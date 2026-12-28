// made in Kim.T.W. 수정일 : 2026-12-26
//! CPU 속도 재기: Dormann 시험을 되풀이해 돌린 사이클 / 걸린 시간 (Apple II 는 1.0205 MHz).
//!   cargo run --release -p a2-core --example cpuspeed

use a2_core::cpu::{Bus, Cpu, Model};

struct Ram(Box<[u8; 65536]>);

impl Bus for Ram {
    fn read(&mut self, a: u16) -> u8 {
        self.0[usize::from(a)]
    }
    fn write(&mut self, a: u16, v: u8) {
        self.0[usize::from(a)] = v;
    }
}

fn main() {
    let bin: &[u8; 65536] = include_bytes!("../testdata/6502_functional_test.bin");
    for model in [Model::Nmos6502, Model::Cmos65C02] {
        let start = std::time::Instant::now();
        let mut cycles = 0;
        for _ in 0..10 {
            let mut ram = Ram(Box::new(*std::hint::black_box(bin)));
            let mut c = Cpu::new(model);
            c.pc = 0x0400;
            c.run(&mut ram, 90_000_000);
            cycles += std::hint::black_box(c.cycles);
        }
        let mhz = cycles as f64 / start.elapsed().as_secs_f64() / 1e6;
        println!("{model:?}: {mhz:.0} MHz = Apple II 의 {:.0} 배", mhz / 1.0205);
    }
}
