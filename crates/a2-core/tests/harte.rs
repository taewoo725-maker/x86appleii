// made in Kim.T.W. 수정일 : 2026-12-26
//! Tom Harte SingleStepTests(65x02): 명령 하나의 처음 상태 → 끝 상태와 버스 사이클(주소·값·읽기/쓰기)을 그대로 맞춘다.
//! 자료 형식은 C판 `tests/harte/conv.py`·`pack.py`: 개수(u32), 시험마다 처음 상태, 끝 상태, 사이클.

use a2_core::cpu::{Bus, Cpu, Model};

struct Logged {
    mem: Box<[u8]>,
    log: Vec<(u16, u8, bool)>,
}

impl Bus for Logged {
    fn read(&mut self, a: u16) -> u8 {
        let v = self.mem[usize::from(a)];
        self.log.push((a, v, false));
        v
    }
    fn write(&mut self, a: u16, v: u8) {
        self.log.push((a, v, true));
        self.mem[usize::from(a)] = v;
    }
}

struct Data<'a>(&'a [u8]);

impl Data<'_> {
    fn u8(&mut self) -> u8 {
        let v = self.0[0];
        self.0 = &self.0[1..];
        v
    }
    fn u16(&mut self) -> u16 {
        u16::from_le_bytes([self.u8(), self.u8()])
    }
    fn state(&mut self, model: Model) -> (Cpu, Vec<(u16, u8)>) {
        let mut c = Cpu::new(model);
        c.pc = self.u16();
        (c.s, c.a, c.x, c.y, c.p) = (self.u8(), self.u8(), self.u8(), self.u8(), self.u8());
        let n = self.u8();
        let ram = (0..n).map(|_| (self.u16(), self.u8())).collect();
        (c, ram)
    }
}

fn run(model: Model, file: &[u8]) {
    let mut d = Data(file);
    let total = u32::from(d.u16()) | u32::from(d.u16()) << 16;
    let mut bus = Logged { mem: vec![0; 65536].into(), log: Vec::new() };
    let mut bad = Vec::new();
    let mut jams = 0;
    for t in 0..total {
        let (mut c, ram) = d.state(model);
        let (want, want_ram) = d.state(model);
        let n = d.u8();
        let cycles: Vec<_> = (0..n).map(|_| (d.u16(), d.u8(), d.u8() != 0)).collect();
        for &(a, v) in &ram {
            bus.mem[usize::from(a)] = v;
        }
        bus.log.clear();
        let op = bus.mem[usize::from(c.pc)];
        c.step(&mut bus);
        // JAM 은 버스 모양을 맞추지 않는다 (C판과 같음)
        if c.jammed {
            jams += 1;
            continue;
        }
        let same = (c.pc, c.s, c.a, c.x, c.y, c.p) == (want.pc, want.s, want.a, want.x, want.y, want.p)
            && want_ram.iter().all(|&(a, v)| bus.mem[usize::from(a)] == v)
            && bus.log == cycles;
        if !same {
            bad.push((t, op));
        }
    }
    assert!(d.0.is_empty(), "자료가 남음");
    println!("harte {model:?}: {total} tests, {jams} jam, {} failed", bad.len());
    assert!(bad.is_empty(), "{model:?}: {}/{total} 실패, 처음 것 (번호, 명령): {:02X?}", bad.len(), &bad[..bad.len().min(8)]);
}

#[test]
fn harte_6502() {
    run(Model::Nmos6502, include_bytes!("../testdata/harte_6502.bin"));
}

#[test]
fn harte_65c02() {
    run(Model::Cmos65C02, include_bytes!("../testdata/harte_65c02.bin"));
}
