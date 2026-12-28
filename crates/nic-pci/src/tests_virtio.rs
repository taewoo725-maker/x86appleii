// made in Kim.T.W. 수정일 : 2026-11-28
//! 호스트 시험: 가짜 virtio-net 장치(공통 설정·가상큐·알림·장치 설정 흉내)로 상태기계·가상큐 인덱스·송수신·복구를 확인한다.
//! 실제 장치와의 일치는 QEMU(`tools\net\qemu_w3b.sh`)에서 확인한다 — 여기서는 우리 논리를 시험한다.

use crate::rtl::InitError;
use crate::virtio::*;
use crate::{Hw, Mem};
use std::cell::RefCell;
use std::rc::Rc;

const BASE: u64 = 0x4000_0000;
const MAC: [u8; 6] = [0x52, 0x54, 0x00, 0x12, 0x34, 0x56];
const MULT: u32 = 4;

#[derive(Clone, Copy, Default)]
struct Q {
    size: u16,
    desc: u64,
    driver: u64,
    device: u64,
    enable: u16,
    avail_seen: u16,
    used_idx: u16,
}

struct Sim {
    mem: Vec<u8>,
    q: [Q; 2],
    sel: u16,
    status: u8,
    feat_sel: u32,
    drv_sel: u32,
    drv_feat: [u32; 2],
    off_lo: u32,
    off_hi: u32,
    link_up: bool,
    clock: u64,
    sent: Vec<Vec<u8>>,
    /// 송신 알림을 받아도 처리하지 않는다(송신 멈춤 시험)
    tx_stall: bool,
    reject_features: bool,
    /// 장치가 내놓는 큐 최대 크기
    qmax: u16,
    resets: u32,
    kicks: [u32; 2],
    msix: [u16; 2],
}

type Shared = Rc<RefCell<Sim>>;

#[derive(Clone, Copy, PartialEq)]
enum Which {
    Common,
    Notify,
    Dev,
}
struct Reg(Shared, Which);
struct SimMem(Shared);

const F_MAC: u32 = 1 << 5;
const F_STATUS: u32 = 1 << 16;
const F_CSUM: u32 = 1;
const F_MRG: u32 = 1 << 15;

fn new_sim() -> Shared {
    Rc::new(RefCell::new(Sim {
        mem: vec![0; MEM_BYTES],
        q: [Q { size: 256, ..Default::default() }; 2],
        sel: 0,
        status: 0,
        feat_sel: 0,
        drv_sel: 0,
        drv_feat: [0; 2],
        off_lo: F_MAC | F_STATUS | F_CSUM | F_MRG,
        off_hi: 1 | 2, // VERSION_1 + ACCESS_PLATFORM
        link_up: true,
        clock: 1_000,
        sent: Vec::new(),
        tx_stall: false,
        reject_features: false,
        qmax: 256,
        resets: 0,
        kicks: [0; 2],
        msix: [0; 2],
    }))
}

impl Sim {
    fn off(&self, a: u64) -> usize {
        (a - BASE) as usize
    }
    fn m16(&self, o: usize) -> u16 {
        u16::from_le_bytes(self.mem[o..o + 2].try_into().unwrap())
    }
    fn m32(&self, o: usize) -> u32 {
        u32::from_le_bytes(self.mem[o..o + 4].try_into().unwrap())
    }
    fn set16(&mut self, o: usize, v: u16) {
        self.mem[o..o + 2].copy_from_slice(&v.to_le_bytes());
    }
    fn set32(&mut self, o: usize, v: u32) {
        self.mem[o..o + 4].copy_from_slice(&v.to_le_bytes());
    }

    fn reset(&mut self) {
        self.resets += 1;
        self.status = 0;
        self.drv_feat = [0; 2];
        let m = self.qmax;
        for q in &mut self.q {
            *q = Q { size: m, ..Default::default() };
        }
    }

    /// 큐 `n` 의 avail 에서 아직 안 본 항목을 하나 꺼낸다 → (서술자 번호)
    fn take_avail(&mut self, n: usize) -> Option<usize> {
        let q = self.q[n];
        let a = self.off(q.driver);
        let idx = self.m16(a + 2);
        if idx == q.avail_seen {
            return None;
        }
        let id = self.m16(a + 4 + 2 * (usize::from(q.avail_seen) % usize::from(q.size)));
        self.q[n].avail_seen = q.avail_seen.wrapping_add(1);
        Some(usize::from(id))
    }

    fn put_used(&mut self, n: usize, id: usize, len: usize) {
        let q = self.q[n];
        let u = self.off(q.device);
        let slot = usize::from(q.used_idx) % usize::from(q.size);
        self.set32(u + 4 + 8 * slot, id as u32);
        self.set32(u + 8 + 8 * slot, len as u32);
        self.q[n].used_idx = q.used_idx.wrapping_add(1);
        let i = self.q[n].used_idx;
        self.set16(u + 2, i);
    }

    fn process_tx(&mut self) {
        if self.tx_stall || self.status & 4 == 0 {
            return;
        }
        while let Some(id) = self.take_avail(1) {
            let d = self.off(self.q[1].desc) + 16 * id;
            let (lo, hi, len) = (self.m32(d), self.m32(d + 4), self.m32(d + 8) as usize);
            let addr = self.off(u64::from(lo) | u64::from(hi) << 32);
            let pkt = self.mem[addr..addr + len].to_vec();
            assert!(pkt[..HDR].iter().all(|&b| b == 0), "header must be zero");
            self.sent.push(pkt[HDR..].to_vec());
            self.put_used(1, id, 0);
        }
    }

    /// 수신 프레임 하나를 장치가 넣어 준다. 수신 버퍼가 없으면 `false`.
    fn inject(&mut self, frame: &[u8]) -> bool {
        let Some(id) = self.take_avail(0) else { return false };
        let d = self.off(self.q[0].desc) + 16 * id;
        let (lo, hi, len) = (self.m32(d), self.m32(d + 4), self.m32(d + 8) as usize);
        assert_eq!(self.m32(d + 12) & 2, 2, "rx descriptor must be device-writable");
        assert!(HDR + frame.len() <= len);
        let addr = self.off(u64::from(lo) | u64::from(hi) << 32);
        self.mem[addr..addr + HDR].fill(0);
        self.mem[addr + HDR..addr + HDR + frame.len()].copy_from_slice(frame);
        self.put_used(0, id, HDR + frame.len());
        true
    }
}

impl Hw for Reg {
    fn r8(&self, off: usize) -> u8 {
        let s = self.0.borrow();
        match self.1 {
            Which::Common if off == 20 => s.status,
            Which::Dev if off < 6 => MAC[off],
            _ => 0,
        }
    }
    fn r16(&self, off: usize) -> u16 {
        let s = self.0.borrow();
        match (self.1, off) {
            (Which::Common, 18) => 2,
            (Which::Common, 22) => s.sel,
            (Which::Common, 24) => s.q[usize::from(s.sel)].size,
            (Which::Common, 26) => s.msix[usize::from(s.sel)],
            (Which::Common, 28) => s.q[usize::from(s.sel)].enable,
            (Which::Common, 30) => s.sel,
            (Which::Dev, 6) => u16::from(s.link_up),
            _ => 0,
        }
    }
    fn r32(&self, off: usize) -> u32 {
        let s = self.0.borrow();
        match (self.1, off) {
            (Which::Common, 4) => {
                if s.feat_sel == 0 {
                    s.off_lo
                } else {
                    s.off_hi
                }
            }
            _ => 0,
        }
    }
    fn w8(&self, off: usize, v: u8) {
        let mut s = self.0.borrow_mut();
        if self.1 == Which::Common && off == 20 {
            if v == 0 {
                s.reset();
            } else {
                let mut v = v;
                if v & 8 != 0 && (s.reject_features || s.drv_feat[1] & 1 == 0) {
                    v &= !8;
                }
                s.status = v;
            }
        }
    }
    fn w16(&self, off: usize, v: u16) {
        let mut s = self.0.borrow_mut();
        match (self.1, off) {
            (Which::Common, 22) => s.sel = v,
            (Which::Common, 24) => {
                let i = usize::from(s.sel);
                s.q[i].size = v;
            }
            (Which::Common, 26) => {
                let i = usize::from(s.sel);
                s.msix[i] = v;
            }
            (Which::Common, 28) => {
                let i = usize::from(s.sel);
                s.q[i].enable = v;
            }
            (Which::Notify, o) => {
                let qn = (o / MULT as usize).min(1);
                s.kicks[qn] += 1;
                if qn == 1 {
                    s.process_tx();
                }
            }
            _ => {}
        }
    }
    fn w32(&self, off: usize, v: u32) {
        let mut s = self.0.borrow_mut();
        if self.1 != Which::Common {
            return;
        }
        let i = usize::from(s.sel);
        match off {
            0 => s.feat_sel = v,
            8 => s.drv_sel = v & 1,
            12 => {
                let d = s.drv_sel as usize;
                s.drv_feat[d] = v;
            }
            32 => s.q[i].desc = (s.q[i].desc & !0xFFFF_FFFF) | u64::from(v),
            36 => s.q[i].desc = (s.q[i].desc & 0xFFFF_FFFF) | u64::from(v) << 32,
            40 => s.q[i].driver = (s.q[i].driver & !0xFFFF_FFFF) | u64::from(v),
            44 => s.q[i].driver = (s.q[i].driver & 0xFFFF_FFFF) | u64::from(v) << 32,
            48 => s.q[i].device = (s.q[i].device & !0xFFFF_FFFF) | u64::from(v),
            52 => s.q[i].device = (s.q[i].device & 0xFFFF_FFFF) | u64::from(v) << 32,
            _ => {}
        }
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
        self.0.borrow_mut().set32(off, v);
    }
    fn read(&self, off: usize, out: &mut [u8]) {
        out.copy_from_slice(&self.0.borrow().mem[off..off + out.len()]);
    }
    fn write(&self, off: usize, data: &[u8]) {
        self.0.borrow_mut().mem[off..off + data.len()].copy_from_slice(data);
    }
}

fn start(s: &Shared) -> Result<VirtioNet<Reg, SimMem>, crate::rtl::Failed<Reg, SimMem>> {
    VirtioNet::init(Reg(s.clone(), Which::Common), Reg(s.clone(), Which::Notify), Reg(s.clone(), Which::Dev), MULT, SimMem(s.clone()))
}

fn make() -> (Shared, VirtioNet<Reg, SimMem>) {
    let s = new_sim();
    let d = start(&s).ok().unwrap();
    (s, d)
}

fn frame(n: usize, seed: u8) -> Vec<u8> {
    (0..n).map(|i| seed.wrapping_add(i as u8)).collect()
}

#[test]
fn init_negotiates_and_sets_up_queues() {
    let (s, d) = make();
    let sim = s.borrow();
    assert_eq!(d.mac(), MAC);
    // 상태기계: ACK | DRIVER | FEATURES_OK | DRIVER_OK
    assert_eq!(sim.status, 0x0F);
    // 기능: VERSION_1(+장치가 내놓은 ACCESS_PLATFORM), MAC·STATUS 만 — 체크섬·병합 수신은 안 맞춤
    assert_eq!(sim.drv_feat[1], 1 | 2);
    assert_eq!(sim.drv_feat[0], F_MAC | F_STATUS);
    // 큐 크기 64, 켜짐, 알림 한 번(수신), MSI-X 벡터 없음
    for n in 0..2 {
        assert_eq!(sim.q[n].size, 64);
        assert_eq!(sim.q[n].enable, 1);
        assert_eq!(sim.msix[n], 0xFFFF);
    }
    assert_eq!(sim.q[0].desc, BASE + RXQ_OFF as u64);
    assert_eq!(sim.q[1].desc, BASE + TXQ_OFF as u64);
    // 수신 버퍼 64 개가 전부 장치에 주어짐
    let a = sim.off(sim.q[0].driver);
    assert_eq!(sim.m16(a + 2), 64);
    assert_eq!(sim.kicks[0], 1);
    let lay = layout(64);
    assert_eq!(sim.q[0].driver, BASE + lay.avail as u64);
    assert_eq!(sim.q[0].device, BASE + lay.used as u64);
    assert!(d.stats().first & 1 != 0, "link up recorded");
}

#[test]
fn init_failures_return_memory() {
    // VERSION_1 없음(레거시 전용)
    let s = new_sim();
    s.borrow_mut().off_hi = 0;
    assert_eq!(start(&s).err().unwrap().err, InitError::Features);
    // 장치가 기능 선택을 거절(FEATURES_OK 가 안 남)
    let s = new_sim();
    s.borrow_mut().reject_features = true;
    assert_eq!(start(&s).err().unwrap().err, InitError::Features);
    // 실패하면 장치를 리셋해 둔다
    assert_eq!(s.borrow().status, 0);
    // MAC 기능 없음
    let s = new_sim();
    s.borrow_mut().off_lo = F_STATUS;
    assert_eq!(start(&s).err().unwrap().err, InitError::BadMac);
    // 큐 크기 0(장치가 큐를 안 줌)
    let s = new_sim();
    s.borrow_mut().qmax = 0;
    assert_eq!(start(&s).err().unwrap().err, InitError::Queue);
    // 응답 없음(모든 기능 비트 1)
    let s = new_sim();
    {
        let mut m = s.borrow_mut();
        m.off_lo = u32::MAX;
        m.off_hi = u32::MAX;
    }
    // VERSION_1 이 서 있으니 NoResponse 로 먼저 걸린다
    assert_eq!(start(&s).err().unwrap().err, InitError::NoResponse);
}

#[test]
fn tx_wraps_ring_and_pads_short_frames() {
    let (s, mut d) = make();
    for i in 0..300usize {
        let f = frame(14 + i % 100, i as u8);
        assert!(d.tx(&f), "send {i}");
    }
    let sim = s.borrow();
    assert_eq!(sim.sent.len(), 300);
    for (i, p) in sim.sent.iter().enumerate() {
        let want = frame(14 + i % 100, i as u8);
        assert_eq!(&p[..want.len()], &want[..]);
        assert!(p.len() >= MIN_FRAME);
        assert!(p[want.len()..].iter().all(|&b| b == 0));
    }
    // avail idx 는 16비트로 돌고 300 번 올라갔다
    let a = sim.off(sim.q[1].driver);
    assert_eq!(sim.m16(a + 2), 300);
    assert!(d.stats().tx_ok >= 299);
}

#[test]
fn tx_full_when_device_stalls_then_recovers_by_watchdog() {
    let (s, mut d) = make();
    s.borrow_mut().tx_stall = true;
    let mut ok = 0;
    for _ in 0..100 {
        if d.tx(&frame(60, 1)) {
            ok += 1;
        }
    }
    assert_eq!(ok, 64, "tx queue holds 64");
    assert_eq!(d.stats().tx_full, 36);
    // 1 초 넘게 안 돌아오면 장치를 다시 켠다
    s.borrow_mut().clock += 1_100_000;
    let mut buf = [0u8; 2048];
    assert_eq!(d.rx(&mut buf), 0);
    assert_eq!(d.stats().resets, 1);
    assert!(!d.is_dead());
    s.borrow_mut().tx_stall = false;
    assert!(d.tx(&frame(60, 2)));
    assert_eq!(s.borrow().sent.last().unwrap()[0], 2);
}

#[test]
fn tx_rejects_bad_sizes() {
    let (_s, mut d) = make();
    assert!(!d.tx(&[]));
    assert!(!d.tx(&vec![0u8; MAX_TX + 1]));
    assert!(d.tx(&vec![0u8; MAX_TX]));
}

#[test]
fn rx_many_laps() {
    let (s, mut d) = make();
    let mut buf = [0u8; 2048];
    for i in 0..500usize {
        let f = frame(60 + i % 1400, i as u8);
        assert!(s.borrow_mut().inject(&f), "device must have an rx buffer at {i}");
        let n = d.rx(&mut buf);
        assert_eq!(n, f.len(), "frame {i}");
        assert_eq!(&buf[..n], &f[..]);
    }
    assert_eq!(d.rx(&mut buf), 0);
    assert_eq!(d.stats().rx_ok, 500);
    // 버퍼는 항상 되돌려져서 64 개가 다 주어진 상태를 유지한다
    let sim = s.borrow();
    let a = sim.off(sim.q[0].driver);
    assert_eq!(sim.m16(a + 2), (64 + 500) as u16);
}

#[test]
fn rx_burst_fills_all_buffers() {
    let (s, mut d) = make();
    let mut n = 0;
    while s.borrow_mut().inject(&frame(100, n as u8)) {
        n += 1;
    }
    assert_eq!(n, 64);
    let mut buf = [0u8; 2048];
    for i in 0..64 {
        assert_eq!(d.rx(&mut buf), 100);
        assert_eq!(buf[0], i as u8);
    }
    assert_eq!(d.rx(&mut buf), 0);
}

#[test]
fn rx_drops_bad_lengths_and_small_buffer() {
    let (s, mut d) = make();
    let mut buf = [0u8; 2048];
    // 이더넷 머리보다 짧은 것: 버림
    assert!(s.borrow_mut().inject(&frame(10, 0)));
    assert_eq!(d.rx(&mut buf), 0);
    assert_eq!(d.stats().rx_bad, 1);
    // 받는 칸보다 큰 프레임: 잘린 채 넘기지 않고 버림, 다음 것은 정상
    assert!(s.borrow_mut().inject(&frame(1000, 7)));
    assert!(s.borrow_mut().inject(&frame(100, 9)));
    let mut small = [0u8; 200];
    assert_eq!(d.rx(&mut small), 100);
    assert_eq!(small[0], 9);
    assert_eq!(d.stats().rx_bad, 2);
}

#[test]
fn link_follows_device_status() {
    let (s, mut d) = make();
    assert!(d.link());
    s.borrow_mut().link_up = false;
    assert!(d.link(), "아직 50 ms 가 안 지나 이전 값");
    s.borrow_mut().clock += 60_000;
    assert!(!d.link());
    s.borrow_mut().link_up = true;
    s.borrow_mut().clock += 60_000;
    assert!(d.link());
    assert_eq!(d.stats().link_changes, 3);
    // STATUS 기능이 없으면 항상 올라와 있다고 본다
    let s = new_sim();
    s.borrow_mut().off_lo = F_MAC;
    s.borrow_mut().link_up = false;
    let mut d = start(&s).ok().unwrap();
    assert!(d.link());
}

#[test]
fn needs_reset_recovers_and_keeps_mac() {
    let (s, mut d) = make();
    s.borrow_mut().status |= 0x40;
    s.borrow_mut().clock += 1_000;
    let mut buf = [0u8; 2048];
    assert_eq!(d.rx(&mut buf), 0);
    assert_eq!(d.stats().resets, 1);
    assert_eq!(d.mac(), MAC);
    assert_eq!(s.borrow().status, 0x0F);
    // 다시 켠 뒤에도 송수신이 된다
    assert!(d.tx(&frame(80, 5)));
    assert!(s.borrow_mut().inject(&frame(90, 6)));
    assert_eq!(d.rx(&mut buf), 90);
    // 1 초 안에 또 부르면 무시
    s.borrow_mut().status |= 0x40;
    s.borrow_mut().clock += 1_000;
    let _ = d.rx(&mut buf);
    assert_eq!(d.stats().resets, 1);
}

#[test]
fn recovery_failure_marks_dead() {
    let (s, mut d) = make();
    s.borrow_mut().status |= 0x40;
    s.borrow_mut().off_hi = 0; // 다시 켤 때 VERSION_1 이 안 보이는 고장 장치
    s.borrow_mut().clock += 1_000;
    let mut buf = [0u8; 2048];
    assert_eq!(d.rx(&mut buf), 0);
    assert!(d.is_dead());
    assert!(!d.tx(&frame(60, 0)));
    assert!(!d.link());
}

#[test]
fn stop_resets_device() {
    let (s, mut d) = make();
    d.stop();
    assert_eq!(s.borrow().status, 0);
    assert!(!d.tx(&frame(60, 0)));
}

#[test]
fn queue_size_and_layout() {
    assert_eq!(pick_queue_size(256), 64);
    assert_eq!(pick_queue_size(64), 64);
    assert_eq!(pick_queue_size(63), 32);
    assert_eq!(pick_queue_size(8), 8);
    assert_eq!(pick_queue_size(2), 2);
    assert_eq!(pick_queue_size(1), 0);
    assert_eq!(pick_queue_size(0), 0);
    let l = layout(64);
    assert_eq!((l.desc, l.avail), (0, 1024));
    assert_eq!(l.used % 4, 0);
    assert!(l.used >= 1024 + 4 + 128 + 2, "used 는 avail 끝(used_event 포함) 뒤");
    assert!(l.end <= 4096);
    assert!(layout(2).used >= 32 + 4 + 4 + 2);
}

#[test]
fn link_decode() {
    assert!(link_from_status(true, 1).up);
    assert!(!link_from_status(true, 0).up);
    assert!(link_from_status(false, 0).up);
}

/// 기능 머리 32비트: id 0x09 | next << 8 | 길이 << 16 | 종류 << 24
const fn cap(next: u32, len: u32, ty: u32) -> u32 {
    0x09 | next << 8 | len << 16 | ty << 24
}

/// QEMU `virtio-net-pci` 설정 공간 모양: 0x34 → 0x98(vendor common) → 0x84(isr) → 0x70(notify) → 0x60(device) → 0x50(PCI cfg) → 0x40(MSI-X) → 끝
fn qemu_space(o: u32) -> Option<u32> {
    // 각 기능 = [id|next|len|type][bar|pad][offset][length](+notify 배수)
    Some(match o {
        0x04 => 0x0010_0000,
        0x34 => 0x98,
        0x98 => cap(0x84, 16, 1), // 공통
        0x9C => 4, // bar 4
        0xA0 => 0x0000,
        0xA4 => 0x38,
        0x84 => cap(0x70, 16, 3), // isr
        0x88 => 4,
        0x8C => 0x1000,
        0x90 => 0x1,
        0x70 => cap(0x60, 20, 2), // 알림
        0x74 => 4,
        0x78 => 0x3000,
        0x7C => 0x1000,
        0x80 => 4,
        0x60 => cap(0x50, 16, 4), // 장치
        0x64 => 4,
        0x68 => 0x2000,
        0x6C => 0x1000,
        0x50 => cap(0x40, 20, 5), // PCI cfg 접근(우리는 안 씀)
        0x40 => 0x0000_0011, // MSI-X, next 0
        _ => 0,
    })
}

#[test]
fn parse_qemu_like_caps() {
    let c = parse_caps(qemu_space);
    assert_eq!(c.common, Some(Region { bar: 4, off: 0, len: 0x38 }));
    assert_eq!(c.isr, Some(Region { bar: 4, off: 0x1000, len: 1 }));
    assert_eq!(c.notify, Some((Region { bar: 4, off: 0x3000, len: 0x1000 }, 4)));
    assert_eq!(c.device, Some(Region { bar: 4, off: 0x2000, len: 0x1000 }));
    // 공통 영역 길이 0x38 = 56 → 쓸 수 있음
    assert!(c.usable());
    // 모자란 공통 영역은 거절
    let mut short = c;
    short.common = Some(Region { bar: 4, off: 0, len: 0x20 });
    assert!(!short.usable());
    assert!(!Caps::default().usable());
}

#[test]
fn parse_caps_rejects_loops_and_missing_list() {
    // 기능 목록 비트 없음
    assert_eq!(parse_caps(|_| Some(0)), Caps::default());
    // 자기 자신을 가리키는 고리: 멈춘다
    let looped = |o: u32| match o {
        0x04 => Some(0x0010_0000),
        0x34 => Some(0x40),
        0x40 => Some(0x0000_4001),
        _ => Some(0),
    };
    assert_eq!(parse_caps(looped), Caps::default());
    // 읽기 실패
    assert_eq!(parse_caps(|_| None), Caps::default());
}
