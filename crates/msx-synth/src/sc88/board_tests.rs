// made in Kim.T.W. 수정일 : 2026-12-16
//! SC-88 보드 시험. 진짜 롬이 있어야 돌아가므로 롬이 없으면 건너뛴다 (롬은 저장소에 없다).

use super::board::{Sc88, WAVE_CHIP_SIZE};
use super::xp::WaveRoms;
use std::path::Path;

const DIR: &str = "H:/msx/####USB X86MSX/midirom/sc88";

fn load() -> Option<(std::vec::Vec<u8>, std::vec::Vec<u8>)> {
    let d = Path::new(DIR);
    let rom = std::fs::read(d.join("ControlROMSC88.bin")).ok()?;
    let mut wave = std::vec::Vec::new();
    for n in 325..=328 {
        wave.extend(unscrambled(&std::fs::read(d.join(std::format!("PCM_IC_{n}.bin"))).ok()?));
    }
    Some((rom, wave))
}

/// 웨이브 칩 하나의 핀 순서를 푼다 (기기가 읽을 때와 같게)
fn unscrambled(raw: &[u8]) -> std::vec::Vec<u8> {
    let mut dec = std::vec![0u8; raw.len()];
    for (s, t) in raw.chunks(super::descramble::BLOCK).zip(dec.chunks_mut(super::descramble::BLOCK)) {
        assert!(super::descramble::descramble_block(s, t));
    }
    dec
}

fn big<F: FnOnce() + Send + 'static>(f: F) {
    std::thread::Builder::new().stack_size(64 << 20).spawn(f).unwrap().join().unwrap();
}

fn text(b: &Sc88) -> std::string::String {
    b.lcd().ddram().iter().map(|&c| if (0x20..0x7f).contains(&c) { c as char } else { '.' }).collect()
}

#[test]
fn boots_and_shows_text() {
    let Some((rom, wave)) = load() else { return };
    big(move || {
        let mut b = std::boxed::Box::new(Sc88::new());
        assert!(b.setup(&rom, wave.len(), false));
        let roms = WaveRoms::from_chunks(&wave, WAVE_CHIP_SIZE);
        for _ in 0..(32_000 * 8) {
            b.render_sample(&rom, &roms);
        }
        let t = text(&b);
        std::println!("LCD: {t}");
        assert!(t.chars().any(|c| c.is_ascii_alphabetic()), "LCD 에 글자가 없다: {t}");
    });
}

#[test]
fn note_makes_sound() {
    let Some((rom, wave)) = load() else { return };
    big(move || {
        let mut b = std::boxed::Box::new(Sc88::new());
        assert!(b.setup(&rom, wave.len(), false));
        let roms = WaveRoms::from_chunks(&wave, WAVE_CHIP_SIZE);
        for _ in 0..(32_000 * 8) {
            b.render_sample(&rom, &roms);
        }
        for &x in &[0x90u8, 0x3c, 0x7f] {
            b.midi_in(0, x);
        }
        let mut peak = 0i32;
        for _ in 0..(32_000 * 3) {
            let (l, r) = b.render_sample(&rom, &roms);
            peak = peak.max(l.abs()).max(r.abs());
        }
        std::println!("peak {peak}");
        assert!(peak > 1000, "소리가 안 난다: {peak}");
    });
}

#[test]
fn synth_48k_boot_and_note() {
    use crate::gs::GsSynth;
    use super::synth::Sc88Synth;
    let Some((rom, wave)) = load() else { return };
    big(move || {
        let rom: &'static [u8] = std::vec::Vec::leak(rom);
        let wave: &'static [u8] = std::vec::Vec::leak(wave);
        let mut s = std::boxed::Box::new(Sc88Synth::new());
        assert!(s.start(rom, wave, false));
        let (mut l, mut r) = ([0i32; 512], [0i32; 512]);
        // 인계 문서의 껍데기 부팅과 같은 길이: 렌더 300 → GS 리셋 → 렌더 130 (48 kHz 512 표본씩)
        for _ in 0..300 {
            s.render(&mut l, &mut r);
        }
        s.reset();
        for _ in 0..130 {
            s.render(&mut l, &mut r);
        }
        for &x in &[0x90u8, 0x3c, 0x7f] {
            s.midi(x);
        }
        let mut peak = 0i32;
        for _ in 0..200 {
            s.render(&mut l, &mut r);
            peak = l.iter().chain(r.iter()).fold(peak, |p, &x| p.max(x.abs()));
        }
        std::println!("synth peak {peak}");
        assert!(peak > 300 && peak <= 32767, "peak {peak}");
    });
}

/// 속도 재기: 소리 큰 화음을 눌러 놓고 48 kHz 800 표본(60 fps 한 프레임)을 돌리는 시간. `--ignored --nocapture` 로 본다
#[test]
#[ignore]
fn synth_speed() {
    use crate::gs::GsSynth;
    use super::synth::Sc88Synth;
    let Some((rom, wave)) = load() else { return };
    big(move || {
        let rom: &'static [u8] = std::vec::Vec::leak(rom);
        let wave: &'static [u8] = std::vec::Vec::leak(wave);
        let mut s = std::boxed::Box::new(Sc88Synth::new());
        assert!(s.start(rom, wave, false));
        let (mut l, mut r) = ([0i32; 800], [0i32; 800]);
        for _ in 0..240 {
            s.render(&mut l, &mut r);
        }
        let run = |s: &mut Sc88Synth, l: &mut [i32; 800], r: &mut [i32; 800], frames: u32| {
            let t = std::time::Instant::now();
            let mut worst = 0.0f64;
            for _ in 0..frames {
                let t1 = std::time::Instant::now();
                s.render(l, r);
                worst = worst.max(t1.elapsed().as_secs_f64() * 1000.0);
            }
            (t.elapsed().as_secs_f64() * 1000.0 / f64::from(frames), worst)
        };
        let (avg, worst) = run(&mut s, &mut l, &mut r, 120);
        std::println!("조용할 때: 평균 {avg:.2} ms/프레임, 최악 {worst:.2} ms (프레임 16.7 ms)");
        for k in 0..16u8 {
            for &x in &[0x90u8, 36 + k * 3, 0x70] {
                s.midi(x);
            }
        }
        for _ in 0..30 {
            s.render(&mut l, &mut r);
        }
        let (avg, worst) = run(&mut s, &mut l, &mut r, 120);
        std::println!("16음: 평균 {avg:.2} ms/프레임, 최악 {worst:.2} ms");
    });
}

#[test]
fn vl_boots() {
    let Some((_, wave)) = load() else { return };
    let Ok(mut rom) = std::fs::read(Path::new(DIR).join("ControlROMSC88VL.bin")) else { return };
    for p in rom.as_chunks_mut::<2>().0.iter_mut() {
        p.swap(0, 1);
    }
    big(move || {
        let mut b = std::boxed::Box::new(Sc88::new());
        assert!(b.setup(&rom, wave.len(), true));
        let roms = WaveRoms::from_chunks(&wave, WAVE_CHIP_SIZE);
        for sec in 1..=12 {
            for _ in 0..32_000 {
                b.render_sample(&rom, &roms);
            }
            std::println!("{sec}s LCD: {}", text(&b));
        }
        for &x in &[0x90u8, 0x3c, 0x7f] {
            b.midi_in(0, x);
        }
        let mut peak = 0i32;
        for _ in 0..(32_000 * 3) {
            let (l, r) = b.render_sample(&rom, &roms);
            peak = peak.max(l.abs()).max(r.abs());
        }
        std::println!("VL peak {peak}");
    });
}

// ---------------------------------------------------------------------------------------------
// XPGS (G-800 / XP-GS 카드): 머리 없는 보드, MIDI 는 SCI 로 오간다
// ---------------------------------------------------------------------------------------------

const XPGS_DIR: &str = "H:/msx/NEWmsx/MIDI관련 ROM,패널";

/// 펌웨어와 웨이브 10 MiB: SC-88 칩 넷 + XP-GS 카드 칩 한 개 (모두 핀 순서를 풀어서)
fn load_xpgs() -> Option<(std::vec::Vec<u8>, std::vec::Vec<u8>)> {
    let d = Path::new(XPGS_DIR);
    let rom = std::fs::read(d.join("xpgs/xpgs_control.bin")).ok()?;
    let mut wave = std::vec::Vec::new();
    for n in 0..4 {
        wave.extend(unscrambled(&std::fs::read(d.join(std::format!("sc88/sc88_wave{n}.bin"))).ok()?));
    }
    let raw = std::fs::read(d.join("xpgs/xpgs_wave4.bin")).ok()?;
    if raw.len() != WAVE_CHIP_SIZE {
        return None;
    }
    wave.extend(unscrambled(&raw));
    Some((rom, wave))
}

#[test]
fn xpgs_boots_and_note_makes_sound() {
    let Some((rom, wave)) = load_xpgs() else { return };
    big(move || {
        let mut b = std::boxed::Box::new(Sc88::new());
        assert!(b.setup_xpgs(&rom, wave.len()));
        assert!(b.is_xpgs());
        let roms = WaveRoms::from_chunks(&wave, WAVE_CHIP_SIZE);
        for _ in 0..(32_000 * 8) {
            b.render_sample(&rom, &roms);
        }
        // 머리가 없으니 LCD 는 비어 있다
        assert!(text(&b).chars().all(|c| c == ' ' || c == '.'), "XPGS 에 LCD 글자가 있다");
        for &x in &[0x90u8, 0x3c, 0x7f] {
            b.midi_in(0, x);
        }
        let mut peak = 0i32;
        for _ in 0..(32_000 * 3) {
            let (l, r) = b.render_sample(&rom, &roms);
            peak = peak.max(l.abs()).max(r.abs());
        }
        std::println!("XPGS peak {peak}");
        assert!(peak > 1000, "소리가 안 난다: {peak}");
    });
}

#[test]
fn xpgs_synth_48k_boot_and_note() {
    use crate::gs::GsSynth;
    use super::synth::Sc88Synth;
    let Some((rom, wave)) = load_xpgs() else { return };
    big(move || {
        let rom: &'static [u8] = std::vec::Vec::leak(rom);
        let wave: &'static [u8] = std::vec::Vec::leak(wave);
        let mut s = std::boxed::Box::new(Sc88Synth::new());
        assert!(s.start_xpgs(rom, wave));
        assert_eq!(s.model_name(), "XPGS");
        let (mut l, mut r) = ([0i32; 512], [0i32; 512]);
        for _ in 0..300 {
            s.render(&mut l, &mut r);
        }
        s.reset();
        for _ in 0..130 {
            s.render(&mut l, &mut r);
        }
        for &x in &[0x90u8, 0x3c, 0x7f] {
            s.midi(x);
        }
        let mut peak = 0i32;
        for _ in 0..200 {
            s.render(&mut l, &mut r);
            peak = l.iter().chain(r.iter()).fold(peak, |p, &x| p.max(x.abs()));
        }
        std::println!("XPGS synth peak {peak}");
        assert!(peak > 300 && peak <= 32767, "peak {peak}");
    });
}

/// XPGS 속도 재기 (`--ignored --nocapture`)
#[test]
#[ignore]
fn xpgs_synth_speed() {
    use crate::gs::GsSynth;
    use super::synth::Sc88Synth;
    let Some((rom, wave)) = load_xpgs() else { return };
    big(move || {
        let rom: &'static [u8] = std::vec::Vec::leak(rom);
        let wave: &'static [u8] = std::vec::Vec::leak(wave);
        let mut s = std::boxed::Box::new(Sc88Synth::new());
        assert!(s.start_xpgs(rom, wave));
        let (mut l, mut r) = ([0i32; 800], [0i32; 800]);
        for _ in 0..240 {
            s.render(&mut l, &mut r);
        }
        let run = |s: &mut Sc88Synth, l: &mut [i32; 800], r: &mut [i32; 800], frames: u32| {
            let t = std::time::Instant::now();
            let mut worst = 0.0f64;
            for _ in 0..frames {
                let t1 = std::time::Instant::now();
                s.render(l, r);
                worst = worst.max(t1.elapsed().as_secs_f64() * 1000.0);
            }
            (t.elapsed().as_secs_f64() * 1000.0 / f64::from(frames), worst)
        };
        let (avg, worst) = run(&mut s, &mut l, &mut r, 120);
        std::println!("XPGS 조용할 때: 평균 {avg:.2} ms/프레임, 최악 {worst:.2} ms (프레임 16.7 ms)");
        for k in 0..16u8 {
            for &x in &[0x90u8, 36 + k * 3, 0x70] {
                s.midi(x);
            }
        }
        for _ in 0..30 {
            s.render(&mut l, &mut r);
        }
        let (avg, worst) = run(&mut s, &mut l, &mut r, 120);
        std::println!("XPGS 16음: 평균 {avg:.2} ms/프레임, 최악 {worst:.2} ms");
    });
}

/// XPGS: SCI 로 나가는 MIDI OUT 을 잡는다 (액티브 센싱 0xFE 가 계속 나오고, GS 데이터 요청에는 DT1 이 따라 나올 수 있다)
#[test]
fn xpgs_midi_out_answers_data_request() {
    let Some((rom, wave)) = load_xpgs() else { return };
    big(move || {
        let mut b = std::boxed::Box::new(Sc88::new());
        assert!(b.setup_xpgs(&rom, wave.len()));
        let roms = WaveRoms::from_chunks(&wave, WAVE_CHIP_SIZE);
        for _ in 0..(32_000 * 4) {
            b.render_sample(&rom, &roms);
        }
        // RQ1: 주소 40 01 10, 크기 00 00 10, 검사합 1F
        for &x in &[0xF0u8, 0x41, 0x10, 0x42, 0x11, 0x40, 0x01, 0x10, 0x00, 0x00, 0x10, 0x1F, 0xF7] {
            b.midi_in(0, x);
        }
        let mut out = std::vec::Vec::new();
        for _ in 0..(32_000 * 2) {
            b.render_sample(&rom, &roms);
            while let Some(x) = b.pop_physical_midi_out() {
                out.push(x);
            }
        }
        let data: std::vec::Vec<u8> = out.iter().copied().filter(|&x| x != 0xFE).collect();
        std::println!("XPGS MIDI OUT {} 바이트 (액티브센싱 뺀 것 {}): {:02x?}", out.len(), data.len(), &data[..data.len().min(32)]);
        assert!(out.contains(&0xFE), "MIDI OUT 이 비었다");
    });
}




#[test]
fn voices_follow_notes_and_panel_text_is_readable() {
    use crate::gs::GsSynth;
    let Some((rom, wave)) = load() else { return };
    big(move || {
        let mut s = std::boxed::Box::new(super::synth::Sc88Synth::new());
        assert!(s.start(std::boxed::Box::leak(rom.into_boxed_slice()), std::boxed::Box::leak(wave.into_boxed_slice()), false));
        let (mut l, mut r) = ([0i32; 480], [0i32; 480]);
        for _ in 0..800 {
            s.render(&mut l, &mut r); // 8 초 (48 kHz)
        }
        assert_eq!(s.voices(), Some(0), "조용할 때는 0");
        for &x in &[0x90u8, 0x3c, 0x7f, 0x91, 0x40, 0x7f, 0x92, 0x44, 0x7f] {
            s.midi(x);
        }
        let (mut texts, mut torn) = (0, 0);
        for _ in 0..100 {
            s.render(&mut l, &mut r);
            match s.panel() {
                Some((t, dots)) => {
                    // 화면을 다시 쓰는 순간이 아니면 늘 같은 글자 (이 롬의 첫 곡 이름)
                    assert!(t.starts_with(b"A01001 Piano 1"), "{:?}", core::str::from_utf8(&t));
                    assert_eq!(dots, [0; 16]);
                    texts += 1;
                }
                None => torn += 1,
            }
        }
        std::println!("글자 {texts} 번, 다시 쓰는 중 {torn} 번");
        assert!(texts > 0);
        let n = s.voices().unwrap();
        assert!((1..=64).contains(&n), "{n}");
        for &x in &[0x80u8, 0x3c, 0, 0x81, 0x40, 0, 0x82, 0x44, 0] {
            s.midi(x);
        }
        for _ in 0..1500 {
            s.render(&mut l, &mut r); // 15 초: 꼬리가 다 사라진다
        }
        assert_eq!(s.voices(), Some(0), "소리가 끝나면 0");
    });
}
