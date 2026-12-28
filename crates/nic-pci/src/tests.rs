// made in Kim.T.W. 수정일 : 2026-12-19
//! 호스트 시험: 가짜 Realtek 칩(레지스터·서술자 링·MDIO·OCP 흉내)으로 초기화·송수신·링 한 바퀴·오류 복구 경로를 확인한다.
//! 실제 칩과의 일치(레지스터 값이 맞는지)는 실기에서만 확인된다 — 여기서는 우리 논리(링 인덱스·소유 비트·복구 규칙·판별 표)를 시험한다.

use crate::chips::*;
use crate::desc::{self, RxVerdict};
use crate::rtl::{Failed, InitError, Rtl};
use crate::{Hw, Mem};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

const BASE: u64 = 0x2000_0000;

struct Sim {
    regs: Vec<u8>,
    mem: Vec<u8>,
    clock: u64,
    sent: Vec<Vec<u8>>,
    rx_base: u64,
    tx_base: u64,
    rx_hw: usize,
    tx_hw: usize,
    mdio: [u16; 32],
    mdio_writes: Vec<(u8, u16)>,
    phyar_read: Option<u8>,
    ocp_mac: HashMap<u16, u16>,
    ocp_phy: HashMap<u16, u16>,
    csi: HashMap<u32, u32>,
    mac_addr: u16,
    phy_addr: u16,
    csi_read: bool,
    reset_hang: bool,
    tx_stall: bool,
    gone: bool,
    resets: u32,
    doorbells: u32,
    is8125: bool,
}

type Shared = Rc<RefCell<Sim>>;

struct SimHw(Shared);
struct SimMem(Shared);

fn new_sim(txcfg: u32, is8125: bool, mac: [u8; 6]) -> Shared {
    let mut s = Sim {
        regs: vec![0; 0x8000],
        mem: vec![0; desc::MEM_BYTES],
        clock: 1_000,
        sent: Vec::new(),
        rx_base: 0,
        tx_base: 0,
        rx_hw: 0,
        tx_hw: 0,
        mdio: [0; 32],
        mdio_writes: Vec::new(),
        phyar_read: None,
        ocp_mac: HashMap::new(),
        ocp_phy: HashMap::new(),
        csi: HashMap::new(),
        mac_addr: 0,
        phy_addr: 0,
        csi_read: false,
        reset_hang: false,
        tx_stall: false,
        gone: false,
        resets: 0,
        doorbells: 0,
        is8125,
    };
    s.regs[0x40..0x44].copy_from_slice(&txcfg.to_le_bytes());
    s.regs[0..6].copy_from_slice(&mac);
    s.regs[0x6C] = 0x13; // 1000M 전이중 링크
    s.regs[0xD3] = 0x30; // MCU FIFO 비었음(8125)
    s.regs[0xE2] = 0x03;
    s.regs[0xE3] = 0x01;
    s.ocp_phy.insert(0xA420, 3);
    Rc::new(RefCell::new(s))
}

impl Sim {
    fn rd(&self, off: usize, n: usize) -> u32 {
        if self.gone {
            return u32::MAX >> (32 - 8 * n as u32);
        }
        let mut v = 0u32;
        for i in 0..n {
            v |= u32::from(self.regs[off + i]) << (8 * i);
        }
        v
    }

    fn st(&mut self, off: usize, n: usize, v: u32) {
        for i in 0..n {
            self.regs[off + i] = (v >> (8 * i)) as u8;
        }
    }

    fn mem_off(&self, a: u64) -> usize {
        (a - BASE) as usize
    }

    fn m32(&self, o: usize) -> u32 {
        u32::from_le_bytes(self.mem[o..o + 4].try_into().unwrap())
    }

    fn set_m32(&mut self, o: usize, v: u32) {
        self.mem[o..o + 4].copy_from_slice(&v.to_le_bytes());
    }

    fn do_reset(&mut self) {
        self.resets += 1;
        self.rx_hw = 0;
        self.tx_hw = 0;
    }

    fn process_tx(&mut self) {
        self.doorbells += 1;
        loop {
            if self.tx_stall {
                break;
            }
            let o = self.mem_off(self.tx_base) + self.tx_hw * 16;
            let o1 = self.m32(o);
            if o1 & desc::OWN == 0 {
                break;
            }
            let addr = u64::from(self.m32(o + 8)) | (u64::from(self.m32(o + 12)) << 32);
            let len = (o1 & 0x3FFF) as usize;
            let a = self.mem_off(addr);
            let frame = self.mem[a..a + len].to_vec();
            self.sent.push(frame);
            self.set_m32(o, o1 & !desc::OWN);
            self.tx_hw = (self.tx_hw + 1) % desc::TX_N;
        }
    }

    /// 칩이 프레임을 받은 것처럼 서술자에 넣는다(FCS 4바이트 포함). 가진 서술자가 없으면 `false`.
    fn inject(&mut self, frame: &[u8], flags: u32) -> bool {
        let o = self.mem_off(self.rx_base) + self.rx_hw * 16;
        let o1 = self.m32(o);
        if o1 & desc::OWN == 0 {
            return false;
        }
        let addr = u64::from(self.m32(o + 8)) | (u64::from(self.m32(o + 12)) << 32);
        let a = self.mem_off(addr);
        self.mem[a..a + frame.len()].copy_from_slice(frame);
        for k in 0..4 {
            self.mem[a + frame.len() + k] = 0xEE; // FCS
        }
        let total = (frame.len() + 4) as u32;
        let new = (o1 & desc::EOR) | desc::FS | desc::LS | total | flags;
        self.set_m32(o, new);
        self.rx_hw = (self.rx_hw + 1) % desc::RX_N;
        true
    }

    fn wr(&mut self, off: usize, n: usize, v: u32) {
        // 쓰면-지우기 인터럽트 상태
        if (!self.is8125 && off == 0x3E && n == 2) || (self.is8125 && off == 0x3C && n == 4) {
            let old = self.rd(off, n);
            self.st(off, n, old & !v);
            return;
        }
        self.st(off, n, v);
        match (off, n) {
            (0x37, 1) if v & 0x10 != 0 => {
                if !self.reset_hang {
                    self.regs[0x37] &= !0x10;
                    self.do_reset();
                }
            }
            (0x38, 1) if !self.is8125 && v & 0x40 != 0 => self.process_tx(),
            (0x90, 2) if self.is8125 => self.process_tx(),
            (0x20 | 0x24, 4) => {
                let (lo, hi) = (self.rd(0x20, 4), self.rd(0x24, 4));
                self.tx_base = u64::from(lo) | (u64::from(hi) << 32);
                self.tx_hw = 0;
            }
            (0xE4 | 0xE8, 4) => {
                let (lo, hi) = (self.rd(0xE4, 4), self.rd(0xE8, 4));
                self.rx_base = u64::from(lo) | (u64::from(hi) << 32);
                self.rx_hw = 0;
            }
            (0x60, 4) => {
                let reg = ((v >> 16) & 0x1F) as u8;
                if v & 0x8000_0000 != 0 {
                    self.mdio[usize::from(reg)] = v as u16;
                    self.mdio_writes.push((reg, v as u16));
                    self.phyar_read = None;
                    self.st(0x60, 4, v & 0x7FFF_FFFF);
                } else {
                    self.phyar_read = Some(reg);
                }
            }
            (0xB0, 4) => {
                let a = (((v >> 16) & 0x7FFF) << 1) as u16;
                if v & 0x8000_0000 != 0 {
                    self.ocp_mac.insert(a, v as u16);
                } else {
                    self.mac_addr = a;
                }
            }
            (0xB8, 4) => {
                let a = (((v >> 16) & 0x7FFF) << 1) as u16;
                if v & 0x8000_0000 != 0 {
                    self.ocp_phy.insert(a, v as u16);
                } else {
                    self.phy_addr = a;
                }
            }
            (0x68, 4) => {
                let reg = v & 0xFFF;
                if v & 0x8000_0000 != 0 {
                    let d = self.rd(0x64, 4);
                    self.csi.insert(reg, d);
                    self.csi_read = false;
                } else {
                    let d = self.csi.get(&reg).copied().unwrap_or(0);
                    self.st(0x64, 4, d);
                    self.csi_read = true;
                }
            }
            _ => {}
        }
    }
}

impl Hw for SimHw {
    fn r8(&self, off: usize) -> u8 {
        self.0.borrow().rd(off, 1) as u8
    }
    fn r16(&self, off: usize) -> u16 {
        self.0.borrow().rd(off, 2) as u16
    }
    fn r32(&self, off: usize) -> u32 {
        let s = self.0.borrow();
        if s.gone {
            return u32::MAX;
        }
        match off {
            0x60 => match s.phyar_read {
                Some(r) => 0x8000_0000 | u32::from(s.mdio[usize::from(r)]),
                None => s.rd(0x60, 4),
            },
            0xB0 => u32::from(s.ocp_mac.get(&s.mac_addr).copied().unwrap_or(0)),
            0xB8 => 0x8000_0000 | u32::from(s.ocp_phy.get(&s.phy_addr).copied().unwrap_or(0)),
            0x68 => {
                if s.csi_read {
                    0x8000_0000
                } else {
                    0
                }
            }
            _ => s.rd(off, 4),
        }
    }
    fn w8(&self, off: usize, v: u8) {
        self.0.borrow_mut().wr(off, 1, u32::from(v));
    }
    fn w16(&self, off: usize, v: u16) {
        self.0.borrow_mut().wr(off, 2, u32::from(v));
    }
    fn w32(&self, off: usize, v: u32) {
        self.0.borrow_mut().wr(off, 4, v);
    }
    fn delay_us(&self, us: u32) {
        self.0.borrow_mut().clock += u64::from(us);
    }
    fn now_us(&self) -> u64 {
        let mut s = self.0.borrow_mut();
        s.clock += 1;
        s.clock
    }
}

impl Mem for SimMem {
    fn dev_base(&self) -> u64 {
        BASE
    }
    fn size(&self) -> usize {
        self.0.borrow().mem.len()
    }
    fn r32(&self, off: usize) -> u32 {
        self.0.borrow().m32(off)
    }
    fn w32(&self, off: usize, v: u32) {
        self.0.borrow_mut().set_m32(off, v);
    }
    fn read(&self, off: usize, out: &mut [u8]) {
        out.copy_from_slice(&self.0.borrow().mem[off..off + out.len()]);
    }
    fn write(&self, off: usize, data: &[u8]) {
        self.0.borrow_mut().mem[off..off + data.len()].copy_from_slice(data);
    }
}

const MAC: [u8; 6] = [0x00, 0xE0, 0x4C, 0x68, 0x01, 0x02];
const TX_8168H: u32 = 0x5400_0000 | 0x0000_0700 | 0x0300_0000;
const TX_8125B: u32 = 0x6410_0000 | 0x0300_0700;

fn make(txcfg: u32, fam: Family) -> (Shared, Rtl<SimHw, SimMem>) {
    let s = new_sim(txcfg, fam == Family::Rtl8125, MAC);
    let r = Rtl::init(SimHw(s.clone()), SimMem(s.clone()), fam).ok().expect("init");
    (s, r)
}

fn frame(n: usize, tag: u8) -> Vec<u8> {
    (0..n).map(|i| (i as u8).wrapping_add(tag)).collect()
}

// ---------------------------------------------------------------- 표·순수 계산
#[test]
fn device_table() {
    assert_eq!(lookup(0x10EC, 0x8168).map(|d| d.family), Some(Family::Rtl8168));
    assert_eq!(lookup(0x10EC, 0x8125).map(|d| d.family), Some(Family::Rtl8125));
    assert_eq!(lookup(0x10EC, 0x8136).map(|d| d.family), Some(Family::Rtl8168));
    assert_eq!(lookup(0x10EC, 0x8126).map(|d| d.family), Some(Family::Unsupported));
    assert!(lookup(0x8086, 0x8168).is_none());
    assert!(lookup(0x10EC, 0x1234).is_none());
}

#[test]
fn xid_tables() {
    // 시험 PC #2 가 보일 법한 판(8168H)·옛 8168C·새 판 깃발
    let h = chip_8168(0x5400_0700 | 0x0300_0000).unwrap();
    assert_eq!(h.name, "RTL8168H/8111H");
    assert!(h.flags.has(Flags::RXDVGATE) && h.flags.has(Flags::EARLYOFFV2) && h.flags.has(Flags::CMDSTOP));
    let c = chip_8168(0x3C00_0000).unwrap();
    assert!(c.flags.has(Flags::MACSTAT) && !c.flags.has(Flags::RXDVGATE));
    let b1 = chip_8168(0x3000_0000).unwrap();
    assert_eq!(b1.flags, Flags::NONE);
    assert!(chip_8168(0x7C00_0000).is_none());
    // 스핀 비트(22)가 선 판은 따로, 표에 없는 스핀 조합은 BSD 마스크로 기본 판에 붙는다
    assert_eq!(chip_8168(0x3840_0000 | 0x0300_0700).unwrap().name, "RTL8168B rev3");
    assert_eq!(chip_8168(0x3800_0000).unwrap().name, "RTL8168B rev2");
    assert_eq!(chip_8168(0x5440_0000).unwrap().name, "RTL8168H/8111H");
    // 표 안 XID 는 모두 마스크 안에 있고 겹치지 않는다
    for (i, a) in CHIPS_8168.iter().enumerate() {
        assert_eq!(a.xid & !XID_MASK_8168_SPIN, 0, "{}", a.name);
        for b in &CHIPS_8168[i + 1..] {
            assert_ne!(a.xid, b.xid);
        }
    }
    // 8125: A·B·D 는 알고 8126(0x649·0x64A)·8127(0x6C9)은 일부러 모른다
    assert_eq!(chip_8125(0x6090_0000 | 0x0300_0700).unwrap().gen_, Gen8125::A);
    assert_eq!(chip_8125(0x6410_0000).unwrap().gen_, Gen8125::B);
    assert_eq!(chip_8125(0x6880_0000).unwrap().gen_, Gen8125::D);
    assert!(chip_8125(0x6490_0000).is_none() && chip_8125(0x64A0_0000).is_none() && chip_8125(0x6C90_0000).is_none());
}

#[test]
fn link_decode() {
    assert_eq!(decode_phystatus(0x13), LinkInfo { up: true, full_duplex: true, mbps: 1000 });
    assert_eq!(decode_phystatus(0x0A), LinkInfo { up: true, full_duplex: false, mbps: 100 });
    assert_eq!(decode_phystatus(0x06), LinkInfo { up: true, full_duplex: false, mbps: 10 });
    assert_eq!(decode_phystatus(0x0403), LinkInfo { up: true, full_duplex: true, mbps: 2500 });
    assert_eq!(decode_phystatus(0x1D), LinkInfo { up: false, full_duplex: true, mbps: 0 });
    assert_eq!(decode_phystatus(0), LinkInfo::default());
}

#[test]
fn mac_rules() {
    assert!(mac_valid(&MAC));
    assert!(!mac_valid(&[0; 6]));
    assert!(!mac_valid(&[0xFF; 6]));
    assert!(!mac_valid(&[0x01, 0, 0x5E, 0, 0, 1])); // 멀티캐스트
}

#[test]
fn descriptor_helpers() {
    assert_eq!(desc::tx_opts1(60, false), desc::OWN | desc::FS | desc::LS | 60);
    assert_eq!(desc::tx_opts1(100, true), desc::OWN | desc::FS | desc::LS | desc::EOR | 100);
    assert_eq!(desc::rx_opts1(false), desc::OWN | 2048);
    assert_eq!(desc::rx_opts1(true), desc::OWN | desc::EOR | 2048);
    assert_eq!(desc::tx_len(0), None);
    assert_eq!(desc::tx_len(14), Some(60));
    assert_eq!(desc::tx_len(60), Some(60));
    assert_eq!(desc::tx_len(1514), Some(1514));
    assert_eq!(desc::tx_len(desc::MAX_TX + 1), None);
    assert_eq!(desc::next(desc::RX_N - 1, desc::RX_N), 0);
    assert_eq!(desc::next(3, desc::RX_N), 4);
    // 배치: 서술자는 256 정렬·버퍼 겹침 없음
    assert_eq!(desc::tx_desc(1) - desc::tx_desc(0), 16);
    assert_eq!(desc::rx_buf(1) - desc::rx_buf(0), desc::BUF);
    assert!(desc::tx_buf(desc::TX_N - 1) + desc::BUF <= desc::MEM_BYTES);
    assert_eq!(desc::MEM_PAGES * 4096, desc::MEM_BYTES);
}

#[test]
fn rx_classify() {
    let (m, e) = (desc::RX_LEN_MASK_8168, desc::RX_ERR_8168);
    assert_eq!(desc::classify_rx(desc::OWN | 100, m, e), RxVerdict::Pending);
    assert_eq!(desc::classify_rx(desc::FS | desc::LS | 64, m, e), RxVerdict::Frame(60));
    assert_eq!(desc::classify_rx(desc::FS | desc::LS | 64 | e, m, e), RxVerdict::Bad);
    assert_eq!(desc::classify_rx(desc::FS | 64, m, e), RxVerdict::Bad, "조각남");
    assert_eq!(desc::classify_rx(desc::LS | 64, m, e), RxVerdict::Bad);
    assert_eq!(desc::classify_rx(desc::FS | desc::LS | 10, m, e), RxVerdict::Bad, "너무 짧음");
    assert_eq!(desc::classify_rx(desc::FS | desc::LS | 3000, m, e), RxVerdict::Bad, "버퍼보다 큼");
    // 8125 는 오류 비트가 다르다(20)
    assert_eq!(desc::classify_rx(desc::FS | desc::LS | 64 | desc::RX_ERR_8125, desc::RX_LEN_MASK_8125, desc::RX_ERR_8125), RxVerdict::Bad);
    assert_eq!(desc::classify_rx(desc::FS | desc::LS | 64 | desc::RX_ERR_8168, desc::RX_LEN_MASK_8125, desc::RX_ERR_8125), RxVerdict::Frame(60));
}

// ---------------------------------------------------------------- 8168 초기화
#[test]
fn init_8168h() {
    let (s, r) = make(TX_8168H, Family::Rtl8168);
    assert_eq!(r.name(), "RTL8168H/8111H");
    assert_eq!(r.mac(), MAC);
    let sim = s.borrow();
    assert_eq!(sim.resets, 1);
    // 링 주소가 칩에 들어갔다
    assert_eq!(sim.tx_base, BASE + desc::TX_RING_OFF as u64);
    assert_eq!(sim.rx_base, BASE + desc::RX_RING_OFF as u64);
    assert_eq!(sim.rd(0x37, 1), 0x0C, "송수신 켬");
    assert_eq!(sim.rd(0x44, 4), 0xE700 | 0x0E | 0x0800, "RxConfig: 새 판은 early-off v2");
    assert_eq!(sim.rd(0x40, 4), 0x0300_0700);
    assert_eq!(sim.rd(0xDA, 2), u32::from(desc::RX_MAX));
    assert_eq!(sim.rd(0xE0, 2), 0x0001 | 0x0008 | 0x0080, "C+: MACSTAT 판");
    assert_eq!(sim.rd(0x50, 1), 0, "설정 잠금 되돌림");
    assert_eq!(sim.rd(0x3C, 2), 0, "인터럽트 마스크 0(폴링)");
    assert_eq!(sim.rd(0xF0, 4) & (1 << 19), 0, "RxDV 문 열림");
    // 모든 수신 서술자가 칩 것, 마지막에 EOR
    for i in 0..desc::RX_N {
        let o1 = sim.m32(desc::rx_desc(i));
        assert!(o1 & desc::OWN != 0);
        assert_eq!(o1 & desc::EOR != 0, i == desc::RX_N - 1);
        let a = u64::from(sim.m32(desc::rx_desc(i) + 8));
        assert_eq!(a, BASE + desc::rx_buf(i) as u64);
    }
    assert_eq!(sim.m32(desc::tx_desc(desc::TX_N - 1)), desc::EOR);
    assert_eq!(sim.m32(desc::tx_desc(0)), 0);
    drop(sim);
    assert!(r.link_info().up);
}

#[test]
fn init_old_8168_has_no_new_flags() {
    let (s, r) = make(0x3C00_0000 | 0x0300_0700, Family::Rtl8168); // 8168C
    assert_eq!(r.name(), "RTL8168C/8111C");
    let sim = s.borrow();
    assert_eq!(sim.rd(0x44, 4), 0xE700 | 0x0E);
    assert_eq!(sim.rd(0xE0, 2), 0x0001 | 0x0008 | 0x0080);
}

#[test]
fn init_unknown_rev_uses_generic() {
    let (s, r) = make(0x2000_0000, Family::Rtl8168); // 표에 없는 옛 번호
    assert!(r.name().contains("unknown"));
    assert_eq!(s.borrow().rd(0x44, 4), 0xE700 | 0x0E);
    let (s2, r2) = make(0x6C00_0000, Family::Rtl8168); // 표에 없는 새 번호(≥0x4C): 새 계열 깃발
    assert!(r2.name().contains("unknown"));
    assert_eq!(s2.borrow().rd(0x44, 4), 0xE700 | 0x0E | 0x0800);
}

#[test]
fn init_failures_return_resources() {
    // 리셋이 끝나지 않는다
    let s = new_sim(TX_8168H, false, MAC);
    s.borrow_mut().reset_hang = true;
    let e: Failed<SimHw, SimMem> = Rtl::init(SimHw(s.clone()), SimMem(s.clone()), Family::Rtl8168).err().unwrap();
    assert_eq!(e.err, InitError::ResetTimeout);
    // 칩이 응답하지 않는다
    let s = new_sim(TX_8168H, false, MAC);
    s.borrow_mut().gone = true;
    assert_eq!(Rtl::init(SimHw(s.clone()), SimMem(s.clone()), Family::Rtl8168).err().unwrap().err, InitError::NoResponse);
    // 잘못된 MAC
    let s = new_sim(TX_8168H, false, [0; 6]);
    assert_eq!(Rtl::init(SimHw(s.clone()), SimMem(s.clone()), Family::Rtl8168).err().unwrap().err, InitError::BadMac);
    // 구동하지 않는 계열
    let s = new_sim(TX_8168H, false, MAC);
    assert_eq!(Rtl::init(SimHw(s.clone()), SimMem(s.clone()), Family::Unsupported).err().unwrap().err, InitError::Unsupported);
    // 8125 계열 번호가 아닌 칩을 8125 로 구동하려 함
    let s = new_sim(TX_8168H, true, MAC);
    assert_eq!(Rtl::init(SimHw(s.clone()), SimMem(s.clone()), Family::Rtl8125).err().unwrap().err, InitError::UnknownChip8125(TX_8168H));
    // 메모리가 모자람
    let s = new_sim(TX_8168H, false, MAC);
    s.borrow_mut().mem.truncate(4096);
    assert_eq!(Rtl::init(SimHw(s.clone()), SimMem(s.clone()), Family::Rtl8168).err().unwrap().err, InitError::MemTooSmall);
}

// ---------------------------------------------------------------- 송신
#[test]
fn tx_basic_and_padding() {
    let (s, mut r) = make(TX_8168H, Family::Rtl8168);
    let f = frame(42, 1); // ARP 요청 크기 — 60 으로 채워 보낸다
    assert!(r.tx(&f));
    {
        let sim = s.borrow();
        assert_eq!(sim.doorbells, 1);
        assert_eq!(sim.sent.len(), 1);
        assert_eq!(sim.sent[0].len(), 60);
        assert_eq!(&sim.sent[0][..42], &f[..]);
        assert!(sim.sent[0][42..].iter().all(|&b| b == 0));
    }
    let big = frame(1514, 9);
    assert!(r.tx(&big));
    assert_eq!(s.borrow().sent[1], big);
    assert!(!r.tx(&frame(1601, 0)), "너무 큼");
    assert!(!r.tx(&[]), "빈 프레임");
    assert_eq!(r.stats().tx_ok, 1, "두 번째는 다음 송신에서 거둔다");
    assert!(r.tx(&frame(60, 3)));
    assert_eq!(r.stats().tx_ok, 2);
}

#[test]
fn tx_ring_wraps_many_times() {
    let (s, mut r) = make(TX_8168H, Family::Rtl8168);
    for i in 0..(desc::TX_N * 5 + 7) {
        let f = frame(60 + (i % 100), i as u8);
        assert!(r.tx(&f), "{i}");
        assert_eq!(s.borrow().sent.last().unwrap(), &f);
    }
    assert_eq!(s.borrow().sent.len(), desc::TX_N * 5 + 7);
    assert_eq!(r.stats().tx_full, 0);
}

#[test]
fn tx_full_when_chip_stalls_and_recovers_by_watchdog() {
    let (s, mut r) = make(TX_8168H, Family::Rtl8168);
    s.borrow_mut().tx_stall = true;
    let mut sent = 0;
    while r.tx(&frame(80, 5)) {
        sent += 1;
        assert!(sent < 100);
    }
    assert_eq!(sent, desc::TX_N - 1, "링 한 칸은 비워 둔다");
    assert_eq!(r.stats().tx_full, 1);
    // 아직 1 초 전: 복구 없음
    s.borrow_mut().clock += 500_000;
    let mut b = [0u8; 2048];
    r.rx(&mut b);
    assert_eq!(r.stats().resets, 0);
    // 1 초를 넘기면 칩을 다시 켠다: 링이 비고 다시 보낼 수 있다
    s.borrow_mut().clock += 600_000;
    s.borrow_mut().tx_stall = false;
    r.rx(&mut b);
    assert_eq!(r.stats().resets, 1);
    assert_eq!(r.stats().last_reset_why, crate::rtl::Why::TxStall as u32);
    assert!(!r.is_dead());
    assert!(r.tx(&frame(100, 6)));
    assert_eq!(s.borrow().sent.last().unwrap().len(), 100);
}

// ---------------------------------------------------------------- 수신
#[test]
fn rx_basic_wrap_and_errors() {
    let (s, mut r) = make(TX_8168H, Family::Rtl8168);
    let mut b = [0u8; 2048];
    assert_eq!(r.rx(&mut b), 0, "받은 것 없음");
    // 링 두 바퀴 + 오류 프레임이 섞여도 순서대로
    for i in 0..(desc::RX_N * 2 + 5) {
        let f = frame(64 + (i % 200), i as u8);
        assert!(s.borrow_mut().inject(&f, 0), "{i}");
        let n = r.rx(&mut b);
        assert_eq!(n, f.len(), "{i}");
        assert_eq!(&b[..n], &f[..]);
        if i % 7 == 3 {
            assert!(s.borrow_mut().inject(&frame(70, 0), desc::RX_ERR_8168), "오류 프레임");
            assert_eq!(r.rx(&mut b), 0, "오류 프레임은 버려지고 다음이 없음");
        }
    }
    let st = r.stats();
    assert_eq!(st.rx_ok as usize, desc::RX_N * 2 + 5);
    assert!(st.rx_bad > 0);
    // 쌓였다가 한꺼번에: 서술자를 다 쓰고 비우기
    let mut want = Vec::new();
    for i in 0..desc::RX_N {
        let f = frame(100, i as u8);
        assert!(s.borrow_mut().inject(&f, 0));
        want.push(f);
    }
    assert!(!s.borrow_mut().inject(&frame(100, 0), 0), "링이 가득 차면 칩은 못 받는다");
    for f in &want {
        let n = r.rx(&mut b);
        assert_eq!(&b[..n], &f[..]);
    }
    assert_eq!(r.rx(&mut b), 0);
}

#[test]
fn rx_truncated_buffer_drops_frame() {
    let (s, mut r) = make(TX_8168H, Family::Rtl8168);
    assert!(s.borrow_mut().inject(&frame(200, 1), 0));
    let mut small = [0u8; 100];
    assert_eq!(r.rx(&mut small), 0, "받는 칸보다 큰 프레임은 버림");
    assert_eq!(r.stats().rx_bad, 1);
    assert!(s.borrow_mut().inject(&frame(90, 2), 0));
    assert_eq!(r.rx(&mut small), 90);
}

#[test]
fn rx_overrun_rekicks_receiver() {
    let (s, mut r) = make(TX_8168H, Family::Rtl8168);
    s.borrow_mut().regs[0x37] = 0; // 수신이 멎은 상태
    s.borrow_mut().regs[0x3E] = 0x10; // RxOverflow
    s.borrow_mut().clock += 1000;
    let mut b = [0u8; 2048];
    r.rx(&mut b);
    assert_eq!(s.borrow().rd(0x37, 1), 0x0C, "수신을 다시 켬");
    assert_eq!(s.borrow().rd(0x3E, 2), 0, "상태를 지움");
    assert_eq!(r.stats().resets, 0, "넘침은 재초기화까지 안 감");
}

// ---------------------------------------------------------------- 복구
#[test]
fn recover_on_system_error_and_rate_limit() {
    let (s, mut r) = make(TX_8168H, Family::Rtl8168);
    let mut b = [0u8; 2048];
    assert!(r.tx(&frame(80, 1)));
    s.borrow_mut().regs[0x3E] = 0x00;
    s.borrow_mut().regs[0x3F] = 0x80; // SysErr
    s.borrow_mut().clock += 5_000_000;
    r.rx(&mut b);
    assert_eq!(r.stats().resets, 1);
    assert_eq!(s.borrow().resets, 2, "칩 리셋 두 번(처음 + 복구)");
    // 복구 직후 또 오류: 1 초 안이면 무시
    s.borrow_mut().regs[0x3F] = 0x80;
    s.borrow_mut().clock += 400_000;
    r.rx(&mut b);
    assert_eq!(r.stats().resets, 1);
    s.borrow_mut().regs[0x3F] = 0x80;
    s.borrow_mut().clock += 2_000_000;
    r.rx(&mut b);
    assert_eq!(r.stats().resets, 2);
    // 복구 뒤에도 송수신이 된다
    assert!(r.tx(&frame(100, 2)));
    assert!(s.borrow_mut().inject(&frame(70, 3), 0));
    assert_eq!(r.rx(&mut b), 70);
}

#[test]
fn recover_failure_marks_dead() {
    let (s, mut r) = make(TX_8168H, Family::Rtl8168);
    let mut b = [0u8; 2048];
    s.borrow_mut().reset_hang = true;
    s.borrow_mut().regs[0x3F] = 0x80;
    s.borrow_mut().clock += 5_000_000;
    r.rx(&mut b);
    assert!(r.is_dead());
    assert!(!r.link());
    assert!(!r.tx(&frame(60, 0)));
    assert_eq!(r.rx(&mut b), 0);
}

#[test]
fn chip_gone_detected() {
    let (s, mut r) = make(TX_8168H, Family::Rtl8168);
    let mut b = [0u8; 2048];
    s.borrow_mut().gone = true;
    s.borrow_mut().clock += 5_000_000;
    r.rx(&mut b);
    assert_eq!(r.stats().last_reset_why, crate::rtl::Why::Gone as u32);
    assert!(r.is_dead(), "리셋도 안 되니 죽은 것");
}

// ---------------------------------------------------------------- 링크
#[test]
fn link_polling_and_autoneg_kick() {
    let (s, mut r) = make(TX_8168H, Family::Rtl8168);
    assert!(r.link());
    s.borrow_mut().regs[0x6C] = 0; // 케이블 뽑음
    s.borrow_mut().clock += 100_000;
    assert!(!r.link());
    assert_eq!(r.stats().link_changes, 2, "처음 올라옴 + 끊김");
    // 5 초 넘게 안 올라오면 자동협상 다시 시작(최대 3번)
    let before = s.borrow().mdio_writes.len();
    for _ in 0..30 {
        s.borrow_mut().clock += 1_000_000;
        r.link();
    }
    let writes = s.borrow().mdio_writes.clone();
    let kicks = writes[before..].iter().filter(|w| **w == (0, 0x1200)).count();
    assert_eq!(kicks, 3);
    assert!(writes[before..].contains(&(4, 0x01E1)) && writes[before..].contains(&(9, 0x0300)));
    // 올라오면 횟수 초기화
    s.borrow_mut().regs[0x6C] = 0x0B;
    s.borrow_mut().clock += 100_000;
    assert!(r.link());
    assert_eq!(r.link_info().mbps, 100);
    assert_eq!(r.stats().first & 1, 1);
}

#[test]
fn phy_powered_down_is_woken_at_start() {
    let s = new_sim(TX_8168H, false, MAC);
    s.borrow_mut().mdio[0] = 0x0800 | 0x1000; // PDOWN
    let _r = Rtl::init(SimHw(s.clone()), SimMem(s.clone()), Family::Rtl8168).ok().unwrap();
    let w = s.borrow().mdio_writes.clone();
    assert!(w.contains(&(0x1F, 0)) && w.contains(&(0x0E, 0)), "PHYWAKE 판의 MDIO 깨우기");
    assert!(w.contains(&(0, 0x1000 | 0x0200)), "전원 내림 해제 + 재협상");
    // 꺼져 있지 않으면 링크 협상을 건드리지 않는다
    let s = new_sim(TX_8168H, false, MAC);
    s.borrow_mut().mdio[0] = 0x1000;
    let _r = Rtl::init(SimHw(s.clone()), SimMem(s.clone()), Family::Rtl8168).ok().unwrap();
    assert!(!s.borrow().mdio_writes.iter().any(|w| w.0 == 0));
}

// ---------------------------------------------------------------- 멈추기
#[test]
fn stop_quiesces_chip() {
    let (s, mut r) = make(TX_8168H, Family::Rtl8168);
    r.stop();
    let sim = s.borrow();
    assert!(sim.resets >= 2);
    assert_eq!(sim.rd(0x44, 4) & 0x0F, 0, "받기 끊음");
    assert_eq!(sim.rd(0x3C, 2), 0);
}

// ---------------------------------------------------------------- 8125
#[test]
fn init_8125b_and_data_path() {
    let s = new_sim(TX_8125B, true, MAC);
    s.borrow_mut().regs[0x6C] = 0x03;
    s.borrow_mut().regs[0x6D] = 0x04; // 2500M
    let mut r = Rtl::init(SimHw(s.clone()), SimMem(s.clone()), Family::Rtl8125).ok().unwrap();
    assert_eq!(r.name(), "RTL8125B");
    assert_eq!(r.mac(), MAC);
    assert_eq!(r.link_info().mbps, 2500);
    {
        let sim = s.borrow();
        assert_eq!(sim.rd(0x44, 4), 0x4000_0C00 | 0x0E);
        assert_eq!(sim.rd(0x37, 1), 0x0C);
        assert_eq!(sim.tx_base, BASE + desc::TX_RING_OFF as u64);
        // OCP 설정 몇 개가 들어갔다
        assert_eq!(sim.ocp_mac.get(&0xC140), Some(&0xFFFF));
        assert_eq!(sim.ocp_mac.get(&0xE098), Some(&0xC302));
        assert_eq!(sim.ocp_mac.get(&0xE0C0), Some(&0x4000));
        assert_eq!(sim.ocp_mac.get(&0xE614).map(|v| v & 0x0700), Some(0x0200), "8125B");
        assert_eq!(sim.rd(0x57, 1), 0x10);
        // 자동협상: ANAR·1000T·BMCR(리셋+자동협상+재시작), 2.5G 광고 비트
        assert_eq!(sim.ocp_phy.get(&0xA412), Some(&0x0300));
        assert_eq!(sim.ocp_phy.get(&0xA400), Some(&0x9200));
        assert_eq!(sim.ocp_phy.get(&0xA5D4).map(|v| v & 0x0080), Some(0x0080));
    }
    // 8125 은 송신 시작 레지스터가 다르다(0x90) — 송신·수신
    assert!(r.tx(&frame(120, 4)));
    assert_eq!(s.borrow().sent[0], frame(120, 4));
    let mut b = [0u8; 2048];
    assert!(s.borrow_mut().inject(&frame(300, 8), 0));
    assert_eq!(r.rx(&mut b), 300);
    // 8125 오류 비트(20)
    assert!(s.borrow_mut().inject(&frame(70, 0), desc::RX_ERR_8125));
    assert_eq!(r.rx(&mut b), 0);
    assert_eq!(r.stats().rx_bad, 1);
    // 시스템 오류 복구(8125 상태 레지스터는 0x3C·32비트)
    s.borrow_mut().regs[0x3C] = 0x00;
    s.borrow_mut().regs[0x3D] = 0x80;
    s.borrow_mut().clock += 5_000_000;
    r.rx(&mut b);
    assert_eq!(r.stats().resets, 1);
    assert!(!r.is_dead());
    assert!(r.tx(&frame(64, 1)));
}

#[test]
fn rtl8125_permanent_mac_slot_preferred() {
    let s = new_sim(TX_8125B, true, MAC);
    s.borrow_mut().regs[0x19E0..0x19E4].copy_from_slice(&[0x00, 0xE0, 0x4C, 0xAA]);
    s.borrow_mut().regs[0x19E4..0x19E6].copy_from_slice(&[0xBB, 0xCC]);
    let r = Rtl::init(SimHw(s.clone()), SimMem(s.clone()), Family::Rtl8125).ok().unwrap();
    assert_eq!(r.mac(), [0x00, 0xE0, 0x4C, 0xAA, 0xBB, 0xCC]);
}

// 얼린 블록과 내장 드라이버를 같은 가짜 칩에 나란히 돌려 비교 (이 모듈의 가짜 칩을 그대로 씀)
#[path = "tests_block.rs"]
mod tests_block;
