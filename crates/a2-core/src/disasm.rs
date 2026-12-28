// made in Kim.T.W. 수정일 : 2026-12-29
//! 6502·65C02 역어셈블 (디버거). 없는 명령은 `???`.

/// 첫 바이트마다 `명령 + 주소 방식` 넉 자. 방식: `-` 없음, `A` 누산기, `#` 즉시, `z` `x` `y` 영 페이지,
/// `a` `X` `Y` 절대, `i` `I` 간접, `(` `)` 영 페이지 간접, `p` 65C02 `(zp)`, `r` 상대. 소문자 명령은 65C02 에만
const TABLE: [&str; 16] = [
    "BRK- ORA( ???- ???- tsbz ORAz ASLz ???- PHP- ORA# ASLA ???- tsba ORAa ASLa ???-",
    "BPLr ORA) oraP ???- trbz ORAx ASLx ???- CLC- ORAY incA ???- trba ORAX ASLX ???-",
    "JSRa AND( ???- ???- BITz ANDz ROLz ???- PLP- AND# ROLA ???- BITa ANDa ROLa ???-",
    "BMIr AND) andP ???- bitx ANDx ROLx ???- SEC- ANDY decA ???- bitX ANDX ROLX ???-",
    "RTI- EOR( ???- ???- ???- EORz LSRz ???- PHA- EOR# LSRA ???- JMPa EORa LSRa ???-",
    "BVCr EOR) eorP ???- ???- EORx LSRx ???- CLI- EORY phy- ???- ???- EORX LSRX ???-",
    "RTS- ADC( ???- ???- stzz ADCz RORz ???- PLA- ADC# RORA ???- JMPi ADCa RORa ???-",
    "BVSr ADC) adcP ???- stzx ADCx RORx ???- SEI- ADCY ply- ???- jmpI ADCX RORX ???-",
    "brar STA( ???- ???- STYz STAz STXz ???- DEY- bit# TXA- ???- STYa STAa STXa ???-",
    "BCCr STA) staP ???- STYx STAx STXy ???- TYA- STAY TXS- ???- stza STAX stzX ???-",
    "LDY# LDA( LDX# ???- LDYz LDAz LDXz ???- TAY- LDA# TAX- ???- LDYa LDAa LDXa ???-",
    "BCSr LDA) ldaP ???- LDYx LDAx LDXy ???- CLV- LDAY TSX- ???- LDYX LDAX LDXY ???-",
    "CPY# CMP( ???- ???- CPYz CMPz DECz ???- INY- CMP# DEX- ???- CPYa CMPa DECa ???-",
    "BNEr CMP) cmpP ???- ???- CMPx DECx ???- CLD- CMPY phx- ???- ???- CMPX DECX ???-",
    "CPX# SBC( ???- ???- CPXz SBCz INCz ???- INX- SBC# NOP- ???- CPXa SBCa INCa ???-",
    "BEQr SBC) sbcP ???- ???- SBCx INCx ???- SED- SBCY plx- ???- ???- SBCX INCX ???-",
];

/// 명령 하나의 글과 바이트 수
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Line {
    text: [u8; 16],
    n: usize,
    pub len: u16,
}

impl Line {
    pub fn text(&self) -> &str {
        core::str::from_utf8(&self.text[..self.n]).unwrap_or("")
    }

    fn put(&mut self, s: &[u8]) {
        for &b in s {
            if let Some(t) = self.text.get_mut(self.n) {
                *t = b;
                self.n += 1;
            }
        }
    }

    fn hex(&mut self, v: u16, digits: u32) {
        for d in (0..digits).rev() {
            self.put(&[b"0123456789ABCDEF"[usize::from(v >> (4 * d)) & 15]]);
        }
    }
}

/// `b` 는 `pc` 부터 세 바이트
pub fn line(pc: u16, b: [u8; 3], cmos: bool) -> Line {
    let row = TABLE[usize::from(b[0] >> 4)].as_bytes();
    let at = usize::from(b[0] & 15) * 5;
    let mut name = [row[at], row[at + 1], row[at + 2]];
    let mode = row[at + 3];
    let mut out = Line { text: [0; 16], n: 0, len: 1 };
    let only_cmos = name[0].is_ascii_lowercase();
    if name == *b"???" || only_cmos && !cmos {
        out.put(b"???");
        return out;
    }
    name.make_ascii_uppercase();
    out.put(&name);
    let word = u16::from_le_bytes([b[1], b[2]]);
    let byte = u16::from(b[1]);
    let (head, value, digits, tail, len): (&[u8], u16, u32, &[u8], u16) = match mode {
        b'-' => return out,
        b'A' => {
            out.put(b" A");
            return out;
        }
        b'#' => (b" #$", byte, 2, b"", 2),
        b'z' => (b" $", byte, 2, b"", 2),
        b'x' => (b" $", byte, 2, b",X", 2),
        b'y' => (b" $", byte, 2, b",Y", 2),
        b'a' => (b" $", word, 4, b"", 3),
        b'X' => (b" $", word, 4, b",X", 3),
        b'Y' => (b" $", word, 4, b",Y", 3),
        b'i' => (b" ($", word, 4, b")", 3),
        b'I' => (b" ($", word, 4, b",X)", 3),
        b'(' => (b" ($", byte, 2, b",X)", 2),
        b')' => (b" ($", byte, 2, b"),Y", 2),
        b'P' => (b" ($", byte, 2, b")", 2),
        _ => (b" $", pc.wrapping_add(2).wrapping_add(i16::from(b[1] as i8) as u16), 4, b"", 2),
    };
    out.put(head);
    out.hex(value, digits);
    out.put(tail);
    out.len = len;
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn common_forms() {
        let t = |b: [u8; 3], cmos| line(0x300, b, cmos);
        assert_eq!(t([0xA9, 0x41, 0], false).text(), "LDA #$41");
        assert_eq!(t([0x20, 0xED, 0xFD], false).text(), "JSR $FDED");
        assert_eq!(t([0x91, 0x28, 0], false).text(), "STA ($28),Y");
        assert_eq!(t([0xD0, 0xFB, 0], false).text(), "BNE $02FD");
        assert_eq!(t([0x6C, 0x36, 0], false).text(), "JMP ($0036)");
        assert_eq!(t([0x80, 0x02, 0], true).text(), "BRA $0304");
        assert_eq!(t([0x80, 0x02, 0], false).text(), "???");
        assert_eq!((t([0xB2, 0x06, 0], true).text(), t([0x60, 0, 0], false).len), ("LDA ($06)", 1));
        // 표의 모든 칸이 넉 자 + 빈칸
        assert!(TABLE.iter().all(|r| r.len() == 16 * 5 - 1));
    }
}
