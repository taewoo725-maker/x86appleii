// made in Kim.T.W. 수정일 : 2026-12-19
//! 인텔 8000 집안(Wireless-AC 8265·8260) 드라이버 시험: 가짜 칩(보안 부팅 싣기 CPU1/CPU2 · 켜기용/본 펌웨어 · 확장 NVM 구역 · 페이징 명령 · PHY DB ·
//! 한 줄 수신 링 · 128 바이트 TFD)으로 켜기 순서와 레지스터·명령 바이트를 리눅스 iwlwifi(`pcie/trans.c`·`mvm/fw.c`·`mvm/nvm.c`·`fw/paging.c`)와 대조한다.
//! 가짜 칩은 이 드라이버가 이해한 대로만 답하므로 **실제 칩과의 일치는 보장하지 못한다** (8265 가 있는 PC 가 없다).
//! 스캔·접속은 2 단계(UMAC 스캔) 뒤에 시험한다 — 지금은 스캔이 막혀 있음을 확인한다.

use super::*;
use crate::abi::testhost::Thru;
use crate::dev::{LinkState, LogSink, WifiLink};
use crate::iwl::CHIPS;
use crate::tests::{FakeAp, setup};
use net::Nic;
use std::collections::{HashMap, VecDeque};
use std::string::String;
use std::vec::Vec;

const DMA_BASE: u32 = 0x1000_0000;
const MAC: [u8; 6] = [0x02, 0x11, 0x22, 0x33, 0x44, 0x55];
const BSSID: [u8; 6] = [0x10, 0x20, 0x30, 0x40, 0x50, 0x60];
const HW_REV_8265: u32 = 0x311; // 종류 0x31 (PU), 단계 B
const HW_REV_TH: u32 = 0x321; // 종류 0x32 (TH), 단계 B

/// 보낸 명령 (번호, 내용)
type Sent = (u16, Vec<u8>);

struct FakeBus {
    regs: HashMap<u32, u32>,
    prph: HashMap<u32, u32>,
    prph_raddr: u32,
    dma: Vec<u8>,
    us: u64,
    log: Vec<String>,
    hw_rev: u32,
    int: u32,
    /// 서비스 채널로 실은 조각 (SRAM 주소, 길이, 첫 바이트, LMPM_CHICK 켜짐)
    loads: Vec<(u32, u32, u8, bool)>,
    /// 몇 번째 펌웨어가 떴나 (1 = INIT, 2 = RT)
    boots: u32,
    rx_on: bool,
    /// 칩이 읽은 빈 칸 수 · 닫은(쓴) 칸 수 · 칩이 이번 쓴 칸에 대신 적을 이상한 vid (시험용)
    hw_w: u32,
    closed: u32,
    bad_vid: VecDeque<u32>,
    /// 프레임마다 802.11 머리 뒤에 빈 2 바이트를 끼운다 · RFH 쉼 비트를 끝내 안 올린다 · ALIVE 를 안 보낸다 (시험용)
    pad_rx: bool,
    rf_id: u32,
    rx_never_idle: bool,
    no_alive: bool,
    drv_w: u32,
    pending: VecDeque<Vec<u8>>,
    cmds: Vec<Sent>,
    cmd_rp: u16,
    txq_rp: HashMap<u16, u16>,
    /// 보낸 프레임 (큐, 명령 머리 60, 프레임, 바이트 수 칸)
    tx_frames: Vec<(u16, Vec<u8>, Vec<u8>, u16)>,
    /// NVM 구역 내용 (구역 번호 → 바이트). 없는 구역은 오류 상태로 답한다
    nvm: HashMap<u16, Vec<u8>>,
    /// 순서 대조용 사건 기록 (WFPM_GP2 · CPU 리셋 풀기 · 상태 비트 · 조각 싣기 · ALIVE)
    ev: Vec<String>,
    cpu_released: bool,
    send_init_complete: bool,
    send_papd: bool,
    /// 이 명령을 받으면 칩이 SW 오류를 올린다
    fw_err_on_cmd: Option<u16>,
    mcc_valid: u64,
    /// 읽은 NVM (구역, 자리)
    nvm_reads: Vec<(u16, u16)>,
    /// 스캔 요청에 답해 흉내 낼 비콘 (프레임, 채널, 세기)
    scan_beacon: Option<(Vec<u8>, u8, u8)>,
    /// 스캔 끝 알림을 보내지 않는다
    scan_swallow: bool,
    /// 독립 대조(`iwl9_audit.rs`)용 못된 칩 손잡이
    /// 이 명령에는 아무 답도 안 한다
    mute_cmd: Option<u16>,
    /// ADD_STA 응답의 상태 (1 = 성공)
    add_sta_status: u32,
    /// BINDING 응답의 상태 (0 = 성공)
    bind_status: u32,
    /// 명령 응답을 두 번 보낸다
    dup_replies: bool,
    /// 스캔 끝 알림의 uid 를 이 값으로 비틀어 보낸다 (0 = 정상)
    scan_done_uid_xor: u32,
    /// 송신 응답을 보내지 않는다
    no_tx_status: bool,
    /// 송신 응답의 상태 (1 = 성공)
    tx_status: u16,
    /// 레지스터 읽기·쓰기 횟수 · DMA 오간 바이트 · 지연으로 쓴 µs (한 번의 `poll` 이 한 일을 재는 용)
    ops: u64,
    dma_bytes: u64,
    slept: u64,
}

fn le16(p: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([p[o], p[o + 1]])
}
fn le32(p: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([p[o], p[o + 1], p[o + 2], p[o + 3]])
}

impl FakeBus {
    fn new(hw_rev: u32) -> Self {
        Self {
            regs: HashMap::new(),
            prph: HashMap::new(),
            prph_raddr: 0,
            dma: std::vec![0; DMA_NEED],
            us: 0,
            log: Vec::new(),
            hw_rev,
            int: 0,
            loads: Vec::new(),
            boots: 0,
            rx_on: false,
            hw_w: 0,
            closed: 0,
            bad_vid: VecDeque::new(),
            pad_rx: false,
            rf_id: 0x0010_5100,
            rx_never_idle: false,
            no_alive: false,
            drv_w: 0,
            pending: VecDeque::new(),
            cmds: Vec::new(),
            cmd_rp: 0,
            txq_rp: HashMap::new(),
            tx_frames: Vec::new(),
            nvm: default_nvm(),
            ev: Vec::new(),
            cpu_released: false,
            send_init_complete: true,
            send_papd: true,
            fw_err_on_cmd: None,
            mcc_valid: u64::MAX,
            nvm_reads: Vec::new(),
            scan_beacon: None,
            scan_swallow: false,
            mute_cmd: None,
            add_sta_status: 1,
            bind_status: 0,
            dup_replies: false,
            scan_done_uid_xor: 0,
            no_tx_status: false,
            tx_status: 1,
            ops: 0,
            dma_bytes: 0,
            slept: 0,
        }
    }

    fn adv(&mut self, ms: u32) {
        self.us += u64::from(ms) * 1000;
    }

    fn off(a: u32) -> usize {
        (a - DMA_BASE) as usize
    }

    fn push_pkt(&mut self, cmd: u8, grp: u8, seq: u16, pl: &[u8]) {
        let mut p = Vec::new();
        p.extend_from_slice(&((4 + pl.len()) as u32).to_le_bytes());
        p.extend_from_slice(&[cmd, grp]);
        p.extend_from_slice(&seq.to_le_bytes());
        p.extend_from_slice(pl);
        self.pending.push_back(p);
        self.deliver();
    }

    /// 다중 큐 수신 흉내: 빈 칸 표 칸 `hw_w` 의 `주소 | vid` 버퍼에 패킷 하나를 넣고, 쓴 칸 표에 vid, 상태에 닫은 수를 적는다
    fn deliver(&mut self) {
        if !self.rx_on {
            return;
        }
        while self.hw_w != self.drv_w {
            let Some(p) = self.pending.pop_front() else { break };
            let e = u64::from_le_bytes(self.dma[D_RBD + self.hw_w as usize * 8..D_RBD + self.hw_w as usize * 8 + 8].try_into().unwrap());
            let (a, vid) = ((e & !0xFFF) as u32, (e & 0xFFF) as u32);
            assert!(vid >= 1 && vid <= 256, "빈 칸 표의 vid");
            assert_eq!(u64::from(a), u64::from(DMA_BASE) + (D_RXB as u64) + u64::from(vid - 1) * 4096, "vid 와 버퍼 주소가 맞는다");
            let o = Self::off(a);
            self.dma[o..o + p.len()].copy_from_slice(&p);
            let e = o + p.len().div_ceil(64) * 64;
            self.dma[e..e + 4].copy_from_slice(&c::FRAME_INVALID.to_le_bytes());
            self.hw_w = (self.hw_w + 1) % 512;
            let wv = self.bad_vid.pop_front().unwrap_or(vid);
            let ui = (self.closed & 511) as usize;
            self.dma[D_URB + ui * 4..D_URB + ui * 4 + 4].copy_from_slice(&wv.to_le_bytes());
            self.closed = (self.closed + 1) & 0xFFF;
            let st = (self.closed as u16).to_le_bytes();
            self.dma[D_STTS..D_STTS + 2].copy_from_slice(&st);
        }
    }

    /// RX_MPDU 하나 (새 모양: 설명자 48 바이트 + 프레임, 상태 CRC·OVERRUN 좋음, 칩 복호 없음)
    fn inject_frame(&mut self, f: &[u8], chan: u8, energy: u8) {
        let hl = if self.pad_rx { k::hdr_len(u16::from(f[0]) | u16::from(f[1]) << 8) } else { 0 };
        self.inject_desc(f, chan, energy, hl, 3);
    }

    /// `pad` = 802.11 머리 `hl` 바이트 뒤에 빈 2 바이트를 끼운다 (`MFLG2_PAD`)
    fn inject_desc(&mut self, f: &[u8], chan: u8, energy: u8, hl: usize, status: u32) {
        let mut m = std::vec![0u8; 48];
        let mut fr = f.to_vec();
        if hl != 0 {
            fr.splice(hl..hl, [0u8, 0u8]);
            m[3] = 0x20;
        }
        m[0..2].copy_from_slice(&(fr.len() as u16).to_le_bytes());
        m[12..16].copy_from_slice(&status.to_le_bytes());
        m[32] = energy;
        m[33] = energy + 3;
        m[34] = chan;
        m.extend_from_slice(&fr);
        self.push_pkt(k::N_RX_MPDU, 0, 0x8000, &m);
    }

    /// 1세대 TFD 를 모은다 (TB 수 +3, TB i: 주소 +4+6i, 길이 +8+6i >> 4)
    fn gather(&self, tfd: usize) -> (usize, Vec<u8>) {
        let n = usize::from(self.dma[tfd + 3]);
        let mut v = Vec::new();
        for i in 0..n {
            let a = Self::off(le32(&self.dma, tfd + 4 + 6 * i));
            let hl = le16(&self.dma, tfd + 8 + 6 * i);
            assert_eq!(hl & 0xF, 0, "주소 위 4 비트");
            let l = usize::from(hl >> 4);
            v.extend_from_slice(&self.dma[a..a + l]);
        }
        (n, v)
    }

    fn alive(&mut self) {
        if self.no_alive {
            return;
        }
        let mut a = std::vec![0u8; 68];
        a[0..2].copy_from_slice(&c::ALIVE_OK.to_le_bytes());
        a[4..8].copy_from_slice(&36u32.to_le_bytes());
        a[20..24].copy_from_slice(&0x0080_0000u32.to_le_bytes());
        a[40..44].copy_from_slice(&0x0080_A000u32.to_le_bytes());
        self.push_pkt(k::N_ALIVE, 0, 0x8000, &a);
    }

    fn calib(&mut self, ty: u16, data: &[u8]) {
        let mut p = ty.to_le_bytes().to_vec();
        p.extend_from_slice(&(data.len() as u16).to_le_bytes());
        p.extend_from_slice(data);
        self.push_pkt(k::N_CALIB_RES, 0, 0x8000, &p);
    }

    fn cmd_kick(&mut self, wp: u16) {
        while self.cmd_rp != wp {
            let (_, b) = self.gather(D_CMDQ + usize::from(self.cmd_rp) * k::TFD_SIZE);
            let grp = b[1];
            let id = u16::from(grp) << 8 | u16::from(b[0]);
            let seq = le16(&b, 2);
            assert_eq!(seq, self.cmd_rp, "순번 = 쓰기 자리");
            let pl = if grp == 0 {
                b[4..].to_vec()
            } else {
                let n = usize::from(le16(&b, 4));
                b[8..8 + n].to_vec()
            };
            self.cmds.push((id, pl.clone()));
            self.cmd_rp = (self.cmd_rp + 1) % 256;
            let mut rsp = std::vec![0u8; 4];
            match id {
                k::C_NVM_ACCESS => {
                    // `iwl_nvm_access_resp`: 자리 · 길이 · 구역 · 상태. 없는 구역 = 오류(2), 끝을 넘은 자리 = NOT_VALID_ADDRESS(1)
                    let (s, off, want) = (le16(&pl, 2), usize::from(le16(&pl, 4)), usize::from(le16(&pl, 6)));
                    let mut d = Vec::new();
                    let mut st = 0u16;
                    match self.nvm.get(&s) {
                        None => st = 2,
                        Some(v) if off >= v.len() => st = 1,
                        Some(v) => d.extend_from_slice(&v[off..(off + want).min(v.len())]),
                    }
                    self.nvm_reads.push((s, off as u16));
                    rsp = std::vec![0u8; 8];
                    rsp[0..2].copy_from_slice(&(off as u16).to_le_bytes());
                    rsp[2..4].copy_from_slice(&(d.len() as u16).to_le_bytes());
                    rsp[4..6].copy_from_slice(&s.to_le_bytes());
                    rsp[6..8].copy_from_slice(&st.to_le_bytes());
                    rsp.extend_from_slice(&d);
                }
                k::C_BINDING => rsp[0..4].copy_from_slice(&self.bind_status.to_le_bytes()),
                k::C_ADD_STA => rsp[0..4].copy_from_slice(&self.add_sta_status.to_le_bytes()),
                k::C_MCC_UPDATE => {
                    rsp = std::vec![0u8; 16 + 4 * 39];
                    rsp[4..6].copy_from_slice(&u16::from_be_bytes(*b"ZZ").to_le_bytes());
                    rsp[12..16].copy_from_slice(&39u32.to_le_bytes());
                    for i in 0..39 {
                        let v = u32::from(self.mcc_valid >> i & 1 != 0);
                        rsp[16 + 4 * i..20 + 4 * i].copy_from_slice(&v.to_le_bytes());
                    }
                }
                k::C_TIME_EVENT if le32(&pl, 4) == k::ACT_ADD => {
                    rsp = std::vec![0u8; 16];
                    rsp[8..12].copy_from_slice(&7u32.to_le_bytes());
                }
                _ => {}
            }
            if self.mute_cmd == Some(id) {
                continue;
            }
            self.push_pkt(b[0], grp, seq, &rsp);
            if self.dup_replies {
                self.push_pkt(b[0], grp, seq, &rsp);
            }
            if self.fw_err_on_cmd == Some(id) {
                self.int |= c::INT_SW_ERR;
            }
            match id {
                k::C_SCAN_REQ_UMAC => {
                    if let Some((f, ch, e)) = self.scan_beacon.clone() {
                        self.inject_frame(&f, ch, e);
                    }
                    let mut n = std::vec![0u8; 16];
                    n[0..4].copy_from_slice(&(le32(&pl, 4) ^ self.scan_done_uid_xor).to_le_bytes());
                    if !self.scan_swallow {
                        self.push_pkt(k::N_SCAN_COMPLETE_UMAC, 0, 0x8000, &n);
                    }
                }
                k::C_PHY_CFG if self.boots == 1 => {
                    self.calib(1, &[0xC1; 10]);
                    self.calib(2, &[0xC2; 6]);
                    if self.send_papd {
                        self.calib(4, &[1, 0, 0xD1, 0xD1]);
                        self.calib(4, &[0, 0, 0xD0, 0xD0]);
                    }
                    self.calib(5, &[0, 0, 0xE0, 0xE0, 0xE0, 0xE0]);
                    if self.send_init_complete {
                        self.push_pkt(k::N_INIT_COMPLETE, 0, 0x8000, &[0; 4]);
                    }
                }
                k::C_TIME_EVENT if le32(&pl, 4) == k::ACT_ADD => {
                    let mut d = std::vec![0u8; 24];
                    d[8] = 7;
                    d[16] = 1;
                    d[20] = 1;
                    self.push_pkt(k::N_TIME_EVENT, 0, 0x8000, &d);
                }
                _ => {}
            }
        }
    }

    fn data_kick(&mut self, q: u16, wp: u16) {
        let mut rp = self.txq_rp.get(&q).copied().unwrap_or(0);
        if q != k::Q_MGMT {
            // 링을 안 받은 큐 (보조 큐 1) — 쓰기 자리만 맞춘다
            self.txq_rp.insert(q, wp);
            return;
        }
        while rp != wp {
            let idx = usize::from(rp);
            let (n, b) = self.gather(D_TXQ + idx * k::TFD_SIZE);
            assert!(n == 2 || n == 3);
            let bce = le16(&self.dma, D_BC + (usize::from(q) * k::BC_PER_Q + idx) * 2);
            self.tx_frames.push((q, b[..k::TX_HDR].to_vec(), b[k::TX_HDR..].to_vec(), bce));
            rp = (rp + 1) % 256;
            let mut r = std::vec![0u8; 44];
            r[0] = 1;
            r[36..38].copy_from_slice(&self.tx_status.to_le_bytes());
            r[40..44].copy_from_slice(&u32::from(rp).to_le_bytes());
            if !self.no_tx_status {
                self.push_pkt(k::N_TX, 0, q << 8 | idx as u16, &r);
            }
        }
        self.txq_rp.insert(q, rp);
    }

    fn cmd_ids(&self) -> Vec<u16> {
        self.cmds.iter().map(|c| c.0).collect()
    }
}

impl LogSink for FakeBus {
    fn line(&mut self, a: core::fmt::Arguments<'_>) {
        self.log.push(std::format!("{a}"));
    }
}

impl Bus for FakeBus {
    fn r8(&mut self, off: u32) -> u8 {
        self.r32(off & !3).wrapping_shr(8 * (off & 3)) as u8
    }
    fn r16(&mut self, off: u32) -> u16 {
        self.r32(off & !3).wrapping_shr(8 * (off & 3)) as u16
    }
    fn r32(&mut self, off: u32) -> u32 {
        self.ops += 1;
        let v = self.regs.get(&off).copied().unwrap_or(0);
        match off {
            c::CSR_HW_REV => self.hw_rev,
            c::CSR_HW_RF_ID => self.rf_id,
            c::CSR_INT => self.int,
            c::CSR_GP_CNTRL => {
                let mut g = v | c::GP_HW_RF_KILL_SW;
                if v & c::GP_INIT_DONE != 0 {
                    g |= c::GP_MAC_CLOCK_READY;
                }
                g
            }
            c::CSR_RESET => v | c::RESET_MASTER_DISABLED,
            c::HBUS_TARG_PRPH_RDAT if self.prph_raddr == k::RFH_GEN_STATUS & 0xF_FFFF => if self.rx_never_idle { 0 } else { k::RXF_DMA_IDLE },
            c::HBUS_TARG_PRPH_RDAT => self.prph.get(&self.prph_raddr).copied().unwrap_or(0),
            c::HBUS_TARG_MEM_RDAT => 0xDEAD_0000,
            k::FH_TSSR_TX_STATUS => 0x00FF_0000,
            k::FH_RX_STATUS => k::FH_RX_STATUS_IDLE,
            _ => v,
        }
    }
    fn w8(&mut self, off: u32, v: u8) {
        self.regs.insert(off, u32::from(v));
    }
    fn w16(&mut self, _off: u32, _v: u16) {
        panic!("16 비트 쓰기는 쓰지 않는다");
    }
    fn w32(&mut self, off: u32, v: u32) {
        self.ops += 1;
        match off {
            c::CSR_INT => {
                self.int &= !v;
                return;
            }
            c::HBUS_TARG_PRPH_RADDR => {
                assert_eq!(v >> 24, 3);
                self.prph_raddr = v & 0xF_FFFF;
            }
            c::HBUS_TARG_PRPH_WDAT => {
                let a = self.regs.get(&c::HBUS_TARG_PRPH_WADDR).copied().unwrap_or(0);
                assert_eq!(a >> 24, 3);
                self.prph.insert(a & 0xF_FFFF, v);
                if a & 0xF_FFFF == k::RFH_RXF_DMA_CFG & 0xF_FFFF {
                    self.rx_on = v == k::RFH_RXF_DMA_CFG_VAL;
                    if self.rx_on {
                        self.hw_w = 0;
                        self.closed = 0;
                        self.pending.clear();
                    }
                }
                if a & 0xF_FFFF == k::WFPM_GP2 & 0xF_FFFF {
                    self.ev.push(std::format!("gp2={v:#x}"));
                }
                if a & 0xF_FFFF == k::RELEASE_CPU_RESET & 0xF_FFFF {
                    assert_eq!(v, k::RELEASE_CPU_RESET_BIT);
                    self.cpu_released = true;
                    self.ev.push("release".into());
                }
            }
            x if x == k::fh_tx_config(k::FH_SRVC_CHNL) && v == k::FH_TX_CONFIG_LOAD => {
                // 서비스 채널 DMA: 바로 끝내고 FH_TX 끼어들기
                assert!(self.regs.get(&c::CSR_GP_CNTRL).copied().unwrap_or(0) & c::GP_MAC_ACCESS_REQ != 0, "NIC 를 잡고 싣는다");
                let dst = self.regs[&k::FH_SRVC_SRAM_ADDR];
                let pa = self.regs[&k::FH_TFDIB_CTRL0];
                let len = self.regs[&k::FH_TFDIB_CTRL1] & 0x0FFF_FFFF;
                assert_eq!(self.regs[&k::FH_TX_BUF_STS], k::FH_TX_BUF_STS_VAL);
                let chick = self.prph.get(&(k::LMPM_CHICK & 0xF_FFFF)).copied().unwrap_or(0) & 1 != 0;
                let first = self.dma[Self::off(pa)];
                assert!(self.cpu_released, "CPU 리셋을 푼 뒤에 싣는다");
                self.ev.push(std::format!("load={dst:#x}:{len}"));
                self.loads.push((dst, len, first, chick));
                self.int |= k::INT_FH_TX;
            }
            k::FH_UCODE_LOAD_STATUS => {
                // 보안 부팅: 상태 비트가 `0xFFFF_FFFF` 가 되면 (CPU1 `0xFFFF` + CPU2 위 16 비트) 펌웨어가 시작 → ALIVE
                self.ev.push(std::format!("st={v:#x}"));
                if v == 0xFFFF_FFFF {
                    assert!(self.cpu_released, "CPU 리셋을 풀기 전에 시작할 수 없다");
                    self.boots += 1;
                    self.cmd_rp = 0;
                    self.txq_rp.clear();
                    self.alive();
                }
            }
            c::CSR_RESET if v & c::RESET_SW_RESET != 0 => {
                // 소프트 리셋: CPU 도 멈추고 싣기 상태도 지워진다
                self.cpu_released = false;
                self.regs.insert(k::FH_UCODE_LOAD_STATUS, 0);
            }
            x if x == k::rfh_frbdcb_widx_trg(0) => {
                assert_eq!(v & 7, 0);
                self.drv_w = v % 512;
                self.deliver();
            }
            c::HBUS_TARG_WRPTR => {
                let q = ((v >> 8) & 0x1F) as u16;
                let wp = (v & 0xFF) as u16;
                if q == 0 {
                    if self.boots > 0 {
                        self.cmd_kick(wp);
                    }
                } else {
                    self.data_kick(q, wp);
                }
            }
            _ => {}
        }
        self.regs.insert(off, v);
    }
    fn dma_read(&mut self, off: usize, out: &mut [u8]) {
        self.dma_bytes += out.len() as u64;
        out.copy_from_slice(&self.dma[off..off + out.len()]);
    }
    fn dma_write(&mut self, off: usize, data: &[u8]) {
        self.dma_bytes += data.len() as u64;
        self.dma[off..off + data.len()].copy_from_slice(data);
    }
    fn dma_addr(&self, off: usize) -> u32 {
        DMA_BASE + off as u32
    }
    fn dma_size(&self) -> usize {
        self.dma.len()
    }
    fn ms(&mut self) -> u32 {
        (self.us / 1000) as u32
    }
    fn delay_us(&mut self, us: u32) {
        self.slept += u64::from(us);
        self.us += u64::from(us);
    }
}

// ---------------------------------------------------------------- 가짜 펌웨어
fn tlv(out: &mut Vec<u8>, t: u32, d: &[u8]) {
    out.extend_from_slice(&t.to_le_bytes());
    out.extend_from_slice(&(d.len() as u32).to_le_bytes());
    out.extend_from_slice(d);
    while !out.len().is_multiple_of(4) {
        out.push(0);
    }
}

fn sec(out: &mut Vec<u8>, t: u32, addr: u32, len: usize, fill: u8) {
    let mut d = addr.to_le_bytes().to_vec();
    d.extend(std::iter::repeat_n(fill, len));
    tlv(out, t, &d);
}

fn bits(idx: u32, list: &[u32]) -> [u8; 8] {
    let mut w = 0u32;
    for b in list {
        if b / 32 == idx {
            w |= 1 << (b % 32);
        }
    }
    let mut o = [0u8; 8];
    o[..4].copy_from_slice(&idx.to_le_bytes());
    o[4..].copy_from_slice(&w.to_le_bytes());
    o
}

fn calib_tlv(ty: u32, flow: u32, ev: u32) -> [u8; 12] {
    let mut o = [0u8; 12];
    o[..4].copy_from_slice(&ty.to_le_bytes());
    o[4..8].copy_from_slice(&flow.to_le_bytes());
    o[8..].copy_from_slice(&ev.to_le_bytes());
    o
}

const PG_SIZE: u32 = 0x27000;

/// 8265-36 모양 합성 (보안 부팅 둘 CPU + 페이징):
/// RT = CPU1 3 조각(하나는 128 KiB 넘음, 하나는 0x40000 대) · 칸막이 · CPU2 2 조각 · 칸막이 · 페이징(CSS 664 + 데이터 0x27000),
/// INIT = CPU1 2 조각 · CPU2 1 조각 · 페이징 · 보정 · SKU · 능력(LAR 1, DQA 12) · CPU 수 2 · 페이징 크기
fn synth(dqa: bool) -> Vec<u8> {
    synth_x(dqa, false)
}

/// `empty`: 켜기용 CPU1 맨 앞에 길이 0 조각을 하나 끼운다
fn synth_x(dqa: bool, empty: bool) -> Vec<u8> {
    let mut f = std::vec![0u8; 88];
    f[4..8].copy_from_slice(&fw::MAGIC.to_le_bytes());
    f[8..12].copy_from_slice(b"8265");
    f[72..76].copy_from_slice(&36u32.to_le_bytes());
    tlv(&mut f, fw::TLV_PHY_SKU, &0x0033_0018u32.to_le_bytes());
    tlv(&mut f, fw::TLV_NUM_OF_CPU, &2u32.to_le_bytes());
    tlv(&mut f, fw::TLV_N_SCAN_CHANNELS, &40u32.to_le_bytes());
    tlv(&mut f, fw::TLV_PAGING, &PG_SIZE.to_le_bytes());
    tlv(&mut f, fw::TLV_DEF_CALIB, &calib_tlv(0, 0x008C_15FB, 0x9133));
    tlv(&mut f, fw::TLV_DEF_CALIB, &calib_tlv(1, 0x008C_15FB, 0));
    let caps: &[u32] = if dqa { &[1, 2, 12, 29, 74, 75] } else { &[1, 2] };
    for i in 0..4 {
        tlv(&mut f, fw::TLV_ENABLED_CAPABILITIES, &bits(i, caps));
    }
    // 본 펌웨어
    sec(&mut f, fw::TLV_SEC_RT, 0x0080_0000, 3000, 0x11);
    sec(&mut f, fw::TLV_SEC_RT, 0, 0x20000 + 100, 0x12);
    sec(&mut f, fw::TLV_SEC_RT, 0x0004_0000, 700, 0x13);
    sec(&mut f, fw::TLV_SEC_RT, fw::SEP_CPU, 28, 0);
    sec(&mut f, fw::TLV_SEC_RT, 0x0081_0000, 1500, 0x14);
    sec(&mut f, fw::TLV_SEC_RT, 0x0001_0000, 300, 0x15);
    sec(&mut f, fw::TLV_SEC_RT, fw::SEP_PAGING, 28, 0);
    sec(&mut f, fw::TLV_SEC_RT, 0x0044_0000, 664, 0x16);
    sec(&mut f, fw::TLV_SEC_RT, 0x0100_0000, PG_SIZE as usize, 0x17);
    // 켜기용
    if empty {
        sec(&mut f, fw::TLV_SEC_INIT, 0x0080_0200, 0, 0);
    }
    sec(&mut f, fw::TLV_SEC_INIT, 0x0080_0000, 2000, 0x21);
    sec(&mut f, fw::TLV_SEC_INIT, 0, 5000, 0x22);
    sec(&mut f, fw::TLV_SEC_INIT, fw::SEP_CPU, 28, 0);
    sec(&mut f, fw::TLV_SEC_INIT, 0x0081_0000, 900, 0x23);
    sec(&mut f, fw::TLV_SEC_INIT, fw::SEP_PAGING, 28, 0);
    sec(&mut f, fw::TLV_SEC_INIT, 0x0044_0000, 664, 0x24);
    sec(&mut f, fw::TLV_SEC_INIT, 0x0100_0000, PG_SIZE as usize, 0x25);
    f
}

/// 가짜 NVM (확장형): SW(판 0xE45 → LAR 낱말 0x507, 주소 수 1) · REGULATORY(LAR 켜짐, 2 덩이) · HW · MAC_OVERRIDE(MAC) · PHY_SKU(안테나 3·3, 2.4·5 GHz)
fn default_nvm() -> HashMap<u16, Vec<u8>> {
    let mut m = HashMap::new();
    let mut sw = std::vec![0u8; 0x40];
    sw[0..4].copy_from_slice(&0xE45u32.to_le_bytes());
    sw[6] = 1;
    m.insert(k::NVM_SEC_SW, sw);
    let mut reg = std::vec![0u8; 2 * 0x507 + 2 + 30];
    reg[2 * 0x507..2 * 0x507 + 2].copy_from_slice(&7u16.to_le_bytes());
    m.insert(k::NVM_SEC_REGULATORY, reg);
    m.insert(k::NVM_SEC_HW, std::vec![0u8; 0x30]);
    let mut mao = std::vec![0u8; 12];
    mao[2..8].copy_from_slice(&MAC);
    m.insert(k::NVM_SEC_MAC_OVERRIDE, mao);
    let mut phy = std::vec![0u8; 12];
    phy[0..4].copy_from_slice(&0x3300_0000u32.to_le_bytes());
    phy[4..8].copy_from_slice(&3u32.to_le_bytes());
    m.insert(k::NVM_SEC_PHY_SKU, phy);
    m
}

fn chip() -> &'static Chip {
    CHIPS.iter().find(|c| c.devices.contains(&0x2526)).unwrap()
}

fn new_drv(f: &[u8]) -> Iwl9<'_, Thru<FakeBus>> {
    Iwl9::new(Thru::new(FakeBus::new(HW_REV_8265)), f, chip())
}

fn run_ms(d: &mut Iwl9<'_, Thru<FakeBus>>, ms: u32) {
    for _ in 0..ms {
        d.bus().adv(1);
        d.poll(0);
    }
}

fn has_log(d: &mut Iwl9<'_, Thru<FakeBus>>, s: &str) -> bool {
    d.bus().log.iter().any(|l| l.contains(s))
}

fn real_file(name: &str) -> Option<Vec<u8>> {
    let p = std::format!("{}/../../../무선랜에 관한 모든것/펌웨어/IWLWIFI/{}", env!("CARGO_MANIFEST_DIR"), name);
    std::fs::read(p).ok()
}

// ---------------------------------------------------------------- 순수 부품
#[test]
fn gen1_tfd_header_and_byte_count() {
    let mut h = [0u8; 8];
    assert_eq!(k::cmd_hdr(&mut h, k::C_PHY_CFG, 5, 12, 0), 4);
    assert_eq!(&h[..4], &[0x6a, 0, 5, 0]);
    assert_eq!(k::cmd_hdr(&mut h, k::C_DQA_ENABLE, 9, 4, 0), 8);
    assert_eq!(h, [0x00, 5, 9, 0, 4, 0, 0, 0]);
    // 페이징 명령은 묶음 1 의 긴 머리
    assert_eq!(k::cmd_hdr(&mut h, k::C_FW_PAGING, 3, 144, 0), 8);
    assert_eq!((h[0], h[1], le16(&h, 4)), (0x4f, 1, 144));
    let mut t = [0u8; k::TFD_SIZE];
    k::tfd(&mut t, &[(0x1234_5000, 20), (0x1234_5014, 300)]);
    assert_eq!(t[3], 2);
    assert_eq!(le32(&t, 4), 0x1234_5000);
    assert_eq!(le16(&t, 8), 20 << 4);
    assert_eq!(le32(&t, 10), 0x1234_5014);
    assert_eq!(le16(&t, 14), 300 << 4);
    assert_eq!(k::bc_entry(100, 0), 27);
    assert_eq!(k::bc_entry(101, 1), 28 | 1 << 12);
    assert_eq!(k::BC_TBL_BYTES, 19840);
}

#[test]
fn gen1_command_payloads_match_linux_structs() {
    let mut b = [0u8; 2048];
    assert_eq!(k::sf_cfg_init_off(&mut b), 92);
    assert_eq!(k::scd_txq_cfg(&mut b, 0, 8, 5, true, 3), 12);
    assert_eq!(&b[..12], &[0, 0, 8, 5, 1, 0, 3, 64, 0, 0, 0, 0]);
    // ADD_STA 판 10 (48 바이트, station_type @35): 링크 0 · 보조 4
    let s = k::Sta { sta_id: 1, mac_id: 4, queues: 2, ..k::Sta::default() };
    assert_eq!(k::add_sta(&mut b, &s), 48);
    assert_eq!((b[0], le16(&b, 2), le32(&b, 4), b[16], le32(&b, 40), b[35]), (0, 0xFFFF, 4, 1, 2, 0));
    let s = k::Sta { sta_id: 1, mac_id: 4, queues: 2, ty: k::STA_TYPE_AUX_ACTIVITY, ..k::Sta::default() };
    assert_eq!(k::add_sta(&mut b, &s), 48);
    assert_eq!(b[35], 4);
    assert_eq!(k::phy_ctx(&mut b, k::ACT_ADD, 6, 1, 1), 40);
    assert_eq!((le32(&b, 4), le32(&b, 16), b[20], b[21], le32(&b, 24), le32(&b, 28)), (1, 6, 1, 0, 1, 0x1402));
    assert_eq!(k::binding(&mut b, k::ACT_ADD), 24);
    assert_eq!(k::time_quota(&mut b, true), 48);
    assert_eq!(k::time_event(&mut b, true, 0), 36);
    // 송신 명령 (판 5 의 앞머리는 2 단계에서 따로 대조한다 — 지금은 7000 모양 그대로)
    let mut h = [0u8; k::TX_HDR];
    k::tx_cmd(&mut h, 5 << 8 | 3, 30, k::TX_FLG_ACK | k::TX_FLG_SEQ_CTL, k::RATE_CCK1, 8, true, 3, 0xABCD);
    assert_eq!((h[0], le16(&h, 2), le16(&h, 4)), (0x1c, 0x503, 30));
}

#[test]
fn mcc_and_alive_parse() {
    let mut r = std::vec![0u8; 16 + 4 * 51];
    r[4] = b'R';
    r[5] = b'K';
    r[12] = 51;
    // 2.4 GHz 칸 0 · 5 · 10, 5 GHz 칸 14 · 15 · 50 (37 번째 칸까지 온다)
    for i in [0usize, 5, 10, 14, 15, 50] {
        r[16 + 4 * i] = 1;
    }
    let (cc, m2, m5) = k::parse_mcc(&r).unwrap();
    assert_eq!((cc, m2), (*b"KR", 1 | 1 << 5 | 1 << 10));
    assert_eq!(m5 & 3, 3, "5 GHz 앞 두 칸");
    assert_ne!(m5 >> 36 & 1, 0, "칸 50 = 5 GHz 37 번째 칸 (u64 가 필요)");
    let mut a = std::vec![0u8; 68];
    a[0] = 0xFE;
    a[1] = 0xCA;
    a[40] = 0x34;
    assert_eq!(k::parse_alive(&a).map(|x| (x.status, x.scd_base)), Some((0xCAFE, 0x34)));
    assert!(k::parse_alive(&a[..60]).is_none());
}

#[test]
fn nvm8_parses_ext_sections_like_linux() {
    let n = default_nvm();
    let mut v = k::Nvm8::default();
    // 아무렇게 쪼개 받아도 같은 값 (2 KiB 덩이 경계가 낱말 가운데를 지나도)
    for (&sec, data) in &n {
        for (i, ch) in data.chunks(7).enumerate() {
            v.feed(sec, i * 7, ch);
        }
    }
    assert!(v.complete());
    assert_eq!((v.version(), v.n_hw_addrs(), v.sku(), v.radio_cfg()), (0xE45, 1, 3, 0x3300_0000));
    assert_eq!((v.valid_tx_ant(), v.valid_rx_ant()), (3, 3));
    assert!(v.lar_enabled());
    assert_eq!(v.mac_override(), Some(MAC));
    // 판 0xE39 미만이면 낱말 0x4C7 (옛 자리)
    let mut o = k::Nvm8::default();
    let mut sw = n[&k::NVM_SEC_SW].clone();
    sw[0..4].copy_from_slice(&0xE00u32.to_le_bytes());
    o.feed(k::NVM_SEC_SW, 0, &sw);
    let mut reg = n[&k::NVM_SEC_REGULATORY].clone();
    reg[2 * 0x4C7..2 * 0x4C7 + 2].copy_from_slice(&0u16.to_le_bytes());
    o.feed(k::NVM_SEC_REGULATORY, 0, &reg);
    assert!(!o.lar_enabled());
    // 예약 MAC (02:cc:aa:ff:ee:00) 은 쓰지 않는다
    let mut r = k::Nvm8::default();
    r.feed(k::NVM_SEC_MAC_OVERRIDE, 0, &[0, 0, 0x02, 0xcc, 0xaa, 0xff, 0xee, 0x00]);
    assert_eq!(r.mac_override(), None);
    // 구역 하나가 빠지면 불완전, 버리면 다시 불완전
    let mut m = v;
    m.drop_section(k::NVM_SEC_PHY_SKU);
    assert!(!m.complete());
    // OTP 주소: WFMP_MAC_ADDR_0 의 네 바이트와 _1 의 아래 두 바이트를 뒤집는다
    assert_eq!(k::wfmp_mac(0x1122_3344, 0x0000_5566), [0x11, 0x22, 0x33, 0x44, 0x55, 0x66]);
}

#[test]
fn nvm_chunk_status_branches_follow_linux() {
    let rsp = |off: u16, len: u16, st: u16| {
        let mut r = std::vec![0u8; 8 + usize::from(len)];
        r[0..2].copy_from_slice(&off.to_le_bytes());
        r[2..4].copy_from_slice(&len.to_le_bytes());
        r[6..8].copy_from_slice(&st.to_le_bytes());
        r
    };
    assert_eq!(k::nvm_chunk(&rsp(0, 100, 0), 0, 2048), Ok(k::NvmChunk::Data(100)));
    assert_eq!(k::nvm_chunk(&rsp(0, 0, 1), 0, 2048), Ok(k::NvmChunk::Absent), "첫 조각이 틀린 자리 → 구역 없음");
    assert_eq!(k::nvm_chunk(&rsp(2048, 0, 1), 2048, 2048), Ok(k::NvmChunk::End), "둘째 조각 이후 = 정상 끝");
    assert_eq!(k::nvm_chunk(&rsp(0, 0, 2), 0, 2048), Ok(k::NvmChunk::Absent));
    assert!(k::nvm_chunk(&rsp(4, 10, 0), 0, 2048).is_err(), "자리가 다르면 오류");
    assert!(k::nvm_chunk(&rsp(0, 3000, 0), 0, 2048).is_err(), "요청보다 길면 오류");
}

#[test]
fn paging_shape_and_command_match_linux() {
    // 8265-36: 0x27000 = 39 쪽 = 5 덩이, 마지막 덩이 7 쪽 · 8000C-36: 0x26000 = 38 쪽 = 5 덩이, 6 쪽
    assert_eq!(k::paging_shape(0x27000), Some((5, 7)));
    assert_eq!(k::paging_shape(0x26000), Some((5, 6)));
    assert_eq!(k::paging_shape(0x8000), Some((1, 8)));
    assert_eq!(k::paging_shape(0), None);
    assert_eq!(k::paging_shape(0x27001), None);
    let mut b = [0u8; 160];
    let a: Vec<u32> = (1..=6).collect();
    assert_eq!(k::paging_cmd(&mut b, 5, 7, &a), 144);
    assert_eq!((le32(&b, 0), le32(&b, 4), le32(&b, 8), le32(&b, 12), le32(&b, 32)), (1 << 9 | 1 << 8 | 7, 15, 5, 1, 6));
    assert_eq!(le32(&b, 36), 0, "나머지 주소 칸은 0");
    assert_eq!(k::C_FW_PAGING, 0x014f);
}

#[test]
fn synthetic_and_real_8000_parse() {
    let f = synth(true);
    let im = fw::parse_8000(&f).unwrap();
    assert_eq!((im.n_lmac, im.n_umac, im.n_paging, im.n_init, im.n_init2, im.n_init_paging), (3, 2, 2, 2, 1, 2));
    assert_eq!((im.n_cpu, im.n_scan_channels, im.phy_sku, im.paging_size), (2, 40, 0x0033_0018, PG_SIZE));
    assert_eq!(im.calib, [(0x008C_15FB, 0x9133), (0x008C_15FB, 0), (0, 0)]);
    for (name, pg, ver) in [("iwlwifi-9000-pu-b0-jf-b0-46.ucode", 0x3B000u32, 46u32), ("iwlwifi-9260-th-b0-jf-b0-46.ucode", 0x3B000, 46)] {
        let Some(r) = real_file(name) else { continue };
        let im = fw::parse_8000(&r).unwrap();
        assert_eq!((im.ver, im.n_cpu, im.paging_size, im.phy_sku, im.n_scan_channels), (ver, 2, pg, im.phy_sku, 52), "{name}");
        // 진짜 9000-46 파일: 본 펌웨어 CPU1 4 · CPU2 4 · 페이징 2, 켜기용은 가름표 없이 9 조각 (모두 CPU1 묶음)
        assert_eq!((im.n_lmac, im.n_umac, im.n_init, im.n_init2), (4, 4, 9, 0), "{name}");
        // 페이징 = CSS(4 KiB 이하) 하나 + 데이터 하나 (크기 = TLV 크기)
        assert_eq!(im.n_paging, 2, "{name}");
        assert!(im.paging[0].len as usize <= k::PAGE_SIZE && im.paging[1].len == pg, "{name}");
        assert_eq!(im.n_init_paging, 0, "{name}: 켜기용에는 페이징이 없다");
        assert!(im.has_capa(fw::CAPA_DQA_SUPPORT) && im.has_capa(fw::CAPA_LAR_SUPPORT), "{name}");
        assert!(im.has_capa(fw::CAPA_UMAC_SCAN), "{name}: UMAC 스캔 능력 (2 단계의 이유)");
        assert!(im.has_api(30), "{name}: ADD_STA station_type");
        // 스캔 명령 모양을 정하는 능력: 적응 대기(32)·적응 대기 v2(42) 있음, 줄인 설정(56)·확장 채널 판(58) 없음 → 옛 긴 설정 + 요청 v8 + tail_v1
        assert!(im.has_api(32) && im.has_api(42) && !im.has_api(56) && !im.has_api(58), "{name}");
        // 진짜 파일에서 쓰는 명령 판 (묶음 1)
        for (cmd, want) in [(0x18u8, 10u8), (0x88, 3), (0x1c, 6), (0x0d, 8), (0x0c, 2)] {
            assert_eq!(im.cmd_ver_raw(&r, 1, cmd, 0), want, "{name} cmd {cmd:#x}");
        }
    }
}

#[test]
fn chip_rows_route_to_8000() {
    assert_eq!(CHIPS.len(), 4);
    for id in [0x2526u16, 0x271B, 0x271C, 0x30DC, 0x31DC, 0x9DF0, 0xA370] {
        let c = crate::iwl::find_chip(0x8086, id).unwrap();
        assert!(c.kind.gen1(), "{id:04x}");
        assert_eq!(c.fw_files[0], "DRV\\IWLWIFI\\iwlwifi-9000-pu-b0-jf-b0-46.ucode");
        assert_eq!(c.fw_files[1], "DRV\\IWLWIFI\\iwlwifi-9260-th-b0-jf-b0-46.ucode");
    }
    // 칩셋 안 (9560 줄) 과 따로 (9260 줄) — 대조 못 한 가정
    assert!(!crate::iwl::find_chip(0x8086, 0x2526).unwrap().integrated && crate::iwl::find_chip(0x8086, 0x9DF0).unwrap().integrated);
    // 8000 집안 번호 · AX201 갈래 번호 · 다른 회사는 맡지 않는다
    for id in [0x24FDu16, 0x24F3, 0x24FB, 0x095A, 0x02F0, 0x06F0, 0xA0F0] {
        assert!(crate::iwl::find_chip(0x8086, id).is_none(), "{id:04x}");
    }
    assert!(crate::iwl::find_chip(0x10EC, 0x2526).is_none());
    // 블록의 PCI 번호표와 칩 표가 같다
    let ids: Vec<u16> = crate::abi::IDS.iter().map(|i| i.device).collect();
    let mut tab: Vec<u16> = CHIPS.iter().flat_map(|c| c.devices.iter().copied()).collect();
    tab.sort_unstable();
    let mut ids2 = ids.clone();
    ids2.sort_unstable();
    assert_eq!(ids2, tab);
}

// ---------------------------------------------------------------- 켜기
fn ready(f: &[u8]) -> Iwl9<'_, Thru<FakeBus>> {
    let mut d = new_drv(f);
    assert_eq!(d.start(), DevState::Ready, "{:#?}", d.bus().log);
    d
}

#[test]
fn ac9260_secure_load_follows_linux_order() {
    let f = synth(true);
    let mut d = ready(&f);
    let b = d.bus();
    assert_eq!(b.boots, 2, "INIT 다음 RT");
    // INIT 싣기: GP2 → CPU 리셋 풀기 → CPU1 조각마다 (싣기, 상태 비트 1 → 3) → 0xFFFF → CPU2 조각 (위 16 비트, 읽어 더하므로 0x1ffff) → 0xFFFFFFFF → (RT 도 같은 모양)
    let init_ev: Vec<&str> = b.ev.iter().map(String::as_str).take(10).collect();
    assert_eq!(
        init_ev,
        std::vec!["gp2=0x1010101", "release", "load=0x800000:2000", "st=0x1", "load=0x0:5000", "st=0x3", "st=0xffff", "load=0x810000:900", "st=0x1ffff", "st=0xffffffff"]
    );
    // RT: CPU1 3 조각 (조각 하나는 128 KiB 를 넘어 두 덩이) · CPU2 2 조각
    let rt_ev: Vec<String> = b.ev[init_ev.len()..].to_vec();
    assert_eq!(
        rt_ev,
        std::vec![
            "gp2=0x1010101",
            "release",
            "load=0x800000:3000",
            "st=0x1",
            "load=0x0:131072",
            "load=0x20000:100",
            "st=0x3",
            "load=0x40000:700",
            "st=0x7",
            "st=0xffff",
            "load=0x810000:1500",
            "st=0x1ffff",
            "load=0x10000:300",
            "st=0x3ffff",
            "st=0xffffffff",
        ]
    );
    // 페이징 조각(CSS·데이터)은 칩 SRAM 으로 싣지 않는다 — 위 목록에 없다. LMPM_CHICK 은 0x40000 대 조각 동안만 켜고 끝나면 0
    assert!(b.loads.iter().all(|l| l.0 != 0x44_0000 && l.0 != 0x100_0000));
    assert_eq!(b.loads.iter().filter(|l| l.3).count(), 1);
    assert_eq!(b.prph.get(&(k::LMPM_CHICK & 0xF_FFFF)).copied(), Some(0));
    // 7000 과 달리 CSR_RESET = 0 (CPU 시작) 을 쓰지 않는다 — 마지막 값은 소프트 리셋 쪽이다
    assert_eq!(b.prph[&(k::RELEASE_CPU_RESET & 0xF_FFFF)], k::RELEASE_CPU_RESET_BIT);
    assert!(has_log(&mut d, "IWL9.fwload res=ok rt=0"));
    assert!(has_log(&mut d, "IWL9.fwload res=ok rt=1"));
}

#[test]
fn ac9260_bring_up_follows_linux_order() {
    let f = synth(true);
    let mut d = ready(&f);
    assert_eq!(d.mac(), MAC);
    let b = d.bus();
    // NVM: 구역 1 · 3(두 덩이) · 10 · 11 · 12 를 2 KiB 씩 (REGULATORY 는 2 KiB 를 넘어 둘째 덩이를 읽는다)
    assert_eq!(b.nvm_reads, std::vec![(1, 0), (3, 0), (3, 2048), (10, 0), (11, 0), (12, 0)]);
    // 리눅스 순서: INIT (NVM ×6 → TX_ANT → PHY_CFG; BT 설정 없음) → RT (페이징 → SF → TX_ANT → PHY_DB ×5 → PHY_CFG → BT → DQA → 보조 큐 → 보조 STA → 온도 → 전원 → MCC → MAC)
    let ids = b.cmd_ids();
    assert_eq!(
        ids,
        std::vec![
            k::C_NVM_ACCESS,
            k::C_NVM_ACCESS,
            k::C_NVM_ACCESS,
            k::C_NVM_ACCESS,
            k::C_NVM_ACCESS,
            k::C_NVM_ACCESS,
            k::C_TX_ANT,
            k::C_PHY_CFG,
            k::C_FW_PAGING,
            k::C_SF_CFG,
            k::C_TX_ANT,
            k::C_PHY_DB,
            k::C_PHY_DB,
            k::C_PHY_DB,
            k::C_PHY_DB,
            k::C_PHY_DB,
            k::C_PHY_CFG,
            k::C_BT_CONFIG,
            k::C_DQA_ENABLE,
            k::C_SCD_QUEUE_CFG,
            k::C_ADD_STA,
            k::C_TEMP_THS,
            k::C_POWER_TABLE,
            k::C_MCC_UPDATE,
            k::C_MAC_CONTEXT,
            k::C_MAC_PM_POWER,
            k::C_BEACON_FILTER
        ]
    );
    let cmds = b.cmds.clone();
    assert_eq!(cmds[6].1, std::vec![3, 0, 0, 0], "TX_ANT = NVM 과 펌웨어가 모두 허락한 3");
    // 보정: INIT 는 사건 0, RT 는 0x9133. PHY_CFG 의 안테나 칸은 3·3
    assert_eq!((le32(&cmds[7].1, 0), le32(&cmds[7].1, 4), le32(&cmds[7].1, 8)), (0x0033_0018, 0x008C_15FB, 0));
    assert_eq!(le32(&cmds[16].1, 8), 0x9133);
    // 페이징 명령: 깃발(보안·켜짐·마지막 덩이 7 쪽) · 지수 15 · 덩이 5 · 주소 = (CSS, 덩이 ×5) >> 12
    let pg = &cmds[8].1;
    assert_eq!(pg.len(), 144);
    assert_eq!((le32(pg, 0), le32(pg, 4), le32(pg, 8)), (1 << 9 | 1 << 8 | 7, 15, 5));
    assert_eq!(le32(pg, 12), (DMA_BASE + D_PG_CSS as u32) >> 12);
    for i in 0..5 {
        assert_eq!(le32(pg, 16 + 4 * i), (DMA_BASE + (D_PG + i * 0x8000) as u32) >> 12);
    }
    assert_eq!(le32(pg, 36), 0);
    // 페이징 내용: CSS 는 664 바이트(0x16), 데이터 덩이는 32 KiB 씩 (마지막은 7 쪽 = 0x7000)
    assert!(b.dma[D_PG_CSS..D_PG_CSS + 664].iter().all(|&x| x == 0x16));
    assert_eq!(b.dma[D_PG_CSS + 664], 0);
    assert!(b.dma[D_PG..D_PG + 4 * 0x8000 + 0x7000].iter().all(|&x| x == 0x17));
    assert_eq!(b.dma[D_PG + 4 * 0x8000 + 0x7000], 0);
    // PHY DB 는 받은 그대로, CFG → NCH → PAPD 0 → PAPD 1 → TXP 0
    let pdb: Vec<(u16, Vec<u8>)> = cmds[11..16].iter().map(|c| (le16(&c.1, 0), c.1[4..4 + usize::from(le16(&c.1, 2))].to_vec())).collect();
    assert_eq!(
        pdb,
        std::vec![(1, std::vec![0xC1; 10]), (2, std::vec![0xC2; 6]), (4, std::vec![0, 0, 0xD0, 0xD0]), (4, std::vec![1, 0, 0xD1, 0xD1]), (5, std::vec![0, 0, 0xE0, 0xE0, 0xE0, 0xE0])]
    );
    // 보조 큐 1 (STA 1, TID 8, FIFO 5) · 보조 STA (MAC_INDEX_AUX, 큐 비트 1, 48 바이트, 종류 AUX = 4)
    assert_eq!(&cmds[19].1[..8], &[0, 1, 8, 1, 1, 0, 5, 64]);
    assert_eq!((cmds[20].1.len(), cmds[20].1[16], le32(&cmds[20].1, 4), le32(&cmds[20].1, 40), cmds[20].1[35]), (48, 1, 4, 2, 4));
    assert_eq!(&cmds[23].1[..2], b"ZZ");
    // MAC 전원: 40 바이트, 깃발 0, keep-alive 25
    assert_eq!((cmds[25].1.len(), le16(&cmds[25].1, 4), le16(&cmds[25].1, 6)), (40, 0, 25));
    // 스케줄러: 바이트 수 표 · EN_CTRL 은 7000 처럼 0 → 1 · 명령 큐 상태 · FIFO 켬 · DMA 채널
    assert_eq!(b.prph[&(k::SCD_DRAM_BASE & 0xF_FFFF)], (DMA_BASE + D_BC as u32) >> 10);
    assert_eq!(b.prph[&(k::scd_status(0) & 0xF_FFFF)], k::SCD_CMDQ_STATUS);
    assert_eq!(b.prph[&(k::SCD_TXFACT & 0xF_FFFF)], 0xFF);
    assert_eq!(b.regs[&k::fh_tx_config(7)], k::FH_TX_CONFIG_RUN);
    assert_eq!(b.regs[&k::fh_cbbc(0)], (DMA_BASE + D_CMDQ as u32) >> 8);
    // 8000 집안은 APMG 를 만지지 않는다 (PS_CTRL · DMA 시계 · L1-Active · 끝낼 때 ME 알림)
    // (APMG_PS_CTRL 0x300C 는 RELEASE_CPU_RESET 과 같은 자리 — 위에서 값이 CPU 리셋 풀기 비트 하나뿐임을 확인했다)
    for a in [k::APMG_CLK_EN, k::APMG_CLK_DIS, k::APMG_PCIDEV_STT, k::APMG_RTC_INT_STT] {
        assert!(!b.prph.contains_key(&(a & 0xF_FFFF)), "APMG {a:#x} 를 만지면 안 된다");
    }
    // NIC 설정: PHY 종류·단계·대시, RADIO_SI 는 켜지 않는다. MAC 단계 = hw_rev 아래 4 비트
    let hw = b.regs[&c::CSR_HW_IF_CONFIG];
    assert_eq!(hw & (0xF | 0xFC00 | 0x300), (HW_REV_8265 & 0xF) | ((0x18 >> 2) & 3) << 14 | ((0x18 >> 4) & 3) << 12);
    assert_eq!(hw & c::HW_IF_BIT_RADIO_SI, 0);
    assert!(has_log(&mut d, "IWL9.probe hw_rev=0x311 type=0x31 step=1"));
    assert!(has_log(&mut d, "IWL9.nvm res=ok ver=0xe45 sku=0x3"));
    assert!(has_log(&mut d, "mac_src=override"));
    assert!(has_log(&mut d, "IWL9.paging res=ok blocks=5 last_pages=7"));
    assert!(has_log(&mut d, "IWL9.init_complete res=ok phydb cfg=1 nch=1 papd=2 txp=1"));
    assert!(has_log(&mut d, "IWL9.phydb res=ok sent=5"));
    assert!(has_log(&mut d, "IWL9.ready res=ok"));
    assert_eq!(d.bus().regs[&c::CSR_GP_CNTRL] & c::GP_MAC_ACCESS_REQ, 0);
}

#[test]
fn mac_comes_from_otp_when_no_override() {
    let f = synth(true);
    let mut d = new_drv(&f);
    d.bus().nvm.remove(&k::NVM_SEC_MAC_OVERRIDE);
    // WFMP_MAC_ADDR_0/1 (OTP): 뒤집어 읽는다
    d.bus().prph.insert(k::WFMP_MAC_ADDR_0 & 0xF_FFFF, 0x0211_2233);
    d.bus().prph.insert(k::WFMP_MAC_ADDR_1 & 0xF_FFFF, 0x0000_4455);
    assert_eq!(d.start(), DevState::Ready, "{:#?}", d.bus().log);
    assert_eq!(d.mac(), [0x02, 0x11, 0x22, 0x33, 0x44, 0x55]);
    assert!(has_log(&mut d, "IWL9.nvm section=11 res=absent"));
    assert!(has_log(&mut d, "mac_src=otp"));
}

#[test]
fn nvm_without_required_sections_fails_cleanly() {
    let f = synth(true);
    let mut d = new_drv(&f);
    d.bus().nvm.remove(&k::NVM_SEC_PHY_SKU);
    assert_eq!(d.start(), DevState::Failed(FAIL_NVM));
    assert!(has_log(&mut d, "IWL9.nvm res=fail why=missing_sections"));
    let mut d = new_drv(&f);
    d.bus().nvm.remove(&k::NVM_SEC_MAC_OVERRIDE);
    // OTP 도 0 → MAC 없음
    assert_eq!(d.start(), DevState::Failed(FAIL_MAC));
    assert!(has_log(&mut d, "IWL9.nvm res=fail why=no_mac"));
}

#[test]
fn missing_init_complete_and_no_dqa_fail_cleanly() {
    let f = synth(true);
    let mut d = new_drv(&f);
    d.bus().send_init_complete = false;
    assert_eq!(d.start(), DevState::Failed(FAIL_CMD));
    assert!(has_log(&mut d, "IWL9.init_complete res=fail why=timeout"));
    let f2 = synth(false);
    let mut d = new_drv(&f2);
    assert_eq!(d.start(), DevState::Failed(FAIL_FWFILE));
    assert!(has_log(&mut d, "IWL9.dqa res=missing"));
    let mut d = Iwl9::new(Thru::new(FakeBus::new(HW_REV_8265)), &[], chip());
    assert_eq!(d.start(), DevState::Failed(FAIL_FWFILE));
    assert!(has_log(&mut d, "IWL9.fw res=fail why=missing name=DRV\\IWLWIFI\\iwlwifi-9000-pu-b0-jf-b0-46.ucode"));
}

#[test]
fn single_cpu_or_bad_paging_firmware_is_refused() {
    // CPU2 조각이 없는 (7000 모양) 파일은 보안 부팅을 끝낼 수 없다
    let mut f = std::vec![0u8; 88];
    f[4..8].copy_from_slice(&fw::MAGIC.to_le_bytes());
    tlv(&mut f, fw::TLV_NUM_OF_CPU, &1u32.to_le_bytes());
    sec(&mut f, fw::TLV_SEC_RT, 0x80_0000, 100, 1);
    sec(&mut f, fw::TLV_SEC_RT, fw::SEP_CPU, 28, 0);
    sec(&mut f, fw::TLV_SEC_INIT, 0x80_0000, 100, 1);
    sec(&mut f, fw::TLV_SEC_INIT, fw::SEP_CPU, 28, 0);
    let mut d = new_drv(&f);
    assert_eq!(d.start(), DevState::Failed(FAIL_FWFILE));
    assert!(has_log(&mut d, "why=not_dual_cpu"));
    // 페이징 덩이가 DMA 자리(6 덩이)를 넘으면 거절
    let mut g = synth(true);
    let at = g.windows(8).position(|w| le32(w, 0) == fw::TLV_PAGING && le32(w, 4) == 4).unwrap();
    g[at + 8..at + 12].copy_from_slice(&(7u32 * 8 * 4096).to_le_bytes());
    let mut d = new_drv(&g);
    assert_eq!(d.start(), DevState::Failed(FAIL_FWFILE));
    assert!(has_log(&mut d, "why=paging_shape"));
}

#[test]
fn missing_papd_is_logged_as_partial() {
    let f = synth(true);
    let mut d = new_drv(&f);
    d.bus().send_papd = false;
    assert_eq!(d.start(), DevState::Ready);
    assert!(has_log(&mut d, "IWL9.phydb res=partial sent=3 papd=0 txp=1"));
}

#[test]
fn hw_rev_type_picks_the_firmware_file() {
    // 종류 0x31 = PU, 0x32 = TH (`iwl_drv_get_fwname_pre`). 두 파일에 다른 이름표를 붙여 어느 쪽이 쓰였는지 로그로 가린다
    let (mut pu, mut th) = (synth(true), synth(true));
    pu[8..12].copy_from_slice(b"PU46");
    th[8..12].copy_from_slice(b"TH46");
    for (rev, want) in [(0x311u32, "iwlwifi-9000-pu-b0-jf-b0-46"), (0x312, "iwlwifi-9000-pu-b0-jf-b0-46"), (0x321, "iwlwifi-9260-th-b0-jf-b0-46"), (0x322, "iwlwifi-9260-th-b0-jf-b0-46")] {
        let mut d = Iwl9::new2(Thru::new(FakeBus::new(rev)), &pu, &th, chip());
        assert_eq!(d.start(), DevState::Ready, "{rev:#x}");
        assert!(has_log(&mut d, &std::format!("IWL9.probe hw_rev={rev:#x} type={:#x} step={} chip=", (rev & 0xFFF0) >> 4, rev & 0xF)));
        assert!(has_log(&mut d, &std::format!("IWL9.fw res=ok name=DRV\\IWLWIFI\\{want}.ucode")), "{rev:#x}");
    }
}

#[test]
fn unknown_hw_type_or_step_a_is_refused_without_touching_the_chip() {
    let f = synth(true);
    // 8000 집안(0x230) · 7000 집안 · AX 종류 · 단계 A(0) 는 거절 (9000 은 B·C 만)
    for rev in [0x230u32, 0x208, 0x340, 0x310, 0x320, 0x0] {
        let mut d = Iwl9::new(Thru::new(FakeBus::new(rev)), &f, chip());
        let want = if rev == 0 { FAIL_NODEV } else { FAIL_FWFILE };
        assert_eq!(d.start(), DevState::Failed(want), "{rev:#x}");
        assert!(d.bus().loads.is_empty(), "{rev:#x}: 거절한 칩에 펌웨어를 싣지 않는다");
    }
}

#[test]
fn poll_path_bring_up_is_not_blocking() {
    // 쉬는 중 켜기(begin + poll): 한 번의 poll 이 오래 막지 않는다 (조각 하나 싣기·페이징 복사는 한 걸음에 한 덩이)
    let f = synth(true);
    let mut d = new_drv(&f);
    d.begin();
    let mut worst = 0u64;
    for _ in 0..8000 {
        let t0 = d.bus().us;
        d.bus().adv(1);
        d.poll(0);
        worst = worst.max(d.bus().us - t0 - 1000);
        if d.state() == DevState::Ready {
            break;
        }
    }
    assert_eq!(d.state(), DevState::Ready, "{:?}", d.bus().log.iter().rev().take(5).collect::<Vec<_>>());
    assert!(worst < 20_000, "poll 한 번 {worst} µs");
}

#[test]
fn firmware_error_dumps_and_fails() {
    let f = synth(true);
    let mut d = new_drv(&f);
    d.bus().fw_err_on_cmd = Some(k::C_MCC_UPDATE);
    let st = d.start();
    assert_eq!(st, DevState::Failed(FAIL_FWERR), "{:#?}", d.bus().log);
    assert!(has_log(&mut d, "IWL9.fwerr int=") && has_log(&mut d, "ptr=0x800000"));
    assert!(has_log(&mut d, "IWL9.fwerr valid=0xdead0000"));
}

#[test]
fn power_off_stops_dma_and_sets_wake_me_via_csr() {
    let f = synth(true);
    let mut d = ready(&f);
    d.power_off();
    assert_eq!(d.state(), DevState::Off);
    let b = d.bus();
    assert_eq!(b.prph[&(k::RFH_RXF_DMA_CFG & 0xF_FFFF)], 0);
    assert_eq!(b.regs[&k::fh_tx_config(0)], 0);
    // 8000: CSR_HW_IF_CONFIG 의 WAKE_ME + PCIE_OWNER_EN (APMG 가 아니다), 링크 절전 막기는 풀었다
    assert_eq!(b.regs[&c::CSR_HW_IF_CONFIG] & (c::HW_IF_WAKE_ME | k::HW_IF_WAKE_ME_PCIE_OWNER_EN), c::HW_IF_WAKE_ME | k::HW_IF_WAKE_ME_PCIE_OWNER_EN);
    assert_eq!(b.regs[&c::CSR_DBG_LINK_PWR_MGMT] & c::RESET_LINK_PWR_MGMT_DISABLED, 0);
    assert!(!b.prph.contains_key(&(k::APMG_PCIDEV_STT & 0xF_FFFF)));
    assert_eq!(b.regs[&c::CSR_GP_CNTRL] & c::GP_INIT_DONE, 0);
}

#[test]
fn rx_ring_wraps_and_restocks() {
    let f = synth(true);
    let mut d = ready(&f);
    let start = d.bus().closed;
    for i in 0..600u32 {
        let mut b = std::vec![0u8; 36];
        b[0] = 0x80;
        b[10] = i as u8;
        d.bus().inject_frame(&b, 1, 50);
        if i % 20 == 0 {
            run_ms(&mut d, 1);
        }
    }
    run_ms(&mut d, 200);
    assert!(d.bus().pending.is_empty(), "다 받았다");
    assert_eq!(d.bus().closed.wrapping_sub(start) & 0xFFF, 600);
    assert!(d.rx_frames >= 600);
}

#[test]
fn real_8000_files_bring_up_on_fake_chip_if_present() {
    for (name, id, rev, pg_last) in [("iwlwifi-9000-pu-b0-jf-b0-46.ucode", 0x2526u16, HW_REV_8265, 3usize), ("iwlwifi-9260-th-b0-jf-b0-46.ucode", 0x2526, HW_REV_TH, 3)] {
        let Some(r) = real_file(name) else { continue };
        let c = CHIPS.iter().find(|c| c.devices.contains(&id)).unwrap();
        let mut d = Iwl9::new(Thru::new(FakeBus::new(rev)), &r, c);
        assert_eq!(d.start(), DevState::Ready, "{name}: {:?}", d.bus().log);
        assert!(has_log(&mut d, &std::format!("IWL9.fw res=ok name=DRV\\IWLWIFI\\{name} ")));
        assert!(has_log(&mut d, &std::format!("IWL9.paging res=ok blocks=8 last_pages={pg_last}")));
        // 진짜 파일의 명령 판 표가 우리 모양과 다르면 로그가 남는다 — 없어야 한다
        let diffs: Vec<String> = d.bus().log.iter().filter(|l| l.starts_with("IWL9.ver differs")).cloned().collect();
        assert!(diffs.is_empty(), "{name}: {diffs:?}");
        // 싣기 조각 수는 파일의 CPU1 + CPU2 조각 수와 같다 (128 KiB 넘는 조각은 덩이 수만큼)
        let im = fw::parse_8000(&r).unwrap();
        let chunks = |s: &[fw::Sec]| s.iter().map(|x| (x.len as usize).div_ceil(0x20000)).sum::<usize>();
        // 진짜 파일로 스캔: 채널 칸 52 → 요청 1688 바이트 (v8)
        d.bus().scan_beacon = Some((beacon(b"X", 1), 1, 40));
        assert!(d.scan_start());
        run_ms(&mut d, 30);
        let req = d.bus().cmds.iter().find(|c| c.0 == k::C_SCAN_REQ_UMAC).unwrap().1.len();
        assert_eq!(req, 1688, "{name}");
        let cfg = d.bus().cmds.iter().find(|c| c.0 == k::C_SCAN_CFG).unwrap().1.len();
        assert_eq!(cfg, 36 + 52, "{name}: 옛 긴 설정");
        assert_eq!(d.aps().len(), 1, "{name}");
        let want = chunks(&im.init[..im.n_init]) + chunks(&im.init2[..im.n_init2]) + chunks(&im.lmac[..im.n_lmac]) + chunks(&im.umac[..im.n_umac]);
        assert_eq!(d.bus().loads.len(), want, "{name}");
    }
}

fn beacon(ssid: &[u8], chan: u8) -> Vec<u8> {
    let mut f = std::vec![0u8; 36];
    f[0] = 0x80;
    f[4..10].fill(0xFF);
    f[10..16].copy_from_slice(&BSSID);
    f[16..22].copy_from_slice(&BSSID);
    f[24..32].copy_from_slice(&0x1234_5678u64.to_le_bytes());
    f[32] = 100;
    f[34] = 0x11;
    f[35] = 0x04;
    f.extend_from_slice(&[0, ssid.len() as u8]);
    f.extend_from_slice(ssid);
    f.extend_from_slice(&[3, 1, chan]);
    f.extend_from_slice(&[5, 4, 1, 3, 0, 0]);
    f.extend_from_slice(&crate::dot11::own_rsn_ie([0x00, 0x0F, 0xAC, 0x04]));
    f
}

// ---------------------------------------------------------------- UMAC 스캔 (2 단계)
#[test]
fn umac_scan_layout_matches_linux_v8() {
    let mut b = [0u8; 2048];
    let n = k::scan_req_umac(&mut b, 5, 0, &[1, 6, 36], 52, &MAC);
    // 고정 52 + 채널 칸 8 × 52 + tail_v1 (12 + 528 + 680) = 1688
    assert_eq!(n, 52 + 8 * 52 + 12 + 528 + 20 * 34);
    assert_eq!(n, 1688);
    // flags 0 · uid · ooc_priority 6 · general_flags (PASS_ALL | PASSIVE | ADAPTIVE_DWELL) · mac id
    assert_eq!((le32(&b, 0), le32(&b, 4), le32(&b, 8), le16(&b, 12), b[15]), (0, 5, 6, 0x200C, 0));
    // v8: active[0] 10 · n_aps 2 · social 10 · general_flags2 2 · 예산 300 · 우선순위 6 · passive[0] 110 · 채널 개수 3
    assert_eq!((b[16], b[17], b[19], b[20], b[21], le16(&b, 22), le32(&b, 40), b[44], b[45], b[49]), (10, 0, 2, 10, 2, 300, 6, 110, 0, 3));
    assert_eq!((le32(&b, 24), le32(&b, 28), le32(&b, 32), le32(&b, 36)), (0, 0, 0, 0), "나가 있는 시간·멈춤 0");
    // 채널 칸: flags u32 · 번호 · 반복 1 · 간격 0 — 나머지 칸은 0
    assert_eq!((le32(&b, 52), b[56], b[57], le16(&b, 58)), (0, 1, 1, 0));
    assert_eq!((b[52 + 8 * 2 + 4], b[52 + 8 * 3 + 4]), (36, 0));
    // tail_v1: 일정[0] = 간격 0 · 반복 1 · 틈 0 → 탐색 틀 (머리 24 + 빈 SSID)
    let t = 52 + 8 * 52;
    assert_eq!((le16(&b, t), b[t + 2], le16(&b, t + 8)), (0, 1, 0));
    assert_eq!((le16(&b, t + 12 + 2), le16(&b, t + 12 + 12)), (26, 26), "머리 길이 · 공통 부분 자리");
    assert_eq!((b[t + 28], &b[t + 28 + 10..t + 28 + 16]), (0x40, &MAC[..]));
    // SCAN_CFG (옛 긴 모양): 36 + 채널 칸 52, 깃발 · 안테나 · 속도 · 대기 · MAC · 보조 STA · 채널 표
    assert_eq!(k::scan_cfg(&mut b, 3, 3, &MAC, &[1, 6, 36], 52), 36 + 52);
    assert_eq!(le32(&b, 0) >> 26, 3, "채널 수");
    assert_eq!(le32(&b, 0) & 0x03FF_FFFF, 1 | 1 << 3 | 1 << 8 | 1 << 9 | 1 << 10 | 1 << 11 | 1 << 13 | 1 << 14 | 1 << 15 | 1 << 17);
    assert_eq!((le32(&b, 4), le32(&b, 8), le32(&b, 12), le32(&b, 16), le32(&b, 20)), (3, 3, 0x0FFF_0FFF, 0, 0));
    assert_eq!((&b[24..28], &b[28..34], b[34], b[35], &b[36..40]), (&[10u8, 110, 44, 90][..], &MAC[..], 1, 0x0F, &[1u8, 6, 36, 0][..]));
    assert_eq!((k::C_SCAN_CFG, k::C_SCAN_REQ_UMAC, k::C_SCAN_ABORT_UMAC), (0x010c, 0x010d, 0x010e));
    assert_eq!(k::parse_scan_complete_umac(&[9, 0, 0, 0, 1, 1, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0]), Some((9, 2)));
}

#[test]
fn umac_scan_sends_cfg_once_then_requests_and_collects_beacons() {
    let f = synth(true);
    let mut d = ready(&f);
    d.bus().scan_beacon = Some((beacon(b"HomeAP", 6), 6, 40));
    assert!(d.scan_start());
    run_ms(&mut d, 30);
    assert!(!d.scanning());
    assert_eq!(d.aps().len(), 1);
    let a = d.aps().iter().next().unwrap();
    assert_eq!((a.chan, a.rssi, a.bssid), (6, -40, BSSID));
    let ids: Vec<u16> = d.bus().cmd_ids().into_iter().filter(|&i| i == k::C_SCAN_CFG || i == k::C_SCAN_REQ_UMAC).collect();
    assert_eq!(ids, std::vec![k::C_SCAN_CFG, k::C_SCAN_REQ_UMAC, k::C_SCAN_REQ_UMAC], "설정 한 번, 두 번 훑는다");
    let req = d.bus().cmds.iter().find(|c| c.0 == k::C_SCAN_REQ_UMAC).unwrap().1.clone();
    assert_eq!(req.len(), 52 + 8 * 40 + 1220, "합성 파일은 채널 칸 40 (진짜 9000-46 은 52 → 1688)");
    assert!((1..=52).contains(&req[49]), "채널 개수 칸");
    assert!(has_log(&mut d, "IWL9.scan cfg res=sent"));
    assert!(has_log(&mut d, "IWL9.scan res=start umac pass=0"));
    assert!(has_log(&mut d, "IWL9.scan_done umac"));
    // 다시 스캔해도 설정은 다시 보내지 않는다
    assert!(d.scan_start());
    run_ms(&mut d, 30);
    assert_eq!(d.bus().cmd_ids().iter().filter(|&&i| i == k::C_SCAN_CFG).count(), 1);
}

#[test]
fn mcc_mask_limits_scan_and_connect() {
    let f = synth(true);
    let mut d = new_drv(&f);
    // 2.4 GHz 1~11 만, 5 GHz 는 36·40 만
    d.bus().mcc_valid = 0x7FF | 1 << 14 | 1 << 15;
    assert_eq!(d.start(), DevState::Ready);
    assert!(d.scan_start());
    run_ms(&mut d, 5);
    let sc = d.bus().cmds.iter().rev().find(|c| c.0 == k::C_SCAN_REQ_UMAC).unwrap().1.clone();
    assert_eq!(sc[49], 13);
    let chans: Vec<u8> = (0..13).map(|i| sc[52 + 8 * i + 4]).collect();
    assert_eq!(chans, std::vec![1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 36, 40]);
    let mut ap = Ap::EMPTY;
    ap.chan = 13;
    assert!(!d.assoc_start(&ap, b"x"));
}

#[test]
fn umac_scan_without_end_notice_is_aborted() {
    let f = synth(true);
    let mut d = ready(&f);
    d.bus().scan_swallow = true;
    assert!(d.scan_start());
    run_ms(&mut d, SCAN_PASS_MS + 100);
    assert!(has_log(&mut d, "IWL9.scan res=timeout pass=0"));
    assert!(d.bus().cmd_ids().contains(&k::C_SCAN_ABORT_UMAC));
}

#[test]
fn firmware_error_during_scan_dumps_and_fails() {
    let f = synth(true);
    let mut d = ready(&f);
    d.bus().fw_err_on_cmd = Some(k::C_SCAN_REQ_UMAC);
    assert!(d.scan_start());
    run_ms(&mut d, 5);
    assert_eq!(d.state(), DevState::Failed(FAIL_FWERR));
    assert!(has_log(&mut d, "IWL9.fwerr int="));
}

// ---------------------------------------------------------------- 접속
fn air(b: &mut FakeBus, ap: &mut FakeAp, seen: &mut usize, got_m4: &mut bool, uplink: &mut Vec<Vec<u8>>) {
    while *seen < b.tx_frames.len() {
        let f = b.tx_frames[*seen].2.clone();
        *seen += 1;
        let mut reply: Option<Vec<u8>> = None;
        let mut h = std::vec![0u8; 24];
        h[4..10].copy_from_slice(&MAC);
        h[10..16].copy_from_slice(&BSSID);
        h[16..22].copy_from_slice(&BSSID);
        match f[0] {
            0xB0 => {
                h[0] = 0xB0;
                h.extend_from_slice(&[0, 0, 2, 0, 0, 0]);
                reply = Some(h);
            }
            0x00 => {
                h[0] = 0x10;
                h.extend_from_slice(&[0x11, 0x04, 0, 0, 0x01, 0xC0]);
                b.inject_frame(&h, 6, 40);
                // 결합 뒤 비콘 하나 (MAC 문맥의 DTIM 시각)
                b.inject_frame(&beacon(b"HomeAP", 6), 6, 40);
                let mut x = std::vec![0u8; 24];
                x[0] = 0x08;
                x[1] = 0x02;
                x[4..10].copy_from_slice(&MAC);
                x[10..16].copy_from_slice(&BSSID);
                x[16..22].copy_from_slice(&BSSID);
                x.extend_from_slice(&[0xAA, 0xAA, 3, 0, 0, 0, 0x88, 0x8E]);
                x.extend_from_slice(&ap.m1());
                reply = Some(x);
            }
            0x08 => {
                let prot = f[1] & 0x40 != 0;
                if !prot && f[24..32] == [0xAA, 0xAA, 3, 0, 0, 0, 0x88, 0x8E] {
                    let body = &f[32..];
                    let mut x = std::vec![0u8; 24];
                    x[0] = 0x08;
                    x[1] = 0x02;
                    x[4..10].copy_from_slice(&MAC);
                    x[10..16].copy_from_slice(&BSSID);
                    x[16..22].copy_from_slice(&BSSID);
                    x.extend_from_slice(&[0xAA, 0xAA, 3, 0, 0, 0, 0x88, 0x8E]);
                    if ap.ptk.is_none() {
                        assert!(ap.on_m2(body), "메시지 2 검사");
                        x.extend_from_slice(&ap.m3());
                        reply = Some(x);
                    } else {
                        assert!(ap.on_m4(body), "메시지 4 검사");
                        *got_m4 = true;
                    }
                } else if prot {
                    let tk: [u8; 16] = ap.ptk.unwrap()[32..48].try_into().unwrap();
                    let a = Aes128::new(&tk);
                    let mut out = std::vec![0u8; f.len()];
                    let (n, _) = wpa::ccmp_decrypt(&a, &f[..24], &f[24..], &mut out).expect("CCMP 복호");
                    uplink.push(out[..n].to_vec());
                }
            }
            _ => {}
        }
        if let Some(fr) = reply {
            b.inject_frame(&fr, 6, 40);
        }
    }
}

/// 스캔 → 인증·결합 → 4-way → CCMP 위·아래 → deauth → 정리
#[test]
fn ac3165_link_connects_end_to_end() {
    let f = synth(true);
    let mut d = new_drv(&f);
    d.bus().scan_beacon = Some((beacon(b"HomeAP", 6), 6, 40));
    let mut l = WifiLink::new(d, 0xABCD);
    l.dev.begin();
    let (_, mut ap) = setup(b"correct horse", b"correct horse");
    ap.aa = BSSID;
    ap.spa = MAC;
    assert!(l.connect(b"HomeAP", b"correct horse"));
    let (mut seen, mut m4) = (0usize, false);
    let mut uplink = Vec::new();
    let mut t = 0u32;
    while t < 60_000 && l.state() != LinkState::Connected {
        t += 1;
        l.dev.bus().adv(1);
        l.step(t);
        air(l.dev.bus(), &mut ap, &mut seen, &mut m4, &mut uplink);
        assert!(!matches!(l.state(), LinkState::Failed(_) | LinkState::NotFound), "state {:?} log {:?}", l.state(), l.dev.bus().log);
    }
    assert_eq!(l.state(), LinkState::Connected, "t={t} {:?}", l.dev.bus().log.iter().rev().take(8).collect::<Vec<_>>());
    assert!(m4);
    // 리눅스 옛 mvm 순서: PHY → BINDING → MAC 전원 → MAC(BSSID) → STA → 큐 5 → STA(큐) → 시간 사건 → [인증·결합] → STA(aid) → MAC(결합) → MAC 전원 → 시간 몫 → 시간 사건 지움
    let b = l.dev.bus();
    let after: Vec<u16> = b.cmds.iter().map(|x| x.0).skip_while(|x| *x != k::C_PHY_CONTEXT).collect();
    assert_eq!(
        after,
        std::vec![
            k::C_PHY_CONTEXT,
            k::C_BINDING,
            k::C_MAC_PM_POWER,
            k::C_MAC_CONTEXT,
            k::C_ADD_STA,
            k::C_SCD_QUEUE_CFG,
            k::C_ADD_STA,
            k::C_TIME_EVENT,
            k::C_ADD_STA,
            k::C_MAC_CONTEXT,
            k::C_MAC_PM_POWER,
            k::C_TIME_QUOTA,
            k::C_TIME_EVENT
        ]
    );
    let sta: Vec<&Sent> = b.cmds.iter().filter(|x| x.0 == k::C_ADD_STA).collect();
    assert_eq!((sta[1].1[0], sta[1].1[17], le32(&sta[1].1, 40)), (0, 0, 0));
    assert_eq!((sta[2].1[0], sta[2].1[17], le32(&sta[2].1, 40)), (1, k::STA_MODIFY_QUEUES, 1 << 5));
    assert_eq!(le16(&sta[3].1, 36), 1, "aid");
    let q = b.cmds.iter().rev().find(|x| x.0 == k::C_SCD_QUEUE_CFG).unwrap();
    assert_eq!(&q.1[..8], &[0, 0, 8, 5, 1, 0, 3, 64]);
    let macs: Vec<&Sent> = b.cmds.iter().filter(|x| x.0 == k::C_MAC_CONTEXT).collect();
    let m = &macs.last().unwrap().1;
    assert_eq!((le32(&m.clone(), 100), le32(m, 116), le32(m, 124), le32(m, 136)), (1, 100, 300, 1));
    // DTIM: 비콘 TSF + 셈(1) × 주기 → 시각
    assert_eq!(u64::from(le32(m, 108)) | u64::from(le32(m, 112)) << 32, 0x1234_5678 + 100 * 1024);
    let te: Vec<&Sent> = b.cmds.iter().filter(|x| x.0 == k::C_TIME_EVENT).collect();
    assert_eq!((le32(&te[1].1, 4), le32(&te[1].1, 8)), (k::ACT_REMOVE, 7));
    // 관리 프레임: 큐 5, CCK 1M, TID 8, 재시도 3, 바이트 수 칸
    let (q0, hdr, fr, bce) = b.tx_frames[0].clone();
    assert_eq!((q0, fr[0]), (5, 0xB0));
    assert_eq!((le16(&hdr, 4) as usize, le32(&hdr, 8), le32(&hdr, 16), hdr[20], hdr[54], hdr[55]), (fr.len(), 0x2008, k::RATE_CCK1, 0, 3, 8));
    assert_eq!(bce, k::bc_entry(fr.len(), 0));
    assert_eq!(le32(&hdr, 48), DMA_BASE + D_TX_BUF as u32 + 12, "scratch");
    // 위로 (CCMP, OFDM 6M)
    let mut eth = std::vec![0u8; 14];
    eth[..6].copy_from_slice(&[0xFF; 6]);
    eth[6..12].copy_from_slice(&MAC);
    eth[12..14].copy_from_slice(&[0x08, 0x06]);
    eth.extend_from_slice(&[7u8; 28]);
    assert!(l.tx(&eth));
    air(l.dev.bus(), &mut ap, &mut seen, &mut m4, &mut uplink);
    assert_eq!(uplink.len(), 1);
    assert_eq!(&uplink[0][..8], &[0xAA, 0xAA, 3, 0, 0, 0, 8, 6]);
    assert_eq!(&uplink[0][8..], &[7u8; 28][..]);
    let (_, hl, _, _) = l.dev.bus().tx_frames.last().unwrap().clone();
    assert_eq!((le32(&hl, 16), hl[53], hl[54]), (k::RATE_OFDM6, 60, 15));
    // 아래로 (CCMP)
    let tk: [u8; 16] = ap.ptk.unwrap()[32..48].try_into().unwrap();
    let a = Aes128::new(&tk);
    let mut h = std::vec![0u8; 24];
    h[0] = 0x08;
    h[1] = 0x42;
    h[4..10].copy_from_slice(&MAC);
    h[10..16].copy_from_slice(&BSSID);
    h[16..22].copy_from_slice(&[0x66; 6]);
    let mut pt = std::vec![0xAA, 0xAA, 3, 0, 0, 0, 8, 0];
    pt.extend_from_slice(&[0x45, 0, 0, 20, 1, 2, 3, 4]);
    let mut enc = std::vec![0u8; pt.len() + 16];
    let n = wpa::ccmp_encrypt(&a, &h, &[1, 0, 0, 0, 0, 0], 0, &pt, &mut enc);
    h.extend_from_slice(&enc[..n]);
    l.dev.bus().inject_frame(&h, 6, 40);
    run_ms(&mut l.dev, 2);
    let mut buf = [0u8; 1600];
    let n = l.rx(&mut buf);
    assert_eq!(n, 14 + 8);
    assert_eq!(&buf[6..12], &[0x66; 6]);
    // PN 되풀이 방어: 복호가 성공한 같은 프레임(PN 1)이 다시 와도 위로 올리지 않는다. 정상으로 늘어난 PN 은 통과하고,
    // 옛 번호·같은 번호는 버리며, MIC 가 틀린 가짜(PN 아주 큼)는 기억값을 못 올린다.
    {
        let mk = |pn: u64, forge: bool| -> Vec<u8> {
            let mut g = h[..24].to_vec();
            let mut e = std::vec![0u8; pt.len() + 16];
            let p = pn.to_le_bytes();
            let n = wpa::ccmp_encrypt(&a, &g, &[p[0], p[1], p[2], p[3], p[4], p[5]], 0, &pt, &mut e);
            if forge {
                e[n - 1] ^= 1;
            }
            g.extend_from_slice(&e[..n]);
            g
        };
        for (pn, forge, want) in [(1u64, false, false), (2, false, true), (2, false, false), (1, false, false), (9, false, true), (1_000_000, true, false), (10, false, true), (10, false, false)] {
            let g = mk(pn, forge);
            l.dev.bus().inject_frame(&g, 6, 40);
            run_ms(&mut l.dev, 2);
            assert_eq!(l.rx(&mut buf), if want { 14 + 8 } else { 0 }, "PN {pn} forge {forge}");
        }
    }
    assert!(l.dev.tx_done > 0);
    // 끊김
    let mut dh = std::vec![0u8; 24];
    dh[0] = 0xC0;
    dh[4..10].copy_from_slice(&MAC);
    dh[10..16].copy_from_slice(&BSSID);
    dh[16..22].copy_from_slice(&BSSID);
    dh.extend_from_slice(&[7, 0]);
    l.dev.bus().inject_frame(&dh, 6, 40);
    t += 1;
    l.dev.bus().adv(1);
    l.step(t);
    assert_eq!(l.state(), LinkState::Failed(crate::dev::FAIL_LINK));
    // 정리: MAC(결합 끔) → 시간 몫 끔 → 비우기 → 큐 끔 → STA 지움 → BINDING → PHY → MAC(BSSID 비움)
    l.dev.disassoc();
    let before = l.dev.bus().cmds.len();
    run_ms(&mut l.dev, 30);
    let tear: Vec<u16> = l.dev.bus().cmds[before..].iter().map(|x| x.0).collect();
    assert_eq!(tear, std::vec![k::C_MAC_CONTEXT, k::C_TIME_QUOTA, k::C_TXPATH_FLUSH, k::C_SCD_QUEUE_CFG, k::C_REMOVE_STA, k::C_BINDING, k::C_PHY_CONTEXT, k::C_MAC_CONTEXT]);
    let last = l.dev.bus().cmds.last().unwrap().1.clone();
    assert_eq!(&last[24..30], &[0; 6]);
    assert_eq!(l.dev.assoc_state(), AssocState::Idle);
    // 다시 접속할 수 있다
    assert!(l.dev.scan_start());
}

#[path = "iwl9_audit.rs"]
mod audit;

#[path = "iwl9_rx_int.rs"]
mod rx_int;
