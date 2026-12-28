// made in Kim.T.W. 수정일 : 2026-12-19
//! 2단계(MAC·BBP·RF 처음 설정) 가짜 동글 시험: 원본 표 차례 그대로 쓰였나, 걸음 하나의 양, eFuse 값 쓰임, 실패 길.

use std::vec::Vec;

use super::{Mock, fake_fw, run};
use crate::chip::{Bringup, Status};
use crate::init::{InitFail, InitStatus, MacInit, PROGRAM, rf_switch_pick};
use crate::mcu::Seq;
use crate::regs::*;
use crate::tables;

/// 1단계를 끝낸 가짜 동글
fn ready() -> (Mock, Seq) {
    let fwf = fake_fw(100, 100);
    let mut m = Mock::new();
    let mut b = Bringup::new();
    assert_eq!(run(&mut m, &mut b, &fwf, 10_000).0, Status::Ready);
    m.auto_resp = true;
    m.bulks.clear();
    m.ops.clear();
    (m, Seq(3))
}

/// 2단계 끝까지: (결과, 걸음 수, 걸음 하나 제어 요청 최대, 걸음 하나 벌크 최대)
fn run2(m: &mut Mock, seq: &mut Seq, limit: u32) -> (InitStatus, u32, usize, usize) {
    let mut i = MacInit::new();
    let (mut most_c, mut most_b) = (0, 0);
    for n in 0..limit {
        let (c0, b0) = (m.ctl_n, m.bulks.len());
        let s = i.step(m, seq);
        most_c = most_c.max(m.ctl_n - c0);
        most_b = most_b.max(m.bulks.len() - b0);
        if s != InitStatus::Busy {
            return (s, n, most_c, most_b);
        }
        m.now += 1;
    }
    (InitStatus::Busy, limit, most_c, most_b)
}

#[test]
fn tables_are_vendor_values() {
    // 원본 값이라는 표시 몇 개 (리눅스 표와 다른 줄): AMPDU 0xBAA99887 (리눅스 0xAAA99887), RXO_R20 0x26C00057
    assert!(tables::MAC_MT76X0.contains(&(0x1640, 0xBAA9_9887)) || tables::MAC_MT76X0.iter().any(|p| p.1 == 0xBAA9_9887));
    assert_eq!(tables::MAC_MT76X0[0], (0x0400, 0x0008_0C00));
    assert!(tables::MAC_COMMON.contains(&(0x1018, 0x1F00)), "MAX_LEN_CFG = 3840 | 0x1000");
    assert!(tables::MAC_COMMON.contains(&(0x1400, 0x0001_7F97)));
    assert_eq!(tables::BBP_INIT[0], (0x2004, 2));
    assert!(tables::BBP_INIT.iter().any(|p| p.1 == 0x26C0_0057));
    assert_eq!(tables::DCOC.len(), 9);
    assert_eq!((tables::RF_CENTRAL.len(), tables::RF_2G_CH0.len(), tables::RF_5G_CH0.len(), tables::RF_VGA_CH0.len()), (44, 68, 38, 35));
    assert!(tables::RF_2G_CH0.iter().all(|p| p.0 == 5) && tables::RF_5G_CH0.iter().all(|p| p.0 == 6) && tables::RF_VGA_CH0.iter().all(|p| p.0 == 7));
    // 바꿈 표 고르기 (원본 조건): 폭 표는 G 대역·BW_20 만, 대역 표는 G 대역
    assert!(rf_switch_pick(tables::RF_G_BAND | tables::BW_20, true));
    assert!(!rf_switch_pick(tables::RF_G_BAND | tables::BW_40, true));
    assert!(!rf_switch_pick(tables::RF_A_BAND | tables::BW_20, true));
    assert!(rf_switch_pick(tables::RF_G_BAND, false) && !rf_switch_pick(tables::RF_A_BAND, false));
}

#[test]
fn stage2_writes_vendor_order() {
    let (mut m, mut seq) = ready();
    m.efuse[0x24] = 0x00; // TR 스위치 아님
    m.efuse[0x3A] = 0x2C;
    let (s, steps, most_c, most_b) = run2(&mut m, &mut seq, 5_000);
    assert_eq!(s, InitStatus::Ready, "{:?}", m.logs);
    // 걸음 하나는 작다 (호스트 한도: 제어 64·벌크 16)
    assert!(most_c <= 3 * 8 + 2, "most ctl per step {most_c}");
    assert!(most_b <= 1, "most bulk per step {most_b}");
    assert!(steps < 600, "steps {steps}");
    // MCU 로 쓴 MAC·BBP = 공통 MAC → MT76x0 MAC → BBP 처음 → DCOC (원본 차례)
    let want: Vec<(u32, u32)> = tables::MAC_COMMON.iter().chain(&tables::MAC_MT76X0).chain(&tables::BBP_INIT).chain(&tables::DCOC).copied().collect();
    assert_eq!(m.mcu_w, want);
    // RF = 가운데 → 2G → 5G → VGA → 폭(G·20) → 대역(G) → R22 → R73 켬·끔·켬 → R04 켬
    let mut rf: Vec<(u8, u8, u8)> = tables::RF_CENTRAL.iter().chain(&tables::RF_2G_CH0).chain(&tables::RF_5G_CH0).chain(&tables::RF_VGA_CH0).copied().collect();
    rf.extend(tables::RF_BW_SWITCH.iter().filter(|e| rf_switch_pick(e.2, true)).map(|e| (e.0, e.1, e.3)));
    rf.extend(tables::RF_BAND_SWITCH.iter().filter(|e| rf_switch_pick(e.2, false)).map(|e| (e.0, e.1, e.3)));
    rf.push((0, 22, 0x2C));
    let r73 = rf.iter().rev().find(|e| e.0 == 0 && e.1 == 73).map_or(0x15, |e| e.2);
    rf.extend([(0, 73, r73 | 0x80), (0, 73, r73 & !0x80), (0, 73, r73 | 0x80)]);
    let r04 = rf.iter().rev().find(|e| e.0 == 0 && e.1 == 4).map_or(0x15, |e| e.2);
    rf.push((0, 4, r04 | 0x80));
    assert_eq!(m.rf_w, rf);
    // 바로 쓴 것들
    assert_eq!(m.regs[&MAC_WCID_BASE], 0xFFFF_FFFF);
    assert_eq!(m.regs[&(MAC_WCID_BASE + 4)], 0x00FF_FFFF);
    assert_eq!(m.regs[&(MAC_WCID_BASE + 254 * 8 - 4)], 0x00FF_FFFF);
    assert!(!m.regs.contains_key(&(MAC_WCID_BASE + 254 * 8)));
    assert!((0..256).all(|i| m.regs[&(MAC_WCID_ATTRIBUTE_BASE + 4 * i)] == 1));
    assert!((0..4).all(|i| m.regs[&(SHARED_KEY_MODE_BASE + 4 * i)] == 0));
    assert_eq!(m.regs[&0x041C], 0x1810_0800);
    assert_eq!(m.regs[&WMM_CTRL] & 0x3FF, 0x201);
    assert_eq!(m.regs[&EXT_CCA_CFG] & 0xF000, 0xF000);
    assert_eq!(m.regs[&MAX_LEN_CFG] & 0x3FFF, 0x3FFF);
    assert_eq!(m.regs[&TXOP_CTRL_CFG], 0x583F);
    assert_eq!(m.regs[&USB_CYC_CFG] & 0xFF, 0x1E);
    assert_eq!(m.regs[&BCN_TIME_CFG] & BCN_TIME_SYNC_BITS, 0);
    assert_eq!(m.regs[&MAC_SYS_CTRL] & 3, 0);
    assert_ne!(m.regs[&TX_SW_CFG1], 0x0004_0200, "TR 스위치가 아니면 표 값 그대로");
    // BBP 바꿈 표는 G·20 줄만 바로 씀
    let g20 = tables::RF_G_BAND | tables::RF_BW_20;
    for &(bw, a, v) in tables::BBP_SWITCH.iter().filter(|e| e.0 & g20 == g20) {
        let _ = bw;
        assert_eq!(m.regs[&a], v, "bbp {a:04X}");
    }
}

#[test]
fn stage2_efuse_trsw_and_freq_limit() {
    let (mut m, mut seq) = ready();
    m.efuse[0x24] = 0x30; // 비트 5..4 = 3 → TR 스위치 방식
    m.efuse[0x3A] = 0xC5; // 0xBF 넘음 → 0xBF
    assert_eq!(run2(&mut m, &mut seq, 5_000).0, InitStatus::Ready);
    assert_eq!(m.regs[&TX_SW_CFG1], 0x0004_0200);
    assert!(m.rf_w.contains(&(0, 22, 0xBF)));
    // 빈 eFuse (0xFF) → 0
    let (mut m, mut seq) = ready();
    assert_eq!(run2(&mut m, &mut seq, 5_000).0, InitStatus::Ready);
    assert!(m.rf_w.contains(&(0, 22, 0)));
}

#[test]
fn stage2_failures_are_clean() {
    // MCU 가 답을 안 함 → 300 ms 뒤 실패 (막지 않고 걸음으로)
    let (mut m, mut seq) = ready();
    m.auto_resp = false;
    let (s, steps, ..) = run2(&mut m, &mut seq, 5_000);
    assert!(matches!(s, InitStatus::Failed(InitFail::Mcu(_, -2))), "{s:?}");
    assert!((300..400).contains(&steps), "{steps}");
    // BBP 가 안 섬
    let (mut m, mut seq) = ready();
    m.bbp_dead = true;
    let (s, ..) = run2(&mut m, &mut seq, 5_000);
    assert_eq!(s, InitStatus::Failed(InitFail::BbpDead));
    assert_eq!(InitFail::BbpDead.code(), 82);
    // 빠짐 → USB 실패
    let (mut m, mut seq) = ready();
    m.die_after = Some(m.ctl_n + 20);
    let (s, ..) = run2(&mut m, &mut seq, 5_000);
    assert!(matches!(s, InitStatus::Failed(InitFail::Usb(_))), "{s:?}");
    assert!(PROGRAM.len() > 40);
}
