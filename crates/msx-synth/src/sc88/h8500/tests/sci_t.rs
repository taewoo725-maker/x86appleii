// made in Kim.T.W. 수정일 : 2026-12-10
//! 직렬 통신 인터페이스 시험 (원본 `test_sci.cpp`; H8/510 설명서 13장).

use super::{tcase, Board};
use crate::sc88::h8500::intc::irq;
use crate::sc88::h8500::sci::*;

const SMR: u32 = 0xFEC8;
const BRR: u32 = 0xFEC9;
const SCR: u32 = 0xFECA;
const TDR: u32 = 0xFECB;
const SSR: u32 = 0xFECC;
const RDR: u32 = 0xFECD;
const BIT: u64 = 320; // BRR = 9, n = 0: 32 * 10 상태 = 10 MHz 에서 31250 baud
const FRAME: u64 = 10 * BIT; // 시작 + 데이터 8 + 정지 1

fn board() -> Board {
    let mut b = Board::std();
    b.start_vectors(0);
    b.wr8(0xFF02, 0x05); // SCI1 우선순위 5
    b.wr8(BRR, 9);
    b
}

/// SSR 을 읽고 주어진 깃발을 0 으로 쓴다 (지우는 절차).
fn clear_flags(b: &mut Board, flags: u8) {
    let s = b.rd8(SSR);
    b.wr8(SSR, s & !flags);
}

fn rx(b: &mut Board, byte: u8, fer: bool, per: bool) {
    b.c.sci_receive_byte(&mut b.h, 0, byte, fer, per);
}

tcase!(reset_values_and_reserved_bits, {
    let mut b = board();
    assert_eq!(b.rd8(SMR), 0x04);
    assert_eq!(b.rd8(SCR), 0x0C);
    assert_eq!(b.rd8(SSR), 0x87);
    assert_eq!(b.rd8(TDR), 0xFF);
    assert_eq!(b.rd8(RDR), 0x00);
    assert_eq!(b.rd8(0xFED1), 0xFF); // SCI2 BRR
    b.wr8(SMR, 0x00);
    assert_eq!(b.rd8(SMR), 0x04);
    b.wr8(SCR, 0x00);
    assert_eq!(b.rd8(SCR), 0x0C);
    b.wr8(SSR, 0xFF); // 깃발은 못 세운다
    assert_eq!(b.rd8(SSR), 0x87);
    b.wr8(RDR, 0x55);
    assert_eq!(b.rd8(RDR), 0x00);
    assert_eq!(b.c.sci[0].bit_states(), BIT);
    assert_eq!(b.c.sci[0].frame_states(), FRAME);
    b.wr8(SMR, SMR_PE | SMR_STOP | 0x01); // 패리티, 정지 2, phi/4
    assert_eq!(b.c.sci[0].frame_states(), 12 * 4 * BIT);
    b.wr8(SMR, SMR_CA | 0x02); // 동기식, phi/16
    assert_eq!(b.c.sci[0].frame_states(), 8 * 4 * 16 * (9 + 1));
});

// 두 바이트를 잇달아 보낸다: TDR 이 시프트 레지스터로 옮겨 가자마자 TDRE 가 1 로 돌아오고, 받는 쪽은 프레임 끝에 바이트를 보며,
// 두 프레임은 정확히 한 프레임 시간 떨어져 있다.
tcase!(transmit, {
    let mut b = board();
    b.wr8(SCR, SCR_TE); // 먼저 1 로 된 프레임 하나
    let t0 = b.now();
    b.wr8(TDR, 0x90);
    clear_flags(&mut b, SSR_TDRE); // TSR 이 예비 프레임으로 바쁨: TDRE 는 0 그대로
    assert!(b.rd8(SSR) & SSR_TDRE == 0);
    b.run(FRAME + 100); // 예비 프레임이 끝나 바이트가 TSR 로 옮겨 감
    assert!(b.rd8(SSR) & SSR_TDRE != 0);
    assert_eq!(b.h.sent.len(), 0);
    b.wr8(TDR, 0x3C);
    clear_flags(&mut b, SSR_TDRE);
    b.run(FRAME);
    assert_eq!(b.h.sent.len(), 1);
    assert_eq!(b.h.sent[0].0, 0x90);
    assert_eq!(b.h.sent[0].1 - t0, 2 * FRAME);
    assert!(b.rd8(SSR) & SSR_TDRE != 0); // 둘째 바이트는 경계에서 올라감
    b.run(FRAME);
    assert_eq!(b.h.sent.len(), 2);
    assert_eq!(b.h.sent[1].0, 0x3C);
    assert_eq!(b.h.sent[1].1 - b.h.sent[0].1, FRAME);
    // 그 뒤에는 쉰다: 더 보내지 않는다.
    b.run(3 * FRAME);
    assert_eq!(b.h.sent.len(), 2);
    // 7비트 모드는 윗비트를 가린다.
    b.wr8(SMR, SMR_CHR);
    b.wr8(TDR, 0xFF);
    clear_flags(&mut b, SSR_TDRE);
    b.run(FRAME);
    assert_eq!(b.h.sent.last().unwrap().0, 0x7F);
});

tcase!(txi_interrupt, {
    let mut b = board();
    b.wr8(SCR, SCR_TE);
    b.run(FRAME + 10);
    // TDRE 가 이미 1 일 때 TIE 를 켜면 바로 요청 (펌웨어는 보낼 데이터가 있을 때만 TIE 를 켠다).
    b.wr8(SCR, SCR_TE | SCR_TIE);
    assert_eq!(b.wait_vector(200).0, 0x6C); // SCI1 TXI
    b.wr8(TDR, 0x42);
    clear_flags(&mut b, SSR_TDRE); // TSR 쉼: 곧바로 올라가 TDRE 가 1 로 -> 또 TXI
    assert!(b.c.intc.request(irq::SCI1_TXI));
    b.wr8(SCR, SCR_TE); // TIE 끔: 요청이 떨어진다
    assert!(!b.c.intc.request(irq::SCI1_TXI));
});

// 받기: 호스트가 밀어 넣은 바이트는 한 프레임씩 떨어져 완료; RDRF 와 RXI;
// RDRF 가 아직 선 채 완료되는 바이트는 ORER 를 세우고 사라진다.
tcase!(receive_and_overrun, {
    let mut b = board();
    b.wr8(SCR, SCR_RE | SCR_RIE);
    let t0 = b.now();
    rx(&mut b, 0xF8, false, false);
    rx(&mut b, 0x90, false, false);
    rx(&mut b, 0x3C, false, false);
    assert!(b.rd8(SSR) & SSR_RDRF == 0);
    let (v, at) = b.wait_vector(2 * FRAME);
    assert_eq!(v, 0x6A); // RXI
    assert!(at >= t0 + FRAME && at <= t0 + FRAME + 40);
    assert_eq!(b.rd8(RDR), 0xF8);
    assert!(b.rd8(SSR) & SSR_RDRF != 0);
    // 제때 읽지 않음: 둘째 바이트는 넘치고 RDR 은 첫째를 지킨다.
    b.run(FRAME);
    assert!(b.rd8(SSR) & SSR_ORER != 0);
    assert_eq!(b.rd8(RDR), 0xF8);
    assert!(b.c.intc.request(irq::SCI1_ERI));
    // RDRF 와 ORER 를 지운다; 셋째 바이트가 그제야 들어온다.
    clear_flags(&mut b, SSR_RDRF | SSR_ORER);
    assert!(!b.c.intc.request(irq::SCI1_ERI));
    b.run(FRAME);
    assert_eq!(b.rd8(RDR), 0x3C);
    assert!(b.rd8(SSR) & SSR_RDRF != 0);
    assert_eq!(b.c.sci[0].rx_pending(), 0);
});

tcase!(receive_errors_and_disabled, {
    let mut b = board();
    // RE = 0: 프레임은 끝나지만 무시.
    rx(&mut b, 0x11, false, false);
    b.run(FRAME + 50);
    assert!(b.rd8(SSR) & SSR_RDRF == 0);
    assert_eq!(b.rd8(RDR), 0x00);
    // 프레이밍 오류: FER 서고 데이터 전송, RDRF 는 안 섬 (선 끊김 = 0 + FER).
    b.wr8(SCR, SCR_RE | SCR_RIE);
    rx(&mut b, 0x00, true, false);
    b.run(FRAME + 50);
    assert!(b.rd8(SSR) & SSR_FER != 0);
    assert!(b.rd8(SSR) & SSR_RDRF == 0);
    assert_eq!(b.rd8(RDR), 0x00);
    assert!(b.c.intc.request(irq::SCI1_ERI));
    clear_flags(&mut b, SSR_FER);
    // 패리티 오류는 패리티가 켜져 있을 때만 센다.
    rx(&mut b, 0x55, false, true);
    b.run(FRAME + 50);
    assert!(b.rd8(SSR) & SSR_PER == 0);
    assert!(b.rd8(SSR) & SSR_RDRF != 0);
    assert_eq!(b.rd8(RDR), 0x55);
    clear_flags(&mut b, SSR_RDRF);
    b.wr8(SMR, SMR_PE);
    rx(&mut b, 0xAA, false, true);
    b.run(11 * BIT + 50);
    assert!(b.rd8(SSR) & SSR_PER != 0);
    assert!(b.rd8(SSR) & SSR_RDRF == 0);
    assert_eq!(b.rd8(RDR), 0xAA);
    // 7비트 받기는 MSB 를 지운다.
    clear_flags(&mut b, SSR_PER);
    b.wr8(SMR, SMR_CHR);
    rx(&mut b, 0xC5, false, false);
    b.run(9 * BIT + 50);
    assert_eq!(b.rd8(RDR), 0x45);
});

// H8 코드로 쓴 폴링 루프: RDRF 를 기다려 바이트를 되돌려 보내고 RDRF 를 지운다.
tcase!(echo_program, {
    let mut b = board();
    b.poke(
        0x0100,
        &[
            0x15, 0xFE, 0xCC, 0x80, // L: MOV.B @H'FECC:16,R0 ; SSR
            0xA0, 0xF6, //    BTST.B #6,R0 ; RDRF
            0x27, 0xF8, //    BEQ L
            0x15, 0xFE, 0xCD, 0x81, //    MOV.B @H'FECD:16,R1 ; RDR
            0x15, 0xFE, 0xCB, 0x91, //    MOV.B R1,@H'FECB:16 ; TDR
            0x04, 0x3F, 0x50, //    AND.B #H'3F,R0 ; RDRF 와 TDRE 지우기 (둘 다 1 로 읽힘)
            0x15, 0xFE, 0xCC, 0x90, //    MOV.B R0,@H'FECC:16 ; SSR
            0x20, 0xE7, //    BRA L (25 바이트 뒤로)
        ],
    );
    b.c.invalidate_all();
    b.c.cpu.regs.pc = 0x0100;
    b.wr8(SCR, SCR_TE | SCR_RE);
    b.run(FRAME + 100); // 예비 프레임
    for c in [0x90u8, 0x3C, 0x7F] {
        rx(&mut b, c, false, false);
    }
    b.run(8 * FRAME);
    assert_eq!(b.h.sent.len(), 3);
    if b.h.sent.len() == 3 {
        assert_eq!(b.h.sent[0].0, 0x90);
        assert_eq!(b.h.sent[1].0, 0x3C);
        assert_eq!(b.h.sent[2].0, 0x7F);
    }
});
