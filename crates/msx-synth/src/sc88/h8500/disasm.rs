// made in Kim.T.W. 수정일 : 2026-12-10
//! 시험용 역어셈블러 (원본 `disasm.cpp`). 해독 결과를 히타치 어셈블러 글자로 바꾼다.

use super::decode::{flags::*, Cc, DecodedInsn, EaMode, Op, Size, SCB_EQ, SCB_F};

fn op_name(op: Op) -> &'static str {
    match op {
        Op::Invalid | Op::NoExec => "???",
        Op::Mov => "MOV",
        Op::MovFpe => "MOVFPE",
        Op::MovTpe => "MOVTPE",
        Op::Ldm => "LDM",
        Op::Stm => "STM",
        Op::Xch => "XCH",
        Op::Swap => "SWAP",
        Op::Add => "ADD",
        Op::AddQ => "ADD:Q",
        Op::Adds => "ADDS",
        Op::Addx => "ADDX",
        Op::Dadd => "DADD",
        Op::Sub => "SUB",
        Op::Subs => "SUBS",
        Op::Subx => "SUBX",
        Op::Dsub => "DSUB",
        Op::Mulxu => "MULXU",
        Op::Divxu => "DIVXU",
        Op::Cmp => "CMP",
        Op::Exts => "EXTS",
        Op::Extu => "EXTU",
        Op::Tst => "TST",
        Op::Neg => "NEG",
        Op::Clr => "CLR",
        Op::Tas => "TAS",
        Op::Shal => "SHAL",
        Op::Shar => "SHAR",
        Op::Shll => "SHLL",
        Op::Shlr => "SHLR",
        Op::Rotl => "ROTL",
        Op::Rotr => "ROTR",
        Op::Rotxl => "ROTXL",
        Op::Rotxr => "ROTXR",
        Op::And => "AND",
        Op::Or => "OR",
        Op::Xor => "XOR",
        Op::Not => "NOT",
        Op::Bset => "BSET",
        Op::Bclr => "BCLR",
        Op::Btst => "BTST",
        Op::Bnot => "BNOT",
        Op::Ldc => "LDC",
        Op::Stc => "STC",
        Op::Andc => "ANDC",
        Op::Orc => "ORC",
        Op::Xorc => "XORC",
        Op::Trapa => "TRAPA",
        Op::TrapVs => "TRAP/VS",
        Op::Rte => "RTE",
        Op::Link => "LINK",
        Op::Unlk => "UNLK",
        Op::Sleep => "SLEEP",
        Op::Nop => "NOP",
        Op::Bcc => "Bcc",
        Op::Jmp => "JMP",
        Op::Bsr => "BSR",
        Op::Jsr => "JSR",
        Op::Rts => "RTS",
        Op::Rtd => "RTD",
        Op::Scb => "SCB",
        Op::Pjmp => "PJMP",
        Op::Pjsr => "PJSR",
        Op::Prts => "PRTS",
        Op::Prtd => "PRTD",
    }
}

fn cc_name(cc: Cc) -> &'static str {
    const N: [&str; 16] = [
        "BRA", "BRN", "BHI", "BLS", "BCC", "BCS", "BNE", "BEQ", "BVC", "BVS", "BPL", "BMI", "BGE", "BLT", "BGT", "BLE",
    ];
    N[cc as usize & 15]
}

fn cr_name(cr: u8) -> &'static str {
    match cr & 7 {
        0 => "SR",
        1 => "CCR",
        3 => "BR",
        4 => "EP",
        5 => "DP",
        7 => "TP",
        _ => "CR?",
    }
}

fn hex(v: u32, digits: usize) -> String {
    format!("H'{:0w$X}", v, w = digits)
}

fn signed_hex(v: i32, digits: usize) -> String {
    if v < 0 {
        format!("-{}", hex(v.unsigned_abs(), digits))
    } else {
        hex(v as u32, digits)
    }
}

fn reg_name(r: u8) -> String {
    format!("R{}", r & 7)
}

fn size_suffix(s: Size) -> &'static str {
    match s {
        Size::Word => ".W",
        Size::Byte => ".B",
        Size::None => "",
    }
}

fn imm_text(d: &DecodedInsn) -> String {
    let four = d.size == Size::Word && !d.has(IMM8);
    let v = d.imm as u32 & if four { 0xFFFF } else { 0xFF };
    format!("#{}", hex(v, if four { 4 } else { 2 }))
}

fn ea_text(d: &DecodedInsn, pc_next: u32) -> String {
    match d.ea {
        EaMode::Reg => reg_name(d.ea_reg),
        EaMode::RegInd => format!("@{}", reg_name(d.ea_reg)),
        EaMode::Disp8 => format!("@({},{})", signed_hex(d.ea_ext, 2), reg_name(d.ea_reg)),
        EaMode::Disp16 => format!("@({},{})", signed_hex(d.ea_ext, 4), reg_name(d.ea_reg)),
        EaMode::PreDec => format!("@-{}", reg_name(d.ea_reg)),
        EaMode::PostInc => format!("@{}+", reg_name(d.ea_reg)),
        EaMode::Abs8 => format!("@{}:8", hex(d.ea_ext as u32 & 0xFF, 2)),
        EaMode::Abs16 => format!("@{}:16", hex(d.ea_ext as u32 & 0xFFFF, 4)),
        EaMode::Abs24 => format!("@{}", hex(d.ea_ext as u32 & 0xFF_FFFF, 6)),
        EaMode::Imm => imm_text(d),
        EaMode::PcRel8 | EaMode::PcRel16 => hex(pc_next.wrapping_add(d.ea_ext as u32) & 0xFFFF, 4),
        EaMode::None => String::new(),
    }
}

fn reglist_text(list: u8) -> String {
    let mut s = String::from("(");
    let mut first = true;
    let mut i = 0usize;
    while i < 8 {
        if list & (1 << i) == 0 {
            i += 1;
            continue;
        }
        let mut j = i;
        while j + 1 < 8 && list & (1 << (j + 1)) != 0 {
            j += 1;
        }
        if !first {
            s.push(',');
        }
        first = false;
        s += &reg_name(i as u8);
        if j > i {
            s.push('-');
            s += &reg_name(j as u8);
        }
        i = j + 1;
    }
    s.push(')');
    s
}

/// 한 명령을 글자로 만든다. `pc_next` 는 다음 명령 주소 (상대 분기 목적지 계산용).
pub fn disassemble(d: &DecodedInsn, pc_next: u32) -> String {
    let ea = ea_text(d, pc_next);
    let rd = reg_name(d.reg);
    let sz = size_suffix(d.size);
    let name = op_name(d.op);
    match d.op {
        Op::Invalid | Op::NoExec => ".DATA.B (invalid)".to_string(),
        Op::Nop | Op::Rte | Op::Rts | Op::Sleep | Op::TrapVs | Op::Prts => name.to_string(),
        Op::Unlk => "UNLK FP".to_string(),
        Op::Link => format!("LINK FP,#{}", d.imm),
        Op::Rtd | Op::Prtd => format!("{} #{}", name, d.imm),
        Op::Trapa => format!("TRAPA #{}", d.reg),
        Op::Ldm => format!("LDM.W @SP+,{}", reglist_text(d.reg)),
        Op::Stm => format!("STM.W {},@-SP", reglist_text(d.reg)),
        Op::Bcc => format!("{} {}", cc_name(Cc::from_u8(d.reg)), ea),
        Op::Bsr | Op::Jmp | Op::Jsr | Op::Pjmp | Op::Pjsr => format!("{} {}", name, ea),
        Op::Scb => {
            let c = if d.aux == SCB_F {
                "F"
            } else if d.aux == SCB_EQ {
                "EQ"
            } else {
                "NE"
            };
            format!("SCB/{} {},{}", c, rd, ea)
        }
        Op::Mov => {
            let mut mn = "MOV";
            if d.has(SHORT) {
                if d.ea == EaMode::Imm {
                    return format!("{} {},{}", if d.size == Size::Word { "MOV:I" } else { "MOV:E" }, ea, rd);
                }
                mn = if d.ea == EaMode::Abs8 {
                    if d.has(STORE) {
                        "MOV:S"
                    } else {
                        "MOV:L"
                    }
                } else {
                    "MOV:F"
                };
            }
            if d.has(IMM_SRC) {
                format!("{}{} {},{}", mn, sz, imm_text(d), ea)
            } else if d.has(STORE) {
                format!("{}{} {},{}", mn, sz, rd, ea)
            } else {
                format!("{}{} {},{}", mn, sz, ea, rd)
            }
        }
        Op::Cmp => {
            if d.has(SHORT) {
                format!("{} {},{}", if d.size == Size::Word { "CMP:I" } else { "CMP:E" }, ea, rd)
            } else if d.has(IMM_SRC) {
                format!("CMP{} {},{}", sz, imm_text(d), ea)
            } else {
                format!("CMP{} {},{}", sz, ea, rd)
            }
        }
        Op::AddQ => format!("ADD:Q{} #{},{}", sz, d.imm, ea),
        Op::MovFpe => format!("MOVFPE.B {},{}", ea, rd),
        Op::MovTpe => format!("MOVTPE.B {},{}", rd, ea),
        Op::Xch => format!("XCH.W {},{}", ea, rd),
        Op::Dadd | Op::Dsub => format!("{}.B {},{}", name, ea, rd),
        Op::Swap | Op::Exts | Op::Extu => format!("{}.B {}", name, rd),
        Op::Add | Op::Adds | Op::Addx | Op::Sub | Op::Subs | Op::Subx | Op::Mulxu | Op::Divxu | Op::And | Op::Or | Op::Xor => {
            format!("{}{} {},{}", name, sz, ea, rd)
        }
        Op::Tst
        | Op::Neg
        | Op::Clr
        | Op::Not
        | Op::Shal
        | Op::Shar
        | Op::Shll
        | Op::Shlr
        | Op::Rotl
        | Op::Rotr
        | Op::Rotxl
        | Op::Rotxr => format!("{}{} {}", name, sz, ea),
        Op::Tas => format!("TAS.B {}", ea),
        Op::Bset | Op::Bclr | Op::Bnot | Op::Btst => {
            let bit = if d.has(BIT_IN_REG) { rd } else { format!("#{}", d.aux) };
            format!("{}{} {},{}", name, sz, bit, ea)
        }
        Op::Ldc => format!("LDC{} {},{}", sz, ea, cr_name(d.reg)),
        Op::Stc => format!("STC{} {},{}", sz, cr_name(d.reg), ea),
        Op::Andc | Op::Orc | Op::Xorc => format!("{}{} {},{}", name, sz, imm_text(d), cr_name(d.reg)),
    }
}

/// 명령 바이트를 "D0 21" 꼴로 찍는다.
pub fn format_bytes(bytes: &[u8]) -> String {
    let mut s = String::new();
    for (i, b) in bytes.iter().enumerate() {
        if i > 0 {
            s.push(' ');
        }
        s += &format!("{:02X}", b);
    }
    s
}
