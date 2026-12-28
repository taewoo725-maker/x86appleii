// made in Kim.T.W. 수정일 : 2026-12-10
//! CPU 실행·시간 시험 (원본 `test_cpu.cpp`). 값은 모두 원본 그대로.

use super::{tcase, Board};
use crate::sc88::h8500::cpu::*;
use crate::sc88::h8500::{BusClass, ChipModel};

/// 64 KB 16비트 2상태 RAM 에 벡터·코드·데이터가 다 들어 있는 H8/510 비슷한 시스템.
fn sys_with(model: ChipModel, mode: u8) -> Board {
    let mut b = Board::bare(model, mode);
    b.c.map_memory(0x0000, 0x10000, BusClass::W16S2, 0);
    b.c.set_noexec(0xFE80, 0x180, false); // 원본 System 은 칩 없이 버스만 있어 실행 금지가 없다
    b
}

fn sys() -> Board {
    sys_with(ChipModel::H8_510, 2)
}

fn start(s: &mut Board, pc: u16) {
    s.start(pc, 0xFE00);
}

tcase!(reset_and_nop, {
    let mut s = sys();
    s.poke(0x0100, &[0x00, 0x00]);
    start(&mut s, 0x0100);
    assert_eq!(s.c.cpu.regs.pc, 0x0100);
    assert_eq!(s.c.cpu.interrupt_mask(), 7);
    assert_eq!(s.step(), 2); // NOP: 2 상태
    assert_eq!(s.c.cpu.regs.pc, 0x0101);
});

// 설명서 2.6.5 예 1: 16비트 2상태 메모리의 ADD.W @R0,R1 은 짝수 주소 6, 홀수 주소 5 상태.
tcase!(add_timing_parity, {
    let mut s = sys();
    s.poke(0x0100, &[0xD8, 0x21]);
    s.poke(0x0201, &[0xD8, 0x21]);
    s.poke16(0x0300, 0x1234);
    start(&mut s, 0x0100);
    s.c.cpu.regs.r[0] = 0x0300;
    s.c.cpu.regs.r[1] = 0x0001;
    assert_eq!(s.step(), 6);
    assert_eq!(s.c.cpu.regs.r[1], 0x1235);

    start(&mut s, 0x0201);
    s.c.cpu.regs.r[0] = 0x0300;
    s.c.cpu.regs.r[1] = 0x0001;
    assert_eq!(s.step(), 5);
});

// 설명서 2.6.5 예 2: 스택이 8비트 3상태 영역인 JSR @R0: 9 + 0 + 2*2 = 13 (짝수), 14 (홀수).
tcase!(jsr_timing_slow_stack, {
    let mut s = sys();
    s.c.map_memory(0xC000, 0x1000, BusClass::W8S3, 0);
    s.poke(0x0100, &[0x11, 0xD8]);
    s.poke(0x0201, &[0x11, 0xD8]);
    s.start(0x0100, 0xC800);
    s.c.cpu.regs.r[0] = 0x2000;
    assert_eq!(s.step(), 13);
    assert_eq!(s.c.cpu.regs.pc, 0x2000);
    assert_eq!(s.c.cpu.regs.r[7], 0xC7FE);
    assert_eq!(s.peek16(0xC7FE), 0x0102);

    s.start(0x0201, 0xC800);
    s.c.cpu.regs.r[0] = 0x2000;
    assert_eq!(s.step(), 14);
});

// 설명서 2.6.5 예 3: 8비트 3상태 영역에서 가져온 명령, 피연산자는 16비트 2상태: 5 + 2*(1+1) = 9.
tcase!(fetch_from_slow_bus, {
    let mut s = sys();
    s.c.map_memory(0x9000, 0x1000, BusClass::W8S3, 0);
    s.poke(0x9002, &[0xD8, 0x21]); // ADD.W @R0,R1 at H'9002
    start(&mut s, 0x9002);
    s.c.cpu.regs.r[0] = 0x0300;
    assert_eq!(s.step(), 9);
});

// 대기 상태: 3상태 영역의 피연산자에 접근마다 대기 2.
tcase!(wait_states, {
    let mut s = sys();
    s.c.map_memory(0xA000, 0x1000, BusClass::W16S3, 2);
    s.poke(0x0100, &[0xD8, 0x21]); // ADD.W @R0,R1
    start(&mut s, 0x0100);
    s.c.cpu.regs.r[0] = 0xA000;
    // 5 + 1 (짝수) + I/2 (16비트 3상태 워드: 1) + 대기 2 * 버스 1번 = 9
    assert_eq!(s.step(), 9);
});

tcase!(flags_and_alu, {
    let mut s = sys();
    s.poke(
        0x0100,
        &[
            0x50, 0x7F, // MOV:E #H'7F,R0
            0x04, 0x01, 0x20, // ADD.B #1,R0 -> H'80, N=1 V=1
            0x40, 0x80, // CMP:E #H'80,R0 -> Z=1
            0xA0, 0x11, // EXTS R0 -> H'FF80, N=1
            0x0C, 0x00, 0x80, 0x30, // SUB.W #H'0080,R0 -> H'FF00
            0xA8, 0x1A, // SHLL.W R0 -> H'FE00, C=1
        ],
    );
    start(&mut s, 0x0100);
    s.step();
    assert_eq!(s.c.cpu.regs.r[0] & 0xFF, 0x7F);
    s.step();
    assert_eq!(s.c.cpu.regs.r[0] & 0xFF, 0x80);
    assert!(s.c.cpu.regs.sr & SR_N != 0);
    assert!(s.c.cpu.regs.sr & SR_V != 0);
    assert!(s.c.cpu.regs.sr & SR_C == 0);
    s.step();
    assert!(s.c.cpu.regs.sr & SR_Z != 0);
    s.step();
    assert_eq!(s.c.cpu.regs.r[0], 0xFF80);
    s.step();
    assert_eq!(s.c.cpu.regs.r[0], 0xFF00);
    s.step();
    assert_eq!(s.c.cpu.regs.r[0], 0xFE00);
    assert!(s.c.cpu.regs.sr & SR_C != 0);
});

// EA 덧붙임과 숫자가 같이 오는 메모리 목적지 형식.
tcase!(memory_immediates, {
    let mut s = sys();
    s.poke(
        0x0100,
        &[
            0xE0, 0x10, 0x07, 0x12, 0x34, // MOV.B #H'34,@(H'10,R0)
            0xF8, 0x00, 0x20, 0x07, 0xAB, 0xCD, // MOV.W #H'ABCD,@(H'20,R0)
            0xF8, 0x00, 0x20, 0x05, 0xAB, 0xCD, // CMP.W #H'ABCD,@(H'20,R0) -> Z=1
            0xE8, 0x20, 0x0D, // ADD:Q.W #-2,@(H'20,R0) -> H'ABCB
            0x1D, 0x20, 0x00, 0x06, 0xFF, // MOV.W #H'FF,@H'2000:16
            0xD0, 0xC7, // BSET.B #7,@R0
            0xD0, 0xF7, // BTST.B #7,@R0 -> Z=0
        ],
    );
    start(&mut s, 0x0100);
    s.c.cpu.regs.r[0] = 0x1000;
    s.step();
    assert_eq!(s.peek8(0x1010), 0x34);
    s.step();
    assert_eq!(s.peek16(0x1020), 0xABCD);
    s.step();
    assert!(s.c.cpu.regs.sr & SR_Z != 0);
    s.step();
    assert_eq!(s.peek16(0x1020), 0xABCB);
    s.step();
    assert_eq!(s.peek16(0x2000), 0xFFFF);
    s.poke(0x1000, &[0x01]);
    s.step();
    assert_eq!(s.peek8(0x1000), 0x81);
    assert!(s.c.cpu.regs.sr & SR_Z != 0); // BSET 전에 비트가 0
    s.step();
    assert!(s.c.cpu.regs.sr & SR_Z == 0);
});

// 설명서의 SCB/F 반복: 10 번 돌고 R1 = 10.
tcase!(scb_loop, {
    let mut s = sys();
    s.poke(
        0x0100,
        &[
            0x58, 0x00, 0x09, // MOV:I #9,R0
            0xA9, 0x13, // CLR.W R1
            0xA9, 0x08, // LO: ADD:Q.W #1,R1
            0x01, 0xB8, 0xFB, // SCB/F R0,LO (disp -5)
            0x00, // NOP
        ],
    );
    start(&mut s, 0x0100);
    let mut guard = 0;
    while s.c.cpu.regs.pc != 0x010A && guard < 100 {
        s.step();
        guard += 1;
    }
    assert_eq!(s.c.cpu.regs.r[1], 10);
    assert_eq!(s.c.cpu.regs.r[0], 0xFFFF);
});

tcase!(stack_ops, {
    let mut s = sys();
    s.poke(
        0x0100,
        &[
            0x12, 0x0F, // STM (R0-R3),@-SP
            0xA8, 0x13, 0xA9, 0x13, 0xAA, 0x13, 0xAB, 0x13, // CLR.W R0..R3
            0x02, 0x0F, // LDM @SP+,(R0-R3)
            0x17, 0xFC, // LINK FP,#-4
            0x0F, // UNLK FP
            0x18, 0x02, 0x00, // JSR @H'0200:16
        ],
    );
    s.poke(0x0200, &[0x14, 0x02]); // RTD #2
    s.start(0x0100, 0xF000);
    for (i, r) in s.c.cpu.regs.r.iter_mut().take(4).enumerate() {
        *r = 0x1111 * (i as u16 + 1);
    }
    let stm_states = s.step();
    assert_eq!(stm_states, 6 + 3 * 4); // 6 + 3n (EA 열이 없어 짝홀 보정 없음)
    assert_eq!(s.c.cpu.regs.r[7], 0xEFF8);
    assert_eq!(s.peek16(0xEFF8), 0x1111);
    assert_eq!(s.peek16(0xEFFE), 0x4444);
    for _ in 0..4 {
        s.step();
    }
    assert_eq!(s.c.cpu.regs.r[2], 0);
    let ldm_states = s.step();
    assert_eq!(ldm_states, 6 + 4 * 4);
    assert_eq!(s.c.cpu.regs.r[7], 0xF000);
    assert_eq!(s.c.cpu.regs.r[3], 0x4444);
    s.c.cpu.regs.r[6] = 0xABCD;
    s.step(); // LINK
    assert_eq!(s.c.cpu.regs.r[6], 0xEFFE);
    assert_eq!(s.c.cpu.regs.r[7], 0xEFFA);
    assert_eq!(s.peek16(0xEFFE), 0xABCD);
    s.step(); // UNLK
    assert_eq!(s.c.cpu.regs.r[6], 0xABCD);
    assert_eq!(s.c.cpu.regs.r[7], 0xF000);
    s.c.cpu.regs.r[7] = 0xEFFE; // 인자 워드를 밀어 넣은 셈
    s.step(); // JSR
    assert_eq!(s.c.cpu.regs.pc, 0x0200);
    assert_eq!(s.peek16(0xEFFC), 0x0112);
    s.step(); // RTD #2
    assert_eq!(s.c.cpu.regs.pc, 0x0112);
    assert_eq!(s.c.cpu.regs.r[7], 0xF000);
});

tcase!(trapa_and_rte, {
    let mut s = sys();
    s.poke16(0x0028, 0x0400); // TRAPA #4 벡터 (최소 모드: H'0028)
    s.poke(0x0100, &[0x08, 0x14, 0x00]); // TRAPA #4 ; NOP
    s.poke(0x0400, &[0x0A]); // RTE
    s.start(0x0100, 0xF000);
    s.c.cpu.regs.sr |= SR_T; // 추적을 켜서 저장되고 지워지는지 본다
    let t = s.step();
    assert_eq!(t, 17);
    assert_eq!(s.c.cpu.regs.pc, 0x0400);
    assert_eq!(s.c.cpu.regs.r[7], 0xEFFC);
    assert_eq!(s.peek16(0xEFFC) & SR_T, SR_T); // 저장된 SR 에 T
    assert_eq!(s.peek16(0xEFFE), 0x0102); // 돌아올 주소
    assert!(s.c.cpu.regs.sr & SR_T == 0);
    s.step(); // RTE
    assert_eq!(s.c.cpu.regs.pc, 0x0102);
    assert!(s.c.cpu.regs.sr & SR_T != 0);
    assert_eq!(s.c.cpu.regs.r[7], 0xF000);
});

// 추적: T 가 서 있으면 명령마다 추적 예외. RTE 자체는 추적되지 않는다 (설명서 4.8.1).
tcase!(trace, {
    let mut s = sys();
    s.poke16(0x0012, 0x0400); // 추적 벡터
    s.poke(0x0100, &[0x00, 0x00, 0x00]); // NOP NOP NOP
    s.poke(0x0400, &[0x0A]); // RTE
    s.start(0x0100, 0xF000);
    s.c.cpu.regs.sr |= SR_T;
    s.step(); // NOP + 추적 예외
    assert_eq!(s.c.cpu.regs.pc, 0x0400);
    assert_eq!(s.c.cpu.exc_count, 1);
    assert!(s.c.cpu.regs.sr & SR_T == 0);
    s.step(); // RTE 는 T 를 되돌리고 자기 경계에서는 추적 없음
    assert_eq!(s.c.cpu.regs.pc, 0x0101);
    assert_eq!(s.c.cpu.exc_count, 1);
    assert!(s.c.cpu.regs.sr & SR_T != 0);
    s.step(); // RTE 다음 NOP: 실행하고 추적
    assert_eq!(s.c.cpu.regs.pc, 0x0400);
    assert_eq!(s.c.cpu.exc_count, 2);
    assert_eq!(s.peek16(0xEFFE), 0x0102); // 돌아올 주소 = 추적된 NOP 다음 명령
});

tcase!(interrupt, {
    let mut s = sys();
    s.poke16(0x0040, 0x0500); // IRQ0 벡터 (최소 모드 H'0040)
    s.poke(0x0100, &[0x00, 0x00, 0x00]);
    s.poke(0x0500, &[0x0A]);
    s.start(0x0100, 0xF000);
    s.c.cpu.regs.sr &= !SR_MASK_BITS; // 마스크 0
    s.c.cpu_set_irq(3, 32);
    let t = s.step(); // NOP, 명령이 끝나면 인터럽트
    assert_eq!(t, 2 + IRQ_STATES_MIN);
    assert!(s.c.cpu.irq_taken);
    assert_eq!(s.c.cpu.regs.pc, 0x0500);
    assert_eq!(s.c.cpu.interrupt_mask(), 3);
    assert_eq!(s.peek16(0xEFFE), 0x0101);
    s.c.cpu_set_irq(0, 0);
    s.step(); // RTE
    assert_eq!(s.c.cpu.regs.pc, 0x0101);
    assert_eq!(s.c.cpu.interrupt_mask(), 0);

    // 마스크된 인터럽트는 받지 않는다.
    s.c.cpu.regs.sr |= SR_MASK_BITS;
    s.c.cpu_set_irq(5, 32);
    s.step();
    assert!(!s.c.cpu.irq_taken);
    assert_eq!(s.c.cpu.regs.pc, 0x0102);
});

// 마스크를 푸는 LDC 뒤: 다음 명령이 먼저 실행된 다음 인터럽트 (H8/510 설명서 4.8.1).
tcase!(irq_deferred_after_ldc, {
    let mut s = sys();
    s.poke16(0x0040, 0x0500);
    s.poke(
        0x0100,
        &[
            0x0C, 0x00, 0x00, 0x88, // LDC.W #H'0000,SR (마스크 0)
            0x58, 0x00, 0x01, // MOV:I #1,R0 (3 상태; 인터럽트 전에 실행돼야 함)
            0x58, 0x00, 0x02, // MOV:I #2,R0 (인터럽트 전에 실행되면 안 됨)
        ],
    );
    s.poke(0x0500, &[0x0A]);
    s.start(0x0100, 0xF000);
    s.c.cpu_set_irq(3, 32); // 걸려 있지만 마스크됨 (리셋 뒤 수준 7)
    s.step(); // LDC
    assert!(!s.c.cpu.irq_taken);
    assert_eq!(s.c.cpu.regs.pc, 0x0104);
    s.step(); // MOV:I #1 다음 인터럽트
    assert!(s.c.cpu.irq_taken);
    assert_eq!(s.c.cpu.regs.r[0], 1);
    assert_eq!(s.c.cpu.regs.pc, 0x0500);
    assert_eq!(s.peek16(0xEFFE), 0x0107);
});

// 새 마스크는 LDC 뒤 세 번째 상태에 듣는다: 2상태 NOP 으로는 모자라 한 명령 더 기다린다.
tcase!(irq_mask_delay_after_ldc, {
    let mut s = sys();
    s.poke16(0x0040, 0x0500);
    s.poke(
        0x0100,
        &[
            0x0C, 0x00, 0x00, 0x88, // LDC.W #H'0000,SR
            0x00, // NOP (2 상태)
            0x50, 0x01, // MOV:E #1,R0 (이것도 실행)
            0x50, 0x02, // MOV:E #2,R0 (인터럽트 뒤)
        ],
    );
    s.poke(0x0500, &[0x0A]);
    s.start(0x0100, 0xF000);
    s.c.cpu_set_irq(3, 32);
    s.step(); // LDC
    s.step(); // NOP: 마스크가 아직 듣지 않음
    assert!(!s.c.cpu.irq_taken);
    assert_eq!(s.c.cpu.regs.pc, 0x0105);
    s.step(); // MOV:E #1, 그리고 인터럽트
    assert!(s.c.cpu.irq_taken);
    assert_eq!(s.c.cpu.regs.r[0] & 0xFF, 1);
    assert_eq!(s.peek16(0xEFFE), 0x0107);
    // 한참 뒤에 오는 인터럽트는 묵은 지연 상태에 영향받지 않는다.
    s.c.cpu_set_irq(0, 0);
    s.step(); // RTE
    s.step(); // MOV:E #2
    s.c.cpu_set_irq(3, 32);
    s.step();
    assert!(s.c.cpu.irq_taken);
});

// @-SP / @SP+ 의 바이트 접근은 워드 접근이다: SP 는 2 움직이고 바이트는 워드 칸의 홀수 쪽.
tcase!(stack_byte_odd_lane, {
    let mut s = sys();
    s.poke(
        0x0100,
        &[
            0x50, 0x5A, // MOV:E #H'5A,R0
            0xB7, 0x90, // MOV.B R0,@-R7
            0xC7, 0x81, // MOV.B @R7+,R1
        ],
    );
    s.start(0x0100, 0x0202);
    s.step();
    s.step();
    assert_eq!(s.c.cpu.regs.r[7], 0x0200);
    assert_eq!(s.peek8(0x0201), 0x5A);
    assert_eq!(s.peek8(0x0200), 0x00);
    s.step();
    assert_eq!(s.c.cpu.regs.r[1] & 0xFF, 0x5A);
    assert_eq!(s.c.cpu.regs.r[7], 0x0202);
});

// 스택을 거치는 LDC.B/STC.B: EP 는 EP:DP 쌍을 옮기고 다른 레지스터는 양쪽 바이트에 쓰고 홀수 쪽에서 읽는다.
tcase!(ldc_stc_stack_pair, {
    let mut s = sys();
    s.poke(
        0x0100,
        &[
            0xB7, 0x9C, // STC.B EP,@-SP
            0xC7, 0x8C, // LDC.B @SP+,EP
            0xB7, 0x9D, // STC.B DP,@-SP
            0xC7, 0x8D, // LDC.B @SP+,DP
        ],
    );
    s.start(0x0100, 0x0400);
    s.c.cpu.regs.ep = 0x12;
    s.c.cpu.regs.dp = 0x34;
    s.step(); // STC.B EP
    assert_eq!(s.c.cpu.regs.r[7], 0x03FE);
    assert_eq!(s.peek16(0x03FE), 0x1234);
    s.c.cpu.regs.ep = 0;
    s.c.cpu.regs.dp = 0;
    s.step(); // LDC.B EP
    assert_eq!(s.c.cpu.regs.r[7], 0x0400);
    assert_eq!(s.c.cpu.regs.ep, 0x12);
    assert_eq!(s.c.cpu.regs.dp, 0x34);
    s.c.cpu.regs.dp = 0x56;
    s.step(); // STC.B DP: 두 바이트에 같은 값
    assert_eq!(s.peek16(0x03FE), 0x5656);
    s.poke16(0x03FE, 0x1278);
    s.step(); // LDC.B DP: 홀수 쪽, EP 는 그대로
    assert_eq!(s.c.cpu.regs.dp, 0x78);
    assert_eq!(s.c.cpu.regs.ep, 0x12);
});

// 바이트 제어 레지스터의 워드 형식 (설명서는 "불가"라 했지만 펌웨어가 쓴다).
tcase!(control_register_word_forms, {
    let mut s = sys();
    s.poke(
        0x0100,
        &[
            0x0C, 0x00, 0x03, 0x8D, // LDC.W #H'0003,DP -> DP = 3
            0xA8, 0x9D, // STC.W DP,R0 -> R0 = H'0303
            0x0C, 0x12, 0x34, 0x8C, // LDC.W #H'1234,EP -> EP = H'12, DP = H'34
            0xA9, 0x9C, // STC.W EP,R1 -> R1 = H'1234
            0x04, 0x07, 0x8D, // LDC.B #7,DP -> DP = 7, EP 그대로
        ],
    );
    start(&mut s, 0x0100);
    assert_eq!(s.step(), 6); // LDC.W #xx:16: 6 상태
    assert_eq!(s.c.cpu.regs.dp, 3);
    s.step();
    assert_eq!(s.c.cpu.regs.r[0], 0x0303);
    s.step();
    assert_eq!(s.c.cpu.regs.ep, 0x12);
    assert_eq!(s.c.cpu.regs.dp, 0x34);
    s.step();
    assert_eq!(s.c.cpu.regs.r[1], 0x1234);
    assert_eq!(s.step(), 4); // LDC.B #xx:8: 4 상태
    assert_eq!(s.c.cpu.regs.dp, 7);
    assert_eq!(s.c.cpu.regs.ep, 0x12);
});

// ADDX 의 Z 는 끈적임 (이전 Z 이고 결과 0), SUBX 는 아니다.
tcase!(addx_subx_zero_flag, {
    let mut s = sys();
    s.poke(
        0x0100,
        &[
            0xA9, 0xA0, // ADDX.W R1,R0
            0xA9, 0xB0, // SUBX.W R1,R0
        ],
    );
    start(&mut s, 0x0100);
    s.c.cpu.regs.r[0] = 0xFFFF;
    s.c.cpu.regs.r[1] = 0x0001;
    s.c.cpu.regs.sr &= !(SR_Z | SR_C); // 앞서 Z = 0
    s.step(); // 0xFFFF + 1 = 0 올림 있지만 Z 는 0 그대로
    assert_eq!(s.c.cpu.regs.r[0], 0);
    assert!(s.c.cpu.regs.sr & SR_Z == 0);
    assert!(s.c.cpu.regs.sr & SR_C != 0);
    s.c.cpu.regs.r[0] = 0x0002;
    s.c.cpu.regs.r[1] = 0x0001; // 2 - 1 - C(1) = 0 -> Z = 1 (앞서 Z = 0 이었어도)
    s.step();
    assert_eq!(s.c.cpu.regs.r[0], 0);
    assert!(s.c.cpu.regs.sr & SR_Z != 0);
});

tcase!(swap_and_bit_number_flags, {
    let mut s = sys();
    s.poke(
        0x0100,
        &[
            0xA0, 0x10, // SWAP R0
            0xA0, 0x10, // SWAP R0
            0xA1, 0xF9, // BTST.B #9,R1 -> 바이트 밖 비트: Z = 1
            0xA1, 0xC9, // BSET.B #9,R1 -> 바이트에 영향 없음
            0xA1, 0xF1, // BTST.B #1,R1 -> Z = 0
        ],
    );
    start(&mut s, 0x0100);
    s.c.cpu.regs.r[0] = 0x0080;
    s.step(); // -> H'8000: N 은 워드 결과에서
    assert_eq!(s.c.cpu.regs.r[0], 0x8000);
    assert!(s.c.cpu.regs.sr & SR_N != 0);
    assert!(s.c.cpu.regs.sr & SR_Z == 0);
    s.step(); // -> H'0080
    assert!(s.c.cpu.regs.sr & SR_N == 0);
    s.c.cpu.regs.r[1] = 0xFFFF;
    s.step();
    assert!(s.c.cpu.regs.sr & SR_Z != 0);
    s.step();
    assert_eq!(s.c.cpu.regs.r[1], 0xFFFF);
    s.step();
    assert!(s.c.cpu.regs.sr & SR_Z == 0);
});

tcase!(divxu_zero_divide, {
    let mut s = sys();
    s.poke16(0x0006, 0x0600); // 0 나누기 벡터
    s.poke(0x0100, &[0xA1, 0xB8]); // DIVXU.B R1,R0
    s.start(0x0100, 0xF000);
    s.c.cpu.regs.r[0] = 0x1234;
    s.c.cpu.regs.r[1] = 0;
    let t = s.step();
    assert_eq!(t, 20);
    assert_eq!(s.c.cpu.regs.pc, 0x0600);
    assert!(s.c.cpu.regs.sr & SR_Z != 0);
    assert_eq!(s.peek16(0xEFFE), 0x0102);
});

tcase!(divxu_and_mulxu, {
    let mut s = sys();
    s.poke(
        0x0100,
        &[
            0xA1, 0xB8, // DIVXU.B R1,R0 0x1234 / 0x10 -> q=0x123 넘침 -> V=1, R0 그대로, 20-12 = 8 상태
            0xA1, 0xB8, // DIVXU.B R1,R0 0x0234 / 0x10 -> q=0x23 r=4 -> R0 = 0x0423
            0xA1, 0xA8, // MULXU.B R1,R0 0x23 * 0x10 = 0x0230
            0xAB, 0xB8, // DIVXU.W R3,R0 R0:R1 = 0x0230_0000 / 0x0100 = 0x00023000 넘침
        ],
    );
    start(&mut s, 0x0100);
    s.c.cpu.regs.r[0] = 0x1234;
    s.c.cpu.regs.r[1] = 0x0010;
    assert_eq!(s.step(), 8);
    assert!(s.c.cpu.regs.sr & SR_V != 0);
    assert_eq!(s.c.cpu.regs.r[0], 0x1234);
    s.c.cpu.regs.r[0] = 0x0234;
    assert_eq!(s.step(), 20);
    assert_eq!(s.c.cpu.regs.r[0], 0x0423);
    assert!(s.c.cpu.regs.sr & SR_V == 0);
    s.step();
    assert_eq!(s.c.cpu.regs.r[0], 0x0230);
    s.c.cpu.regs.r[1] = 0;
    s.c.cpu.regs.r[3] = 0x0100;
    assert_eq!(s.step(), 26 - 18);
    assert!(s.c.cpu.regs.sr & SR_V != 0);
});

tcase!(max_mode_pjsr, {
    let mut s = sys_with(ChipModel::H8_510, 4);
    s.c.map_memory(0x010000, 0x10000, BusClass::W16S2, 0);
    s.poke(0x0000, &[0x00, 0x00, 0x01, 0x00]); // 리셋 벡터: CP=0, PC=H'0100
    s.poke(0x0100, &[0x03, 0x01, 0x20, 0x00]); // PJSR @H'012000
    s.poke(0x012000, &[0x11, 0x19]); // PRTS
    s.c.invalidate_all();
    s.c.cpu_reset(&mut s.h);
    s.c.cpu.regs.r[7] = 0xF000;
    s.c.cpu.regs.tp = 0;
    assert!(s.c.max_mode());
    assert_eq!(s.c.cpu.regs.pc, 0x0100);
    assert_eq!(s.step(), 15);
    assert_eq!(s.c.cpu.regs.cp, 1);
    assert_eq!(s.c.cpu.regs.pc, 0x2000);
    assert_eq!(s.c.cpu.regs.r[7], 0xEFFC);
    assert_eq!(s.peek16(0xEFFE), 0x0104);
    assert_eq!(s.step(), 12);
    assert_eq!(s.c.cpu.regs.cp, 0);
    assert_eq!(s.c.cpu.regs.pc, 0x0104);
    assert_eq!(s.c.cache_pages_allocated(), 2);
});

tcase!(invalid_instruction_exception, {
    let mut s = sys();
    s.poke16(0x0004, 0x0700);
    s.poke(0x0100, &[0x0B]);
    s.start(0x0100, 0xF000);
    s.step();
    assert_eq!(s.c.cpu.regs.pc, 0x0700);
    assert_eq!(s.c.cpu.exc_count, 1);
    assert_eq!(s.peek16(0xEFFE), 0x0100); // 잘못된 명령의 PC
});

tcase!(address_error, {
    let mut s = sys();
    s.poke16(0x0010, 0x0800); // 주소 오류 벡터
    s.poke(0x0100, &[0xD8, 0x81, 0x00]); // MOV.W @R0,R1 ; NOP
    s.start(0x0100, 0xF000);
    s.c.cpu.regs.r[0] = 0x0301; // 홀수 워드 주소
    s.step();
    assert_eq!(s.c.cpu.regs.pc, 0x0800);
    assert_eq!(s.peek16(0xEFFE), 0x0102); // 다음 명령
    assert_eq!(s.c.cpu.exc_count, 1);

    // 실행 금지 레지스터 영역에서 미리 읽기.
    let mut t = sys();
    t.c.set_noexec(0xFE80, 0x180, true);
    t.poke16(0x0010, 0x0800);
    t.poke(0x0100, &[0x10, 0xFE, 0x80]); // JMP @H'FE80:16
    t.start(0x0100, 0xF000);
    t.step(); // JMP
    assert_eq!(t.c.cpu.regs.pc, 0xFE80);
    t.step(); // 미리 읽기 -> 주소 오류
    assert_eq!(t.c.cpu.regs.pc, 0x0800);
    assert_eq!(t.peek16(0xEFFE), 0xFE80);
});

tcase!(sleep_and_wake, {
    let mut s = sys();
    s.poke16(0x0040, 0x0500);
    s.poke(0x0100, &[0x1A, 0x00]); // SLEEP ; NOP
    s.poke(0x0500, &[0x0A]);
    s.start(0x0100, 0xF000);
    s.c.cpu.regs.sr &= !SR_MASK_BITS;
    assert_eq!(s.step(), 2);
    assert!(s.c.cpu.sleeping);
    assert_eq!(s.step(), SLEEP_IDLE_STATES);
    assert_eq!(s.c.cpu.regs.pc, 0x0101);
    let before = s.c.cpu.cycles;
    s.c.cpu_run(&mut s.h, 1000);
    assert_eq!(s.c.cpu.cycles - before, 1000);
    s.c.cpu_set_irq(2, 32);
    s.step();
    assert!(!s.c.cpu.sleeping);
    assert_eq!(s.c.cpu.regs.pc, 0x0500);
    assert_eq!(s.peek16(0xEFFE), 0x0101);
});

// RAM 의 코드: 버스로 쓰면 해독된 칸이 버려진다.
tcase!(self_modifying_code, {
    let mut s = sys();
    s.poke(
        0x0100,
        &[
            0x50, 0x01, // MOV:E #1,R0
            0x20, 0xFC, // BRA -4 (0x0100 으로)
        ],
    );
    start(&mut s, 0x0100);
    s.step();
    assert_eq!(s.c.cpu.regs.r[0] & 0xFF, 1);
    s.step(); // BRA
    s.wr8(0x0101, 0x02); // 숫자를 고친다
    s.step();
    assert_eq!(s.c.cpu.regs.r[0] & 0xFF, 2);
});

// run() 은 명령 경계에서 멈추고 넘친 만큼을 알려 준다.
tcase!(run_budget, {
    let mut s = sys();
    s.poke(0x0100, &[0xA9, 0x08, 0x20, 0xFC]); // ADD:Q.W #1,R1 (2 상태) ; BRA -4 (7 상태)
    start(&mut s, 0x0100);
    let used = s.c.cpu_run(&mut s.h, 10); // 2 + 7 + 2 = 11
    assert_eq!(used, 11);
    assert_eq!(s.c.cpu.cycles, 11);
    assert_eq!(s.c.cpu.insn_count, 3);
    assert_eq!(s.c.cpu.regs.pc, 0x0102);
});

// 페이지 끝을 넘는 순차 흐름. PC 는 16비트고 최소 모드는 64 KB 한 페이지라 H'FFFF 다음은 H'0000.
tcase!(pc_wraps_at_page_end, {
    let mut s = sys();
    start(&mut s, 0xFFF0); // H'FFF0-H'FFFF: RAM 은 H'00 = NOP
    s.poke(0x0000, &[0x50, 0x5A, 0x1A]); // MOV:E #H'5A,R0 ; SLEEP (쓰고 난 리셋 벡터 위)
    s.c.cpu_run(&mut s.h, 1000);
    assert_eq!(s.c.cpu.regs.r[0] & 0xFF, 0x5A);
    assert_eq!(s.c.cpu.regs.pc, 0x0003);
    assert!(s.c.cpu.sleeping);
    assert_eq!(s.c.cpu.insn_count, 18); // NOP 16, MOV:E, SLEEP

    // 페이지 끝에 걸친 명령은 나머지 바이트를 페이지 처음에서 가져온다.
    let mut t = sys();
    start(&mut t, 0xFFFE);
    t.poke(0xFFFE, &[0x59, 0x12]); // MOV:I #H'1234,R1 ...
    t.poke(0x0000, &[0x34, 0x50, 0x5A, 0x1A]); // ... H'34 ; MOV:E #H'5A,R0 ; SLEEP
    t.c.cpu_run(&mut t.h, 1000);
    assert_eq!(t.c.cpu.regs.r[1], 0x1234);
    assert_eq!(t.c.cpu.regs.r[0] & 0xFF, 0x5A);
    assert_eq!(t.c.cpu.regs.pc, 0x0004);
});

// 최대 모드: 페이지는 따로고 순차 흐름은 CP 를 바꾸지 않아 PC 는 같은 페이지의 H'0000 으로 돈다 (설명서 3.6.2).
tcase!(pc_wraps_within_code_page, {
    let mut s = sys_with(ChipModel::H8_510, 4);
    s.c.map_memory(0x010000, 0x20000, BusClass::W16S2, 0); // 페이지 1, 2: NOP 으로 비어 있음
    s.poke(0x0000, &[0x00, 0x01, 0xFF, 0xF0]); // 리셋 벡터: CP=1, PC=H'FFF0
    s.poke(0x010000, &[0x50, 0x5A, 0x1A]); // MOV:E #H'5A,R0 ; SLEEP
    s.poke(0x020000, &[0x50, 0xA5, 0x1A]); // 닿지 않음: CP 는 1 그대로
    s.c.invalidate_all();
    s.c.cpu_reset(&mut s.h);
    s.c.cpu_run(&mut s.h, 1000);
    assert_eq!(s.c.cpu.regs.cp, 1);
    assert_eq!(s.c.cpu.regs.pc, 0x0003);
    assert_eq!(s.c.cpu.regs.r[0] & 0xFF, 0x5A);
    assert_eq!(s.c.cache_pages_allocated(), 1);
});

// 페이지 끝에 걸친 명령의 어느 절반에 써도 그 칸이 버려진다. H'0000 의 줄은 이 명령 때문에만 코드를 담는다.
tcase!(page_end_straddle_invalidation, {
    let mut s = sys();
    start(&mut s, 0xFFFE);
    s.poke(0xFFFE, &[0x10, 0x20]); // JMP @H'2000:16 (주소 낮은 바이트가 H'0000)
    s.poke(0x0000, &[0x00]);
    s.poke(0x2000, &[0x50, 0x5A, 0x1A]); // MOV:E #H'5A,R0 ; SLEEP
    s.poke(0x2080, &[0x50, 0xA5, 0x1A]); // MOV:E #H'A5,R0 ; SLEEP
    s.poke(0x2180, &[0x50, 0x3C, 0x1A]); // MOV:E #H'3C,R0 ; SLEEP
    s.c.cpu_run(&mut s.h, 1000);
    assert_eq!(s.c.cpu.regs.r[0] & 0xFF, 0x5A);

    s.wr8(0x0000, 0x80); // -> JMP @H'2080
    s.c.cpu.regs.pc = 0xFFFE;
    s.c.set_sleeping(false);
    s.c.cpu_run(&mut s.h, 1000);
    assert_eq!(s.c.cpu.regs.r[0] & 0xFF, 0xA5);
    assert_eq!(s.c.cpu.regs.pc, 0x2083);

    s.wr8(0xFFFF, 0x21); // -> JMP @H'2180
    s.c.cpu.regs.pc = 0xFFFE;
    s.c.set_sleeping(false);
    s.c.cpu_run(&mut s.h, 1000);
    assert_eq!(s.c.cpu.regs.r[0] & 0xFF, 0x3C);
    assert_eq!(s.c.cpu.regs.pc, 0x2183);
});
