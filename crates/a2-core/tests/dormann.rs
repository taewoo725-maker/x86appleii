// made in Kim.T.W. 수정일 : 2026-12-26
//! Klaus Dormann 6502 기능 시험: $0400 에서 시작해 PC 가 한 자리에서 맴돌면 멈춘다. 그 자리가 $3469 면 통과.

use a2_core::cpu::{Bus, Cpu, Model};

struct Ram(Box<[u8]>);

impl Bus for Ram {
    fn read(&mut self, a: u16) -> u8 {
        self.0[usize::from(a)]
    }
    fn write(&mut self, a: u16, v: u8) {
        self.0[usize::from(a)] = v;
    }
}

fn run(model: Model) {
    let mut ram = Ram(include_bytes!("../testdata/6502_functional_test.bin").to_vec().into());
    let mut c = Cpu::new(model);
    c.pc = 0x0400;
    let (mut last, mut same) = (0xFFFF, 0);
    while c.cycles < 200_000_000 {
        let pc = c.pc;
        c.step(&mut ram);
        if c.pc == pc || c.pc == last {
            same += 1;
            if same > 4 {
                break;
            }
        } else {
            same = 0;
        }
        last = pc;
    }
    assert_eq!(c.pc, 0x3469, "{model:?}: ${:04X} 에서 멈춤, {} 사이클", c.pc, c.cycles);
}

#[test]
fn dormann_6502() {
    run(Model::Nmos6502);
}

#[test]
fn dormann_65c02() {
    run(Model::Cmos65C02);
}
