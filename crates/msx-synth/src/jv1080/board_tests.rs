// made in Kim.T.W. 수정일 : 2026-12-13
//! JV-1080 보드 시험 (gearmulator `88emu` 의 `boards/nu10b.cpp` 이식 확인, GPL-3.0).
//! 켜는 시간표·MIDI 늦춤·웨이브 롬 풀기 크기는 롬 없이, 부팅·소리·속도는 진짜 롬이 있어야 하므로 `--ignored` 로 돈다
//! (롬이 없으면 건너뛴다; 롬은 저장소에 없다). 환경 변수 `X86MSX_PREVIEW` 가 있으면 그 폴더에 WAV 를 쓴다.

use super::board::*;
use super::gate_array::{IRQ_STATUS, SOURCE_TIMER_TICK};
use crate::gs::GsSynth;
use std::boxed::Box;
use std::path::Path;
use std::time::Instant;
use std::vec::Vec;

const DIR: &str = "H:/msx/NEWmsx/MIDI관련 ROM,패널/jv1080";

fn big<F: FnOnce() + Send + 'static>(f: F) {
    std::thread::Builder::new().stack_size(64 << 20).spawn(f).unwrap().join().unwrap();
}

/// 롬 셋 (풀어 둔 웨이브 포함, 시험 동안 살아 있게 `'static`)
#[derive(Clone, Copy)]
struct Files {
    cpu: &'static [u8],
    program: &'static [u8],
    wave: &'static [u8],
}

impl Files {
    fn roms(&self) -> BoardRoms<'static> {
        BoardRoms { cpu: self.cpu, program: self.program, wave: self.wave }
    }
}

fn load() -> Option<Files> {
    let d = Path::new(DIR);
    let cpu = std::fs::read(d.join("jv1080_internal.bin")).ok()?;
    let program = std::fs::read(d.join("jv1080_program.bin")).ok()?;
    let mut chips: Vec<Vec<u8>> = Vec::new();
    for i in 0..WAVE_CHIPS {
        chips.push(std::fs::read(d.join(std::format!("jv1080_wave{i}.bin"))).ok()?);
    }
    let mut wave = std::vec![0u8; WAVE_SIZE];
    assert!(descramble_waves([&chips[0], &chips[1], &chips[2], &chips[3]], &mut wave));
    Some(Files { cpu: Vec::leak(cpu), program: Vec::leak(program), wave: Vec::leak(wave) })
}

/// 불법 명령·슬롯 불법 명령·CPU 주소 오류·DMA 주소 오류 처리기 주소 (VBR 기준)
fn bad_handlers(b: &mut Jv1080, roms: &BoardRoms<'_>) -> [u32; 4] {
    let vbr = b.machine().regs().vbr;
    [4u32, 6, 9, 10].map(|v| b.debug_read32(roms, vbr.wrapping_add(v * 4)))
}

/// 켜는 시간표 끝까지 돌린다. 걸음마다 PC 가 오류 처리기에 들어가는지 본다. (보드, 오류 처리기에 들어간 횟수)
fn boot(f: &Files, factory: bool) -> (Box<Jv1080>, u32) {
    let roms = f.roms();
    let mut b = Box::new(Jv1080::new());
    assert!(b.setup(&roms, factory));
    let mut vbr = u32::MAX;
    let mut bad = [0u32; 4];
    let mut hits = 0u32;
    let mut samples = 0u64;
    while !b.booted() {
        if b.machine().regs().vbr != vbr {
            vbr = b.machine().regs().vbr;
            bad = bad_handlers(&mut b, &roms);
        }
        b.render_sample(&roms);
        samples += 1;
        let pc = b.machine().regs().pc;
        if bad.iter().any(|&h| h != 0 && pc == h) {
            hits += 1;
        }
        assert!(samples < 40 * u64::from(SAMPLE_RATE), "시간표가 끝나지 않는다");
    }
    // 시간표 표본 다음의 첫 표본에서 끝난 것을 알게 된다 (그 표본은 보통 표본: MIDI 도 들어간다)
    assert_eq!(samples, boot_samples(factory) + 1);
    (b, hits)
}

/// 표본 `n` 개를 돌려 (최대 절댓값, 왼·오 섞어 담은 표본)
fn render(b: &mut Jv1080, roms: &BoardRoms<'_>, n: u32, out: &mut Vec<(i32, i32)>) -> i32 {
    let mut peak = 0i32;
    for _ in 0..n {
        let (l, r) = b.render_sample(roms);
        peak = peak.max(l.abs()).max(r.abs());
        out.push((l, r));
    }
    peak
}

fn send(b: &mut Jv1080, bytes: &[u8]) {
    for &x in bytes {
        b.midi_in(x);
    }
}

/// 32 kHz 스테레오 16비트 WAV (24비트 값을 8비트 내림)
fn write_wav(path: &Path, frames: &[(i32, i32)]) {
    let data_len = (frames.len() * 4) as u32;
    let mut w = Vec::with_capacity(44 + data_len as usize);
    w.extend_from_slice(b"RIFF");
    w.extend_from_slice(&(36 + data_len).to_le_bytes());
    w.extend_from_slice(b"WAVEfmt ");
    w.extend_from_slice(&16u32.to_le_bytes());
    w.extend_from_slice(&1u16.to_le_bytes());
    w.extend_from_slice(&2u16.to_le_bytes());
    w.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    w.extend_from_slice(&(SAMPLE_RATE * 4).to_le_bytes());
    w.extend_from_slice(&4u16.to_le_bytes());
    w.extend_from_slice(&16u16.to_le_bytes());
    w.extend_from_slice(b"data");
    w.extend_from_slice(&data_len.to_le_bytes());
    for &(l, r) in frames {
        for v in [l, r] {
            w.extend_from_slice(&((v >> 8).clamp(-32768, 32767) as i16).to_le_bytes());
        }
    }
    std::fs::write(path, w).unwrap();
    std::println!("WAV 씀: {}", path.display());
}

// ---- 롬 없이 ---------------------------------------------------------------------------

#[test]
fn boot_timeline_lengths() {
    // 4 초 + SHIFT/PERFORM(40+40+90 ms) + 1 초
    let hold = u64::from(SAMPLE_RATE) * 40 / 1000;
    let gap = u64::from(SAMPLE_RATE) * 90 / 1000;
    let sr = u64::from(SAMPLE_RATE);
    assert_eq!(boot_samples(false), 4 * sr + hold * 2 + gap + sr);
    // 공장 초기화: 탭 12 번 + 1.5 + 1 + 0.7 초
    let tap = hold + gap;
    assert_eq!(boot_samples(true), boot_samples(false) + 12 * tap + sr * 3 / 2 + sr + sr * 7 / 10);
}

#[test]
fn wave_descramble_refuses_wrong_sizes() {
    let small = [0u8; 16];
    let mut out = std::vec![0u8; WAVE_SIZE];
    assert!(!descramble_waves([&small, &small, &small, &small], &mut out));
    let chip = std::vec![0u8; WAVE_CHIP_SIZE];
    let mut short = std::vec![0u8; 16];
    assert!(!descramble_waves([&chip, &chip, &chip, &chip], &mut short));
    assert!(descramble_waves([&chip, &chip, &chip, &chip], &mut out));
}

#[test]
fn setup_refuses_wrong_rom_sizes() {
    big(|| {
        let mut b = Box::new(Jv1080::new());
        let roms = BoardRoms { cpu: &[0; 16], program: &[], wave: &[] };
        assert!(!b.setup(&roms, false));
        assert!(!b.is_valid());
        assert_eq!(b.render_sample(&roms), (0, 0));
    });
}

// ---- 진짜 롬 ---------------------------------------------------------------------------

/// 공장 초기화 → SHIFT + PERFORM 시간표를 오류 처리기에 빠지지 않고 끝까지 돈다. 틱 인터럽트도 계속 받는다.
#[test]
#[ignore]
fn jv1080_boots_to_gm_mode() {
    big(|| {
        let Some(f) = load() else {
            std::println!("JV-1080 롬 없음: 건너뜀");
            return;
        };
        let t = Instant::now();
        let (mut b, hits) = boot(&f, true);
        let secs = boot_samples(true) as f64 / f64::from(SAMPLE_RATE);
        std::println!(
            "부팅 {secs:.2} 초어치 = {:.0} ms, 상태 {} 명령 {} 예외 {} ICR {:04X} 리셋 {}",
            t.elapsed().as_secs_f64() * 1000.0,
            b.cycles(),
            b.machine().cpu().insn_count,
            b.machine().cpu().exc_count,
            b.machine().intc().icr(),
            b.machine().resets()
        );
        assert_eq!(hits, 0, "오류 처리기에 들어갔다");
        assert_eq!(b.machine().resets(), 1, "워치독 리셋이 났다");
        // 펌웨어가 RTOS 틱을 계속 받고 있나: 0.1 초 동안 IRQ5 원인에 틱이 보이고 선이 계속 서 있지 않다
        let roms = f.roms();
        let mut low = 0u32;
        let mut tick_seen = false;
        for _ in 0..SAMPLE_RATE / 10 {
            b.render_sample(&roms);
            low += u32::from(b.gate_array().irq_line());
            tick_seen |= b.gate_array().peek(IRQ_STATUS) == SOURCE_TIMER_TICK;
        }
        std::println!("IRQ5 선 서 있던 표본 {low} / {}", SAMPLE_RATE / 10);
        assert!(tick_seen);
        assert!(low < SAMPLE_RATE / 10, "IRQ5 가 받히지 않는다");
    });
}

/// GM 노트(채널 1 프로그램 0, 노트 60 세기 100)와 드럼(채널 10 노트 38)에 소리가 나고, 1 초어치 소리에 CPU 가 얼마 드는지 잰다
#[test]
#[ignore]
fn jv1080_gm_note_and_drum() {
    big(|| {
        let Some(f) = load() else {
            std::println!("JV-1080 롬 없음: 건너뜀");
            return;
        };
        let roms = f.roms();
        let (mut b, hits) = boot(&f, true);
        assert_eq!(hits, 0);
        let sr = SAMPLE_RATE;
        let mut wav = Vec::new();
        let t = Instant::now();
        let silence = render(&mut b, &roms, sr / 2, &mut wav);
        send(&mut b, &[0xC0, 0x00, 0x90, 60, 100]);
        let note = render(&mut b, &roms, sr * 3 / 2, &mut wav);
        let voices = b.active_voices();
        send(&mut b, &[0x80, 60, 0]);
        let release = render(&mut b, &roms, sr, &mut wav);
        send(&mut b, &[0x99, 38, 100]);
        let drum = render(&mut b, &roms, sr / 2, &mut wav);
        send(&mut b, &[0x89, 38, 0]);
        let drum_tail = render(&mut b, &roms, sr / 2, &mut wav);
        let elapsed = t.elapsed().as_secs_f64();
        let audio = wav.len() as f64 / f64::from(sr);
        std::println!(
            "조용 {silence} · 노트 {note} (목소리 {voices}) · 뗀 뒤 {release} · 드럼 {drum} · 드럼 뒤 {drum_tail} (24비트 최대 {})",
            1 << 23
        );
        std::println!(
            "CPU: 소리 {audio:.1} 초에 {:.0} ms → 1 초어치 {:.0} ms",
            elapsed * 1000.0,
            elapsed * 1000.0 / audio
        );
        if let Ok(dir) = std::env::var("X86MSX_PREVIEW") {
            write_wav(&Path::new(&dir).join("jv1080_gm_note_drum.wav"), &wav);
        }
        assert!(note > 0x2_0000, "노트 소리가 너무 작다: {note}");
        assert!(drum > 0x2_0000, "드럼 소리가 너무 작다: {drum}");
        assert!(note > silence * 8 && drum > silence * 8);
    });
}

/// 48 kHz 껍데기도 켜지고(시간표는 render 가 밟는다) 노트에 소리가 난다
#[test]
#[ignore]
fn jv1080_synth_48k_note() {
    big(|| {
        let Some(f) = load() else {
            return;
        };
        let mut s = Box::new(super::synth::Jv1080Synth::new());
        assert!(s.start(f.cpu, f.program, f.wave));
        let (mut l, mut r) = ([0i32; 480], [0i32; 480]);
        // 시간표가 끝나기 전에 넣은 MIDI 는 기다렸다 들어간다
        s.reset();
        while !s.booted() {
            s.render(&mut l, &mut r);
        }
        for _ in 0..20 {
            s.render(&mut l, &mut r);
        }
        for &x in &[0x90u8, 64, 110] {
            s.midi(x);
        }
        let mut peak = 0i32;
        for _ in 0..100 {
            s.render(&mut l, &mut r);
            peak = l.iter().chain(r.iter()).fold(peak, |p, &x| p.max(x.abs()));
        }
        std::println!("JV-1080 48 kHz 껍데기 최대 {peak}");
        assert!(peak > 300 && peak <= 32767, "peak {peak}");
    });
}
