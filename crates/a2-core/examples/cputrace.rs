// made in Kim.T.W. 수정일 : 2026-12-26
//! Rust 코어에 무작위 입력을 넣고 명령마다 상태를 적는다. `tools/cpu_compare/cdrv.c` 와 난수·순서·형식이 같아야 한다.
//!   cputrace 0|1(65C02) 명령수 씨앗 결과파일

use a2_core::cpu::{Bus, Cpu, Model};
use std::io::Write;

struct Hashed {
    mem: Box<[u8]>,
    hash: u32,
}

impl Hashed {
    fn mix(&mut self, v: u32) {
        self.hash = (self.hash ^ v).wrapping_mul(16_777_619);
    }
}

impl Bus for Hashed {
    fn read(&mut self, a: u16) -> u8 {
        let v = self.mem[usize::from(a)];
        self.mix(u32::from(a));
        self.mix(u32::from(v));
        v
    }
    fn write(&mut self, a: u16, v: u8) {
        self.mix(u32::from(a));
        self.mix(u32::from(v));
        self.mix(0x100);
        self.mem[usize::from(a)] = v;
    }
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
}

fn main() -> std::io::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [model, total, seed, path] = args.as_slice() else { panic!("cputrace 0|1 명령수 씨앗 결과파일") };
    let model = if model == "1" { Model::Cmos65C02 } else { Model::Nmos6502 };
    let total: u64 = total.parse().expect("명령수");
    let mut rng = Rng(seed.parse().expect("씨앗"));
    let mut f = std::io::BufWriter::new(std::fs::File::create(path)?);
    let mut bus = Hashed { mem: (0..65536).map(|_| rng.next() as u8).collect(), hash: 0 };
    let mut c = Cpu::new(model);
    let mut done = 0;
    while done < total {
        for _ in 0..256 {
            let r = rng.next();
            bus.mem[(r & 0xFFFF) as usize] = (r >> 16) as u8;
        }
        let r = rng.next();
        c.pc = r as u16;
        (c.a, c.x, c.y, c.s) = ((r >> 16) as u8, (r >> 24) as u8, (r >> 32) as u8, (r >> 40) as u8);
        c.p = ((r >> 48) as u8 & 0xEF) | 0x20;
        (c.jammed, c.irq, c.nmi) = (false, 0, false);
        let mut i = 0;
        while i < 64 && done < total {
            let e = rng.next();
            if e & 63 == 1 {
                c.irq = (e >> 8) as u8 & 1;
            }
            if e & 127 == 2 {
                c.nmi = true;
            }
            bus.hash = 2_166_136_261;
            if e & 255 == 3 {
                c.reset(&mut bus);
            } else {
                c.step(&mut bus);
            }
            f.write_all(&c.pc.to_le_bytes())?;
            f.write_all(&[c.a, c.x, c.y, c.s, c.p, u8::from(c.jammed)])?;
            f.write_all(&(c.cycles as u32).to_le_bytes())?;
            f.write_all(&bus.hash.to_le_bytes())?;
            if c.jammed && i < 60 {
                i = 60; // 멈춘 뒤 몇 번만 보고 다음으로
            }
            i += 1;
            done += 1;
        }
    }
    f.flush()
}
