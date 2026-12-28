// made in Kim.T.W. 수정일 : 2026-12-10
//! 인터럽트 컨트롤러 시험 (원본 `test_intc.cpp`; H8/510 설명서 5장).

use super::{handler, tcase, Board};
use crate::sc88::h8500::intc::irq;

tcase!(registers, {
    let mut b = Board::std();
    b.start_vectors(7);
    assert_eq!(b.rd8(0xFF00), 0x00); // IPRA
    assert_eq!(b.rd8(0xFF08), 0x00); // DTEA
    assert_eq!(b.rd8(0xFF1C), 0xFE); // NMICR
    assert_eq!(b.rd8(0xFF1D), 0xF0); // IRQCR
    assert_eq!(b.rd8(0xFF04), 0xFF); // 안 쓰는 레지스터
    b.wr8(0xFF00, 0xFF);
    assert_eq!(b.rd8(0xFF00), 0x77); // 비트 7 과 3 은 늘 0
    b.wr8(0xFF1C, 0x01);
    assert_eq!(b.rd8(0xFF1C), 0xFF);
    b.wr8(0xFF1D, 0x05);
    assert_eq!(b.rd8(0xFF1D), 0xF5);
    b.wr8(0xFF0B, 0xA5);
    assert_eq!(b.rd8(0xFF0B), 0xA5);
    assert_eq!(b.c.intc.level_of(irq::IRQ0), 7);
    assert_eq!(b.c.intc.level_of(irq::IRQ1), 7);
    assert!(b.c.intc.dtc_enabled(irq::ADI));
    assert!(!b.c.intc.dtc_enabled(irq::SCI2_ERI)); // ERI 는 DTE 비트가 없다

    // 명령으로 접근: MOV.B #H'53,@H'FF01:16 ; MOV.B @H'FF01:16,R1
    b.poke(0x0200, &[0x15, 0xFF, 0x01, 0x06, 0x53, 0x15, 0xFF, 0x01, 0x81]);
    b.c.cpu.regs.pc = 0x0200;
    b.step();
    b.step();
    assert_eq!(b.c.cpu.regs.r[1] & 0xFF, 0x53);
    assert_eq!(b.c.intc.level_of(irq::FRT1_ICI), 5);
    assert_eq!(b.c.intc.level_of(irq::FRT2_OCIB), 3);
});

tcase!(priority_levels, {
    let mut b = Board::std();
    b.start_vectors(0);
    b.wr8(0xFF01, 0x25); // FRT1 수준 2, FRT2 수준 5

    // 수준이 다른 요청 둘: 높은 쪽이 먼저.
    b.c.set_request(irq::FRT1_OCIA, true);
    b.c.set_request(irq::FRT2_FOVI, true);
    assert_eq!(b.wait_vector(200).0, 0x5E); // FRT2 FOVI
    assert_eq!(b.c.cpu.interrupt_mask(), 5);
    b.c.set_request(irq::FRT2_FOVI, false); // 핸들러가 깃발을 지운다
    // 주 루프로 돌아오면 수준 2 요청을 받는다.
    assert_eq!(b.wait_vector(200).0, 0x52);
    assert_eq!(b.c.cpu.interrupt_mask(), 2);
    b.c.set_request(irq::FRT1_OCIA, false);
    assert_eq!(b.wait_vector(100).0, 0);
});

// 지금 마스크와 같은 수준의 요청은 RTE 를 기다린다.
tcase!(mask_blocks_equal_level, {
    let mut b = Board::std();
    b.start_vectors(0);
    b.wr8(0xFF01, 0x05); // FRT2 수준 5
    b.wr8(0xFF02, 0x50); // 8비트 타이머 수준 5
    b.c.set_request(irq::FRT2_FOVI, true);
    assert_eq!(b.wait_vector(200).0, 0x5E);
    // FRT2 핸들러 안(마스크 5)에서 수준 5 타이머 요청은 보류.
    b.c.set_request(irq::TMR_CMIA, true);
    b.c.set_request(irq::FRT2_FOVI, false);
    b.step(); // RTE (마스크 0)
    assert_eq!(b.c.cpu.interrupt_mask(), 0);
    assert_eq!(b.c.cpu.exc_count, 1);
    b.step(); // RTE 다음 명령은 늘 실행 (2상태 NOP: 새 마스크는 아직 듣지 않음, 4.8.1 주)
    assert_eq!(b.c.cpu.exc_count, 1);
    b.step(); // 둘째 NOP, 그리고 타이머 인터럽트
    assert_eq!(b.c.cpu.exc_count, 2);
    assert_eq!(b.c.cpu.regs.pc, handler(0x60));
});

tcase!(same_level_ordering, {
    let mut b = Board::std();
    b.start_vectors(0);
    b.wr8(0xFF01, 0x05); // FRT2 수준 5
    b.wr8(0xFF02, 0x50); // 8비트 타이머 수준 5

    // 같은 수준의 두 모듈: 표 5-2 순서 (FRT2 가 8비트 타이머보다 먼저).
    b.c.set_request(irq::TMR_CMIB, true);
    b.c.set_request(irq::FRT2_ICI, true);
    assert_eq!(b.wait_vector(200).0, 0x58); // FRT2 ICI
    b.c.set_request(irq::FRT2_ICI, false);
    assert_eq!(b.wait_vector(200).0, 0x62); // 다음 TMR CMIB
    b.c.set_request(irq::TMR_CMIB, false);

    // 한 모듈 안: ICI > OCIA > OCIB > FOVI.
    b.c.set_request(irq::FRT2_FOVI, true);
    b.c.set_request(irq::FRT2_OCIB, true);
    b.c.set_request(irq::FRT2_OCIA, true);
    assert_eq!(b.wait_vector(200).0, 0x5A); // OCIA
    b.c.set_request(irq::FRT2_OCIA, false);
    assert_eq!(b.wait_vector(200).0, 0x5C); // OCIB
    b.c.set_request(irq::FRT2_OCIB, false);
    assert_eq!(b.wait_vector(200).0, 0x5E); // FOVI
    b.c.set_request(irq::FRT2_FOVI, false);

    // 수준 0 = 마스크 0 이어도 막힘.
    b.wr8(0xFF01, 0x00);
    b.c.set_request(irq::FRT2_ICI, true);
    assert_eq!(b.wait_vector(100).0, 0);
    // 나중에 수준을 올리면 지나간다.
    b.wr8(0xFF01, 0x01);
    assert_eq!(b.wait_vector(200).0, 0x58);
});

tcase!(irq_pins, {
    let mut b = Board::std();
    b.start_vectors(0);
    b.wr8(0xFF00, 0x63); // IRQ0 수준 6, IRQ1-3 수준 3

    // 꺼진 핀은 아무 일 없다.
    b.c.set_irq_pin(1, true);
    b.c.set_irq_pin(1, false);
    b.c.set_irq_pin(0, true);
    assert_eq!(b.wait_vector(50).0, 0);

    // IRQ1: 모서리 래치. 켜고 낮게 한 번 치면 받을 때까지 요청이 남는다.
    b.wr8(0xFF1D, 0x02);
    b.c.set_irq_pin(1, true);
    b.c.set_irq_pin(1, false);
    assert!(b.c.intc.request(irq::IRQ1));
    assert_eq!(b.wait_vector(200).0, 0x48);
    assert!(!b.c.intc.request(irq::IRQ1)); // 받으면 지워진다
    assert_eq!(b.wait_vector(100).0, 0); // 다시 걸리지 않음
    // 낮게 붙들고 있어도 다시 걸리지 않고, 새 하강 모서리면 걸린다.
    b.c.set_irq_pin(1, true);
    assert_eq!(b.wait_vector(200).0, 0x48);
    assert_eq!(b.wait_vector(100).0, 0);
    b.c.set_irq_pin(1, false);
    b.c.set_irq_pin(1, true);
    assert_eq!(b.wait_vector(200).0, 0x48);
    b.c.set_irq_pin(1, false);
    // 핀을 끄면 걸린 요청이 떨어진다.
    b.c.set_irq_pin(1, true);
    assert!(b.c.intc.request(irq::IRQ1));
    b.wr8(0xFF1D, 0x00);
    assert!(!b.c.intc.request(irq::IRQ1));
    b.c.set_irq_pin(1, false);

    // IRQ0: 수준 감지. 핀이 낮은 동안 RTE 뒤 또 받는다.
    b.wr8(0xFF1D, 0x01); // 핀 0 은 이미 낮음: 켜면 요청
    assert!(b.c.intc.request(irq::IRQ0));
    assert_eq!(b.wait_vector(200).0, 0x40);
    assert_eq!(b.wait_vector(200).0, 0x40);
    b.c.set_irq_pin(0, false);
    assert!(!b.c.intc.request(irq::IRQ0));
    b.run(50); // 지금 핸들러가 돌아오게 둔다
    assert_eq!(b.wait_vector(100).0, 0);
});

tcase!(nmi, {
    let mut b = Board::std();
    b.start_vectors(7); // 전부 마스크: NMI 만 지나간다
    b.c.set_nmi_pin(true);
    b.c.set_nmi_pin(false); // 하강 모서리 (NMIEG = 0)
    assert_eq!(b.wait_vector(200).0, 0x16);
    assert_eq!(b.c.cpu.interrupt_mask(), 7);
    assert_eq!(b.c.cpu.exc_count, 1);
    b.c.set_nmi_pin(true); // 상승 모서리: 무시
    assert_eq!(b.wait_vector(50).0, 0);
    b.wr8(0xFF1C, 0x01); // NMIEG = 1: 상승 모서리
    b.c.set_nmi_pin(false);
    assert_eq!(b.wait_vector(50).0, 0);
    b.c.set_nmi_pin(true);
    assert_eq!(b.wait_vector(200).0, 0x16);
    assert_eq!(b.c.cpu.exc_count, 2);
});

// DTE 비트가 켜진 원천은 DTC 받는 쪽이 있으면 그리로 간다.
tcase!(dte_routing, {
    let mut b = Board::std();
    b.start_vectors(0);
    b.wr8(0xFF01, 0x40); // FRT1 수준 4
    // DTE 비트가 없으면 CPU 가 맡는다.
    b.c.set_request(irq::FRT1_OCIA, true);
    assert_eq!(b.wait_vector(200).0, 0x52);
    b.c.set_request(irq::FRT1_OCIA, false);
    b.run(50);
    // DTE 비트가 있으면 칩의 DTC 가 받고 (레지스터 표는 0 그대로: 해롭지 않은 전송) CPU 는 방해받지 않는다.
    b.wr8(0xFF09, 0x20); // DTEB 비트 5: FRT1 OCIA -> DTC
    b.c.set_request(irq::FRT1_OCIA, true);
    assert_eq!(b.wait_vector(100).0, 0);
    assert!(b.c.dtc_transfers() >= 1);
    b.c.set_request(irq::FRT1_OCIA, false);
    // 대신 받는 쪽이 있으면 요청이 그리로 간다.
    b.c.set_fake_dtc(true);
    let exc = b.c.cpu.exc_count;
    b.c.set_request(irq::FRT1_OCIA, true);
    assert_eq!(b.wait_vector(100).0, 0);
    assert_eq!(b.c.intc.fake_calls, 1);
    assert_eq!(b.c.intc.fake_last, irq::FRT1_OCIA);
    assert_eq!(b.c.intc.fake_vec, 0x52 / 2);
    assert_eq!(b.c.cpu.exc_count, exc);
    // DTE 비트 없는 원천은 여전히 CPU 로 간다.
    b.c.set_request(irq::FRT1_OCIA, false);
    b.c.set_request(irq::FRT1_FOVI, true);
    assert_eq!(b.wait_vector(200).0, 0x56);
});
