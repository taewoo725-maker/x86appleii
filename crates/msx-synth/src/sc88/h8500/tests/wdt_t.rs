// made in Kim.T.W. 수정일 : 2026-12-10
//! 감시 타이머 시험 (원본 `test_wdt.cpp`; H8/510 설명서 16장).

use super::{tcase, Board};
use crate::sc88::h8500::intc::irq;
use crate::sc88::h8500::wdt::*;

const TCSR: u32 = 0xFF10;
const TCNT: u32 = 0xFF11;
const RSTCSR_W: u32 = 0xFF1E;
const RSTCSR_R: u32 = 0xFF1F;

fn board() -> Board {
    let mut b = Board::std();
    b.start_vectors(0);
    b.wr8(0xFF00, 0x60); // IRQ0 / WDT 우선순위 6
    b
}

tcase!(register_protocol, {
    let mut b = board();
    assert_eq!(b.rd8(TCSR), 0x18);
    assert_eq!(b.rd8(TCNT), 0x00);
    assert_eq!(b.rd8(RSTCSR_R), 0x3F);
    // 바이트 쓰기는 무시.
    b.wr8(TCSR, 0xFF);
    b.wr8(TCNT, 0x55);
    assert_eq!(b.rd8(TCSR), 0x18);
    assert_eq!(b.rd8(TCNT), 0x00);
    // 워드 쓰기는 암호가 필요하다.
    b.wr16(TCSR, 0x1207); // 틀린 암호
    assert_eq!(b.rd8(TCSR), 0x18);
    b.wr16(TCSR, 0x5A55); // TCNT
    assert_eq!(b.rd8(TCNT), 0x55);
    assert_eq!(b.rd8(TCSR), 0x18);
    b.wr16(TCSR, 0xA5C7); // TCSR: OVF 는 못 세움; WT/IT, CKS 는 받음
    assert_eq!(b.rd8(TCSR), 0x5F);
    b.wr16(TCSR, 0xA500);
    assert_eq!(b.rd8(TCSR), 0x18);
    // RSTCSR: H'5A 로 RSTOE, H'A500 으로 WRST 지움.
    b.wr16(RSTCSR_W, 0x5AFF);
    assert_eq!(b.rd8(RSTCSR_R), 0x7F);
    b.wr16(RSTCSR_W, 0x5A00);
    assert_eq!(b.rd8(RSTCSR_R), 0x3F);
    // CPU 로: MOV.W #H'5A12,@H'FF10:16 은 한 워드로 닿아야 한다.
    b.poke(0x0200, &[0x1D, 0xFF, 0x10, 0x07, 0x5A, 0x12]);
    b.c.cpu.regs.pc = 0x0200;
    b.step();
    assert_eq!(b.rd8(TCNT), 0x12);
});

// 인터벌 모드: TME = 1, WT/IT = 0. phi/2 로 512 상태마다 넘쳐 OVF 를 지울 때까지 WDT 인터럽트 (벡터 H'42).
tcase!(interval_mode, {
    let mut b = board();
    b.wr16(TCSR, 0xA520); // TME, 인터벌, phi/2
    let (v, at) = b.wait_vector(1000);
    assert_eq!(v, 0x42);
    assert!((512..=512 + 40).contains(&at));
    assert!(b.rd8(TCSR) & TCSR_OVF != 0);
    assert!(b.c.intc.request(irq::WDT));
    // OVF 지우기: 1 로 읽고 (위에서) 0 쓰기.
    b.wr16(TCSR, 0xA520);
    assert!(b.rd8(TCSR) & TCSR_OVF == 0);
    assert!(!b.c.intc.request(irq::WDT));
    // 다음 넘침은 한 주기 뒤.
    let (v2, at2) = b.wait_vector(1000);
    assert_eq!(v2, 0x42);
    assert!(at2 - at >= 512 - 40 && at2 - at <= 512 + 40);
    // 타이머를 멈추면 카운터는 0 이 되어 멈춘다.
    b.wr16(TCSR, 0xA500);
    assert_eq!(b.rd8(TCNT), 0);
    b.run(2000);
    assert_eq!(b.rd8(TCNT), 0);
    assert_eq!(b.c.resets(), 1); // start() 의 리셋뿐
});

// 감시 모드: 넘치면 칩이 리셋되고 WRST 가 서서 리셋을 넘어 남는다; 프로그램은 리셋 벡터에서 다시 시작한다.
// 제때 TCNT 를 갱신 (H'00 쓰기) 하면 막을 수 있다.
tcase!(watchdog_mode, {
    let mut b = board();
    // 주 루프는 R1 을 계속 늘린다 -> 아무것도 갱신하지 않으면 리셋이 나야 한다.
    b.poke(0x0100, &[0xA9, 0x08, 0x20, 0xFC]); // ADD:Q.W #1,R1 ; BRA -4
    b.c.invalidate_all();
    b.wr16(TCSR, 0xA560); // TME, 감시 모드, phi/2
    assert_eq!(b.c.resets(), 1);
    b.run(600);
    assert_eq!(b.c.resets(), 2);
    assert_eq!(b.rd8(RSTCSR_R) & RST_WRST, RST_WRST);
    assert_eq!(b.rd8(TCSR), 0x18); // TCSR 다시 초기화: 타이머 멈춤
    assert_eq!(b.c.cpu.regs.pc & 0xFFFC, 0x0100); // 벡터에서 다시 시작
    assert_eq!(b.c.cpu.interrupt_mask(), 7);
    // 소프트웨어가 WRST 를 지운다.
    b.wr16(RSTCSR_W, 0xA500);
    assert_eq!(b.rd8(RSTCSR_R) & RST_WRST, 0);
    // 카운터를 갱신하면 감시견이 조용하다.
    b.wr16(TCSR, 0xA560);
    for _ in 0..10 {
        b.run(300);
        b.wr16(TCSR, 0x5A00);
    }
    assert_eq!(b.c.resets(), 2);
});
