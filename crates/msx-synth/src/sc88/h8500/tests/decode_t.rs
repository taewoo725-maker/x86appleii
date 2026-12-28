// made in Kim.T.W. 수정일 : 2026-12-10
//! 해독기 시험 (원본 `test_decode.cpp`): 설명서의 명령 형식 상자와 표 2-1 / A-1 에서 가져온 부호들.

use super::tcase;
use crate::sc88::h8500::decode::{decode, decode_bytes, flags::*, Cc, EaMode, Op, Size};
use crate::sc88::h8500::disasm::{disassemble, format_bytes};

struct Case {
    bytes: &'static [u8],
    text: &'static str,
    length: u8,
}

const fn c(bytes: &'static [u8], text: &'static str, length: u8) -> Case {
    Case { bytes, text, length }
}

fn padded(b: &[u8]) -> [u8; 8] {
    let mut buf = [0u8; 8];
    buf[..b.len()].copy_from_slice(b);
    buf
}

tcase!(cases, {
    let cases = [
        // --- 설명서 예 ---
        c(&[0xD0, 0x21], "ADD.B @R0,R1", 2),
        c(&[0x0D, 0x11, 0x21], "ADD.W @H'11:8,R1", 3),
        c(&[0x11, 0xD8], "JSR @R0", 2),
        c(&[0x00], "NOP", 1),
        // --- 데이터 이동 ---
        c(&[0xA1, 0x80], "MOV.B R1,R0", 2),
        c(&[0xD9, 0x82], "MOV.W @R1,R2", 2),
        c(&[0xD9, 0x92], "MOV.W R2,@R1", 2),
        c(&[0xE0, 0x10, 0x83], "MOV.B @(H'10,R0),R3", 3),
        c(&[0xF8, 0xFF, 0xFE, 0x93], "MOV.W R3,@(-H'0002,R0)", 4),
        c(&[0xB7, 0x90], "MOV.B R0,@-R7", 2),
        c(&[0xCF, 0x85], "MOV.W @R7+,R5", 2),
        c(&[0x05, 0xA0, 0x80], "MOV.B @H'A0:8,R0", 3),
        c(&[0x1D, 0x12, 0x34, 0x97], "MOV.W R7,@H'1234:16", 4),
        c(&[0x04, 0x55, 0x80], "MOV.B #H'55,R0", 3),
        c(&[0x0C, 0xFF, 0x00, 0x85], "MOV.W #H'FF00,R5", 4),
        c(&[0xDC, 0x07, 0x12, 0x34], "MOV.W #H'1234,@R4", 4),
        c(&[0xDC, 0x06, 0x80], "MOV.W #H'80,@R4", 3),
        c(&[0x1D, 0x12, 0x34, 0x07, 0x56, 0x78], "MOV.W #H'5678,@H'1234:16", 6),
        c(&[0x50, 0x55], "MOV:E #H'55,R0", 2),
        c(&[0x5D, 0xFF, 0x00], "MOV:I #H'FF00,R5", 3),
        c(&[0x60, 0xA0], "MOV:L.B @H'A0:8,R0", 2),
        c(&[0x78, 0xA0], "MOV:S.W R0,@H'A0:8", 2),
        c(&[0x80, 0x04], "MOV:F.B @(H'04,R6),R0", 2),
        c(&[0x98, 0xFE], "MOV:F.W R0,@(-H'02,R6)", 2),
        c(&[0xD0, 0x00, 0x81], "MOVFPE.B @R0,R1", 3),
        c(&[0xD1, 0x00, 0x90], "MOVTPE.B R0,@R1", 3),
        c(&[0x02, 0x15], "LDM.W @SP+,(R0,R2,R4)", 2),
        c(&[0x12, 0x0F], "STM.W (R0-R3),@-SP", 2),
        c(&[0x12, 0x8F], "STM.W (R0-R3,R7),@-SP", 2),
        c(&[0xA9, 0x90], "XCH.W R1,R0", 2),
        c(&[0xA4, 0x10], "SWAP.B R4", 2),
        // --- 산술 ---
        c(&[0x04, 0x05, 0x20], "ADD.B #H'05,R0", 3),
        c(&[0xD0, 0x08], "ADD:Q.B #1,@R0", 2),
        c(&[0xA8, 0x0D], "ADD:Q.W #-2,R0", 2),
        c(&[0x0C, 0x00, 0x10, 0x2B], "ADDS.W #H'0010,R3", 4),
        c(&[0xE4, 0x20, 0xA0], "ADDX.B @(H'20,R4),R0", 3),
        c(&[0xA0, 0x00, 0xA1], "DADD.B R0,R1", 3),
        c(&[0xD9, 0x30], "SUB.W @R1,R0", 2),
        c(&[0x04, 0x02, 0x3A], "SUBS.B #H'02,R2", 3),
        c(&[0xCA, 0xB0], "SUBX.W @R2+,R0", 2),
        c(&[0xA2, 0x00, 0xB3], "DSUB.B R2,R3", 3),
        c(&[0xA0, 0xA9], "MULXU.B R0,R1", 2),
        c(&[0xDB, 0xB8], "DIVXU.W @R3,R0", 2),
        c(&[0xB3, 0x04, 0xAA], "CMP.B #H'AA,@-R3", 3),
        c(&[0xDB, 0x05, 0x12, 0x34], "CMP.W #H'1234,@R3", 4),
        c(&[0x40, 0x00], "CMP:E #H'00,R0", 2),
        c(&[0x49, 0xFF, 0xFF], "CMP:I #H'FFFF,R1", 3),
        c(&[0xA0, 0x11], "EXTS.B R0", 2),
        c(&[0xA1, 0x12], "EXTU.B R1", 2),
        c(&[0xF9, 0x10, 0x00, 0x16], "TST.W @(H'1000,R1)", 4),
        c(&[0xA8, 0x14], "NEG.W R0", 2),
        c(&[0xC8, 0x13], "CLR.W @R0+", 2),
        c(&[0x15, 0xF0, 0x00, 0x17], "TAS.B @H'F000:16", 4),
        // --- 시프트·논리 ---
        c(&[0xB7, 0x1A], "SHLL.B @-R7", 2),
        c(&[0xC2, 0x18], "SHAL.B @R2+", 2),
        c(&[0xA8, 0x1C], "ROTL.W R0", 2),
        c(&[0xE9, 0x02, 0x1E], "ROTXL.W @(H'02,R1)", 3),
        c(&[0x05, 0xF8, 0x51], "AND.B @H'F8:8,R1", 3),
        c(&[0x05, 0xF0, 0x41], "OR.B @H'F0:8,R1", 3),
        c(&[0x05, 0xA0, 0x60], "XOR.B @H'A0:8,R0", 3),
        c(&[0xE2, 0x10, 0x15], "NOT.B @(H'10,R2)", 3),
        // --- 비트 조작 ---
        c(&[0x15, 0xFF, 0x00, 0xC3], "BSET.B #3,@H'FF00:16", 4),
        c(&[0x15, 0xFF, 0x00, 0xD7], "BCLR.B #7,@H'FF00:16", 4),
        c(&[0xA9, 0x68], "BNOT.W R0,R1", 2),
        c(&[0x05, 0xF0, 0x78], "BTST.B R0,@H'F0:8", 3),
        c(&[0xC1, 0x48], "BSET.B R0,@R1+", 2),
        // --- 시스템 제어 ---
        c(&[0x04, 0xFE, 0x59], "ANDC.B #H'FE,CCR", 3),
        c(&[0x0C, 0x07, 0x00, 0x48], "ORC.W #H'0700,SR", 4),
        c(&[0x04, 0x01, 0x69], "XORC.B #H'01,CCR", 3),
        c(&[0x04, 0x01, 0x8D], "LDC.B #H'01,DP", 3),
        c(&[0xA1, 0x8F], "LDC.B R1,TP", 2),
        c(&[0xD8, 0x98], "STC.W SR,@R0", 2),
        c(&[0xA0, 0x9B], "STC.B BR,R0", 2),
        c(&[0x08, 0x14], "TRAPA #4", 2),
        c(&[0x09], "TRAP/VS", 1),
        c(&[0x0A], "RTE", 1),
        c(&[0x17, 0xFC], "LINK FP,#-4", 2),
        c(&[0x1F, 0xFF, 0x00], "LINK FP,#-256", 3),
        c(&[0x0F], "UNLK FP", 1),
        c(&[0x1A], "SLEEP", 1),
        // --- 분기 (pc_next = 0x1000 + 길이) ---
        c(&[0x20, 0x10], "BRA H'1012", 2),
        c(&[0x27, 0xFE], "BEQ H'1000", 2),
        c(&[0x37, 0xFF, 0x00], "BEQ H'0F03", 3),
        c(&[0x2F, 0x7F], "BLE H'1081", 2),
        c(&[0x10, 0x12, 0x34], "JMP @H'1234:16", 3),
        c(&[0x11, 0xD3], "JMP @R3", 2),
        c(&[0x11, 0xE4, 0x10], "JMP @(H'10,R4)", 3),
        c(&[0x11, 0xF4, 0x01, 0x00], "JMP @(H'0100,R4)", 4),
        c(&[0x0E, 0x10], "BSR H'1012", 2),
        c(&[0x1E, 0x01, 0x00], "BSR H'1103", 3),
        c(&[0x18, 0x12, 0x34], "JSR @H'1234:16", 3),
        c(&[0x11, 0xEB, 0xF0], "JSR @(-H'10,R3)", 3),
        c(&[0x11, 0xF8, 0x0F, 0xFF], "JSR @(H'0FFF,R0)", 4),
        c(&[0x19], "RTS", 1),
        c(&[0x14, 0x02], "RTD #2", 2),
        c(&[0x1C, 0x01, 0x00], "RTD #256", 3),
        c(&[0x01, 0xB9, 0xFE], "SCB/F R1,H'1001", 3),
        c(&[0x06, 0xBB, 0xFA], "SCB/NE R3,H'0FFD", 3),
        c(&[0x07, 0xBC, 0x00], "SCB/EQ R4,H'1003", 3),
        c(&[0x13, 0x12, 0x34, 0x56], "PJMP @H'123456", 4),
        c(&[0x11, 0xC2], "PJMP @R2", 2),
        c(&[0x03, 0x01, 0x00, 0x00], "PJSR @H'010000", 4),
        c(&[0x11, 0xCA], "PJSR @R2", 2),
        c(&[0x11, 0x19], "PRTS", 2),
        c(&[0x11, 0x14, 0x08], "PRTD #8", 3),
        c(&[0x11, 0x1C, 0x01, 0x00], "PRTD #256", 4),
    ];
    let mut failures = Vec::new();
    for cs in cases.iter() {
        let buf = padded(cs.bytes);
        let d = decode_bytes(&buf);
        let text = disassemble(&d, 0x1000 + d.length as u32);
        if text != cs.text || d.length != cs.length {
            failures.push(format!(
                "[{}] got \"{}\" (len {}), expected \"{}\" (len {})",
                format_bytes(cs.bytes),
                text,
                d.length,
                cs.text,
                cs.length
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
});

tcase!(field_checks, {
    // ADD.B @R0,R1
    let mut d = decode_bytes(&[0xD0, 0x21]);
    assert_eq!(d.op, Op::Add);
    assert_eq!(d.size, Size::Byte);
    assert_eq!(d.ea, EaMode::RegInd);
    assert_eq!(d.ea_reg, 0);
    assert_eq!(d.reg, 1);
    assert_eq!(d.length, 2);

    // MOV.W #H'80,@R4 -> 워드 목적지에는 8비트 숫자를 부호 확장
    d = decode_bytes(&[0xDC, 0x06, 0x80]);
    assert_eq!(d.op, Op::Mov);
    assert!(d.has(IMM_SRC));
    assert!(d.has(IMM8));
    assert_eq!(d.imm, -128);

    // XCH R1,R0: Rs 는 EA 칸, Rd 는 OP 칸
    d = decode_bytes(&[0xA9, 0x90]);
    assert_eq!(d.op, Op::Xch);
    assert_eq!(d.ea_reg, 1);
    assert_eq!(d.reg, 0);

    // PJMP 표시
    d = decode_bytes(&[0x13, 0x12, 0x34, 0x56]);
    assert!(d.has(MAX_MODE_ONLY));
    assert_eq!(d.ea_ext, 0x123456);

    // Bcc 조건 칸
    d = decode_bytes(&[0x2F, 0x7F]);
    assert_eq!(Cc::from_u8(d.reg), Cc::Le);
    assert_eq!(d.ea_ext, 127);

    // TRAPA 벡터
    d = decode_bytes(&[0x08, 0x1F]);
    assert_eq!(d.reg, 15);

    // ORC.W #H'0700,SR -> cr = SR (0)
    d = decode_bytes(&[0x0C, 0x07, 0x00, 0x48]);
    assert_eq!(d.op, Op::Orc);
    assert_eq!(d.reg, 0);
    assert_eq!(d.imm, 0x0700);
});

tcase!(invalid_checks, {
    let invalid: [&[u8]; 19] = [
        &[0x0B],
        &[0x16],
        &[0x1B], // 정의 안 된 특수 부호
        &[0x11, 0x00],
        &[0x11, 0xBF], // 0x11 뒤 정의 안 된 둘째 바이트
        &[0x01, 0x00, 0x00], // 잘못된 레지스터 바이트의 SCB
        &[0xA0, 0x01],
        &[0xA0, 0x0A],
        &[0xA0, 0x0F], // 레지스터 EA 에 정의 안 된 OP
        &[0xD0, 0x01],
        &[0xD0, 0x10],
        &[0xD0, 0x12], // 메모리 EA: SWAP/EXTU 는 레지스터가 필요
        &[0x04, 0x00, 0x06], // 즉치 EA 로 MOV #xx,<EAd>
        &[0x04, 0x00, 0x78], // 즉치 목적지의 BTST
        &[0x04, 0x00, 0x90],
        &[0x04, 0x00, 0xC0], // XCH/MOV 저장, 즉치의 BSET #n
        &[0xA0, 0x00, 0x80], // MOVFPE 는 메모리 EA 필요
        &[0xD0, 0x00, 0xA1], // DADD 는 레지스터 EA 필요
        &[0xD0, 0x00, 0x00], // 앞붙이 뒤 정의 안 된 부호
    ];
    for b in invalid.iter() {
        let buf = padded(b);
        let d = decode_bytes(&buf);
        assert!(!d.valid(), "[{}] decoded as \"{}\" but should be invalid", format_bytes(b), disassemble(&d, 0));
    }
});

// 일반 형식 두 바이트 조합은 모두 길이 6 이하로 해독되고 선언한 길이 너머를 읽지 않는다.
tcase!(exhaustive_lengths, {
    for b0 in 0..256u32 {
        for b1 in 0..256u32 {
            let mut max_read = 0u32;
            let bytes = [b0 as u8, b1 as u8, 0, 0, 0, 0, 0, 0];
            let d = decode(|off| {
                if off + 1 > max_read {
                    max_read = off + 1;
                }
                bytes[if off < 8 { off as usize } else { 7 }]
            });
            assert!(d.length != 0 && d.length <= 6 && max_read <= d.length as u32, "bytes {:02X} {:02X} -> length {}, max read {}", b0, b1, d.length, max_read);
        }
    }
});
