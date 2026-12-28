// made in Kim.T.W. 수정일 : 2026-12-10
//! 8비트 타이머 시험 (원본 `test_tmr.cpp`; H8/510 설명서 11장).

use super::{tcase, Board};
use crate::sc88::h8500::cpu::IRQ_STATES_MIN;
use crate::sc88::h8500::tmr::*;

const TCR: u32 = 0xFEC0;
const TCSR: u32 = 0xFEC1;
const TCORA: u32 = 0xFEC2;
const TCORB: u32 = 0xFEC3;
const TCNT: u32 = 0xFEC4;

fn board() -> Board {
    let mut b = Board::std();
    b.start_vectors(0);
    b.wr8(0xFF02, 0x50); // 8비트 타이머 우선순위 5
    b
}

tcase!(registers, {
    let mut b = board();
    assert_eq!(b.rd8(TCR), 0x00);
    assert_eq!(b.rd8(TCSR), 0x10); // 비트 4 는 1 로 읽힘
    assert_eq!(b.rd8(TCORA), 0xFF);
    assert_eq!(b.rd8(TCORB), 0xFF);
    assert_eq!(b.rd8(TCNT), 0x00);
    b.wr8(TCSR, 0xEF); // 깃발은 못 세우고 OS 비트는 받는다
    assert_eq!(b.rd8(TCSR), 0x1F);
    // 멈춘 상태: 세지 않는다.
    b.run(2000);
    assert_eq!(b.rd8(TCNT), 0x00);
    assert_eq!(b.c.next_event_time(), u64::MAX);
});

tcase!(count_rates_and_overflow, {
    let mut b = board();
    b.wr8(TCR, 0x01); // phi/8
    b.run(800);
    assert_eq!(b.rd8(TCNT), (b.now() / 8) as u8);
    b.wr8(TCR, 0x03); // phi/1024
    let before = b.rd8(TCNT);
    b.run(1024 * 4);
    assert_eq!(b.rd8(TCNT).wrapping_sub(before), 4);
    // 넘침 인터럽트: phi/64 에서 TCNT = H'FC -> 4 카운트 (256 상태) 뒤 OVI.
    b.wr8(TCR, 0x02 | TCR_OVIE);
    b.wr8(TCNT, 0xFC);
    let (v, at) = b.wait_vector(600);
    assert_eq!(v, 0x64); // OVI
    assert!(at >= 256 - 64 + IRQ_STATES_MIN as u64); // 격자 정렬: 64 상태짜리 틱 4 개
    assert!(b.rd8(TCSR) & TCSR_OVF != 0);
    assert!(b.rd8(TCNT) < 8);
});

// 비교 일치 A 는 카운터를 지우고 (CCLR = 01) 인터럽트를 건다; 주기는 (TCORA + 1) 카운트.
tcase!(compare_match_a_periodic, {
    let mut b = board();
    b.wr8(TCORA, 9);
    b.wr8(TCR, 0x08 | 0x01 | TCR_CMIEA); // A 에서 지우기, phi/8, CMIA
    let (v1, t1) = b.wait_vector(400);
    assert_eq!(v1, 0x60); // CMIA
    assert!(b.rd8(TCSR) & TCSR_CMFA != 0);
    b.wr8(TCSR, 0x00); // 지우기 (읽기로 무장)
    assert!(b.rd8(TCSR) & TCSR_CMFA == 0);
    let (v2, t2) = b.wait_vector(400);
    assert_eq!(v2, 0x60);
    // 8 상태짜리 카운트 10 개 = 80 상태 간격 (핸들러 부담은 같음).
    assert!(t2 - t1 >= 80 - 8 && t2 - t1 <= 80 + 40);
    assert!(b.rd8(TCNT) <= 9);
});

// B 에서 지우는 비교 일치 B 와 출력 선택: A 에서 1, B 에서 0 은 설명서 11.5 견본의 펄스 파형.
tcase!(match_b_and_output, {
    let mut b = board();
    b.wr8(TCORA, 3);
    b.wr8(TCORB, 7);
    b.wr8(TCSR, 0x06); // OS: B -> 0, A -> 1
    b.wr8(TCR, 0x10 | 0x01); // B 에서 지우기, phi/8
    assert!(!b.c.tmr_output());
    // 일치 A (틱 4 = 상태 32) 직후, B (상태 64) 전까지 돌린다.
    b.run(40);
    assert!(b.c.tmr_output());
    assert!(b.rd8(TCSR) & TCSR_CMFA != 0);
    assert!(b.rd8(TCSR) & TCSR_CMFB == 0);
    b.run(40);
    assert!(!b.c.tmr_output());
    assert!(b.rd8(TCSR) & TCSR_CMFB != 0);
    assert!(b.rd8(TCNT) < 5); // 상태 64 에 지워졌고 그 뒤 몇 카운트 (run() 넘침)
    // A 와 B 가 동시에 일치: 토글이 "0 출력" 을 이긴다.
    b.wr8(TCR, 0x00);
    b.wr8(TCORA, 0x20);
    b.wr8(TCORB, 0x20);
    b.wr8(TCSR, 0x07); // B -> 0, A -> 토글
    b.wr8(TCNT, 0x20);
    b.wr8(TCR, 0x01);
    b.run(16);
    assert!(b.c.tmr_output());
});

tcase!(external_clock_and_reset, {
    let mut b = board();
    b.wr8(TCR, 0x18 | 0x05); // TMRI 에서 지우기, 바깥 상승 모서리
    b.run(500);
    assert_eq!(b.rd8(TCNT), 0);
    b.c.tmr_external_clock_edge(true);
    b.c.tmr_external_clock_edge(false); // 무시
    b.c.tmr_external_clock_edge(true);
    assert_eq!(b.rd8(TCNT), 2);
    b.wr8(TCR, 0x18 | 0x07); // 양쪽 모서리
    b.c.tmr_external_clock_edge(false);
    assert_eq!(b.rd8(TCNT), 3);
    b.c.tmr_external_reset_edge();
    assert_eq!(b.rd8(TCNT), 0);
});
