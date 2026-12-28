// made in Kim.T.W. 수정일 : 2026-12-19
//! ATH9K 의 [`WifiDev`] 구현 — 걸음 기계(`hw::Ath9k`)를 `poll` 마다 한 걸음씩 돌리고, 주변 공유기 훑기(수동: 채널마다 맞추고 비콘을 듣는다)를 한다.
//! 접속(인증 → 결합 → 키 → 데이터)은 같은 파일에서 한다: 인증·결합 프레임은 `dot11` 으로 만들어 송신 큐 0 으로 보내고, 응답은 수신 줄에서 가려낸다.
//! 데이터는 하드웨어 CCMP(키 캐시) — 송신은 CCMP 머리(PN)를 우리가 붙이고 칩이 암호화·MIC, 수신은 칩이 복호한 것에서 머리·MIC 를 떼고 PN 반복을 막는다.
//! Copyright (c) 2008-2011 Atheros Communications Inc. 등 — ISC 허가 (Permission to use, copy, modify, and/or distribute this software for any purpose with or without fee is hereby granted, provided that the above copyright notice and this permission notice appear in all copies).
//!
//! 규칙 대응: MSX 는 멈추지 않는다(`poll` 한 번은 한 걸음 ≤ 60 ms, 프레임은 한 번에 8 개까지), 무거운 일은 이 걸음 기계가 IO 쪽에서 조금씩,
//! 칩이 안 움직이면 30 초 지킴이가 `Failed` 로 끝낸다(켜기), 채널 맞추기가 3 번 잇따라 실패해도 `Failed`.

use crate::bus::Bus;
use crate::dev::{AssocState, DevState, KeyInfo, WifiDev};
use crate::dma::Take;
use crate::keys::{self, KeyMap};
use crate::dot11::{self, Ap, ApList};
use crate::hw::{Ath9k, Step};
use crate::tx::{self, Poll};

/// 훑는 채널 (2.4 GHz 1~11 번 — 규제 입력이 정해지기 전이라 모든 나라에서 열린 채널만)
pub const SCAN_CHANNELS: [u8; 11] = [1, 6, 11, 2, 3, 4, 5, 7, 8, 9, 10];
/// 채널마다 듣는 시간 (ms) — 비콘 간격 102.4 ms 보다 조금 길게
pub const DWELL_MS: u32 = 120;
/// 켜기 지킴이 (ms)
pub const BOOT_WATCHDOG_MS: u32 = 30_000;
/// `poll` 한 번에 꺼내는 프레임 상한
const FRAMES_PER_POLL: usize = 8;
/// 수신 세기 환산에 쓰는 소음 바닥 (dBm). 리눅스는 보정된 값(`ah->noise`)을 더하지만 이 블록은 보정 전이라 고정 −95.
const NOISE_DBM: i32 = -95;
/// 인증·결합 응답 기다림 (ms)과 시도 수 — 다른 블록의 `QUICK_ASSOC` 규칙(인증 0.6 초·결합 0.8 초 × 3)
pub const AUTH_WAIT_MS: u32 = 600;
pub const ASSOC_WAIT_MS: u32 = 800;
pub const JOIN_TRIES: u8 = 3;
/// 접속한 뒤 비콘이 이만큼(ms) 없으면 끊김
pub const BEACON_LOST_MS: u32 = 8_000;
/// 받은 데이터를 쌓아 두는 칸 수
const RXQ: usize = 4;
const ETH_MAX: usize = 1536;
/// 실패 번호 (`assoc_state` 의 `Failed(n)`)
pub const F_AUTH_TIMEOUT: i32 = 1;
pub const F_ASSOC_TIMEOUT: i32 = 2;
pub const F_AUTH_REFUSED: i32 = 3;
pub const F_ASSOC_REFUSED: i32 = 4;
pub const F_CHANNEL: i32 = 5;
pub const F_TXFULL: i32 = 6;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mode {
    Off,
    /// 호스트가 끔 (`power_off`): 더는 아무것도 안 한다
    Down,
    Boot,
    Idle,
    /// 채널 맞추는 중 (걸음 기계)
    Switch,
    /// 채널에서 듣는 중
    Listen,
    /// 접속할 채널로 맞추는 중
    JoinSwitch,
    /// 인증 요청을 보내고 기다림
    Auth,
    /// 결합 요청을 보내고 기다림
    Assoc,
    /// 접속됨
    Joined,
    Failed,
}

pub struct Ath9kDev<B: Bus> {
    pub hw: Ath9k<B>,
    mode: Mode,
    st: DevState,
    aps: ApList,
    mac: [u8; 6],
    chan_idx: usize,
    t_start: u32,
    t_listen: u32,
    scanning: bool,
    bad_chan: u8,
    /// 훑은 채널 수·받은 비콘 수 (시험·기록용)
    pub scanned: u32,
    pub beacons: u32,
    buf: [u8; crate::dma::RX_DATABUF],
    // ---- 접속 ----
    now: u32,
    cur_freq: u16,
    target: Ap,
    ssid: [u8; 32],
    ssid_len: u8,
    assoc: AssocState,
    t_state: u32,
    tries: u8,
    seq: u16,
    keymap: KeyMap,
    ptk: Option<u32>,
    tx_pn: u64,
    /// 받을 수 있는 가장 작은 PN (0 = 아직 하나도 못 받음). 개별 키는 TID(0~15, 16 = 비QoS)별
    rx_pn_ptk: [u64; 17],
    /// 그룹 키 번호(0~3) × TID
    rx_pn_gtk: [[u64; 17]; 4],
    gtk_set: [bool; 4],
    port: bool,
    lost: bool,
    t_beacon: u32,
    rxq: [[u8; ETH_MAX]; RXQ],
    rxq_len: [usize; RXQ],
    rxq_head: usize,
    rxq_n: usize,
    /// 시험·기록용 세는 값
    pub rx_dropped_unprotected: u32,
    pub rx_replay: u32,
    /// `start` 가 켜기를 시작했고 시계는 첫 `poll` 이 잡는다
    t0_pending: bool,
}

impl<B: Bus> Ath9kDev<B> {
    pub fn new(bus: B, device: u16) -> Self {
        Self {
            hw: Ath9k::new(bus, device),
            mode: Mode::Off,
            st: DevState::Off,
            aps: ApList::default(),
            mac: [0; 6],
            chan_idx: 0,
            t_start: 0,
            t_listen: 0,
            scanning: false,
            bad_chan: 0,
            scanned: 0,
            beacons: 0,
            buf: [0; crate::dma::RX_DATABUF],
            now: 0,
            cur_freq: 0,
            target: Ap::EMPTY,
            ssid: [0; 32],
            ssid_len: 0,
            assoc: AssocState::Idle,
            t_state: 0,
            tries: 0,
            seq: 0,
            keymap: KeyMap::default(),
            ptk: None,
            tx_pn: 0,
            rx_pn_ptk: [0; 17],
            rx_pn_gtk: [[0; 17]; 4],
            gtk_set: [false; 4],
            port: false,
            lost: false,
            t_beacon: 0,
            rxq: [[0; ETH_MAX]; RXQ],
            rxq_len: [0; RXQ],
            rxq_head: 0,
            rxq_n: 0,
            rx_dropped_unprotected: 0,
            rx_replay: 0,
            t0_pending: false,
        }
    }

    fn fail(&mut self, code: i32) {
        self.mode = Mode::Failed;
        self.st = DevState::Failed(code);
        self.scanning = false;
    }

    fn begin_chan(&mut self) {
        let ch = SCAN_CHANNELS[self.chan_idx];
        self.hw.scanning = true;
        let f = dot11::chan_freq(u32::from(ch)) as u16;
        self.cur_freq = f;
        self.hw.begin_start_channel(crate::ini::Mode::G20, f);
        self.mode = Mode::Switch;
    }

    /// 받은 프레임 처리 (한 번에 8 개까지): 훑는 중이면 비콘·프로브 응답, 접속 중이면 인증·결합 응답, 접속 뒤엔 데이터·끊김 알림
    fn drain(&mut self) {
        let freq = u32::from(self.cur_freq);
        for _ in 0..FRAMES_PER_POLL {
            if self.rxq_n >= RXQ {
                break; // 받은 데이터가 안 비워졌다 → 더 안 꺼냄(칩 줄에 그대로)
            }
            match self.hw.rx.take(&mut self.hw.bus, &mut self.buf) {
                Take::None => break,
                Take::Dropped => {}
                Take::Frame(st, n) => self.on_frame(st, n, freq),
            }
        }
    }

    fn on_frame(&mut self, st: crate::dma::RxStatus, n: usize, freq: u32) {
        // 칩이 32 비트 경계로 넣은 머리 뒤 빈 칸 제거 (`ath9k_cmn_rx_skb_postprocess`)
        let mut n = n;
        if n >= 2 {
            let hl = if self.buf[0] & 0x0c == 0x08 { dot11::data_hdr_len(&self.buf[..n]) } else { 24 };
            let pad = hl & 3;
            if self.buf[0] & 0x0c == 0x08 && pad != 0 && n >= hl + pad + 4 {
                self.buf.copy_within(hl + pad..n, hl);
                n -= pad;
            }
        }
        if n < 10 {
            return;
        }
        let ty = self.buf[0] & 0x0c;
        if self.scanning {
            if let Some(ap) = dot11::parse_beacon(&self.buf[..n], freq, NOISE_DBM + i32::from(st.rssi)) {
                self.beacons += 1;
                self.aps.add(&ap);
            }
            return;
        }
        let bssid = self.target.bssid;
        match ty {
            0x00 if n >= 24 && self.buf[10..16] == bssid => self.on_mgmt(n),
            0x08 if self.mode == Mode::Joined => self.on_data(st, n),
            _ => {}
        }
    }

    fn on_mgmt(&mut self, n: usize) {
        let sub = self.buf[0] & 0xfc;
        match (sub, self.mode) {
            (0xb0, Mode::Auth) if n >= 30 => {
                let (alg, sq, status) = (u16::from_le_bytes([self.buf[24], self.buf[25]]), u16::from_le_bytes([self.buf[26], self.buf[27]]), u16::from_le_bytes([self.buf[28], self.buf[29]]));
                if alg != 0 || sq != 2 {
                    return; // 엉뚱한 응답은 무시 (다시 기다림)
                }
                if status != 0 {
                    self.fail_join(F_AUTH_REFUSED);
                    return;
                }
                self.tries = 0;
                self.send_assoc();
                self.mode = Mode::Assoc;
            }
            (0x10, Mode::Assoc) if n >= 30 => {
                let status = u16::from_le_bytes([self.buf[26], self.buf[27]]);
                let aid = u16::from_le_bytes([self.buf[28], self.buf[29]]) & 0x3fff;
                if status != 0 {
                    self.fail_join(F_ASSOC_REFUSED);
                    return;
                }
                // `ath9k_hw_write_associd` — 이제부터 내 공유기의 비콘이 걸러져 들어온다
                crate::mac::write_associd(&mut self.hw.bus, &self.target.bssid, aid);
                self.assoc = AssocState::Done;
                self.mode = Mode::Joined;
                self.t_beacon = self.now;
                self.lost = false;
            }
            (0xc0 | 0xa0, Mode::Joined) => self.lost = true, // 해제·인증 해제
            (0x80, Mode::Joined) => self.t_beacon = self.now,
            _ => {}
        }
    }

    fn on_data(&mut self, st: crate::dma::RxStatus, n: usize) {
        let hl = dot11::data_hdr_len(&self.buf[..n]);
        let protected = self.buf[1] & 0x40 != 0;
        let mut end = n;
        let mut pay = hl;
        if protected {
            // 칩이 복호했다는 표시(키 번호)가 있어야 한다. 소프트웨어 복호는 안 한다.
            if st.keyix == 0xff || n < hl + 8 + 8 {
                self.rx_dropped_unprotected += 1;
                return;
            }
            let h = &self.buf[hl..hl + 8];
            let pn = u64::from(h[0]) | u64::from(h[1]) << 8 | u64::from(h[4]) << 16 | u64::from(h[5]) << 24 | u64::from(h[6]) << 32 | u64::from(h[7]) << 40;
            let kid = usize::from(h[3] >> 6);
            let tid = rx_tid(&self.buf[..n]);
            let next = if Some(u32::from(st.keyix)) == self.ptk { &mut self.rx_pn_ptk[tid] } else { &mut self.rx_pn_gtk[kid][tid] };
            if !pn_accept(next, pn) {
                self.rx_replay += 1;
                return;
            }
            pay = hl + 8; // CCMP 머리 건너뜀
            end = n - 8; // MIC
        } else if self.port {
            // 접속 뒤 암호 없는 데이터는 EAPOL 만 받는다 (mac80211 `drop_unencrypted`)
            let et = if n >= hl + 8 { [self.buf[hl + 6], self.buf[hl + 7]] } else { [0; 2] };
            if et != [0x88, 0x8e] {
                self.rx_dropped_unprotected += 1;
                return;
            }
        }
        // 머리 + 자료 를 이어 붙여 `data_to_eth` 가 읽게 한다
        let mut tmp = [0u8; crate::dma::RX_DATABUF];
        tmp[..hl].copy_from_slice(&self.buf[..hl]);
        let m = end - pay;
        tmp[hl..hl + m].copy_from_slice(&self.buf[pay..end]);
        let slot = (self.rxq_head + self.rxq_n) % RXQ;
        let l = dot11::data_to_eth(&tmp[..hl + m], &mut self.rxq[slot]);
        if l > 0 {
            self.rxq_len[slot] = l;
            self.rxq_n += 1;
        }
    }

    fn next_seq(&mut self) -> u16 {
        let s = self.seq;
        self.seq = (self.seq + 1) & 0x0fff;
        s
    }

    /// 인증·결합 요청 한 개 보내기 (관리 프레임: 평문 · 1 Mbps CCK 로 4 번까지)
    fn send_mgmt(&mut self, f: &mut [u8], n: usize) -> bool {
        let sq = self.next_seq() << 4;
        f[22..24].copy_from_slice(&sq.to_le_bytes());
        self.hw.tx.submit(&mut self.hw.bus, &f[..n], tx::RATE_1M, 4, tx::NO_KEY, tx::KEYTYPE_CLEAR, 0, false)
    }

    fn send_auth(&mut self) {
        let mut f = [0u8; 64];
        let n = dot11::build_auth(&mut f, &self.target.bssid, &self.mac);
        if !self.send_mgmt(&mut f, n) {
            self.fail_join(F_TXFULL);
        }
        self.t_state = self.now;
    }

    fn send_assoc(&mut self) {
        let mut f = [0u8; 160];
        let rsn = &self.target.rsn[..usize::from(self.target.rsn_len)];
        let n = dot11::build_assoc(&mut f, &self.target.bssid, &self.mac, &self.ssid[..usize::from(self.ssid_len)], self.target.cap, self.cur_freq > 3000, rsn);
        if !self.send_mgmt(&mut f, n) {
            self.fail_join(F_TXFULL);
        }
        self.t_state = self.now;
    }

    fn fail_join(&mut self, code: i32) {
        self.assoc = AssocState::Failed(code);
        self.mode = Mode::Idle;
    }

    /// 송신 완료 읽기 (한 번에 8 개까지)
    fn reap_tx(&mut self) {
        for _ in 0..8 {
            match self.hw.tx.poll(&mut self.hw.bus) {
                Poll::None => break,
                Poll::Bad | Poll::Done(_) => {}
            }
        }
    }
}

impl<B: Bus> WifiDev for Ath9kDev<B> {
    fn name(&self) -> &'static str {
        "Atheros AR9565"
    }
    fn mac(&self) -> [u8; 6] {
        self.mac
    }
    fn poll(&mut self, now: u32) {
        self.now = now;
        if matches!(self.mode, Mode::Auth | Mode::Assoc | Mode::Joined | Mode::Listen) {
            self.reap_tx();
        }
        match self.mode {
            Mode::Off => {
                self.hw.begin_bring_up();
                self.t_start = now;
                self.st = DevState::Starting;
                self.mode = Mode::Boot;
            }
            Mode::Boot => {
                if self.t0_pending {
                    self.t0_pending = false;
                    self.t_start = now;
                }
                if now.wrapping_sub(self.t_start) > BOOT_WATCHDOG_MS {
                    self.fail(100);
                    return;
                }
                match self.hw.step() {
                    Step::Again => {}
                    Step::Done(Ok(())) => {
                        self.mac = self.hw.eep.as_ref().map(|e| e.mac()).unwrap_or([0; 6]);
                        keys::init_crypto(&mut self.hw.bus); // `ath9k_cmn_init_crypto`
                        self.st = DevState::Ready;
                        self.mode = Mode::Idle;
                    }
                    Step::Done(Err(e)) => self.fail(e.code()),
                }
            }
            Mode::Switch => match self.hw.step() {
                Step::Again => {}
                Step::Done(Ok(())) => {
                    self.bad_chan = 0;
                    self.t_listen = now;
                    self.mode = Mode::Listen;
                }
                Step::Done(Err(e)) => {
                    self.bad_chan += 1;
                    if self.bad_chan >= 3 {
                        self.fail(e.code());
                    } else {
                        self.next_chan();
                    }
                }
            },
            Mode::Listen => {
                self.drain();
                if now.wrapping_sub(self.t_listen) >= DWELL_MS {
                    self.scanned += 1;
                    self.next_chan();
                }
            }
            Mode::JoinSwitch => match self.hw.step() {
                Step::Again => {}
                Step::Done(Ok(())) => {
                    self.tries = 0;
                    self.mode = Mode::Auth;
                    self.send_auth();
                }
                Step::Done(Err(_)) => self.fail_join(F_CHANNEL),
            },
            Mode::Auth | Mode::Assoc => {
                self.drain();
                let (wait, code) = if self.mode == Mode::Auth { (AUTH_WAIT_MS, F_AUTH_TIMEOUT) } else { (ASSOC_WAIT_MS, F_ASSOC_TIMEOUT) };
                if self.mode != Mode::Idle && now.wrapping_sub(self.t_state) >= wait {
                    self.tries += 1;
                    if self.tries >= JOIN_TRIES {
                        self.fail_join(code);
                    } else if self.mode == Mode::Auth {
                        self.send_auth();
                    } else {
                        self.send_assoc();
                    }
                }
            }
            Mode::Joined => {
                self.drain();
                if now.wrapping_sub(self.t_beacon) > BEACON_LOST_MS {
                    self.lost = true;
                }
            }
            Mode::Idle | Mode::Failed | Mode::Down => {}
        }
    }
    fn state(&self) -> DevState {
        self.st
    }
    fn scan_start(&mut self) -> bool {
        if self.mode != Mode::Idle {
            return false;
        }
        self.aps.clear();
        self.scanning = true;
        self.chan_idx = 0;
        self.begin_chan();
        true
    }
    fn scanning(&self) -> bool {
        self.scanning
    }
    fn aps(&self) -> &ApList {
        &self.aps
    }
    fn assoc_start(&mut self, ap: &Ap, ssid: &[u8]) -> bool {
        if !matches!(self.mode, Mode::Idle | Mode::Joined) || ssid.len() > 32 || self.st != DevState::Ready {
            return false;
        }
        self.reset_link();
        self.target = *ap;
        self.ssid[..ssid.len()].copy_from_slice(ssid);
        self.ssid_len = ssid.len() as u8;
        self.assoc = AssocState::Working;
        self.scanning = false;
        self.hw.scanning = false;
        let f = ap.freq as u16;
        if f == self.cur_freq && self.hw.rx_running() {
            // 이미 이 채널에서 듣는 중 → 바로 인증
            self.tries = 0;
            self.mode = Mode::Auth;
            self.send_auth();
        } else {
            self.cur_freq = f;
            let m = if f < 3000 { crate::ini::Mode::G20 } else { crate::ini::Mode::A20 };
            self.hw.begin_start_channel(m, f);
            self.mode = Mode::JoinSwitch;
        }
        true
    }
    fn assoc_state(&self) -> AssocState {
        self.assoc
    }
    fn install_key(&mut self, k: &KeyInfo) -> bool {
        if self.mode != Mode::Joined || !k.cipher_ccmp || k.len != 16 || k.idx > 3 {
            return false;
        }
        let mut key = [0u8; 16];
        key.copy_from_slice(&k.key[..16]);
        let Some(slot) = keys::key_config(&mut self.hw.bus, &mut self.keymap, k.pairwise, k.idx, &key, &k.peer) else {
            return false;
        };
        if k.pairwise {
            self.ptk = Some(slot);
            self.tx_pn = 0;
            self.rx_pn_ptk = [0; 17];
        } else {
            self.gtk_set[usize::from(k.idx)] = true;
            self.rx_pn_gtk[usize::from(k.idx)] = [0; 17];
        }
        true
    }
    fn port_open(&mut self, open: bool) {
        self.port = open;
    }
    fn disassoc(&mut self) {
        self.reset_link();
        self.assoc = AssocState::Idle;
        if self.mode != Mode::Failed && self.mode != Mode::Off && self.mode != Mode::Boot {
            self.mode = Mode::Idle;
        }
    }
    fn tx_eth(&mut self, eth: &[u8]) -> bool {
        if self.mode != Mode::Joined || eth.len() < 14 || eth.len() > ETH_MAX || self.hw.tx.full() {
            return false;
        }
        let mut f = [0u8; 1600];
        let n = dot11::eth_to_data(eth, &self.target.bssid, &mut f);
        if n == 0 {
            return false;
        }
        let sq = self.next_seq() << 4;
        f[22..24].copy_from_slice(&sq.to_le_bytes());
        let eapol = eth[12..14] == [0x88, 0x8e];
        match (self.ptk, eapol) {
            (Some(slot), false) => {
                // CCMP 머리를 머리 24 바이트 뒤에 끼운다 (`GENERATE_IV`): PN 은 1 부터
                self.tx_pn += 1;
                let pn = self.tx_pn;
                f.copy_within(24..n, 32);
                f[24] = pn as u8;
                f[25] = (pn >> 8) as u8;
                f[26] = 0;
                f[27] = 0x20;
                f[28] = (pn >> 16) as u8;
                f[29] = (pn >> 24) as u8;
                f[30] = (pn >> 32) as u8;
                f[31] = (pn >> 40) as u8;
                f[1] |= 0x40; // 보호됨
                self.hw.tx.submit(&mut self.hw.bus, &f[..n + 8], tx::RATE_6M, 4, slot as u8, tx::KEYTYPE_AES, 8, false)
            }
            _ => self.hw.tx.submit(&mut self.hw.bus, &f[..n], tx::RATE_6M, 4, tx::NO_KEY, tx::KEYTYPE_CLEAR, 0, false),
        }
    }
    fn rx_eth(&mut self, buf: &mut [u8]) -> usize {
        if self.rxq_n == 0 {
            return 0;
        }
        let i = self.rxq_head;
        let l = self.rxq_len[i];
        if l > buf.len() {
            return 0;
        }
        buf[..l].copy_from_slice(&self.rxq[i][..l]);
        self.rxq_head = (i + 1) % RXQ;
        self.rxq_n -= 1;
        l
    }
    fn link_lost(&self) -> bool {
        self.lost
    }
}

impl<B: Bus> Ath9kDev<B> {
    /// 호스트의 `start`: 켜기를 시작한다 (30 초 시계는 첫 `poll` 부터). 이미 시작했으면 지금 상태만 돌려준다.
    pub fn start(&mut self) -> DevState {
        if self.mode == Mode::Off {
            self.hw.begin_bring_up();
            self.st = DevState::Starting;
            self.mode = Mode::Boot;
            self.t0_pending = true;
        }
        self.st
    }
    /// 호스트의 `power_off`: 수신을 멈추고 키·주소를 지우고 더는 일하지 않는다 (칩 전원은 호스트가 끈다)
    pub fn power_off(&mut self) {
        if self.mode == Mode::Off || self.mode == Mode::Down || self.mode == Mode::Boot || self.mode == Mode::Failed {
            self.mode = Mode::Down;
            self.st = DevState::Off;
            return;
        }
        self.reset_link();
        let _ = crate::mac::stop_recv(&mut self.hw.bus, &mut self.hw.rx);
        self.assoc = AssocState::Idle;
        self.mode = Mode::Down;
        self.st = DevState::Off;
    }
    /// 접속 상태 지우기 (`ath9k_hw_write_associd(0)`·키 캐시 칸 지움)
    fn reset_link(&mut self) {
        if self.assoc == AssocState::Done || self.ptk.is_some() || self.gtk_set.iter().any(|g| *g) {
            for e in 0..crate::regdefs::AR_KEYTABLE_SIZE {
                if self.keymap.test(e) {
                    keys::keyreset(&mut self.hw.bus, e);
                }
            }
            crate::mac::write_associd(&mut self.hw.bus, &[0; 6], 0);
        }
        self.keymap.clear_all();
        self.ptk = None;
        self.gtk_set = [false; 4];
        self.tx_pn = 0;
        self.rx_pn_ptk = [0; 17];
        self.rx_pn_gtk = [[0; 17]; 4];
        self.port = false;
        self.lost = false;
        self.rxq_n = 0;
        self.rxq_head = 0;
    }
    /// 지금 훑는 채널 번호 (`SCAN_CHANNELS` 안 순서) — 시험·기록용
    pub fn hw_chan(&self) -> usize {
        self.chan_idx.min(SCAN_CHANNELS.len() - 1)
    }
    /// 채널 맞추는 중인가 — 시험용
    pub fn hw_mode_switching(&self) -> bool {
        self.mode == Mode::Switch
    }
    /// 다음 채널로 (끝이면 훑기 끝)
    fn next_chan(&mut self) {
        self.chan_idx += 1;
        if self.chan_idx >= SCAN_CHANNELS.len() {
            self.scanning = false;
            self.hw.scanning = false;
            self.mode = Mode::Idle;
        } else {
            self.begin_chan();
        }
    }
}

/// 수신 프레임의 TID (QoS 데이터면 QoS 제어의 하위 4비트, 아니면 16)
pub(crate) fn rx_tid(f: &[u8]) -> usize {
    if f.len() < 2 || f[0] & 0x80 == 0 {
        return 16;
    }
    let off = if f[1] & 3 == 3 { 30 } else { 24 };
    f.get(off).map_or(16, |q| usize::from(q & 0x0f))
}

/// PN 되풀이 검사: `next`(받을 수 있는 가장 작은 PN)보다 작으면 거부, 아니면 `pn + 1` 로 올리고 수락.
/// 처음 `next == 0` 은 '하나도 못 받음' 이라 PN 0 도 받는다. 48비트 끝(`2^48 - 1`)을 받으면 이후는 모두 거부.
pub(crate) fn pn_accept(next: &mut u64, pn: u64) -> bool {
    if pn < *next {
        return false;
    }
    *next = pn + 1;
    true
}
