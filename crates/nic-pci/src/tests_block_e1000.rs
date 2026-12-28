// made in Kim.T.W. 수정일 : 2026-12-19
//! 호스트 시험 (Intel): 얼린 블록 E1000_v1·E1000E_v1 을 진짜 함수 표로 부르고, 같은 가짜 칩에 내장 드라이버(`E1000`)를 나란히 돌려 칩에 간 쓰기 순서와 결과를 비교한다.
//! (`tests_block.rs` 의 Realtek 쪽과 같은 방식. 이 파일은 `tests_e1000.rs` 의 아래 모듈이라 그쪽 가짜 칩 `Sim` 을 그대로 쓴다.)

use super::*;
use crate::block::{BlockErr, BlockNic, choose};
use crate::tests_bridge::{Log, Side, new_log, RecHw, RecMem};
use drvabi::lan::{self, LanApi};
use net::Nic;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};

static BLK: Mutex<()> = Mutex::new(());
static MS: AtomicU32 = AtomicU32::new(0);

fn now_ms() -> u32 {
    MS.load(Ordering::Relaxed)
}

fn table(fam: Family) -> &'static LanApi {
    match fam {
        Family::E1000 => &drv_e1000_v1::abi::TABLE.0,
        Family::E1000e => &drv_e1000e_v1::abi::TABLE.0,
        _ => unreachable!(),
    }
}

type SideSim = Side<SimHw, SimMem>;

fn builtin(fam: Family) -> (Shared, Log, E1000<RecHw<SimHw>, RecMem<SimMem>>) {
    let s = new_sim(fam == Family::E1000e);
    let log = new_log();
    let d = E1000::init(RecHw(SimHw(s.clone()), log.clone()), RecMem(SimMem(s.clone()), log.clone()), fam).map_err(|e| e.err).expect("builtin init");
    (s, log, d)
}

fn block(fam: Family, setup: impl FnOnce(&Shared, &SideSim)) -> (Shared, Log, SideSim, Result<BlockNic, BlockErr>) {
    block_api(fam, table(fam), setup)
}

fn block_api(fam: Family, api: &'static LanApi, setup: impl FnOnce(&Shared, &SideSim)) -> (Shared, Log, SideSim, Result<BlockNic, BlockErr>) {
    let s = new_sim(fam == Family::E1000e);
    let log = new_log();
    let sd: SideSim = Side::new(SimHw(s.clone()), SimMem(s.clone()), BASE, log.clone());
    setup(&s, &sd);
    let r = BlockNic::start(api, sd.host(), sd.files(), now_ms);
    (s, log, sd, r)
}

fn advance(a: &Shared, b: &Shared, us: u64) {
    a.borrow_mut().clock += us;
    b.borrow_mut().clock += us;
    MS.fetch_add((us / 1000) as u32, Ordering::Relaxed);
}

fn side_by_side(fam: Family) {
    side_by_side_api(fam, table(fam));
}

fn side_by_side_api(fam: Family, api: &'static LanApi) {
    let _g = BLK.lock().unwrap_or_else(|e| e.into_inner());
    let (sa, la, mut a) = builtin(fam);
    let (sb, lb, _sd, r) = block_api(fam, api, |_, _| {});
    let mut b = r.expect("block start");
    assert_eq!(*la.borrow(), *lb.borrow(), "init 쓰기 순서가 같아야 한다");
    assert!(!la.borrow().is_empty());
    assert_eq!(Nic::mac(&b), a.mac());
    assert_eq!(Nic::mac(&b), MAC);
    advance(&sa, &sb, 100_000);
    assert!(a.link() && Nic::link(&mut b));
    for (i, n) in [100usize, 14, 1514, 1600, 1601, 0].into_iter().enumerate() {
        advance(&sa, &sb, 5_000);
        let f = frame(n, i as u8);
        assert_eq!(a.tx(&f), Nic::tx(&mut b, &f), "tx {n}");
    }
    assert_eq!(*la.borrow(), *lb.borrow(), "tx 쓰기 순서");
    assert_eq!(sa.borrow().sent, sb.borrow().sent);
    assert_eq!(sa.borrow().sent.len(), 4);
    // 받기: 정상·오류(에러 비트)·조각(EOP 없음)·정상
    for (i, (n, err, eop)) in [(70usize, 0u8, true), (300, 0, true), (90, 0x01, true), (80, 0, false), (64, 0, true)].into_iter().enumerate() {
        let fr = frame(n, 40 + i as u8);
        assert!(sa.borrow_mut().inject(&fr, err, eop) && sb.borrow_mut().inject(&fr, err, eop));
    }
    let (mut x, mut y) = ([0u8; 2048], [0u8; 2048]);
    for _ in 0..8 {
        advance(&sa, &sb, 5_000);
        let (n1, n2) = (a.rx(&mut x), Nic::rx(&mut b, &mut y));
        assert_eq!(n1, n2);
        assert_eq!(x[..n1], y[..n2]);
    }
    assert_eq!(*la.borrow(), *lb.borrow(), "rx 쓰기 순서(서술자 돌려주기·꼬리)");
    let (p, q) = (a.stats(), b.stats());
    assert_eq!((q.rx_ok, q.tx_ok, q.rx_bad, q.tx_full), (p.rx_ok, p.tx_ok, p.rx_bad, p.tx_full));
    assert_eq!((q.resets, q.link_changes, q.link_mbps, q.first), (p.resets, p.link_changes, p.link_mbps, p.first));
    assert_eq!(q.dead, 0);
    assert!(q.rx_ok >= 2 && q.rx_bad >= 1);
    // 멈추기
    a.stop();
    b.stop();
    assert_eq!(*la.borrow(), *lb.borrow(), "stop 쓰기 순서");
    let n = lb.borrow().len();
    b.stop();
    assert!(!Nic::tx(&mut b, &frame(60, 1)) && Nic::rx(&mut b, &mut y) == 0 && !Nic::link(&mut b));
    assert_eq!(lb.borrow().len(), n, "멈춘 뒤에는 칩에 쓰지 않는다");
}

#[test]
fn block_e1000_matches_builtin() {
    side_by_side(Family::E1000);
}

#[test]
fn block_e1000e_matches_builtin() {
    side_by_side(Family::E1000e);
}

struct FakeBuiltin;
impl Nic for FakeBuiltin {
    fn mac(&self) -> [u8; 6] {
        [9; 6]
    }
    fn link(&mut self) -> bool {
        true
    }
    fn tx(&mut self, _f: &[u8]) -> bool {
        true
    }
    fn rx(&mut self, _b: &mut [u8]) -> usize {
        0
    }
}

#[test]
fn start_failures_fall_back_to_builtin() {
    let _g = BLK.lock().unwrap_or_else(|e| e.into_inner());
    type Setup = fn(&Shared, &SideSim);
    let cases: [(Family, Setup, BlockErr); 3] = [
        (Family::E1000, |s, _| s.borrow_mut().gone = true, BlockErr::Start(lan::LAN_ERR_NO_RESPONSE)),
        (Family::E1000e, |s, _| s.borrow_mut().reset_hang = true, BlockErr::Start(lan::LAN_ERR_RESET_TIMEOUT)),
        (Family::E1000, |_, sd| sd.bridge.dma_cap.set(Some(4096)), BlockErr::Open(-3)),
    ];
    for (i, (fam, setup, want)) in cases.into_iter().enumerate() {
        let s = new_sim(fam == Family::E1000e);
        let log = new_log();
        let sd: SideSim = Side::new(SimHw(s.clone()), SimMem(s.clone()), BASE, log.clone());
        setup(&s, &sd);
        let (picked, err) = choose(|| Some(BlockNic::start(table(fam), sd.host(), sd.files(), now_ms)), || Some(FakeBuiltin));
        assert_eq!(err, Some(want), "case {i}");
        let p = picked.expect("내장으로 넘어감");
        assert!(!p.is_block());
        assert_eq!(Nic::mac(&p), [9; 6]);
    }
}

#[test]
fn chip_lost_after_start_marks_block_dead_like_builtin() {
    let _g = BLK.lock().unwrap_or_else(|e| e.into_inner());
    let (sa, _la, mut a) = builtin(Family::E1000);
    let (sb, _lb, _sd, r) = block(Family::E1000, |_, _| {});
    let mut b = r.ok().unwrap();
    for s in [&sa, &sb] {
        s.borrow_mut().gone = true;
    }
    advance(&sa, &sb, 5_000);
    let (mut x, mut y) = ([0u8; 2048], [0u8; 2048]);
    assert_eq!(a.rx(&mut x), Nic::rx(&mut b, &mut y));
    assert!(a.is_dead() && b.is_dead());
    assert_eq!(b.stats().last_reset_why, a.stats().last_reset_why);
    assert!(!Nic::link(&mut b) && !Nic::tx(&mut b, &frame(60, 0)));
}

/// 진짜 .DRV 파일도 같은 흐름에서 내장 드라이버와 쓰기 순서가 같다 (Windows 호스트, 파일이 없으면 건너뜀)
#[test]
fn real_drv_files_match_builtin() {
    if let Some(api) = crate::tests_bridge::load_real("E1000") {
        side_by_side_api(Family::E1000, api);
    }
    if let Some(api) = crate::tests_bridge::load_real("E1000E") {
        side_by_side_api(Family::E1000e, api);
    }
}
