// made in Kim.T.W. 수정일 : 2026-12-19
//! 3단계: MAC 켜기 → 채널·보정 → 스캔(능동·수동) → 인증·결합 → 데이터 송수신(소프트웨어 CCMP).
//!
//! 접속 순서(WPA2 4-way, IP/DHCP)는 호스트의 공통 계층(`wifi::dev::WifiLink`)이 한다 — 이 블록은 `WifiDev` 모양 그대로
//! 스캔·결합·키·이더넷 프레임만 맡는다 (AC3165·AC8265 블록과 같은 일). 키는 칩의 WCID 표에 넣지 않고 **소프트웨어 CCMP** (`wpa.rs`):
//! 보낼 때 TXINFO 의 WIV 를 켜고 TXWI 의 wcid 를 0xFF 로 두어 칩이 프레임을 건드리지 않게 하고, 받을 때는 칩이 풀지 않은(RXINFO 의 Decrypted = 0) 것을 푼다.
//!
//! 한 번 부를 때([`Link::step`]) 하는 일: 받기 끝점 읽기 최대 몇 번 + 채널 표 한두 걸음. 호스트 예산(벌크 16·제어 64·60 ms) 안에 넉넉히 든다.
//! 보내기는 `tx_eth`·결합 프레임 모두 벌크 OUT 한 번(한도 20 ms). 안 나가면 그 프레임만 버리고 세어 둔다 — 자꾸 안 나가면 장치 실패로 알린다.

use core::fmt::Write;

use crate::bus::{EP_IN_RX, EP_OUT_AC_BE, Regs, ReqRec, UsbBus};
use crate::dot11::{self, Ap, ApList, SEC_WPA2};
use crate::frame::{self, MGMT_RATE, OFDM_6M, QSEL_EDCA};
use crate::mcu::Seq;
use crate::radio::{self, Op, Prog, RadioFail, RunStatus, Runner};
use crate::regs::*;
use crate::wpa::{self, Aes128};

/// 논리 보내기 끝점: 관리 프레임용 (HCCA)
pub const EP_OUT_MGMT: u8 = 5; // 호스트가 열지 않아 v5 는 쓰지 않음 (시험이 "끝점 5 로는 안 나감"을 확인)
/// 받기 꾸러미 크기 (호스트 받기 걸어 둔 크기 16 KiB)
pub const RX_BUF: usize = 16 * 1024;
/// 받은 이더넷 프레임 줄 (칸 수 × 칸 크기)
pub const RXQ: usize = 16;
pub const RXQ_BYTES: usize = 1600;
/// 훑는 채널 (한국·유럽 2.4 GHz 1..=13)
pub const SCAN_CHANNELS: [u8; 13] = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13];
/// 능동 훑기 채널당 기다림 (ms): 프로브 요청을 보낸 뒤 응답·비콘을 듣는 시간
pub const DWELL_ACTIVE_MS: u32 = 60;
/// 수동 훑기 채널당 기다림 (ms): 비콘 간격 102.4 ms 를 넘겨야 비콘을 한 번은 듣는다
pub const DWELL_PASSIVE_MS: u32 = 120;
/// 인증·결합 요청을 보내고 답을 기다리는 시간 (ms)과 시도 횟수
pub const MGMT_WAIT_MS: u32 = 400;
pub const MGMT_TRIES: u8 = 3;
/// 연결된 공유기 프레임이 이만큼 안 오면 끊김으로 본다 (비콘은 ~0.1 초마다)
pub const BEACON_LOST_MS: u32 = 6000;
/// 보내기 벌크 OUT 시간 한도 (ms) — 호스트 한 번 부름 60 ms 안에 들게
pub const TX_TIMEOUT_MS: u32 = 20;
/// 이만큼 연달아 실패하면 장치 실패로 알림
pub const MAX_BULK_ERRS: u8 = 4;
/// 한 번 부를 때 하는 걸음 수 (받기 읽기는 부를 때마다 한 번 + 걸음마다 MCU 벌크 2 이하 → 1 + 6×2 + 보내기 1 ≤ 호스트 벌크 한도 16)
const STEPS_PER_POLL: usize = 6;
/// 한 번 부를 때 쓰는 시간 (ms) — 넘으면 더 하지 않고 돌아간다
const POLL_BUDGET_MS: u32 = 12;

/// 결합 실패 번호 (`assoc_state` 의 번호)
pub const AC_AUTH_TIMEOUT: i32 = 1;
pub const AC_ASSOC_TIMEOUT: i32 = 2;
pub const AC_AUTH_REFUSED: i32 = 3;
pub const AC_ASSOC_REFUSED: i32 = 4;
pub const AC_CHAN: i32 = 5;
pub const AC_TX: i32 = 6;
pub const AC_DEAD: i32 = 7;

/// 장치 실패 번호 (90..94 는 [`RadioFail::code`])
pub const F_RX_BULK: i32 = 95;
pub const F_TX_BULK: i32 = 96;
pub const F_USB: i32 = 97;

/// 훑는 동안·쉬는 동안 받기 거름 (원본 MAC 표의 처음 값 0x17F97: 나한테 온 것이 아닌 유니캐스트는 버리고 관리 프레임·방송은 받음)
pub const RX_FILTER_SCAN: u32 = 0x0001_7F97;
/// 결합한 뒤: 다른 BSS 프레임도 버림 (비트 3)
pub const RX_FILTER_LINKED: u32 = RX_FILTER_SCAN | 0x8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Init,
    Boot,
    Ready,
    Scan,
    Assoc,
    Linked,
    Dead,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Job {
    None,
    ScanHop,
    AssocHop,
    Leave,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Cx {
    Idle,
    Hop,
    Auth(u8),
    Assoc(u8),
    Done,
    Failed(i32),
}

/// 기록 한 줄 (ASCII, 할당 없음)
struct Line {
    b: [u8; 160],
    n: usize,
}

impl Write for Line {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        let k = s.len().min(self.b.len() - self.n);
        self.b[self.n..self.n + k].copy_from_slice(&s.as_bytes()[..k]);
        self.n += k;
        Ok(())
    }
}

/// 기록 한 줄 한도 (호스트 기록 줄 한도 110 바이트에서 여유)
pub const LOG_MAX: usize = 108;

/// 처음 몇 개 데이터 프레임을 줄로 남기는 수
const D_LOG_N: u8 = 6;
/// 거른 프레임을 줄로 남기는 수 / 칩 보내기 결과를 줄로 남기는 수 / 결과를 기다리는 한도·읽는 간격 (ms)
const DROP_LOG_N: u8 = 6;
const TXS_LOG_N: u8 = 12;
const TXS_WAIT_MS: u32 = 1500;
const TXS_EVERY_MS: u32 = 20;
const TXS_FIFO: u32 = 0x1718;
const TXS_FIFO_EXT: u32 = 0x1798;
/// 호스트가 이 시간 넘게 안 부르면 로그에 남김 (ms)
const GAP_NOTE_MS: u32 = 150;

/// 이더넷 프레임의 (종류, UDP 대상 포트 또는 0) — DHCP 는 67/68, ARP 는 0
fn eth_kind(eth: &[u8]) -> (u16, u16) {
    let et = u16::from(eth[12]) << 8 | u16::from(eth[13]);
    let port = if et == 0x0800 && eth.len() >= 14 + 20 + 4 && eth[23] == 17 {
        let ihl = usize::from(eth[14] & 0x0F) * 4;
        if eth.len() >= 14 + ihl + 4 { u16::from(eth[14 + ihl + 2]) << 8 | u16::from(eth[14 + ihl + 3]) } else { 0 }
    } else {
        0
    };
    (et, port)
}

fn note<B: UsbBus + ?Sized>(bus: &mut B, a: core::fmt::Arguments<'_>) {
    let mut l = Line { b: [0; 160], n: 0 };
    let _ = l.write_fmt(a);
    let n = l.n.min(LOG_MAX);
    if let Ok(s) = core::str::from_utf8(&l.b[..n]) {
        bus.log(s);
    }
}

fn past(now: u32, t: u32) -> bool {
    now.wrapping_sub(t) as i32 >= 0
}

fn pn_u64(pn: &[u8; 6]) -> u64 {
    u64::from_le_bytes([pn[0], pn[1], pn[2], pn[3], pn[4], pn[5], 0, 0])
}

/// 통계 (기록·시험용)
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Stats {
    pub rx_pkts: u32,
    pub rx_bad: u32,
    pub rx_data: u32,
    pub rx_drop_crc: u32,
    pub rx_replay: u32,
    pub rx_dec_fail: u32,
    pub tx_ok: u32,
    pub tx_fail: u32,
    pub mgmt_tx: u32,
    pub hops: u32,
    /// 보내기 성공을 종류별로 (관리 / 데이터 / EAPOL) — 모두 끝점 1(EDCA BE)로 나감
    pub tx_mgmt_ok: u32,
    pub tx_data_ok: u32,
    pub tx_eapol_ok: u32,
    /// 받은 관리 프레임, 받은 데이터(그룹 주소), 거른 이유별
    pub rx_mgmt: u32,
    pub rx_data_mc: u32,
    pub rx_drop_flt: u32,
    pub rx_drop_q: u32,
    /// 공유기가 되돌려 준 우리 방송 (버리는 게 맞음)
    pub rx_echo: u32,
    /// 칩이 올려 준 보내기 결과: 읽은 수 / 그중 ACK 받음
    pub txs_n: u32,
    pub txs_ok: u32,
}

impl Stats {
    pub const fn zero() -> Self {
        Self { rx_pkts: 0, rx_bad: 0, rx_data: 0, rx_drop_crc: 0, rx_replay: 0, rx_dec_fail: 0, tx_ok: 0, tx_fail: 0, mgmt_tx: 0, hops: 0, tx_mgmt_ok: 0, tx_data_ok: 0, tx_eapol_ok: 0, rx_mgmt: 0, rx_data_mc: 0, rx_drop_flt: 0, rx_drop_q: 0, rx_echo: 0, txs_n: 0, txs_ok: 0 }
    }
}

pub struct Link {
    mode: Mode,
    job: Job,
    mac: [u8; 6],
    pub seq: Seq,
    prog: Prog,
    run: Runner,
    now: u32,
    /// 보낸 제어 요청 수·잘 끝난 마지막 셋 (걸음을 넘어 이어짐)
    req_n: u32,
    ring: [ReqRec; 3],
    dead: Option<i32>,
    t_boot: u32,
    boot_note: bool,
    cal_ok: bool,
    cur_ch: u8,
    band_set: bool,
    // 훑기
    scan_idx: usize,
    scan_passive: bool,
    scan_wait: u32,
    scan_phase: u8,
    scan_ch_aps: usize,
    aps: ApList,
    // 결합
    target: Ap,
    ssid: [u8; 32],
    ssid_len: usize,
    cx: Cx,
    cx_t: u32,
    cx_t0: u32,
    aid: u16,
    last_heard: u32,
    lost: bool,
    port: bool,
    // 키
    tk: Option<Aes128>,
    gtk: Option<Aes128>,
    gtk_raw: [u8; 16],
    grp_tkip: bool,
    tx_pn: u64,
    /// 받은 쪽 PN 기억 — TID 0..15 와 QoS 없는 프레임(16) 마다 따로 (표준은 TID 마다 재전송 방지를 따로 센다).
    /// 값 = 다음에 받을 수 있는 가장 작은 PN (= 마지막 PN + 1). 0 = 아직 하나도 못 받음 → 첫 프레임은 PN 0 이어도 받는다 (진짜 로그: 공유기의 첫 OFFER 가 PN 0)
    rx_pn_u: [u64; 17],
    rx_pn_g: [u64; 17],
    hwdec_noted: bool,
    decfail_noted: bool,
    // 받은 이더넷 프레임 줄
    rxq: [[u8; RXQ_BYTES]; RXQ],
    rxq_len: [u16; RXQ],
    rxq_head: usize,
    rxq_tail: usize,
    rxbuf: [u8; RX_BUF],
    fr: [u8; 2304],
    plain: [u8; 2304],
    rx_errs: u8,
    tx_errs: u8,
    pub stats: Stats,
    /// 포트가 열린 때 (0 = 아직) · 요약 줄을 어디까지 냈나 · 열린 뒤 처음 몇 프레임 기록 수
    up_t0: u32,
    /// 칩 보내기 결과 읽기: 기다리는 프레임 수 · 그만 볼 때 · 마지막 읽은 때 · 남긴 줄 수 · 거름 줄 수 · 다음 PID
    txs_pend: u8,
    txs_until: u32,
    txs_last: u32,
    txs_logs: u8,
    drop_logs: u8,
    next_pid: u8,
    /// 걸음 사이 가장 긴 틈 (ms) — 호스트가 오래 안 불렀으면 받기 큐가 넘쳐 프레임을 잃을 수 있다
    gap_last: u32,
    gap_max: u32,
    gap_logs: u8,
    up_state: u8,
    d_tx_n: u8,
    d_rx_n: u8,
    /// 데이터 속도 (OFDM 번호, 0 = 6 Mbps)
    pub data_rate: u8,
}

impl Link {
    pub const fn new() -> Self {
        Self {
            mode: Mode::Init,
            job: Job::None,
            mac: [0; 6],
            seq: Seq(8),
            prog: Prog::new(),
            run: Runner::new(),
            now: 0,
            req_n: 0,
            ring: [ReqRec { n: 0, req_type: 0, req: 0, value: 0, index: 0, len: 0, data: 0 }; 3],
            dead: None,
            t_boot: 0,
            boot_note: false,
            cal_ok: true,
            cur_ch: 0,
            band_set: false,
            scan_idx: 0,
            scan_passive: false,
            scan_wait: 0,
            scan_phase: 0,
            scan_ch_aps: 0,
            aps: ApList::new(),
            target: Ap::EMPTY,
            ssid: [0; 32],
            ssid_len: 0,
            cx: Cx::Idle,
            cx_t: 0,
            cx_t0: 0,
            aid: 0,
            last_heard: 0,
            lost: false,
            port: false,
            tk: None,
            gtk: None,
            gtk_raw: [0; 16],
            grp_tkip: false,
            tx_pn: 0,
            rx_pn_u: [0; 17],
            rx_pn_g: [0; 17],
            hwdec_noted: false,
            decfail_noted: false,
            rxq: [[0; RXQ_BYTES]; RXQ],
            rxq_len: [0; RXQ],
            rxq_head: 0,
            rxq_tail: 0,
            rxbuf: [0; RX_BUF],
            fr: [0; 2304],
            plain: [0; 2304],
            rx_errs: 0,
            tx_errs: 0,
            stats: Stats::zero(),
            up_t0: 0,
            txs_pend: 0,
            txs_until: 0,
            txs_last: 0,
            txs_logs: 0,
            drop_logs: 0,
            next_pid: 0,
            gap_last: 0,
            gap_max: 0,
            gap_logs: 0,
            up_state: 0,
            d_tx_n: 0,
            d_rx_n: 0,
            data_rate: OFDM_6M,
        }
    }

    // ------------------------------------------------------------ 겉 모양 (호스트가 부르는 것)

    /// 2단계가 끝난 뒤 한 번: 3단계를 시작한다
    pub fn start(&mut self, mac: [u8; 6], now: u32) {
        if self.mode != Mode::Init {
            return;
        }
        self.mac = mac;
        self.t_boot = now;
        self.now = now;
        self.mode = Mode::Boot;
        self.prog.clear();
        let m = u32::from_le_bytes([mac[0], mac[1], mac[2], mac[3]]);
        let m1 = u32::from(mac[4]) | u32::from(mac[5]) << 8;
        let p = &mut self.prog;
        // MAC 주소·BSSID(처음엔 내 주소) — 원본 AsicSetBssid·리눅스 mt76x02_mac_setaddr
        p.push(Op::Wr(MAC_ADDR_DW0, m));
        p.push(Op::Wr(MAC_ADDR_DW1, m1 | 0xFF << 16));
        p.push(Op::Wr(MAC_BSSID_DW0, m));
        p.push(Op::Wr(MAC_BSSID_DW1, m1));
        // 리눅스 mt76x02u_mac_start: 보내기만 켜고 DMA 가 쉴 때까지 → 받기 거름 → 받기까지 켜고 쉴 때까지
        p.push(Op::Wr(MAC_SYS_CTRL, MAC_SYS_ENABLE_TX));
        p.push(Op::PollIdle(200));
        p.push(Op::Wr(RX_FILTR_CFG, RX_FILTER_SCAN));
        p.push(Op::Wr(MAC_SYS_CTRL, MAC_SYS_ENABLE_TX | MAC_SYS_ENABLE_RX));
        p.push(Op::PollIdle(50));
        // R 보정 → 채널 1 (대역 표 다 씀 + VCO) → 전체 보정
        p.push(Op::Cal(CAL_R, 0));
        radio::set_channel(p, 1, true, false);
        radio::full_cal(p);
        self.run.restart();
        self.cur_ch = 1;
        self.band_set = true;
    }

    pub fn booted(&self) -> bool {
        !matches!(self.mode, Mode::Init | Mode::Boot | Mode::Dead)
    }

    pub fn failed(&self) -> Option<i32> {
        self.dead
    }

    pub fn is_linked(&self) -> bool {
        self.mode == Mode::Linked
    }

    pub fn cur_channel(&self) -> u8 {
        self.cur_ch
    }

    pub fn cal_ok(&self) -> bool {
        self.cal_ok
    }

    /// 훑기를 시작한다 (`passive` = 프로브 요청 없이 비콘만 듣기). 지금 못 하면 `false`
    pub fn scan_start(&mut self, passive: bool) -> bool {
        if self.mode != Mode::Ready || self.job != Job::None {
            return false;
        }
        self.aps.clear();
        self.scan_idx = 0;
        self.scan_passive = passive;
        self.mode = Mode::Scan;
        self.scan_hop();
        true
    }

    pub fn scanning(&self) -> bool {
        self.mode == Mode::Scan
    }

    pub fn aps(&self) -> &ApList {
        &self.aps
    }

    /// 새로 결합한다 (쉬는 중일 때만)
    pub fn assoc_start(&mut self, ap: &Ap, ssid: &[u8]) -> bool {
        if self.mode != Mode::Ready || self.job != Job::None || ssid.is_empty() || ssid.len() > 32 || !(1..=13).contains(&ap.chan) || ap.sec != SEC_WPA2 {
            return false;
        }
        self.target = *ap;
        self.ssid = [0; 32];
        self.ssid[..ssid.len()].copy_from_slice(ssid);
        self.ssid_len = ssid.len();
        self.tk = None;
        self.gtk = None;
        self.tx_pn = 0;
        self.rx_pn_u = [0; 17];
        self.rx_pn_g = [0; 17];
        self.hwdec_noted = false;
        self.gap_max = 0;
        self.gap_logs = 0;
        self.txs_pend = 0;
        self.txs_logs = 0;
        self.drop_logs = 0;
        self.decfail_noted = false;
        self.port = false;
        self.lost = false;
        self.aid = 0;
        self.cx = Cx::Hop;
        self.cx_t0 = self.now;
        self.mode = Mode::Assoc;
        // 공유기 채널로 바꾸고 BSSID 를 쓰고 받기 거름을 "내 BSS 만" 으로
        let ch = ap.chan as u8;
        self.prog.clear();
        radio::set_channel(&mut self.prog, ch, false, false);
        let b = &ap.bssid;
        self.prog.push(Op::Wr(MAC_BSSID_DW0, u32::from_le_bytes([b[0], b[1], b[2], b[3]])));
        self.prog.push(Op::Wr(MAC_BSSID_DW1, u32::from(b[4]) | u32::from(b[5]) << 8));
        self.prog.push(Op::Wr(RX_FILTR_CFG, RX_FILTER_LINKED));
        self.run.restart();
        self.job = Job::AssocHop;
        self.cur_ch = ch;
        true
    }

    /// (`AS_*` 종류, 실패 번호)
    pub fn assoc_state(&self) -> (u32, i32) {
        match self.cx {
            Cx::Idle => (drvabi::AS_IDLE, 0),
            Cx::Done => (drvabi::AS_DONE, 0),
            Cx::Failed(c) => (drvabi::AS_FAILED, c),
            _ => (drvabi::AS_WORKING, 0),
        }
    }

    pub fn install_key(&mut self, k: &drvabi::KeyC) -> bool {
        if k.len < 16 || self.cx != Cx::Done {
            return false;
        }
        let mut raw = [0u8; 16];
        raw.copy_from_slice(&k.key[..16]);
        if k.pairwise != 0 {
            if k.cipher_ccmp == 0 {
                return false;
            }
            self.tk = Some(Aes128::new(&raw));
            self.tx_pn = 0;
            self.rx_pn_u = [0; 17];
        } else if k.cipher_ccmp != 0 {
            self.gtk = Some(Aes128::new(&raw));
            self.grp_tkip = false;
            self.rx_pn_g = [0; 17];
        } else {
            self.gtk_raw = raw;
            self.gtk = None;
            self.grp_tkip = true;
            self.rx_pn_g = [0; 17];
        }
        true
    }

    pub fn port_open(&mut self, open: bool) {
        self.port = open;
        if open {
            self.up_t0 = self.now.max(1);
            self.up_state = 0;
            self.d_tx_n = 0;
            self.d_rx_n = 0;
        } else {
            self.up_t0 = 0;
        }
    }

    pub fn link_lost(&self) -> bool {
        self.lost
    }

    /// 끊는다 (칩은 켜 둠). 해제 프레임을 한 번 보내고 받기 거름을 되돌린다
    pub fn disassoc<B: UsbBus + ?Sized>(&mut self, bus: &mut B) {
        let was = matches!(self.mode, Mode::Linked) || (self.mode == Mode::Assoc && !matches!(self.cx, Cx::Hop | Cx::Idle));
        if was {
            let mut f = [0u8; 26];
            f[0] = 0xC0;
            f[4..10].copy_from_slice(&self.target.bssid);
            f[10..16].copy_from_slice(&self.mac);
            f[16..22].copy_from_slice(&self.target.bssid);
            f[24] = 3;
            let _ = self.send_mgmt(bus, &f, true);
        }
        self.tk = None;
        self.gtk = None;
        self.port = false;
        self.lost = false;
        if matches!(self.mode, Mode::Assoc | Mode::Linked) {
            self.cx = Cx::Idle;
            let m = u32::from_le_bytes([self.mac[0], self.mac[1], self.mac[2], self.mac[3]]);
            self.prog.clear();
            self.prog.push(Op::Wr(MAC_BSSID_DW0, m));
            self.prog.push(Op::Wr(MAC_BSSID_DW1, u32::from(self.mac[4]) | u32::from(self.mac[5]) << 8));
            self.prog.push(Op::Wr(RX_FILTR_CFG, RX_FILTER_SCAN));
            self.run.restart();
            self.job = Job::Leave;
            self.mode = Mode::Ready;
        } else if self.mode == Mode::Ready {
            self.cx = Cx::Idle;
        }
    }

    /// 이더넷 프레임 보내기. 보냈으면 `true`
    pub fn tx_eth<B: UsbBus + ?Sized>(&mut self, bus: &mut B, eth: &[u8]) -> bool {
        if !matches!(self.mode, Mode::Linked) || self.cx != Cx::Done || eth.len() < 14 || eth.len() > 1514 {
            return false;
        }
        let eapol = eth[12] == 0x88 && eth[13] == 0x8E;
        if !eapol && !(self.port && self.tk.is_some()) {
            return false;
        }
        let mut fr = [0u8; 1600];
        let n = dot11::eth_to_data(eth, &self.target.bssid, &mut fr);
        if n == 0 {
            return false;
        }
        let total;
        if let Some(key) = self.tk.as_ref() {
            fr[1] |= 0x40;
            self.tx_pn += 1;
            let pn6 = self.tx_pn.to_le_bytes();
            let pn = [pn6[0], pn6[1], pn6[2], pn6[3], pn6[4], pn6[5]];
            let mut hdr = [0u8; 24];
            hdr.copy_from_slice(&fr[..24]);
            let mut out = [0u8; 1700];
            out[..24].copy_from_slice(&hdr);
            let k2 = wpa::ccmp_encrypt(key, &hdr, &pn, 0, &fr[24..n], &mut out[24..]);
            total = 24 + k2;
            fr[..total].copy_from_slice(&out[..total]);
        } else {
            total = n;
        }
        // 소프트웨어 CCMP 이므로 칩이 IV 를 넣지 않게 WIV 를 켜고 wcid 를 0xFF 로 (frame::pack_tx)
        let rate = if eapol { MGMT_RATE } else { (1, self.data_rate) };
        // 처음 데이터 프레임 몇 개는 PID 를 달아 칩의 보내기 결과(ACK 받았나·몇 번 다시 보냈나)를 읽는다
        let pid = if !eapol && self.up_t0 != 0 && self.d_tx_n < D_LOG_N { 2 + self.d_tx_n } else { 0 };
        self.next_pid = pid;
        let ok = self.send(bus, EP_OUT_AC_BE, QSEL_EDCA, &fr[..total], true, rate);
        if ok {
            if pid != 0 {
                self.txs_pend = self.txs_pend.saturating_add(1);
                self.txs_until = self.now.wrapping_add(TXS_WAIT_MS);
            }
            if eapol {
                self.stats.tx_eapol_ok += 1;
            } else {
                self.stats.tx_data_ok += 1;
                if self.d_tx_n < D_LOG_N && self.up_t0 != 0 {
                    self.d_tx_n += 1;
                    let (et, port) = eth_kind(eth);
                    let t = self.now.wrapping_sub(self.up_t0);
                    note(bus, format_args!("MT76U.d tx#{} +{t}ms ep={EP_OUT_AC_BE} len={} et={et:04X} p={port} pn={} pid={pid}", self.d_tx_n, eth.len(), self.tx_pn));
                }
            }
        }
        ok
    }

    /// 받은 이더넷 프레임 하나를 `buf` 에. 0 = 없음
    pub fn rx_eth(&mut self, buf: &mut [u8]) -> usize {
        if self.rxq_head == self.rxq_tail {
            return 0;
        }
        let n = usize::from(self.rxq_len[self.rxq_tail]).min(buf.len());
        buf[..n].copy_from_slice(&self.rxq[self.rxq_tail][..n]);
        self.rxq_tail = (self.rxq_tail + 1) % RXQ;
        n
    }

    // ------------------------------------------------------------ 보내기

    /// 프레임 하나 = 벌크 OUT 한 번
    fn send<B: UsbBus + ?Sized>(&mut self, bus: &mut B, ep: u8, qsel: u8, f: &[u8], ack: bool, rate: (u8, u8)) -> bool {
        let mut buf = [0u8; 2400];
        let pid = core::mem::take(&mut self.next_pid);
        let n = frame::pack_tx_pid(&mut buf, f, qsel, true, rate, 0xFF, ack, pid);
        if n == 0 {
            return false;
        }
        match bus.bulk_out(ep, &buf[..n], TX_TIMEOUT_MS) {
            Ok(()) => {
                self.tx_errs = 0;
                self.stats.tx_ok += 1;
                true
            }
            Err(e) => {
                self.tx_failed(bus, ep, n, e);
                false
            }
        }
    }

    fn tx_failed<B: UsbBus + ?Sized>(&mut self, bus: &mut B, ep: u8, n: usize, e: i32) {
        self.stats.tx_fail += 1;
        self.tx_errs += 1;
        note(bus, format_args!("MT76U.txfail ep={ep} len={n} err={e} ({}) n={}", crate::bus::cause(e), self.stats.tx_fail));
        if self.tx_errs >= MAX_BULK_ERRS {
            self.die(bus, F_TX_BULK, "tx bulk");
        }
    }

    /// 칩이 올려 준 보내기 결과(TX_STAT_FIFO + 확장 칸)를 읽어 줄로 남긴다. 20 ms 에 한 번, 기다리는 프레임이 있을 때만, 읽기는 짧은 한도(10 ms)
    fn txs_poll<B: UsbBus + ?Sized>(&mut self, bus: &mut B, now: u32) {
        if now.wrapping_sub(self.txs_last) < TXS_EVERY_MS {
            return;
        }
        self.txs_last = now;
        if (now.wrapping_sub(self.txs_until) as i32) >= 0 {
            note(bus, format_args!("MT76U.txs none for {} frame(s) in {TXS_WAIT_MS}ms (no ack info from chip)", self.txs_pend));
            self.txs_pend = 0;
            return;
        }
        for _ in 0..4 {
            let mut r = Regs::new(bus);
            let ext = r.rr_once(TXS_FIFO_EXT, 10);
            let st = r.rr_once(TXS_FIFO, 10);
            let (Ok(ext), Ok(st)) = (ext, st) else { return };
            if st & 1 == 0 {
                return;
            }
            let pid = ((ext >> 8) & 0xFF) as u8;
            let ok = st & (1 << 5) != 0;
            self.stats.txs_n += 1;
            self.stats.txs_ok += u32::from(ok);
            if (2..2 + D_LOG_N).contains(&pid) {
                self.txs_pend = self.txs_pend.saturating_sub(1);
            }
            if self.txs_logs < TXS_LOG_N {
                self.txs_logs += 1;
                note(bus, format_args!("MT76U.txs pid={pid} ok={} ack={} retry={} rate={:04X} wcid={:02X}", u8::from(ok), u8::from(st & (1 << 7) != 0), ext & 0xFF, st >> 16, (st >> 8) & 0xFF));
            }
        }
    }

    /// 포트가 열린 뒤 요약 줄을 낼 때가 됐나 (열린 때, +1 s, +3 s, +6 s)
    fn sum_due(&self, now: u32) -> bool {
        let at = [0u32, 1000, 3000, 6000][usize::from(self.up_state.min(3))];
        now.wrapping_sub(self.up_t0) as i32 >= at as i32
    }

    /// 요약 한 줄 (108 바이트 이하): 보내기 성공(관리/데이터/EAPOL)·실패, 받기(관리/데이터/그룹), 거른 것(crc/복호/되풀이/모양/큐)
    fn sum_line<B: UsbBus + ?Sized>(&mut self, bus: &mut B, now: u32) {
        let s = self.stats;
        let tag = ["up", "s1", "s3", "s6"][usize::from(self.up_state.min(3))];
        self.up_state += 1;
        note(
            bus,
            format_args!(
                "MT76U.{tag} +{} tx m{} d{} e{} f{} rx m{} d{} g{} drop c{} x{} r{} s{} q{} echo{} ts{}/{} gap{}",
                now.wrapping_sub(self.up_t0),
                s.tx_mgmt_ok,
                s.tx_data_ok,
                s.tx_eapol_ok,
                s.tx_fail,
                s.rx_mgmt,
                s.rx_data,
                s.rx_data_mc,
                s.rx_drop_crc,
                s.rx_dec_fail,
                s.rx_replay,
                s.rx_drop_flt,
                s.rx_drop_q,
                s.rx_echo,
                s.txs_ok,
                s.txs_n,
                self.gap_max
            ),
        );
    }

    /// 관리 프레임 보내기. 호스트는 끝점 0(명령)·1(EDCA BE)만 열어 주므로 처음부터 끝점 1 + QSEL EDCA 로 보낸다
    /// (진짜 시험에서 끝점 5 는 늘 -2 였고 되돌아온 이 길로 인증·결합이 됐다 — 같은 바이트)
    fn send_mgmt<B: UsbBus + ?Sized>(&mut self, bus: &mut B, f: &[u8], ack: bool) -> bool {
        self.stats.mgmt_tx += 1;
        let ok = self.send(bus, EP_OUT_AC_BE, QSEL_EDCA, f, ack, MGMT_RATE);
        if ok {
            self.stats.tx_mgmt_ok += 1;
        }
        ok
    }

    fn die<B: UsbBus + ?Sized>(&mut self, bus: &mut B, code: i32, why: &str) {
        if self.dead.is_some() {
            return;
        }
        self.dead = Some(code);
        self.mode = Mode::Dead;
        if let Cx::Hop | Cx::Auth(_) | Cx::Assoc(_) = self.cx {
            self.cx = Cx::Failed(AC_DEAD);
        }
        note(bus, format_args!("MT76U.s3fail code={code} why={why} ch={} req#={}", self.cur_ch, self.req_n));
        let k = self.ring;
        for q in k {
            note(bus, format_args!("MT76U.ok #{} {:02X}/{:02X}/{:04X}/{:04X}/{}={:08X}", q.n, q.req_type, q.req, q.value, q.index, q.len, q.data));
        }
    }

    // ------------------------------------------------------------ 걸음

    /// 한 번 부름: 받기 읽기 + 표·상태 몇 걸음
    pub fn step<B: UsbBus + ?Sized>(&mut self, bus: &mut B) {
        if matches!(self.mode, Mode::Init | Mode::Dead) {
            return;
        }
        let t0 = bus.ms();
        if matches!(self.mode, Mode::Assoc | Mode::Linked) {
            if self.gap_last != 0 {
                let g = t0.wrapping_sub(self.gap_last);
                if g > self.gap_max && g < 600_000 {
                    self.gap_max = g;
                }
                if (GAP_NOTE_MS..600_000).contains(&g) && self.gap_logs < 4 {
                    self.gap_logs += 1;
                    note(bus, format_args!("MT76U.gap {g}ms between polls (host did not call; rx may overflow) #{}", self.gap_logs));
                }
            }
            self.gap_last = t0;
        } else {
            self.gap_last = 0;
        }
        for i in 0..STEPS_PER_POLL {
            if matches!(self.mode, Mode::Dead) {
                break;
            }
            self.one_step(bus, i == 0);
            if bus.ms().wrapping_sub(t0) >= POLL_BUDGET_MS {
                break;
            }
        }
    }

    fn one_step<B: UsbBus + ?Sized>(&mut self, bus: &mut B, rx: bool) {
        let now = bus.ms();
        self.now = now;
        if rx && !matches!(self.mode, Mode::Boot) {
            self.rx_poll(bus, now);
            if matches!(self.mode, Mode::Dead) {
                return;
            }
        }
        if self.job != Job::None || self.mode == Mode::Boot {
            self.run_prog(bus, now);
            return;
        }
        if self.mode == Mode::Linked && self.txs_pend > 0 {
            self.txs_poll(bus, now);
        }
        match self.mode {
            Mode::Scan => self.scan_step(bus, now),
            Mode::Assoc => self.assoc_step(bus, now),
            Mode::Linked if self.up_t0 != 0 && self.up_state < 4 && self.sum_due(now) => self.sum_line(bus, now),
            Mode::Linked if !self.lost && past(now, self.last_heard.wrapping_add(BEACON_LOST_MS)) => {
                self.lost = true;
                note(bus, format_args!("MT76U.link lost why=silent ms={}", now.wrapping_sub(self.last_heard)));
            }
            _ => {}
        }
    }

    fn run_prog<B: UsbBus + ?Sized>(&mut self, bus: &mut B, now: u32) {
        let mut r = Regs::new(bus);
        (r.n, r.ring) = (self.req_n, self.ring);
        let st = self.run.step(&mut r, &mut self.seq, &self.prog);
        let (first, n, ring) = (r.first, r.n, r.ring);
        (self.req_n, self.ring) = (n, ring);
        if let Some(e) = first {
            note(bus, format_args!("MT76U.usbfail #{} s3 pc={} {:02X}/{:02X}/{:04X}/{:04X}/{} err={} ({})", e.n, self.run.pc(), e.req_type, e.req, e.value, e.index, e.len, e.err, crate::bus::cause(e.err)));
            self.die(bus, F_USB, "usb in stage 3");
            return;
        }
        match st {
            RunStatus::Busy => {}
            RunStatus::Done => self.prog_done(bus, now),
            RunStatus::Failed(RadioFail::CalTimeout(pc)) => {
                // 보정이 답하지 않아도 접속은 해 본다 — 기록만 남기고 그 줄을 넘어 간다
                self.cal_ok = false;
                note(bus, format_args!("MT76U.cal timeout op={pc} (go on without it)"));
                self.run.resume_after_cal();
                // 펌웨어가 보정에 답하지 않으면 남은 보정도 같다 — 하나마다 1.5 초씩 기다리지 않고 건너뛴다
                let from = self.run.pc();
                for i in from..self.prog.len {
                    if matches!(self.prog.ops[i], Op::Cal(..)) {
                        self.prog.ops[i] = Op::Delay(1);
                    }
                }
            }
            RunStatus::Failed(f) => {
                note(bus, format_args!("MT76U.radio fail {:?} pc={} job={:?}", f, self.run.pc(), self.job));
                self.die(bus, f.code(), "radio");
            }
        }
    }

    fn prog_done<B: UsbBus + ?Sized>(&mut self, bus: &mut B, now: u32) {
        let msgs = self.run.msgs;
        match (self.mode, self.job) {
            (Mode::Boot, _) => {
                if !self.boot_note {
                    self.boot_note = true;
                    note(bus, format_args!("MT76U.s3 boot res=ok ms={} msgs={msgs} cal={}", now.wrapping_sub(self.t_boot), if self.cal_ok { "ok" } else { "timeout" }));
                }
                self.mode = Mode::Ready;
                self.job = Job::None;
            }
            (Mode::Scan, Job::ScanHop) => {
                self.job = Job::None;
                self.scan_phase = 1;
                self.stats.hops += 1;
            }
            (Mode::Assoc, Job::AssocHop) => {
                self.job = Job::None;
                note(bus, format_args!("MT76U.assoc hop ch={} ms={} msgs={msgs}", self.cur_ch, now.wrapping_sub(self.cx_t0)));
                self.cx = Cx::Auth(0);
                self.cx_t = now.wrapping_sub(MGMT_WAIT_MS);
            }
            _ => {
                self.job = Job::None;
            }
        }
        self.run.restart();
    }

    // ------------------------------------------------------------ 훑기

    fn scan_hop(&mut self) {
        let ch = SCAN_CHANNELS[self.scan_idx];
        self.prog.clear();
        radio::set_channel(&mut self.prog, ch, false, true);
        self.run.restart();
        self.job = Job::ScanHop;
        self.cur_ch = ch;
        self.scan_phase = 0;
        self.scan_ch_aps = self.aps.len();
    }

    fn probe_req(&self, out: &mut [u8]) -> usize {
        out[..24].fill(0);
        out[0] = 0x40;
        out[4..10].fill(0xFF);
        out[10..16].copy_from_slice(&self.mac);
        out[16..22].fill(0xFF);
        let mut n = 24;
        out[n..n + 2].copy_from_slice(&[0, 0]);
        n += 2;
        out[n..n + 10].copy_from_slice(&[1, 8, 0x82, 0x84, 0x8B, 0x96, 0x0C, 0x12, 0x18, 0x24]);
        n += 10;
        out[n..n + 3].copy_from_slice(&[3, 1, self.cur_ch]);
        n += 3;
        out[n..n + 6].copy_from_slice(&[50, 4, 0x30, 0x48, 0x60, 0x6C]);
        n + 6
    }

    fn scan_step<B: UsbBus + ?Sized>(&mut self, bus: &mut B, now: u32) {
        match self.scan_phase {
            1 => {
                if !self.scan_passive {
                    let mut f = [0u8; 64];
                    let n = self.probe_req(&mut f);
                    let _ = self.send_mgmt(bus, &f[..n], false);
                }
                self.scan_wait = now.wrapping_add(if self.scan_passive { DWELL_PASSIVE_MS } else { DWELL_ACTIVE_MS });
                self.scan_phase = 2;
            }
            2 if past(now, self.scan_wait) => {
                    let found = self.aps.len() - self.scan_ch_aps;
                    note(bus, format_args!("MT76U.scan ch={} new={} total={} rx={} bad={} crc={}", self.cur_ch, found, self.aps.len(), self.stats.rx_pkts, self.stats.rx_bad, self.stats.rx_drop_crc));
                    self.scan_idx += 1;
                    if self.scan_idx >= SCAN_CHANNELS.len() {
                        note(bus, format_args!("MT76U.scan done aps={} mode={} hops={}", self.aps.len(), if self.scan_passive { "passive" } else { "active" }, self.stats.hops));
                        self.mode = Mode::Ready;
                        self.scan_phase = 0;
                    } else {
                        self.scan_hop();
                    }
            }
            _ => {}
        }
    }

    // ------------------------------------------------------------ 결합

    fn assoc_step<B: UsbBus + ?Sized>(&mut self, bus: &mut B, now: u32) {
        match self.cx {
            Cx::Auth(t) if past(now, self.cx_t.wrapping_add(MGMT_WAIT_MS)) => {
                if t >= MGMT_TRIES {
                    note(bus, format_args!("MT76U.assoc FAIL code={AC_AUTH_TIMEOUT} auth no answer tries={t} ms={}", now.wrapping_sub(self.cx_t0)));
                    self.cx = Cx::Failed(AC_AUTH_TIMEOUT);
                    return;
                }
                let mut f = [0u8; 64];
                let n = dot11::build_auth(&mut f, &self.target.bssid, &self.mac);
                let ok = self.send_mgmt(bus, &f[..n], true);
                note(bus, format_args!("MT76U.assoc auth tx try={} ep={EP_OUT_AC_BE} q={QSEL_EDCA} ok={}", t + 1, u8::from(ok)));
                self.cx = Cx::Auth(t + 1);
                self.cx_t = now;
            }
            Cx::Assoc(t) if past(now, self.cx_t.wrapping_add(MGMT_WAIT_MS)) => {
                if t >= MGMT_TRIES {
                    note(bus, format_args!("MT76U.assoc FAIL code={AC_ASSOC_TIMEOUT} assoc no answer tries={t} ms={}", now.wrapping_sub(self.cx_t0)));
                    self.cx = Cx::Failed(AC_ASSOC_TIMEOUT);
                    return;
                }
                let mut f = [0u8; 256];
                let ssid = self.ssid;
                let rsn = self.target.rsn;
                let rl = usize::from(self.target.rsn_len);
                let n = dot11::build_assoc(&mut f, &self.target.bssid, &self.mac, &ssid[..self.ssid_len], self.target.cap, false, &rsn[..rl]);
                let ok = self.send_mgmt(bus, &f[..n], true);
                note(bus, format_args!("MT76U.assoc req tx try={} ep={EP_OUT_AC_BE} q={QSEL_EDCA} ok={}", t + 1, u8::from(ok)));
                self.cx = Cx::Assoc(t + 1);
                self.cx_t = now;
            }
            _ => {}
        }
    }

    // ------------------------------------------------------------ 받기

    fn rx_poll<B: UsbBus + ?Sized>(&mut self, bus: &mut B, now: u32) {
        let n = match bus.bulk_in(EP_IN_RX, &mut self.rxbuf) {
            Ok(0) => {
                self.rx_errs = 0;
                return;
            }
            Ok(n) => {
                self.rx_errs = 0;
                n
            }
            Err(e) => {
                self.rx_errs += 1;
                note(bus, format_args!("MT76U.rxfail err={e} ({}) n={}", crate::bus::cause(e), self.rx_errs));
                if self.rx_errs >= MAX_BULK_ERRS {
                    self.die(bus, F_RX_BULK, "rx bulk");
                }
                return;
            }
        };
        let mut off = 0usize;
        loop {
            match frame::rx_next(&self.rxbuf[..n], &mut off) {
                Ok(Some(d)) => {
                    self.stats.rx_pkts += 1;
                    self.rx_frame(bus, &d, now);
                }
                Ok(None) => break,
                Err(frame::RxBad) => {
                    self.stats.rx_bad += 1;
                    break;
                }
            }
        }
    }

    fn rx_frame<B: UsbBus + ?Sized>(&mut self, bus: &mut B, d: &frame::RxDesc, now: u32) {
        // 칩이 스스로 풀었다는 표시가 있으면 한 번만 알린다 (이 블록은 칩 키 표를 안 쓰므로 있으면 안 되는 일)
        if d.rxinfo & frame::RXINFO_DECRYPTED != 0 && !self.hwdec_noted {
            self.hwdec_noted = true;
            note(bus, format_args!("MT76U.rx hwdec info={:08X} (chip decrypted?)", d.rxinfo));
        }
        // 칩이 풀어 보지 않은 프레임의 암호 오류 비트는 믿지 않는다 (소프트웨어 CCMP 가 MIC 으로 다시 확인) — 칩이 푼 것의 오류만 버림
        let cipher_bad = d.rxinfo & frame::RXINFO_CIPHER_ERR != 0 && d.rxinfo & frame::RXINFO_DECRYPTED != 0;
        if d.rxinfo & frame::RXINFO_CRC != 0 || cipher_bad {
            self.stats.rx_drop_crc += 1;
            return;
        }
        let len = usize::from(d.mpdu_len);
        let start = d.start;
        let pad = if d.l2pad() { 2 } else { 0 };
        if len < 10 || len > self.fr.len() || start + len + pad > self.rxbuf.len() {
            self.stats.rx_bad += 1;
            return;
        }
        // 프레임 복사. L2 빈칸은 802.11 머리 바로 뒤의 2 바이트이고 MPDU 길이에는 들어 있지 않다 (원본 RXWI 주석:
        // mpdu = rxfceinfo_len - rxwi_len - rxinfo_len - l2pad, 리눅스 mt76x02_remove_hdr_pad) — 빈칸을 건너뛰고 len 바이트를 그대로 가져온다
        let fl = len;
        if pad != 0 && len > 24 {
            let hl = if self.rxbuf[start] & 0x0C == 0x08 { dot11::data_hdr_len(&self.rxbuf[start..start + len]) } else { 24 };
            if hl > len {
                self.stats.rx_bad += 1;
                return;
            }
            self.fr[..hl].copy_from_slice(&self.rxbuf[start..start + hl]);
            self.fr[hl..len].copy_from_slice(&self.rxbuf[start + hl + 2..start + len + 2]);
        } else {
            self.fr[..len].copy_from_slice(&self.rxbuf[start..start + len]);
        }
        let rssi = i32::from(d.rssi0 as i8);
        match (self.fr[0] >> 2) & 3 {
            0 => self.rx_mgmt(bus, fl, rssi, now),
            2 => self.rx_data(bus, fl, now, d.rxinfo),
            _ => {}
        }
    }

    fn rx_mgmt<B: UsbBus + ?Sized>(&mut self, bus: &mut B, fl: usize, rssi: i32, now: u32) {
        self.stats.rx_mgmt += 1;
        let sub = self.fr[0] >> 4;
        let f = &self.fr[..fl];
        let from_ap = fl >= 22 && f[16..22] == self.target.bssid;
        if from_ap && matches!(self.mode, Mode::Linked | Mode::Assoc) {
            self.last_heard = now;
        }
        match sub {
            // 비콘·프로브 응답
            8 | 5 => {
                if self.mode == Mode::Scan {
                    let freq = dot11::chan_freq(u32::from(self.cur_ch));
                    if let Some(mut ap) = dot11::parse_beacon(f, freq, rssi) {
                        if ap.chan == 0 {
                            ap.chan = u32::from(self.cur_ch);
                        }
                        self.aps.add(&ap);
                    }
                }
            }
            // 인증 응답
            11 if from_ap && fl >= 30 => {
                if let Cx::Auth(_) = self.cx {
                    let (alg, sq, st) = (u16::from_le_bytes([f[24], f[25]]), u16::from_le_bytes([f[26], f[27]]), u16::from_le_bytes([f[28], f[29]]));
                    if alg == 0 && sq == 2 {
                        if st == 0 {
                            note(bus, format_args!("MT76U.assoc auth ok ms={}", now.wrapping_sub(self.cx_t0)));
                            self.cx = Cx::Assoc(0);
                            self.cx_t = now.wrapping_sub(MGMT_WAIT_MS);
                        } else {
                            note(bus, format_args!("MT76U.assoc FAIL code={AC_AUTH_REFUSED} auth status={st}"));
                            self.cx = Cx::Failed(AC_AUTH_REFUSED);
                        }
                    }
                }
            }
            // 결합 응답
            1 if from_ap && fl >= 30 => {
                if let Cx::Assoc(_) = self.cx {
                    let st = u16::from_le_bytes([f[26], f[27]]);
                    if st == 0 {
                        self.aid = u16::from_le_bytes([f[28], f[29]]) & 0x3FFF;
                        note(bus, format_args!("MT76U.assoc res=ok aid={} ms={}", self.aid, now.wrapping_sub(self.cx_t0)));
                        self.cx = Cx::Done;
                        self.mode = Mode::Linked;
                        self.last_heard = now;
                    } else {
                        note(bus, format_args!("MT76U.assoc FAIL code={AC_ASSOC_REFUSED} assoc status={st}"));
                        self.cx = Cx::Failed(AC_ASSOC_REFUSED);
                    }
                }
            }
            // 해제·인증 해제
            10 | 12 if from_ap && matches!(self.mode, Mode::Linked | Mode::Assoc) => {
                if self.mode == Mode::Linked {
                    self.lost = true;
                    note(bus, format_args!("MT76U.link lost why={} reason={}", if sub == 12 { "deauth" } else { "disassoc" }, if fl >= 26 { f[24] } else { 0 }));
                } else if let Cx::Auth(_) | Cx::Assoc(_) = self.cx {
                    note(bus, format_args!("MT76U.assoc FAIL code={AC_ASSOC_REFUSED} deauth during assoc"));
                    self.cx = Cx::Failed(AC_ASSOC_REFUSED);
                }
            }
            _ => {}
        }
    }

    /// 거른 프레임 처음 몇 개를 줄로 남긴다 (이유·길이·종류/부종류·받는 이 종류(u 단일·b 방송·m 그룹)·TID·PN·보낸 이 끝 한 바이트). MAC 전체는 적지 않는다
    fn drop_note<B: UsbBus + ?Sized>(&mut self, bus: &mut B, why: &str, fl: usize, m: [u8; 4], tid: usize, pn: u64) {
        if self.drop_logs >= DROP_LOG_N {
            return;
        }
        self.drop_logs += 1;
        let cls = if m[2] == 2 { 'b' } else if m[2] == 1 { 'm' } else { 'u' };
        note(bus, format_args!("MT76U.drop {why} len={fl} ty={}/{} da={cls} tid={tid} pn={pn:X} sa=..{:02X} #{}", (m[0] >> 2) & 3, m[0] >> 4, m[3], self.drop_logs));
    }

    fn rx_data<B: UsbBus + ?Sized>(&mut self, bus: &mut B, fl: usize, now: u32, rxinfo: u32) {
        if self.mode != Mode::Linked || self.cx != Cx::Done {
            return;
        }
        // 거름 줄에 쓸 머리 요약: [프레임 제어 0, 1, 받는 이 종류(0 단일·1 그룹·2 방송), 보낸 이 끝 바이트]
        let m = {
            let f = &self.fr[..fl];
            if fl >= 24 { [f[0], f[1], if f[4..10] == [0xFF; 6] { 2 } else { u8::from(f[4] & 1 != 0) }, f[21]] } else { [0; 4] }
        };
        let f = &self.fr[..fl];
        let hl = 24 + if f[0] & 0x80 != 0 { 2 } else { 0 };
        // 공유기에서 오는 것(FromDS)만, 널 프레임은 버림
        if fl < hl + 8 || f[1] & 3 != 2 || (f[0] >> 4) & 4 != 0 || f[10..16] != self.target.bssid {
            self.stats.rx_drop_flt += 1;
            self.drop_note(bus, "hdr", fl, m, 0, 0);
            return;
        }
        self.last_heard = now;
        let body = &f[hl..];
        let tid = if f[0] & 0x80 != 0 { usize::from(f[24] & 0x0F) } else { 16 };
        let protected = f[1] & 0x40 != 0;
        let mc = f[4] & 1 != 0;
        let mut pn_seen = 0u64;
        let plen = if protected {
            let r = if mc && self.grp_tkip {
                wpa::tkip_decrypt(&self.gtk_raw, &f[..hl], body, &mut self.plain).map_err(|_| ())
            } else {
                let key = if mc { self.gtk.as_ref() } else { self.tk.as_ref() };
                let Some(k) = key else {
                    self.stats.rx_drop_flt += 1;
                    self.drop_note(bus, "nokey", fl, m, tid, 0);
                    return;
                };
                match wpa::ccmp_decrypt(k, &f[..hl], body, &mut self.plain) {
                    Some((n, pn)) => {
                        // 되풀이 막기: 그룹 키와 개별 키는 따로, TID(QoS 없음 = 16)마다 따로 센다
                        let v = pn_u64(&pn);
                        pn_seen = v;
                        let next_min = if mc { &mut self.rx_pn_g[tid] } else { &mut self.rx_pn_u[tid] };
                        if v < *next_min {
                            self.stats.rx_replay += 1;
                            let w = if mc { "replay-g" } else { "replay-u" };
                            self.drop_note(bus, w, fl, m, tid, v);
                            return;
                        }
                        *next_min = v + 1;
                        Ok(n)
                    }
                    None => Err(()),
                }
            };
            match r {
                Ok(n) => n,
                Err(()) => {
                    self.stats.rx_dec_fail += 1;
                    if !self.decfail_noted {
                        self.decfail_noted = true;
                        note(bus, format_args!("MT76U.rx decfail info={rxinfo:08X} len={fl} tid={tid} mc={}", u8::from(mc)));
                    }
                    self.drop_note(bus, "decrypt", fl, m, tid, 0);
                    return;
                }
            }
        } else {
            if body.len() > self.plain.len() {
                return;
            }
            self.plain[..body.len()].copy_from_slice(body);
            body.len()
        };
        let pl = &self.plain[..plen];
        if plen < 8 || pl[0] != 0xAA || pl[1] != 0xAA || pl[2] != 3 {
            self.stats.rx_drop_flt += 1;
            self.drop_note(bus, "llc", fl, m, tid, pn_seen);
            return;
        }
        let et = [pl[6], pl[7]];
        let eapol = et == [0x88, 0x8E];
        if !(et == [0x08, 0x00] || et == [0x08, 0x06] || et == [0x86, 0xDD] || eapol) {
            self.stats.rx_drop_flt += 1;
            self.drop_note(bus, "etype", fl, m, tid, pn_seen);
            return;
        }
        // 키가 있으면 암호 안 한 프레임은 EAPOL 만 받는다
        if !protected && self.tk.is_some() && !eapol {
            self.stats.rx_drop_flt += 1;
            self.drop_note(bus, "plain", fl, m, tid, pn_seen);
            return;
        }
        if f[16..22] == self.mac {
            // 공유기가 우리 방송(DHCP 요청 등)을 되돌려 보낸 것 — 버리는 게 맞다. 따로 센다
            self.stats.rx_echo += 1;
            return;
        }
        let n = plen - 8 + 14;
        let next = (self.rxq_head + 1) % RXQ;
        if next == self.rxq_tail || n > RXQ_BYTES {
            self.stats.rx_drop_q += 1;
            self.drop_note(bus, "queue", fl, m, tid, pn_seen);
            return;
        }
        let slot = &mut self.rxq[self.rxq_head];
        slot[0..6].copy_from_slice(&f[4..10]);
        slot[6..12].copy_from_slice(&f[16..22]);
        slot[12..14].copy_from_slice(&et);
        slot[14..n].copy_from_slice(&pl[8..]);
        self.rxq_len[self.rxq_head] = n as u16;
        self.rxq_head = next;
        self.stats.rx_data += 1;
        if mc {
            self.stats.rx_data_mc += 1;
        }
        if !eapol && self.d_rx_n < D_LOG_N && self.up_t0 != 0 {
            self.d_rx_n += 1;
            let (et, port) = eth_kind(&self.rxq[(self.rxq_head + RXQ - 1) % RXQ][..n]);
            note(bus, format_args!("MT76U.d rx#{} +{}ms len={n} et={et:04X} p={port} mc={} pn={pn_seen:X} tid={tid}", self.d_rx_n, now.wrapping_sub(self.up_t0), u8::from(mc)));
        }
    }
}

impl Default for Link {
    fn default() -> Self {
        Self::new()
    }
}

impl Link {
    /// 처음 상태로 되돌린다 — 큰 배열을 스택에 만들지 않으려고 칸마다 되돌림 (`*self = Self::new()` 대신)
    pub fn reinit(&mut self) {
        self.mode = Mode::Init;
        self.job = Job::None;
        self.mac = [0; 6];
        self.seq = Seq(8);
        self.prog.clear();
        self.run.restart();
        self.now = 0;
        self.req_n = 0;
        self.ring = [ReqRec { n: 0, req_type: 0, req: 0, value: 0, index: 0, len: 0, data: 0 }; 3];
        self.dead = None;
        self.boot_note = false;
        self.cal_ok = true;
        self.cur_ch = 0;
        self.band_set = false;
        self.aps.clear();
        self.target = Ap::EMPTY;
        self.cx = Cx::Idle;
        self.lost = false;
        self.port = false;
        self.tk = None;
        self.gtk = None;
        self.grp_tkip = false;
        self.tx_pn = 0;
        self.rx_pn_u = [0; 17];
        self.rx_pn_g = [0; 17];
        self.hwdec_noted = false;
        self.decfail_noted = false;
        self.rxq_len = [0; RXQ];
        self.rxq_head = 0;
        self.rxq_tail = 0;
        self.rx_errs = 0;
        self.tx_errs = 0;
        self.stats = Stats::default();
        self.up_t0 = 0;
        self.txs_pend = 0;
        self.txs_logs = 0;
        self.drop_logs = 0;
        self.next_pid = 0;
        self.gap_last = 0;
        self.gap_max = 0;
        self.gap_logs = 0;
        self.up_state = 0;
        self.d_tx_n = 0;
        self.d_rx_n = 0;
        self.data_rate = OFDM_6M;
    }
}
