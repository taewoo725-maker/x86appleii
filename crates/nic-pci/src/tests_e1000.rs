// made in Kim.T.W. 수정일 : 2026-12-19
//! 호스트 시험: 가짜 Intel e1000/e1000e 칩(레지스터·레거시 서술자 링·EERD·MDIC 흉내)으로 초기화·송수신·링 한 바퀴·복구를 확인한다.
//! 실제 칩과의 일치는 QEMU(`-device e1000`·`-device e1000e`)에서 확인한다 — 여기서는 우리 논리(링 인덱스·DD 비트·복구 규칙)를 시험한다.

use crate::chips::{Family, lookup};
use crate::desc::{self, RxVerdict};
use crate::e1000::*;
use crate::rtl::{Failed, InitError};
use crate::{Hw, Mem};
use std::cell::RefCell;
use std::rc::Rc;

const BASE: u64 = 0x2000_0000;
const MAC: [u8; 6] = [0x52, 0x54, 0x00, 0xAB, 0xCD, 0xEF];

struct Sim {
    regs: Vec<u32>,
    mem: Vec<u8>,
    clock: u64,
    sent: Vec<Vec<u8>>,
    /// 82574 계열인가(EERD 배치가 다름)
    e1000e: bool,
    /// RAL/RAH 가 리셋 뒤 비어 있다(EEPROM 으로 읽어야 함)
    ral_empty: bool,
    link_up: bool,
    reset_hang: bool,
    tx_stall: bool,
    gone: bool,
    resets: u32,
    phy_bmcr: u16,
    phy_restarts: u32,
    isr: u32,
}

type Shared = Rc<RefCell<Sim>>;
struct SimHw(Shared);
struct SimMem(Shared);

fn new_sim(e1000e: bool) -> Shared {
    let mut s = Sim {
        regs: vec![0; 0x6000 / 4],
        mem: vec![0; desc::MEM_BYTES],
        clock: 1_000,
        sent: Vec::new(),
        e1000e,
        ral_empty: false,
        link_up: true,
        reset_hang: false,
        tx_stall: false,
        gone: false,
        resets: 0,
        phy_bmcr: 0x1140,
        phy_restarts: 0,
        isr: 0,
    };
    s.hw_reset();
    Rc::new(RefCell::new(s))
}

impl Sim {
    fn r(&self, off: usize) -> u32 {
        self.regs[off / 4]
    }
    fn set(&mut self, off: usize, v: u32) {
        self.regs[off / 4] = v;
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

    fn hw_reset(&mut self) {
        self.resets += 1;
        self.regs.iter_mut().for_each(|r| *r = 0);
        self.set(0x0000, 0x0000_0201); // CTRL 의 FD 같은 기본값
        self.set(0x0008, if self.link_up { 0x83 } else { 0 }); // 전이중·링크·1000
        if !self.ral_empty {
            let m = MAC;
            self.set(0x5400, u32::from_le_bytes([m[0], m[1], m[2], m[3]]));
            self.set(0x5404, u32::from(m[4]) | u32::from(m[5]) << 8 | 1 << 31);
        }
    }

    fn eeprom(&self, w: u32) -> u16 {
        let m = MAC;
        match w {
            0 => u16::from_le_bytes([m[0], m[1]]),
            1 => u16::from_le_bytes([m[2], m[3]]),
            2 => u16::from_le_bytes([m[4], m[5]]),
            _ => 0xFFFF,
        }
    }

    fn tx_ring(&self) -> (usize, usize) {
        (self.mem_off(u64::from(self.r(0x3800)) | u64::from(self.r(0x3804)) << 32), self.r(0x3808) as usize / 16)
    }
    fn rx_ring(&self) -> (usize, usize) {
        (self.mem_off(u64::from(self.r(0x2800)) | u64::from(self.r(0x2804)) << 32), self.r(0x2808) as usize / 16)
    }

    fn process_tx(&mut self) {
        if self.tx_stall || self.r(0x0400) & 2 == 0 {
            return;
        }
        let (base, n) = self.tx_ring();
        let tail = self.r(0x3818) as usize;
        let mut head = self.r(0x3810) as usize;
        while head != tail {
            let d = base + head * 16;
            let (lo, hi, w2) = (self.m32(d), self.m32(d + 4), self.m32(d + 8));
            let (len, cmd) = ((w2 & 0xFFFF) as usize, w2 >> 24);
            assert_eq!(cmd & 0x0B, 0x0B, "EOP|IFCS|RS expected");
            let a = self.mem_off(u64::from(lo) | u64::from(hi) << 32);
            let pkt = self.mem[a..a + len].to_vec();
            self.sent.push(pkt);
            let w3 = self.m32(d + 12);
            self.set_m32(d + 12, w3 | 1); // DD
            head = (head + 1) % n;
        }
        self.set(0x3810, head as u32);
    }

    /// 수신 프레임 하나를 칩이 넣어 준다(CRC 는 SECRC 로 이미 뗌). `errors` = 오류 바이트, `eop` = 마지막 조각 표시. 칩 것인 서술자가 없으면 `false`.
    fn inject(&mut self, frame: &[u8], errors: u8, eop: bool) -> bool {
        if self.r(0x0100) & 2 == 0 {
            return false;
        }
        let (base, n) = self.rx_ring();
        let (head, tail) = (self.r(0x2810) as usize, self.r(0x2818) as usize);
        if head == tail {
            return false;
        }
        let d = base + head * 16;
        let (lo, hi) = (self.m32(d), self.m32(d + 4));
        let a = self.mem_off(u64::from(lo) | u64::from(hi) << 32);
        self.mem[a..a + frame.len()].copy_from_slice(frame);
        self.set_m32(d + 8, frame.len() as u32);
        self.set_m32(d + 12, 1 | if eop { 2 } else { 0 } | u32::from(errors) << 8);
        self.set(0x2810, ((head + 1) % n) as u32);
        true
    }

    fn write(&mut self, off: usize, v: u32) {
        match off {
            0x0000 => {
                if v & (1 << 26) != 0 {
                    if self.reset_hang {
                        self.set(off, v);
                    } else {
                        self.hw_reset();
                    }
                } else {
                    self.set(off, v);
                }
            }
            0x0014 => {
                // EERD
                let (shift, done) = if self.e1000e { (2, 1 << 1) } else { (8, 1 << 4) };
                if v & 1 != 0 {
                    let w = (v >> shift) & 0x00FF_FFFF;
                    let w = if self.e1000e { w & 0x3FFF } else { w & 0xFF };
                    let data = u32::from(self.eeprom(w));
                    self.set(off, data << 16 | done | (w << shift));
                }
            }
            0x0020 => {
                // MDIC: 읽기 = 2, 쓰기 = 1 (비트 26~27), 레지스터 16~20, PHY 21~25
                let (op, reg, phy) = ((v >> 26) & 3, (v >> 16) & 0x1F, (v >> 21) & 0x1F);
                assert_eq!(phy, 1, "PHY address 1");
                if op == 2 {
                    let val = if reg == 0 { u32::from(self.phy_bmcr) } else { 0 };
                    self.set(off, (v & 0xFFFF_0000) | val | 1 << 28);
                } else {
                    if reg == 0 {
                        self.phy_bmcr = v as u16;
                        if v & 0x0200 != 0 {
                            self.phy_restarts += 1;
                        }
                    }
                    self.set(off, v | 1 << 28);
                }
            }
            0x0100 | 0x0400 | 0x2800..=0x2830 | 0x3800..=0x3830 | 0x5200..=0x5700 | 0x0410 | 0x00D8 => {
                self.set(off, v);
                if off == 0x3818 {
                    self.process_tx();
                }
            }
            _ => self.set(off, v),
        }
    }
}

impl Hw for SimHw {
    fn r8(&self, _off: usize) -> u8 {
        unreachable!("e1000 uses 32-bit access only")
    }
    fn r16(&self, _off: usize) -> u16 {
        unreachable!("e1000 uses 32-bit access only")
    }
    fn r32(&self, off: usize) -> u32 {
        let mut s = self.0.borrow_mut();
        if s.gone {
            return u32::MAX;
        }
        if off == 0x00C0 {
            let v = s.isr;
            s.isr = 0;
            return v;
        }
        if off == 0x0008 {
            // 링크 변화는 칩이 바로 반영한다
            let up = s.link_up;
            let v = if up { 0x83 } else { 0 };
            s.set(0x0008, v);
        }
        s.r(off)
    }
    fn w8(&self, _off: usize, _v: u8) {
        unreachable!("e1000 uses 32-bit access only")
    }
    fn w16(&self, _off: usize, _v: u16) {
        unreachable!("e1000 uses 32-bit access only")
    }
    fn w32(&self, off: usize, v: u32) {
        self.0.borrow_mut().write(off, v);
    }
    fn delay_us(&self, us: u32) {
        self.0.borrow_mut().clock += u64::from(us);
    }
    fn now_us(&self) -> u64 {
        self.0.borrow().clock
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

fn start(s: &Shared, fam: Family) -> Result<E1000<SimHw, SimMem>, Failed<SimHw, SimMem>> {
    E1000::init(SimHw(s.clone()), SimMem(s.clone()), fam)
}

fn make(fam: Family) -> (Shared, E1000<SimHw, SimMem>) {
    let s = new_sim(fam == Family::E1000e);
    let d = start(&s, fam).ok().unwrap();
    (s, d)
}

fn frame(n: usize, seed: u8) -> Vec<u8> {
    (0..n).map(|i| seed.wrapping_add(i as u8)).collect()
}

#[test]
fn id_table() {
    assert_eq!(lookup(0x8086, 0x100E).map(|d| d.family), Some(Family::E1000));
    assert_eq!(lookup(0x8086, 0x10D3).map(|d| d.family), Some(Family::E1000e));
    assert_eq!(lookup(0x1AF4, 0x1000).map(|d| d.family), Some(Family::Virtio));
    assert_eq!(lookup(0x1AF4, 0x1041).map(|d| d.family), Some(Family::Virtio));
    assert_eq!(lookup(0x8086, 0x15BC).map(|d| d.family), Some(Family::Unsupported));
    // 제조사까지 맞아야 한다
    assert!(lookup(0x10EC, 0x100E).is_none());
    assert!(lookup(0x8086, 0x8168).is_none());
}

#[test]
fn init_programs_registers_both_families() {
    for fam in [Family::E1000, Family::E1000e] {
        let (s, d) = make(fam);
        let sim = s.borrow();
        assert_eq!(d.mac(), MAC);
        // 링: 주소·길이·머리·꼬리
        assert_eq!(sim.r(0x3800), (BASE + desc::TX_RING_OFF as u64) as u32);
        assert_eq!(sim.r(0x3808), (desc::TX_N * 16) as u32);
        assert_eq!(sim.r(0x2800), (BASE + desc::RX_RING_OFF as u64) as u32);
        assert_eq!(sim.r(0x2808), (desc::RX_N * 16) as u32);
        assert_eq!(sim.r(0x2810), 0);
        assert_eq!(sim.r(0x2818), (desc::RX_N - 1) as u32, "꼬리는 켠 뒤 끝으로");
        assert_eq!(sim.r(0x3818), 0);
        // 켬: RCTL EN·BAM·MPE·SECRC, 버퍼 2048(BSIZE 0), TCTL EN·PSP·CT·COLD
        let rctl = sim.r(0x0100);
        assert_eq!(rctl & (1 << 1 | 1 << 15 | 1 << 4 | 1 << 26), 1 << 1 | 1 << 15 | 1 << 4 | 1 << 26);
        assert_eq!(rctl & (3 << 16), 0);
        assert_eq!(sim.r(0x0400), 0x0004_00FA);
        // 링크 올리기: SLU·ASDE, 강제 속도·이중 없음
        let ctrl = sim.r(0x0000);
        assert_eq!(ctrl & (1 << 6 | 1 << 5), 1 << 6 | 1 << 5);
        assert_eq!(ctrl & (1 << 11 | 1 << 12), 0);
        // MAC 을 다시 써 두고 주소 유효 비트
        assert_eq!(sim.r(0x5404) >> 31, 1);
        // 인터럽트 마스크
        assert_eq!(sim.r(0x00D8), 0xFFFF_FFFF);
        // 82574 만 TXDCTL/RXDCTL 을 만짐
        assert_eq!(sim.r(0x3828) != 0, fam == Family::E1000e);
        if fam == Family::E1000e {
            assert_eq!(sim.r(0x3828) & (1 << 22), 1 << 22);
        }
        assert!(d.stats().first & 1 != 0);
        // 서술자 버퍼 주소
        let rx0 = sim.m32(desc::rx_desc(0));
        assert_eq!(rx0, (BASE + desc::rx_buf(0) as u64) as u32);
    }
}

#[test]
fn mac_from_eeprom_when_ral_empty() {
    for fam in [Family::E1000, Family::E1000e] {
        let s = new_sim(fam == Family::E1000e);
        s.borrow_mut().ral_empty = true;
        let d = start(&s, fam).ok().unwrap();
        assert_eq!(d.mac(), MAC, "{fam:?}");
    }
}

#[test]
fn init_failures() {
    // 응답 없음(전부 1)
    let s = new_sim(false);
    s.borrow_mut().gone = true;
    assert_eq!(start(&s, Family::E1000).err().unwrap().err, InitError::NoResponse);
    // 리셋이 안 끝남
    let s = new_sim(false);
    s.borrow_mut().reset_hang = true;
    assert_eq!(start(&s, Family::E1000).err().unwrap().err, InitError::ResetTimeout);
    // 다른 계열을 넘기면 거절
    let s = new_sim(false);
    assert_eq!(start(&s, Family::Rtl8168).err().unwrap().err, InitError::Unsupported);
    // 메모리 모자람
    let s = new_sim(false);
    s.borrow_mut().mem.truncate(4096);
    assert_eq!(start(&s, Family::E1000).err().unwrap().err, InitError::MemTooSmall);
}

#[test]
fn tx_wraps_and_pads() {
    for fam in [Family::E1000, Family::E1000e] {
        let (s, mut d) = make(fam);
        for i in 0..200usize {
            let f = frame(14 + i % 90, i as u8);
            assert!(d.tx(&f), "send {i}");
        }
        let sim = s.borrow();
        assert_eq!(sim.sent.len(), 200);
        for (i, p) in sim.sent.iter().enumerate() {
            let want = frame(14 + i % 90, i as u8);
            assert_eq!(&p[..want.len()], &want[..]);
            assert!(p.len() >= desc::MIN_FRAME);
            assert!(p[want.len()..].iter().all(|&b| b == 0));
        }
        // 꼬리는 200 mod 32
        assert_eq!(sim.r(0x3818), (200 % desc::TX_N) as u32);
    }
}

#[test]
fn tx_full_and_watchdog() {
    let (s, mut d) = make(Family::E1000e);
    s.borrow_mut().tx_stall = true;
    let mut ok = 0;
    for _ in 0..60 {
        if d.tx(&frame(60, 1)) {
            ok += 1;
        }
    }
    assert_eq!(ok, desc::TX_N - 1, "한 칸은 비워 둔다");
    assert!(d.stats().tx_full > 0);
    s.borrow_mut().clock += 1_100_000;
    let mut buf = [0u8; 2048];
    assert_eq!(d.rx(&mut buf), 0);
    assert_eq!(d.stats().resets, 1);
    assert_eq!(d.stats().last_reset_why, 2);
    s.borrow_mut().tx_stall = false;
    assert!(d.tx(&frame(60, 9)));
    assert_eq!(s.borrow().sent.last().unwrap()[0], 9);
    assert!(!d.is_dead());
}

#[test]
fn tx_rejects_bad_sizes() {
    let (_s, mut d) = make(Family::E1000);
    assert!(!d.tx(&[]));
    assert!(!d.tx(&vec![0u8; desc::MAX_TX + 1]));
    assert!(d.tx(&vec![0u8; desc::MAX_TX]));
}

#[test]
fn rx_many_laps_and_tail_follows() {
    for fam in [Family::E1000, Family::E1000e] {
        let (s, mut d) = make(fam);
        let mut buf = [0u8; 2048];
        for i in 0..600usize {
            let f = frame(60 + i % 1400, i as u8);
            assert!(s.borrow_mut().inject(&f, 0, true), "칩이 쓸 서술자가 있어야 한다 {i}");
            let n = d.rx(&mut buf);
            assert_eq!(n, f.len());
            assert_eq!(&buf[..n], &f[..]);
            // 꼬리는 방금 비운 서술자
            assert_eq!(s.borrow().r(0x2818), (i % desc::RX_N) as u32);
        }
        assert_eq!(d.rx(&mut buf), 0);
        assert_eq!(d.stats().rx_ok, 600);
    }
}

#[test]
fn rx_burst_127_then_full() {
    let (s, mut d) = make(Family::E1000);
    let mut n = 0;
    while s.borrow_mut().inject(&frame(100, n as u8), 0, true) {
        n += 1;
    }
    assert_eq!(n, desc::RX_N - 1);
    let mut buf = [0u8; 2048];
    for i in 0..n {
        assert_eq!(d.rx(&mut buf), 100);
        assert_eq!(buf[0], i as u8);
    }
    assert_eq!(d.rx(&mut buf), 0);
}

#[test]
fn rx_drops_errors_fragments_and_small_buffer() {
    let (s, mut d) = make(Family::E1000);
    let mut buf = [0u8; 2048];
    assert!(s.borrow_mut().inject(&frame(100, 1), 0x01, true)); // CRC 오류
    assert!(s.borrow_mut().inject(&frame(100, 2), 0, false)); // 조각(EOP 없음)
    assert!(s.borrow_mut().inject(&frame(8, 3), 0, true)); // 이더넷 머리보다 짧음
    assert!(s.borrow_mut().inject(&frame(100, 4), 0, true)); // 정상
    assert_eq!(d.rx(&mut buf), 100);
    assert_eq!(buf[0], 4);
    assert_eq!(d.stats().rx_bad, 3);
    // 받는 칸보다 큰 프레임
    assert!(s.borrow_mut().inject(&frame(1000, 5), 0, true));
    assert!(s.borrow_mut().inject(&frame(60, 6), 0, true));
    let mut small = [0u8; 100];
    assert_eq!(d.rx(&mut small), 60);
    assert_eq!(small[0], 6);
    assert_eq!(d.stats().rx_bad, 4);
}

#[test]
fn link_follows_status_and_kicks_autoneg() {
    let (s, mut d) = make(Family::E1000e);
    assert!(d.link());
    assert_eq!(d.link_info().mbps, 1000);
    s.borrow_mut().link_up = false;
    s.borrow_mut().clock += 60_000;
    assert!(!d.link());
    // 5 초 넘게 안 올라오면 자동협상 재시작(최대 3번, 5 초 간격)
    for _ in 0..40 {
        s.borrow_mut().clock += 1_000_000;
        let _ = d.link();
    }
    assert_eq!(s.borrow().phy_restarts, 3);
    assert_eq!(s.borrow().phy_bmcr & 0x1200, 0x1200);
    s.borrow_mut().link_up = true;
    s.borrow_mut().clock += 60_000;
    assert!(d.link());
    assert!(d.stats().link_changes >= 3);
}

#[test]
fn gone_chip_marks_dead_when_reinit_fails() {
    let (s, mut d) = make(Family::E1000);
    s.borrow_mut().gone = true;
    s.borrow_mut().clock += 1_000;
    let mut buf = [0u8; 2048];
    assert_eq!(d.rx(&mut buf), 0);
    // 레지스터가 전부 1 → 다시 켜 보지만 칩이 아직 없으면 죽음 표시, 이후 조용히 아무것도 안 함
    assert!(d.is_dead());
    assert_eq!(d.stats().last_reset_why, 3);
    assert!(!d.tx(&frame(60, 0)));
    assert!(!d.link());
}

#[test]
fn isr_read_is_recorded() {
    let (s, mut d) = make(Family::E1000e);
    s.borrow_mut().isr = 0x40; // 수신 넘침
    s.borrow_mut().clock += 1_000;
    let mut buf = [0u8; 2048];
    assert_eq!(d.rx(&mut buf), 0);
    assert_eq!(d.stats().last_isr, 0x40);
    assert_eq!(d.stats().resets, 0);
}

#[test]
fn stop_resets_chip() {
    let (s, mut d) = make(Family::E1000e);
    let r0 = s.borrow().resets;
    d.stop();
    assert_eq!(s.borrow().resets, r0 + 1);
    assert_eq!(s.borrow().r(0x0100), 0, "수신 꺼짐");
    assert!(!d.tx(&frame(60, 0)));
}

#[test]
fn descriptor_helpers() {
    assert_eq!(tx_word2(60), 60 | 0x0B << 24);
    assert_eq!(classify_rx(0, 0), RxVerdict::Pending);
    assert_eq!(classify_rx(100, 3), RxVerdict::Frame(100));
    assert_eq!(classify_rx(100, 1), RxVerdict::Bad); // EOP 없음
    assert_eq!(classify_rx(100, 3 | 1 << 8), RxVerdict::Bad); // 오류
    assert_eq!(classify_rx(13, 3), RxVerdict::Bad); // 너무 짧음
    assert_eq!(classify_rx(2049, 3), RxVerdict::Bad); // 버퍼보다 큼
    // 체크섬 칸(위 16비트)은 길이에 안 섞인다
    assert_eq!(classify_rx(0xABCD_0040, 3), RxVerdict::Frame(0x40));
    let up = decode_status(0x83);
    assert!(up.up && up.full_duplex && up.mbps == 1000);
    assert_eq!(decode_status(0x43).mbps, 100);
    assert_eq!(decode_status(0x03).mbps, 10);
    assert_eq!(decode_status(0x82).mbps, 1000);
    assert!(!decode_status(0x80).up && decode_status(0x80).mbps == 0);
}

// 얼린 블록(E1000_v1·E1000E_v1)과 내장 드라이버를 같은 가짜 칩에 나란히 돌려 비교
#[path = "tests_block_e1000.rs"]
mod tests_block_e1000;
