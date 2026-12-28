// made in Kim.T.W. 수정일 : 2026-12-27
//! Z80 카드의 CPU 확인: CP/M 용 시험 프로그램(ZEXDOC·ZEXALL)을 돌린다.
//!   zex <파일.com>

use a2_core::z80::{Bus, Z80};
use std::io::Write;

struct Flat(Box<[u8; 0x10000]>);

impl Bus for Flat {
    fn read(&mut self, a: u16) -> u8 {
        self.0[usize::from(a)]
    }
    fn write(&mut self, a: u16, v: u8) {
        self.0[usize::from(a)] = v;
    }
    fn input(&mut self, _: u16) -> u8 {
        0xFF
    }
    fn output(&mut self, _: u16, _: u8) {}
}

fn main() {
    let prog = std::fs::read(std::env::args().nth(1).expect("zex <파일.com>")).expect("읽기");
    let mut m = Flat(Box::new([0; 0x10000]));
    m.0[0x100..0x100 + prog.len()].copy_from_slice(&prog);
    // 끝나면 HALT, BDOS 는 바로 돌아옴, 메모리 끝은 $F000
    (m.0[0], m.0[5], m.0[7]) = (0x76, 0xC9, 0xF0);
    let mut z = Z80::new();
    (z.pc, z.sp) = (0x100, 0xF000);
    let mut text = Vec::new();
    while !(z.halted && z.pc == 1) {
        if z.pc == 5 {
            let from = text.len();
            match z.bc as u8 {
                2 => text.push(z.de as u8),
                9 => text.extend(m.0[usize::from(z.de)..].iter().take_while(|&&c| c != b'$')),
                _ => {}
            }
            std::io::stdout().write_all(&text[from..]).expect("쓰기");
        }
        z.step(&mut m);
    }
    let bad = text.windows(5).filter(|w| w == b"ERROR").count();
    println!("\n오류 {bad}개");
    std::process::exit(i32::from(bad != 0));
}
