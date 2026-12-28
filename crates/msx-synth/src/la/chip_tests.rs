// made in Kim.T.W. 수정일 : 2026-12-16
//! LA32 · 리버브 이식판이 88emu 원본과 같은지: 같은 난수 입력에 같은 요약값.
//! 기준값은 `rust/tools/la_ref` (원본 C++ 를 컴파일해 돌린 것) 에서 나왔다. 롬이 필요 없다.

use super::la32::La32;
use super::reverb::Reverb;

struct Rng(u32);

impl Rng {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }

    fn rom(&mut self, size: usize) -> Vec<u8> {
        (0..size).map(|_| (self.next() >> 24) as u8).collect()
    }
}

struct Hash(u64);

impl Hash {
    fn mix(&mut self, v: u32) {
        self.0 = (self.0 ^ u64::from(v)).wrapping_mul(0x100_0000_01b3);
    }
}

fn write_word(chip: &mut La32, offset: u32, word: u32) {
    chip.write(offset & !1, word as u8);
    chip.write(offset | 1, (word >> 8) as u8);
}

fn la32_case(seed: u32) -> u64 {
    let mut r = Rng(seed);
    let mut h = Hash(0xcbf2_9ce4_8422_2325);
    let mut chip = La32::new();
    chip.reset();
    let pcm = r.rom(0x80000);
    chip.write(0x1c0, r.next() as u8);
    let mode = if seed & 1 != 0 { r.next() & 0x40 } else { r.next() };
    chip.write(0x1c1, mode as u8);
    let preset = if !seed.is_multiple_of(3) { 0 } else { r.next() };
    chip.write(0x1c3, preset as u8);
    for slot in 0..32 {
        for reg in 0..6 {
            let w = r.next() & 0xffff;
            write_word(&mut chip, (reg << 6) | (slot << 1), w);
        }
    }
    for _ in 0..2000 {
        let writes = r.next() % 6;
        for _ in 0..writes {
            let reg = r.next() % 6;
            let slot = r.next() & 31;
            let w = r.next() & 0xffff;
            write_word(&mut chip, (reg << 6) | (slot << 1), w);
        }
        for _ in 0..32 {
            let ahead = 1 + (r.next() & 15);
            h.mix(chip.quiet_slots_ahead(ahead));
            chip.step_slot(&pcm);
            let irq = chip.take_irq().1;
            h.mix(u32::from(irq));
            h.mix(u32::from(chip.read(0)));
            if irq && r.next() & 3 == 0 {
                let status = u32::from(chip.read(0));
                let reg = if status & 0x20 != 0 { 2 } else { 0 };
                let w = r.next() & 0xffff;
                write_word(&mut chip, (reg << 6) | ((status & 31) << 1), w);
            }
        }
        for v in chip.output() {
            h.mix(v as u32);
        }
    }
    h.0
}

#[test]
fn la32_matches_original() {
    const EXPECTED: [u64; 12] = [
        0xf6fe71703fef50c6,
        0x07bf0a0b84f8ea1c,
        0xb367e80748524d80,
        0x3590a93a91b975a3,
        0x30f36a0c13dd48b6,
        0xd17163af7b081b67,
        0x2a48ca500c23fd24,
        0x2c9fbf9650359c1c,
        0xd02592b07b10dd56,
        0x39a2c50b66e6bc84,
        0xf9d22e1c00e1499b,
        0x7fbc84fb918152de,
    ];
    for (i, want) in EXPECTED.iter().enumerate() {
        let seed = (i as u32 + 1).wrapping_mul(0x9e37_79b9);
        assert_eq!(la32_case(seed), *want, "씨앗 {}", i + 1);
    }
}

fn reverb_case(seed: u32, rom_size: usize) -> u64 {
    let mut r = Rng(seed);
    let mut h = Hash(0xcbf2_9ce4_8422_2325);
    let rom = r.rom(rom_size);
    let mut reverb = Box::new(Reverb::new());
    reverb.reset();
    // 원본은 롬을 싣자마자 모드 0 의 처음 프로그램 · 톱니 비트 0 에서 시작한다
    for frame in 0..40000 {
        if frame % 997 == 0 {
            let mode = r.next() & 7;
            let time = r.next() & 7;
            let level = r.next() & 7;
            reverb.set_parameters(&rom, mode, time, level);
        }
        let left = i32::from((r.next() >> 16) as u16 as i16);
        let right = i32::from((r.next() >> 16) as u16 as i16);
        let out = reverb.render_frame(&rom, (left, right));
        h.mix(out.0 as u32);
        h.mix(out.1 as u32);
    }
    h.0
}

#[test]
fn reverb_matches_original() {
    assert_eq!(reverb_case(0x1234567, 0x4000), 0xc62ac6f42ad292f2);
    assert_eq!(reverb_case(0x7654321, 0x8000), 0x18faa19936511169);
}
