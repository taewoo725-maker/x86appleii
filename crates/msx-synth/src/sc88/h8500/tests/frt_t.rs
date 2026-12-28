// made in Kim.T.W. 수정일 : 2026-12-10
//! 16비트 자유 실행 타이머 시험 (원본 `test_frt.cpp`; H8/510 설명서 10장).

use super::{tcase, Board};
use crate::sc88::h8500::cpu::IRQ_STATES_MIN;
use crate::sc88::h8500::frt::*;
use crate::sc88::h8500::intc::irq;

const TCR: u32 = 0xFEA0;
const TCSR: u32 = 0xFEA1;
const FRC: u32 = 0xFEA2;
const OCRA: u32 = 0xFEA4;
const OCRB: u32 = 0xFEA6;
const ICR: u32 = 0xFEA8;

fn board() -> Board {
    let mut b = Board::std();
    b.start_vectors(0);
    b.wr8(0xFF01, 0x50); // FRT1 우선순위 5
    b
}

tcase!(registers_and_temp, {
    let mut b = board();
    assert_eq!(b.rd8(TCR), 0x00);
    assert_eq!(b.rd8(TCSR), 0x00);
    assert_eq!(b.rd16(OCRA), 0xFFFF);
    assert_eq!(b.rd16(OCRB), 0xFFFF);
    assert_eq!(b.rd16(ICR), 0x0000);
    // 워드 쓰기는 TEMP 를 거친다 (높은 바이트를 담아 두고 낮은 바이트가 확정).
    b.wr16(OCRA, 0x1234);
    assert_eq!(b.rd16(OCRA), 0x1234);
    // 높은 바이트만 쓰면 낮은 바이트가 올 때까지 바뀌지 않는다.
    b.wr8(OCRB, 0xAB);
    assert_eq!(b.rd16(OCRB), 0xFFFF);
    b.wr8(OCRB + 1, 0xCD);
    assert_eq!(b.rd16(OCRB), 0xABCD);
    // ICR 은 읽기 전용.
    b.wr16(ICR, 0x5555);
    assert_eq!(b.rd16(ICR), 0x0000);
    // FRC 읽기: 높은 바이트가 낮은 바이트를 TEMP 에 붙잡는다.
    b.wr16(FRC, 0x8001);
    assert_eq!(b.rd8(FRC), 0x80);
    assert_eq!(b.rd8(FRC + 1), 0x01);
    // TCSR 의 깃발 비트는 1 로 쓸 수 없다.
    b.wr8(TCSR, 0xFF);
    assert_eq!(b.rd8(TCSR), 0x0F);
});

// FRC 는 리셋부터 phi/4 격자로 센다: 400 상태 뒤 100, 사건 없이 (인터럽트 꺼짐).
tcase!(counting_and_prescalers, {
    let mut b = board();
    b.run(400); // 400 이상의 명령 경계에서 멈춘다
    assert!(b.now() >= 400 && b.now() < 410);
    assert_eq!(b.rd16(FRC), (b.now() / 4) as u16);
    assert_eq!(b.c.next_event_time(), u64::MAX);
    // phi/32 로 바꾼다: 320 상태 더 = 10 카운트.
    b.wr8(TCR, 0x02);
    let before = b.rd16(FRC);
    b.run(320);
    assert_eq!(b.rd16(FRC).wrapping_sub(before), 10);
    // FRT2 는 따로 phi/8.
    b.wr8(0xFEB0, 0x01);
    b.wr16(0xFEB2, 0);
    let started = b.now();
    b.run(800);
    assert_eq!(b.rd16(0xFEB2), (b.now() / 8 - started / 8) as u16); // phi/8 격자
});

// 카운터 지우기와 OCIA 가 있는 비교 일치 A: 일치 신호는 FRC == OCRA 다음 증가, 곧 상태 (OCRA + 1) * 4 에서.
tcase!(compare_match_clear_and_interrupt, {
    let mut b = board();
    b.wr16(OCRA, 99);
    b.wr8(TCSR, TCSR_CCLRA);
    b.wr8(TCR, TCR_OCIEA);
    let (v, at) = b.wait_vector(600);
    assert_eq!(v, 0x52); // FRT1 OCIA
    // 일치는 상태 400; 진입 (18) + MOV:I (3) + MOV.W 저장 (7) = 428 까지 핸들러 끝.
    let irq_min = IRQ_STATES_MIN as u64;
    assert!(at >= 400 + irq_min && at <= 400 + irq_min + 12);
    let now = b.now();
    assert!(b.c.frt_tcsr(0, now) & TCSR_OCFA != 0);
    // 카운터는 일치에서 0 부터 다시 시작.
    let frc = b.rd16(FRC);
    assert!(frc < 20);
    // 깃발을 지울 때까지(1 을 읽고 0 을 쓰기) 요청이 남는다.
    assert!(b.c.intc.request(irq::FRT1_OCIA));
    b.wr8(TCSR, TCSR_CCLRA); // 읽기 없이 쓰기: 지워지지 않음
    assert!(b.rd8(TCSR) & TCSR_OCFA != 0);
    b.wr8(TCSR, TCSR_CCLRA); // 위 읽기로 무장됨
    assert!(b.rd8(TCSR) & TCSR_OCFA == 0);
    assert!(!b.c.intc.request(irq::FRT1_OCIA));
    // 주기적: 다음 일치는 100 카운트 뒤.
    let (v2, at2) = b.wait_vector(600);
    assert_eq!(v2, 0x52);
    assert!(at2 > at && at2 - at <= 400 + 40);
});

tcase!(overflow_and_match_b, {
    let mut b = board();
    b.wr16(FRC, 0xFFF0);
    b.wr8(TCR, TCR_OVIE);
    let (v, at) = b.wait_vector(200);
    assert_eq!(v, 0x56); // 16 카운트 = 64 상태 뒤 FOVI
    assert!((64..=64 + 40).contains(&at));
    assert!(b.rd8(TCSR) & TCSR_OVF != 0);
    assert!(b.rd16(FRC) < 0x40);
    b.wr8(TCSR, 0); // OVF 지우기 (위 읽기로 무장)
    // OCRB 를 지금 카운트 + 50 에, 지우기 없음: FRC 는 그냥 지나간다.
    let target = b.rd16(FRC).wrapping_add(50);
    b.wr16(OCRB, target);
    b.wr8(TCR, TCR_OCIEB);
    let (v2, _) = b.wait_vector(400);
    assert_eq!(v2, 0x54); // OCIB
    assert!(b.rd8(TCSR) & TCSR_OCFB != 0);
    assert!(b.rd16(FRC) > target);
});

// 인터럽트가 꺼져 있는 동안 선 깃발은 켜는 즉시 요청한다.
tcase!(late_enable_and_lazy_flags, {
    let mut b = board();
    b.wr16(OCRA, 10);
    b.run(200); // 상태 44 의 일치는 인터럽트 꺼진 채 지나갔다
    assert_eq!(b.c.next_event_time(), u64::MAX);
    assert!(b.rd8(TCSR) & TCSR_OCFA != 0);
    assert!(!b.c.intc.request(irq::FRT1_OCIA));
    b.wr8(TCR, TCR_OCIEA);
    assert!(b.c.intc.request(irq::FRT1_OCIA));
    assert_eq!(b.wait_vector(100).0, 0x52);
});

tcase!(input_capture_and_external_clock, {
    let mut b = board();
    b.run(100); // FRC = 25
    b.c.frt_capture_edge(0, true); // IEDG = 0: 하강 모서리만
    assert!(b.rd8(TCSR) & TCSR_ICF == 0);
    b.c.frt_capture_edge(0, false);
    assert!(b.rd8(TCSR) & TCSR_ICF != 0);
    assert_eq!(b.rd16(ICR), 25);
    b.wr8(TCR, TCR_ICIE);
    assert_eq!(b.wait_vector(100).0, 0x50); // ICI
    // 바깥 클록: 세는 것은 시간이 아니라 펄스.
    b.wr8(TCR, 0x03);
    b.wr16(FRC, 0x0100);
    b.run(1000);
    assert_eq!(b.rd16(FRC), 0x0100);
    for _ in 0..5 {
        b.c.frt_external_clock_pulse(0);
    }
    assert_eq!(b.rd16(FRC), 0x0105);
    b.wr16(OCRA, 0x0106);
    b.wr8(TCSR, TCSR_CCLRA);
    b.c.frt_external_clock_pulse(0); // -> 0x0106
    b.c.frt_external_clock_pulse(0); // 일치: 지움
    assert_eq!(b.rd16(FRC), 0);
    assert!(b.rd8(TCSR) & TCSR_OCFA != 0);
});

// 출력 비교 핀은 켜져 있으면 일치 때 OLVL 을 따른다.
tcase!(output_compare_pins, {
    let mut b = board();
    b.wr16(OCRA, 20);
    b.wr8(TCSR, TCSR_OLVLA);
    b.wr8(TCR, TCR_OEA);
    assert!(!b.c.frt_output_a(0));
    b.run(200);
    assert!(b.c.frt_output_a(0));
});
