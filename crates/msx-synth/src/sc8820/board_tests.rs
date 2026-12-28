// made in Kim.T.W. 수정일 : 2026-12-11
//! SC-8820 보드 시험 (gearmulator `88emu` 의 `boards/sc8820.cpp` 이식 확인). 이 보드에는 화면이 없어서
//! 부팅은 "CPU 가 계속 돌고 USB 서브 MCU 가 준비되며 노트에 소리가 나는지"로 본다. 롬이 없으면 건너뛴다 (롬은 저장소에 없다).

use super::board::*;
use std::boxed::Box;
use std::path::Path;
use std::vec::Vec;

const DIR: &str = "H:/msx/NEWmsx/MIDI관련 ROM,패널/sc8820";

fn big<F: FnOnce() + Send + 'static>(f: F) {
    std::thread::Builder::new().stack_size(64 << 20).spawn(f).unwrap().join().unwrap();
}

struct Files {
    cpu: Vec<u8>,
    program: Vec<u8>,
    wave0: Vec<u8>,
    wave1: Vec<u8>,
}

fn load() -> Option<Files> {
    let d = Path::new(DIR);
    Some(Files {
        cpu: std::fs::read(d.join("sc8820_internal.bin")).ok()?,
        program: std::fs::read(d.join("sc8820_program_2000-11-28.bin")).ok()?,
        wave0: std::fs::read(d.join("sc8820_wave0.bin")).ok()?,
        wave1: std::fs::read(d.join("sc8820_wave1.bin")).ok()?,
    })
}

fn run(b: &mut Sc8820, roms: &BoardRoms<'_>, n: u32) -> i32 {
    let mut peak = 0i32;
    for _ in 0..n {
        let (l, r) = b.render_sample(roms);
        peak = peak.max(l.abs()).max(r.abs());
    }
    peak
}

#[test]
fn rejects_wrong_sizes() {
    big(|| {
        let mut b = Box::new(Sc8820::new());
        let empty = BoardRoms::new(&[], &[], &[], &[]);
        assert!(!b.setup(&empty));
        assert!(!b.is_valid());
        assert_eq!(b.render_sample(&empty), (0, 0));
    });
}

#[test]
fn size_report() {
    std::println!(
        "size_of Sc8820 = {} bytes, Sc8820Synth = {} bytes",
        core::mem::size_of::<Sc8820>(),
        core::mem::size_of::<super::synth::Sc8820Synth>()
    );
}

/// 부팅 약 10 초: CPU 가 계속 돌고(상태 수가 늘고) 서브 MCU 가 준비되며, USB 로 노트 온을 보내 소리가 나는지 본다.
#[test]
fn boots_and_plays_usb() {
    let Some(f) = load() else { return };
    big(move || {
        let roms = BoardRoms::new(&f.cpu, &f.program, &f.wave0, &f.wave1);
        let mut b = Box::new(Sc8820::new());
        let t = std::time::Instant::now();
        assert!(b.setup(&roms));
        let mut last = b.cycles();
        for sec in 1..=10 {
            let p = run(&mut b, &roms, 32_000);
            let now = b.cycles();
            assert!(now >= last + 28_000_000, "CPU 가 멈췄다");
            last = now;
            std::println!(
                "{sec} s: leds {:#06x}, PE {:#06x}, sub-mcu ready {}, backlog {}, boot peak {p}",
                b.leds(),
                b.port_e(),
                b.sub_mcu().ready(),
                b.midi_in_backlog()
            );
        }
        std::println!("boot wall time {:.1}s", t.elapsed().as_secs_f64());
        assert!(b.sub_mcu().ready(), "USB 서브 MCU 가 준비되지 않았다");

        b.usb_midi_in(0, &[0x90, 60, 100]);
        let peak = run(&mut b, &roms, 32_000 * 2);
        std::println!("USB cable 0 note-on peak: {peak}");
        assert!(peak > 1000, "소리가 안 난다: {peak}");
    });
}

/// 케이블 1(파트 묶음 B)로도 소리가 난다
#[test]
fn plays_on_cable_one() {
    let Some(f) = load() else { return };
    big(move || {
        let roms = BoardRoms::new(&f.cpu, &f.program, &f.wave0, &f.wave1);
        let mut b = Box::new(Sc8820::new());
        assert!(b.setup(&roms));
        run(&mut b, &roms, 32_000 * 10);
        // 파트 묶음 B 의 채널 17 = 케이블 1 의 채널 1
        b.usb_midi_in(1, &[0x90, 64, 110]);
        let peak = run(&mut b, &roms, 32_000 * 2);
        std::println!("USB cable 1 note-on peak: {peak}");
        assert!(peak > 1000, "소리가 안 난다: {peak}");
    });
}

/// 단추·리셋: 눌러도 CPU 는 계속 돌고, 리셋 뒤 다시 부팅해 소리가 난다
#[test]
fn buttons_and_reset() {
    let Some(f) = load() else { return };
    big(move || {
        let roms = BoardRoms::new(&f.cpu, &f.program, &f.wave0, &f.wave1);
        let mut b = Box::new(Sc8820::new());
        assert!(b.setup(&roms));
        run(&mut b, &roms, 32_000 * 10);
        b.set_button(Button::InstMap, true);
        run(&mut b, &roms, 3200);
        b.set_button(Button::InstMap, false);
        run(&mut b, &roms, 3200);
        b.reset(&roms);
        run(&mut b, &roms, 32_000 * 10);
        b.usb_midi_in(0, &[0x90, 60, 100]);
        let peak = run(&mut b, &roms, 32_000 * 2);
        std::println!("after reset peak: {peak}, leds {:#06x}", b.leds());
        assert!(peak > 1000, "소리가 안 난다: {peak}");
    });
}

/// 속도 재기 (`--ignored --nocapture`): 표본 533 개(= 16.7 ms) 한 묶음에 걸리는 시간
#[test]
#[ignore]
fn speed_533_sample_frames() {
    let Some(f) = load() else { return };
    big(move || {
        let roms = BoardRoms::new(&f.cpu, &f.program, &f.wave0, &f.wave1);
        let mut b = Box::new(Sc8820::new());
        assert!(b.setup(&roms));
        run(&mut b, &roms, 32_000 * 10);
        for (name, notes) in [("노트 없이(쉼)", 0u8), ("16음", 16)] {
            for k in 0..notes {
                b.usb_midi_in(0, &[0x90, 36 + k * 3, 100]);
            }
            run(&mut b, &roms, 3200);
            let frames = 150;
            let mut worst = 0.0f64;
            let t = std::time::Instant::now();
            for _ in 0..frames {
                let t1 = std::time::Instant::now();
                run(&mut b, &roms, 533);
                worst = worst.max(t1.elapsed().as_secs_f64() * 1000.0);
            }
            let avg = t.elapsed().as_secs_f64() * 1000.0 / f64::from(frames);
            std::println!("{name}: 평균 {avg:.2} ms/프레임(533 표본), 최악 {worst:.2} ms  (예산 16.67 ms)");
            for k in 0..notes {
                b.usb_midi_in(0, &[0x80, 36 + k * 3, 0]);
            }
        }
        b.set_xp_enabled(false);
        let frames = 150;
        let mut worst = 0.0f64;
        let t = std::time::Instant::now();
        for _ in 0..frames {
            let t1 = std::time::Instant::now();
            run(&mut b, &roms, 533);
            worst = worst.max(t1.elapsed().as_secs_f64() * 1000.0);
        }
        let avg = t.elapsed().as_secs_f64() * 1000.0 / f64::from(frames);
        std::println!("SH-2 만(XP·LSP 쉼): 평균 {avg:.2} ms/프레임, 최악 {worst:.2} ms");
    });
}

// ---------------------------------------------------------------------------------------------
// 소리 해시 회귀 (최적화가 출력을 한 비트도 바꾸지 않았는지 본다)
// ---------------------------------------------------------------------------------------------

/// 기록해 둔 기대 해시 (최적화 전 기준). 0 이면 해시만 찍는다 (`--nocapture`).
const SC8820_HASH: u64 = 0xdddc_3995_7017_978e;

fn feed(h: &mut u64, l: i32, r: i32) {
    for b in l.to_le_bytes().into_iter().chain(r.to_le_bytes()) {
        *h ^= u64::from(b);
        *h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
}

/// 정해진 연주 (표본 번호, 케이블, MIDI 바이트들): 겹친 음·드럼·리버브/코러스·음색 바꿈·음 떼기·둘째 케이블·16음
fn script() -> Vec<(u32, u8, Vec<u8>)> {
    let mut v: Vec<(u32, u8, Vec<u8>)> = std::vec![
        (0, 0, std::vec![0xc0, 49, 0xb0, 0x5b, 0x7f, 0xb0, 0x5d, 0x7f, 0xb0, 0x07, 0x7f]),
        (0, 0, std::vec![0xc1, 81, 0xb1, 0x5b, 0x60, 0xb1, 0x5d, 0x50]),
        (10, 0, std::vec![0x90, 60, 100]),
        (3000, 0, std::vec![0x90, 64, 90, 0x90, 67, 95]),
        (6000, 0, std::vec![0x91, 72, 110, 0x99, 36, 120]),
        (9000, 0, std::vec![0x90, 71, 80, 0x99, 38, 100, 0x99, 42, 90]),
        (14_000, 0, std::vec![0x91, 76, 100, 0x99, 49, 127]),
        (20_000, 0, std::vec![0x80, 60, 0, 0x81, 72, 0]),
        (24_000, 0, std::vec![0xc0, 5, 0x90, 48, 100, 0x90, 55, 100, 0x90, 59, 100]),
        (30_000, 0, std::vec![0xb0, 0x7b, 0]),
        (34_000, 1, std::vec![0xc0, 30, 0x90, 40, 120, 0x90, 44, 120, 0x90, 47, 120, 0x90, 52, 120]),
        (60_000, 1, std::vec![0x80, 40, 0]),
    ];
    let mut on = Vec::new();
    for k in 0..16u8 {
        on.extend([0x90, 36 + k * 3, 100]);
    }
    v.push((64_000, 0, on));
    v.push((80_000, 0, std::vec![0xb0, 0x7b, 0]));
    v
}

/// 부팅 5 초 + 연주 3 초의 모든 표본 해시
#[test]
fn hash_sc8820() {
    let Some(f) = load() else { return };
    big(move || {
        let roms = BoardRoms::new(&f.cpu, &f.program, &f.wave0, &f.wave1);
        let mut b = Box::new(Sc8820::new());
        assert!(b.setup(&roms));
        let mut h = 0xcbf2_9ce4_8422_2325u64;
        for _ in 0..32_000 * 5 {
            let (l, r) = b.render_sample(&roms);
            feed(&mut h, l, r);
        }
        let boot = h;
        let sc = script();
        let mut next = 0;
        let mut peak = 0;
        for t in 0..32_000 * 3 {
            while next < sc.len() && sc[next].0 == t {
                b.usb_midi_in(sc[next].1, &sc[next].2);
                next += 1;
            }
            let (l, r) = b.render_sample(&roms);
            feed(&mut h, l, r);
            peak = peak.max(l.abs()).max(r.abs());
        }
        assert!(peak > 1000, "소리가 안 난다: {peak}");
        let total = h ^ boot.rotate_left(1);
        std::println!("HASH sc8820 boot = {boot:#018x}, peak {peak}");
        std::println!("HASH sc8820 = {total:#018x}");
        if SC8820_HASH != 0 {
            assert_eq!(total, SC8820_HASH, "SC-8820 출력이 바뀌었다");
        }
    });
}

/// 부담을 CPU · XP · LSP 로 나눠 잰다 (`--ignored --nocapture`)
#[test]
#[ignore]
fn profile_split() {
    let Some(f) = load() else { return };
    big(move || {
        let roms = BoardRoms::new(&f.cpu, &f.program, &f.wave0, &f.wave1);
        let mut b = Box::new(Sc8820::new());
        assert!(b.setup(&roms));
        run(&mut b, &roms, 32_000 * 10);
        for (name, notes) in [("쉼", 0u8), ("16음", 16)] {
            for k in 0..notes {
                b.usb_midi_in(0, &[0x90, 36 + k * 3, 100]);
            }
            run(&mut b, &roms, 3200);
            // 30 프레임씩 10 묶음으로 재고 칸마다 가장 빠른 묶음을 쓴다 (다른 일이 같이 돌아 흔들리는 것을 줄인다)
            let chunk = 30u32;
            let mut best = [f64::MAX; 4];
            let mut sum = [0f64; 4];
            let i0 = b.insn_count();
            let v0 = b.active_voices();
            for _ in 0..10 {
                let mut t = [0u128; 4];
                for _ in 0..chunk * 533 {
                    b.render_sample_prof(&roms, &mut t);
                }
                for k in 0..4 {
                    let ms = t[k] as f64 / 1e6 / f64::from(chunk);
                    best[k] = best[k].min(ms);
                    sum[k] += ms / 10.0;
                }
            }
            std::println!(
                "{name} (voices {v0}) 최소 묶음: CPU {:.2}, XP목소리 {:.2}, XP-DSP {:.2}, LSP {:.2}, 합 {:.2} ms/프레임 | 평균 합 {:.2} | 명령 {} /표본",
                best[0],
                best[1],
                best[3],
                best[2],
                best.iter().sum::<f64>(),
                sum.iter().sum::<f64>(),
                (b.insn_count() - i0) / u64::from(chunk * 533 * 10)
            );
            for k in 0..notes {
                b.usb_midi_in(0, &[0x80, 36 + k * 3, 0]);
            }
        }
    });
}

#[test]
#[ignore]
fn dsp_info_print() {
    let Some(f) = load() else { return };
    big(move || {
        let roms = BoardRoms::new(&f.cpu, &f.program, &f.wave0, &f.wave1);
        let mut b = Box::new(Sc8820::new());
        assert!(b.setup(&roms));
        run(&mut b, &roms, 32_000 * 10);
        std::println!("DSP: {:?}", b.dsp_info());
    });
}
