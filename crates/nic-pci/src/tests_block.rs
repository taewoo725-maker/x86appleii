// made in Kim.T.W. 수정일 : 2026-12-19
//! 호스트 시험 (Realtek): 얼린 블록 RTL8168_v1·RTL8125_v1 을 **진짜 함수 표**로 부르고(`drvabi::lan::LanApi`), 같은 가짜 칩에 내장 드라이버(`Rtl`)를 나란히 돌려
//! 칩에 간 쓰기(레지스터·DMA 서술자) 순서와 결과(보낸 프레임·받은 프레임·통계)가 같은지 비교한다. 연결부(`block::BlockNic`·`choose`)와 실패 때 내장으로 넘어가는 길도 시험한다.
//! (이 파일은 `tests.rs` 의 아래 모듈이라 가짜 칩 `Sim` 을 그대로 쓴다.)

use super::*;
use crate::block::{BlockErr, BlockNic, Picked, choose, header_ok};
use crate::tests_bridge::{Op, RecHw, RecMem, Side, new_log};
use drvabi::lan::{self, LanApi};
use net::Nic;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};

/// 블록 상태는 정적이라 블록을 쓰는 시험을 한 줄로 세운다
static BLK: Mutex<()> = Mutex::new(());
static MS: AtomicU32 = AtomicU32::new(0);

fn now_ms() -> u32 {
    MS.load(Ordering::Relaxed)
}

fn table(fam: Family) -> &'static LanApi {
    match fam {
        Family::Rtl8168 => &drv_rtl8168_v1::abi::TABLE.0,
        Family::Rtl8125 => &drv_rtl8125_v1::abi::TABLE.0,
        _ => unreachable!(),
    }
}

type SideSim = Side<SimHw, SimMem>;

fn side(s: &Shared, log: &crate::tests_bridge::Log) -> SideSim {
    Side::new(SimHw(s.clone()), SimMem(s.clone()), BASE, log.clone())
}

/// 내장 드라이버를 같은 가짜 칩에 (쓰기를 적으면서)
fn builtin(txcfg: u32, fam: Family) -> (Shared, crate::tests_bridge::Log, Rtl<RecHw<SimHw>, RecMem<SimMem>>) {
    let s = new_sim(txcfg, fam == Family::Rtl8125, MAC);
    let log = new_log();
    let r = Rtl::init(RecHw(SimHw(s.clone()), log.clone()), RecMem(SimMem(s.clone()), log.clone()), fam).map_err(|e| e.err).expect("builtin init");
    (s, log, r)
}

fn block(txcfg: u32, fam: Family) -> (Shared, crate::tests_bridge::Log, SideSim, Result<BlockNic, BlockErr>) {
    block_with(txcfg, fam, table(fam))
}

fn block_with(txcfg: u32, fam: Family, api: &'static LanApi) -> (Shared, crate::tests_bridge::Log, SideSim, Result<BlockNic, BlockErr>) {
    let s = new_sim(txcfg, fam == Family::Rtl8125, MAC);
    let log = new_log();
    let sd = side(&s, &log);
    sd.bridge.cfg_val.set(0x1234_5678);
    let r = BlockNic::start(api, sd.host(), sd.files(), now_ms);
    (s, log, sd, r)
}

fn advance(a: &Shared, b: &Shared, us: u64) {
    a.borrow_mut().clock += us;
    b.borrow_mut().clock += us;
    MS.fetch_add((us / 1000) as u32, Ordering::Relaxed);
}

fn side_by_side(txcfg: u32, fam: Family) {
    side_by_side_api(txcfg, fam, table(fam));
}

fn side_by_side_api(txcfg: u32, fam: Family, api: &'static LanApi) {
    let _g = BLK.lock().unwrap_or_else(|e| e.into_inner());
    let (sa, la, mut a) = builtin(txcfg, fam);
    let (sb, lb, sd, r) = block_with(txcfg, fam, api);
    let mut b = r.expect("block start");
    // ---- 켜기: 같은 칩에 같은 쓰기 순서
    assert_eq!(*la.borrow(), *lb.borrow(), "init 쓰기 순서가 같아야 한다");
    assert!(!la.borrow().is_empty());
    assert_eq!(Nic::mac(&b), a.mac());
    assert_eq!(sa.borrow().tx_base, sb.borrow().tx_base);
    assert_eq!(sa.borrow().rx_base, sb.borrow().rx_base);
    // 8125 는 PCIe 확장 설정 0x70C 를 고친다 (내장 `uefi::start` 가 하던 일을 블록이 `cfg_write` 로)
    let cw = sd.bridge.cfg_writes.borrow().clone();
    if fam == Family::Rtl8125 {
        assert_eq!(cw, vec![(0x70C, (0x1234_5678 & !0x3F00_0000) | 0x2700_0000)]);
    } else {
        assert!(cw.is_empty());
    }
    // ---- 링크
    advance(&sa, &sb, 100_000);
    assert_eq!(a.link(), Nic::link(&mut b));
    assert_eq!(*la.borrow(), *lb.borrow());
    // ---- 보내기: 보통·짧은·너무 큼·빈 것
    for (i, n) in [100usize, 14, 1514, 1600, 1601, 0].into_iter().enumerate() {
        advance(&sa, &sb, 5_000);
        let f = frame(n, i as u8);
        assert_eq!(a.tx(&f), Nic::tx(&mut b, &f), "tx {n}");
    }
    assert_eq!(*la.borrow(), *lb.borrow(), "tx 쓰기 순서");
    assert_eq!(sa.borrow().sent, sb.borrow().sent);
    assert_eq!(sa.borrow().sent.len(), 4);
    // ---- 받기: 정상 둘 + 오류 하나 + 정상 하나, 그리고 아무것도 없을 때
    let flag = if fam == Family::Rtl8125 { desc::RX_ERR_8125 } else { desc::RX_ERR_8168 };
    for (i, (n, f)) in [(70usize, 0u32), (300, 0), (90, flag), (64, 0)].into_iter().enumerate() {
        let fr = frame(n, 40 + i as u8);
        assert!(sa.borrow_mut().inject(&fr, f) && sb.borrow_mut().inject(&fr, f));
    }
    let (mut x, mut y) = ([0u8; 2048], [0u8; 2048]);
    for _ in 0..6 {
        advance(&sa, &sb, 5_000);
        let (n1, n2) = (a.rx(&mut x), Nic::rx(&mut b, &mut y));
        assert_eq!(n1, n2);
        assert_eq!(x[..n1], y[..n2]);
    }
    assert_eq!(*la.borrow(), *lb.borrow(), "rx 쓰기 순서(서술자 돌려주기·꼬리)");
    // ---- 통계가 같다
    let (sa_, sb_) = (a.stats(), b.stats());
    assert_eq!((sb_.rx_ok, sb_.tx_ok, sb_.rx_bad, sb_.tx_full), (sa_.rx_ok, sa_.tx_ok, sa_.rx_bad, sa_.tx_full));
    assert_eq!((sb_.resets, sb_.link_changes, sb_.link_mbps, sb_.first), (sa_.resets, sa_.link_changes, sa_.link_mbps, sa_.first));
    assert_eq!(sb_.link_full, u32::from(sa_.link_full));
    assert_eq!(sb_.dead, 0);
    assert_eq!(sb_.rx_ok, 3);
    assert_eq!(sb_.rx_bad, 1);
    // ---- 멈추기: 같은 쓰기, 그 뒤에는 칩을 안 만진다
    a.stop();
    b.stop();
    assert_eq!(*la.borrow(), *lb.borrow(), "stop 쓰기 순서");
    let n = lb.borrow().len();
    b.stop();
    assert!(!Nic::tx(&mut b, &frame(60, 1)) && Nic::rx(&mut b, &mut y) == 0 && !Nic::link(&mut b));
    assert_eq!(lb.borrow().len(), n, "멈춘 뒤에는 칩에 쓰지 않는다");
    drop(sd);
}

#[test]
fn block_8168_matches_builtin() {
    side_by_side(TX_8168H, Family::Rtl8168);
}

#[test]
fn block_8168_old_chip_matches_builtin() {
    // 표의 옛 판(깃발 없음)과 모르는 판도 같은 길을 가는지
    side_by_side(0x3000_0000 | 0x0300_0700, Family::Rtl8168);
    side_by_side(0x7C00_0000 | 0x0300_0700, Family::Rtl8168);
}

#[test]
fn block_8125_matches_builtin() {
    side_by_side(TX_8125B, Family::Rtl8125);
}

#[test]
fn block_8125_skips_cfg_quirk_when_extended_config_unreadable() {
    let _g = BLK.lock().unwrap_or_else(|e| e.into_inner());
    for v in [0u32, 0xFFFF_FFFF] {
        let s = new_sim(TX_8125B, true, MAC);
        let log = new_log();
        let sd = side(&s, &log);
        sd.bridge.cfg_val.set(v);
        let b = BlockNic::start(table(Family::Rtl8125), sd.host(), sd.files(), now_ms);
        assert!(b.is_ok());
        assert!(sd.bridge.cfg_writes.borrow().is_empty(), "읽을 수 없으면 쓰지 않는다 ({v:#x})");
    }
}

#[test]
fn link_is_rate_limited_in_adapter() {
    let _g = BLK.lock().unwrap_or_else(|e| e.into_inner());
    let (s, log, sd, r) = block(TX_8168H, Family::Rtl8168);
    let mut b = r.ok().unwrap();
    s.borrow_mut().clock += 100_000;
    MS.fetch_add(100, Ordering::Relaxed);
    assert!(Nic::link(&mut b));
    let n = log.borrow().len();
    // 케이블을 뽑아도 250 ms 안에는 블록에 다시 묻지 않는다 (모은 값을 돌려줌)
    s.borrow_mut().regs[0x6C] = 0;
    s.borrow_mut().clock += 100_000;
    MS.fetch_add(100, Ordering::Relaxed);
    assert!(Nic::link(&mut b), "250 ms 전에는 앞 값");
    s.borrow_mut().clock += 200_000;
    MS.fetch_add(200, Ordering::Relaxed);
    assert!(!Nic::link(&mut b), "250 ms 뒤에는 새로 물음");
    assert!(log.borrow().len() >= n);
    drop(sd);
}

// ---------------------------------------------------------------- 실패: 내장으로 넘어가는 길
struct FakeBuiltin(Rc<RefCell<u32>>);
impl Nic for FakeBuiltin {
    fn mac(&self) -> [u8; 6] {
        [1, 2, 3, 4, 5, 6]
    }
    fn link(&mut self) -> bool {
        true
    }
    fn tx(&mut self, _f: &[u8]) -> bool {
        *self.0.borrow_mut() += 1;
        true
    }
    fn rx(&mut self, _b: &mut [u8]) -> usize {
        0
    }
}

#[test]
fn start_failures_report_reason_and_fall_back_to_builtin() {
    let _g = BLK.lock().unwrap_or_else(|e| e.into_inner());
    // (칩 상태, 기대 번호)
    type Setup = fn(&Shared, &SideSim);
    let cases: [(u32, Family, Setup, BlockErr); 5] = [
        (TX_8168H, Family::Rtl8168, |s, _| s.borrow_mut().gone = true, BlockErr::Start(lan::LAN_ERR_NO_RESPONSE)),
        (TX_8168H, Family::Rtl8168, |s, _| s.borrow_mut().reset_hang = true, BlockErr::Start(lan::LAN_ERR_RESET_TIMEOUT)),
        (0x6490_0000 | 0x0300_0700, Family::Rtl8125, |_, _| {}, BlockErr::Start(lan::LAN_ERR_UNKNOWN_CHIP)),
        (TX_8168H, Family::Rtl8168, |s, _| s.borrow_mut().regs[0..6].copy_from_slice(&[0; 6]), BlockErr::Start(lan::LAN_ERR_BAD_MAC)),
        (TX_8168H, Family::Rtl8168, |_, sd| sd.bridge.dma_cap.set(Some(8192)), BlockErr::Open(-3)),
    ];
    for (i, (txcfg, fam, setup, want)) in cases.into_iter().enumerate() {
        let s = new_sim(txcfg, fam == Family::Rtl8125, MAC);
        let log = new_log();
        let sd = side(&s, &log);
        setup(&s, &sd);
        let used = Rc::new(RefCell::new(0u32));
        let used2 = used.clone();
        let (picked, err) = choose(|| Some(BlockNic::start(table(fam), sd.host(), sd.files(), now_ms)), || Some(FakeBuiltin(used2)));
        assert_eq!(err, Some(want), "case {i}");
        let mut p = picked.expect("내장으로 넘어감");
        assert!(!p.is_block());
        assert!(matches!(p, Picked::Builtin(_)));
        assert!(Nic::tx(&mut p, &frame(60, 0)));
        assert_eq!(*used.borrow(), 1, "case {i}: 내장 드라이버가 일한다");
        assert_eq!(Nic::mac(&p), [1, 2, 3, 4, 5, 6]);
    }
}

#[test]
fn choose_prefers_block_and_skips_builtin_when_block_works() {
    let _g = BLK.lock().unwrap_or_else(|e| e.into_inner());
    let s = new_sim(TX_8168H, false, MAC);
    let log = new_log();
    let sd = side(&s, &log);
    let mut called = false;
    let (picked, err) = choose::<FakeBuiltin>(|| Some(BlockNic::start(table(Family::Rtl8168), sd.host(), sd.files(), now_ms)), || {
        called = true;
        None
    });
    assert_eq!(err, None);
    assert!(!called, "블록이 되면 내장 드라이버는 시작하지 않는다(카드를 두 번 넘겨받지 않음)");
    let p = picked.unwrap();
    assert!(p.is_block());
    assert_eq!(Nic::mac(&p), MAC);
    // 블록이 없는 PC: 곧바로 내장
    let (picked, err) = choose(|| None, || Some(FakeBuiltin(Rc::new(RefCell::new(0)))));
    assert!(err.is_none() && picked.is_some_and(|p| !p.is_block()));
    // 둘 다 안 되면 None
    let (picked, _) = choose::<FakeBuiltin>(|| None, || None);
    assert!(picked.is_none());
}

#[test]
fn header_checks_refuse_wrong_tables() {
    let _g = BLK.lock().unwrap_or_else(|e| e.into_inner());
    let t = table(Family::Rtl8168);
    assert!(header_ok(t));
    let make = |bus: u32, class: u32, magic: u32, size: u32| LanApi {
        magic,
        abi_version: t.abi_version,
        size,
        class,
        drv_version: t.drv_version,
        _pad: 0,
        name: t.name,
        name_len: t.name_len,
        ids: t.ids,
        ids_len: t.ids_len,
        bar: t.bar,
        dma_below_4g: t.dma_below_4g,
        bar_uc_bytes: t.bar_uc_bytes,
        dma_bytes: t.dma_bytes,
        bus,
        _bus_pad: 0,
        open: t.open,
        start: t.start,
        mac: t.mac,
        link: t.link,
        tx: t.tx,
        rx: t.rx,
        stats: t.stats,
        stop: t.stop,
        reserved: [0; 16],
    };
    let sz = t.size;
    for bad in [make(lan::LAN_BUS_USB, drvabi::CLASS_LAN, drvabi::DRV_MAGIC, sz), make(lan::LAN_BUS_PCI, drvabi::CLASS_WIFI, drvabi::DRV_MAGIC, sz), make(lan::LAN_BUS_PCI, drvabi::CLASS_LAN, 0, sz), make(lan::LAN_BUS_PCI, drvabi::CLASS_LAN, drvabi::DRV_MAGIC, sz - 8)] {
        assert!(!header_ok(&bad));
        let leaked: &'static LanApi = Box::leak(Box::new(bad));
        let s = new_sim(TX_8168H, false, MAC);
        let log = new_log();
        let sd = side(&s, &log);
        assert_eq!(BlockNic::start(leaked, sd.host(), sd.files(), now_ms).err(), Some(BlockErr::Header));
        assert!(log.borrow().is_empty(), "머리가 틀리면 칩을 만지지 않는다");
    }
}

#[test]
fn chip_lost_after_start_marks_block_dead_like_builtin() {
    let _g = BLK.lock().unwrap_or_else(|e| e.into_inner());
    let (sa, _la, mut a) = builtin(TX_8168H, Family::Rtl8168);
    let (sb, lb, sd, r) = block(TX_8168H, Family::Rtl8168);
    let mut b = r.ok().unwrap();
    for s in [&sa, &sb] {
        s.borrow_mut().gone = true;
    }
    advance(&sa, &sb, 5_000_000);
    let (mut x, mut y) = ([0u8; 2048], [0u8; 2048]);
    assert_eq!(a.rx(&mut x), Nic::rx(&mut b, &mut y));
    assert!(a.is_dead() && b.is_dead());
    assert_eq!(b.stats().last_reset_why, a.stats().last_reset_why);
    assert_eq!(b.stats().dead, 1);
    assert!(!Nic::link(&mut b) && !Nic::tx(&mut b, &frame(60, 0)));
    let _ = (lb, sd);
}

#[test]
fn tx_ring_full_matches_builtin() {
    let _g = BLK.lock().unwrap_or_else(|e| e.into_inner());
    let (sa, la, mut a) = builtin(TX_8168H, Family::Rtl8168);
    let (sb, lb, sd, r) = block(TX_8168H, Family::Rtl8168);
    let mut b = r.ok().unwrap();
    sa.borrow_mut().tx_stall = true;
    sb.borrow_mut().tx_stall = true;
    let mut n = 0;
    loop {
        let f = frame(80, n as u8);
        let (x, y) = (a.tx(&f), Nic::tx(&mut b, &f));
        assert_eq!(x, y);
        if !x {
            break;
        }
        n += 1;
        assert!(n < 100);
    }
    assert_eq!(n, desc::TX_N - 1);
    assert_eq!(*la.borrow(), *lb.borrow());
    assert_eq!(b.stats().tx_full, a.stats().tx_full);
    let _ = (&sd, Op::W8(0, 0));
}

/// 진짜 .DRV 파일(재배치·정적 값·함수 표가 PE 로 펼쳐진 것)도 같은 흐름에서 내장 드라이버와 쓰기 순서가 같다 (Windows 호스트, 파일이 없으면 건너뜀)
#[test]
fn real_drv_files_match_builtin() {
    if let Some(api) = crate::tests_bridge::load_real("RTL8168") {
        assert_eq!(api.bus, lan::LAN_BUS_PCI);
        side_by_side_api(TX_8168H, Family::Rtl8168, api);
    }
    if let Some(api) = crate::tests_bridge::load_real("RTL8125") {
        side_by_side_api(TX_8125B, Family::Rtl8125, api);
    }
}
