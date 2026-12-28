// made in Kim.T.W. 수정일 : 2026-12-13
//! XV-3080 보드 시험 (gearmulator `88emu` 의 `boards/miig5.cpp` 이식 확인, GPL-3.0).
//! 롬 크기 거절은 롬 없이, 부팅·소리·속도·크기 견줌은 진짜 롬이 있어야 하므로 `--ignored` 로 돈다 (롬이 없으면 건너뛴다; 롬은 저장소에 없다).
//! 속도는 `--release` 로 잰다. 소리 WAV 는 저장소 밖 `D:\에뮬만들기\msx\NEWmsx\XV3080_첫소리_20261213.wav` 에 쓴다.

use super::board::*;
use super::synth::{Xv3080Synth, GAIN_Q8};
use crate::gs::GsSynth;
use crate::sc8850::par::ParRun;
use std::boxed::Box;
use std::path::Path;
use std::time::Instant;
use std::vec::Vec;

const DIR: &str = "H:/msx/NEWmsx/MIDI관련 ROM,패널/xv3080";
const SC8850_DIR: &str = "H:/msx/NEWmsx/MIDI관련 ROM,패널/sc8850";
const WAV_OUT: &str = "D:/에뮬만들기/msx/NEWmsx/XV3080_첫소리_20261213.wav";

fn big<F: FnOnce() + Send + 'static>(f: F) {
    std::thread::Builder::new().stack_size(256 << 20).spawn(f).unwrap().join().unwrap();
}

/// 롬 셋 (시험 동안 살아 있게 `'static`)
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
    let cpu = std::fs::read(d.join("xv3080_internal.bin")).ok()?;
    let program = std::fs::read(d.join("xv3080_program_1.11.bin")).ok()?;
    let wave = std::fs::read(d.join("xv3080_wave.bin")).ok()?;
    Some(Files { cpu: Vec::leak(cpu), program: Vec::leak(program), wave: Vec::leak(wave) })
}

/// 불법 명령·슬롯 불법 명령·CPU 주소 오류·DMA 주소 오류 처리기 주소 (VBR 기준)
fn bad_handlers(b: &mut Xv3080, roms: &BoardRoms<'_>) -> [u32; 4] {
    let vbr = b.machine().regs().vbr;
    [4u32, 6, 9, 10].map(|v| b.debug_read32(roms, vbr.wrapping_add(v * 4)))
}

fn lcd_text(b: &Xv3080) -> std::string::String {
    let l = b.lcd();
    let line = |r: usize| l.line(r).iter().map(|&c| if (0x20..0x7f).contains(&c) { c as char } else { '?' }).collect::<std::string::String>();
    std::format!("[{}] / [{}] (켜짐 {})", line(0), line(1), l.on())
}

/// 켜는 시간표 끝까지 돌린다. 걸음마다 PC 가 오류 처리기에 들어가는지 본다. (보드, 오류 처리기에 들어간 횟수)
fn boot(f: &Files, factory: bool, par: Option<&dyn ParRun>) -> (Box<Xv3080>, u32) {
    let roms = f.roms();
    let mut b = Box::new(Xv3080::new());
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
        match par {
            Some(p) => b.render_sample_par(&roms, p),
            None => b.render_sample(&roms),
        };
        samples += 1;
        let pc = b.machine().regs().pc;
        if bad.iter().any(|&h| h != 0 && pc == h) {
            hits += 1;
        }
        assert!(samples < 40 * u64::from(SAMPLE_RATE), "시간표가 끝나지 않는다");
    }
    assert_eq!(samples, boot_samples(factory) + 1);
    (b, hits)
}

fn render(b: &mut Xv3080, roms: &BoardRoms<'_>, n: u32, out: &mut Vec<(i32, i32)>) -> i32 {
    let mut peak = 0i32;
    for _ in 0..n {
        let (l, r) = b.render_sample(roms);
        peak = peak.max(l.abs()).max(r.abs());
        out.push((l, r));
    }
    peak
}

fn send(b: &mut Xv3080, bytes: &[u8]) {
    for &x in bytes {
        b.midi_in(x);
    }
}

/// 32 kHz 스테레오 16비트 WAV (껍데기와 같은 크기: `GAIN_Q8` 를 곱하고 16비트로)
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
            let s = ((i64::from(v) * i64::from(GAIN_Q8)) >> 16).clamp(-32767, 32767) as i16;
            w.extend_from_slice(&s.to_le_bytes());
        }
    }
    std::fs::write(path, w).unwrap();
    std::println!("WAV 씀: {}", path.display());
}

// ---- 롬 없이 ---------------------------------------------------------------------------

#[test]
fn setup_refuses_wrong_rom_sizes() {
    big(|| {
        let mut b = Box::new(Xv3080::new());
        let roms = BoardRoms { cpu: &[0; 16], program: &[], wave: &[] };
        assert!(!b.setup(&roms, false));
        assert!(!b.is_valid());
        assert_eq!(b.render_sample(&roms), (0, 0));
        let mut s = Box::new(Xv3080Synth::new());
        assert!(!s.start(&[], &[], &[]));
        assert!(!s.ready());
    });
}

// ---- 진짜 롬 ---------------------------------------------------------------------------

/// 일을 진짜로 다른 스레드에서 하는 [`ParRun`] (시험용 — 비트까지 같은지 보려고). 수 = 도우미 수 (0 이면 늘 혼자)
struct ThreadPar(usize);

impl ParRun for ThreadPar {
    fn par2(&self, job: &mut (dyn FnMut() + Send), main: &mut dyn FnMut()) {
        if self.0 == 0 {
            job();
            main();
            return;
        }
        std::thread::scope(|s| {
            s.spawn(job);
            main();
        });
    }
    fn helpers(&self) -> usize {
        self.0
    }
    fn try_par(&self, jobs: &mut [&mut (dyn FnMut() + Send)], main: &mut dyn FnMut()) -> bool {
        if jobs.len() > self.0 {
            return false;
        }
        std::thread::scope(|s| {
            for j in jobs.iter_mut() {
                s.spawn(move || j());
            }
            main();
        });
        true
    }
}

/// 공장 초기화 → GM 키 시간표를 오류 처리기에 빠지지 않고 끝까지 돈다. 워치독 리셋도 없고, 화면에 GM 이 보인다
#[test]
#[ignore]
fn xv3080_boots_to_gm_mode() {
    big(|| {
        let Some(f) = load() else {
            std::println!("XV-3080 롬 없음: 건너뜀");
            return;
        };
        let t = Instant::now();
        let (b, hits) = boot(&f, true, None);
        let secs = boot_samples(true) as f64 / f64::from(SAMPLE_RATE);
        let ms = t.elapsed().as_secs_f64() * 1000.0;
        std::println!(
            "부팅 {secs:.2} 초어치 = {ms:.0} ms (1 초어치 {:.0} ms), 상태 {} 명령 {} 예외 {} 리셋 {} 램 끝 {:X?}",
            ms / secs,
            b.cycles(),
            b.machine().cpu().insn_count,
            b.machine().cpu().exc_count,
            b.machine().resets(),
            b.ram_extent()
        );
        std::println!("LCD {}", lcd_text(&b));
        assert_eq!(hits, 0, "오류 처리기에 들어갔다");
        assert_eq!(b.machine().resets(), 1, "워치독 리셋이 났다");
        assert!(b.ram_extent().iter().zip(RAM_KEPT).all(|(&e, k)| e as usize <= k), "들고 있는 램 밖에 썼다");
        let text = b.lcd().text();
        assert!(text.windows(2).any(|w| w == b"GM"), "GM 모드 화면이 아니다");
    });
}

/// GM 노트(채널 1 피아노 C4)와 드럼(채널 10 스네어)에 소리가 나고, 1 초어치 소리에 CPU 가 얼마 드는지 잰다. WAV 를 남긴다
#[test]
#[ignore]
fn xv3080_gm_note_and_drum() {
    big(|| {
        let Some(f) = load() else {
            std::println!("XV-3080 롬 없음: 건너뜀");
            return;
        };
        let roms = f.roms();
        let (mut b, hits) = boot(&f, true, None);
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
        // CPU 와 XP 몫을 나눠 잰다 (노트 둘이 울리는 1 초)
        send(&mut b, &[0x90, 60, 100, 0x99, 38, 100]);
        let mut parts = [0u128; 2];
        for _ in 0..sr {
            b.render_sample_timed(&roms, &mut parts);
        }
        std::println!("1 초어치: SH-2 {:.0} ms · XP 둘 {:.0} ms", parts[0] as f64 / 1e6, parts[1] as f64 / 1e6);
        std::println!(
            "조용 {silence} · 노트 {note} (목소리 {voices}) · 뗀 뒤 {release} · 드럼 {drum} · 드럼 뒤 {drum_tail} (24비트 최대 {}) · 버린 MIDI {}",
            1 << 23,
            b.midi_in_dropped()
        );
        std::println!("CPU: 소리 {audio:.1} 초에 {:.0} ms → 1 초어치 {:.0} ms", elapsed * 1000.0, elapsed * 1000.0 / audio);
        std::println!("LCD {}", lcd_text(&b));
        std::println!("램 끝 {:X?}", b.ram_extent());
        assert!(b.ram_extent().iter().zip(RAM_KEPT).all(|(&e, k)| e as usize <= k), "들고 있는 램 밖에 썼다");
        write_wav(Path::new(WAV_OUT), &wav);
        assert!(note > 0x2_0000, "노트 소리가 너무 작다: {note}");
        assert!(drum > 0x2_0000, "드럼 소리가 너무 작다: {drum}");
        assert!(note > silence * 8 && drum > silence * 8);
    });
}

/// 정해진 연주 (표본 번호, MIDI 바이트) — 화음·드럼·리버브/코러스 보냄·음색 바꿈·떼기
fn script() -> Vec<(u32, Vec<u8>)> {
    std::vec![
        (0, std::vec![0xc0, 49, 0xb0, 0x5b, 0x7f, 0xb0, 0x5d, 0x7f]),
        (0, std::vec![0xc1, 81, 0xb1, 0x5b, 0x60, 0xb1, 0x5d, 0x50]),
        (10, std::vec![0x90, 60, 100]),
        (3000, std::vec![0x90, 64, 90, 0x90, 67, 95]),
        (6000, std::vec![0x91, 72, 110, 0x99, 36, 120]),
        (9000, std::vec![0x90, 71, 80, 0x99, 38, 100, 0x99, 42, 90]),
        (14_000, std::vec![0x91, 76, 100, 0x99, 49, 127]),
        (20_000, std::vec![0x80, 60, 0, 0x81, 72, 0]),
        (24_000, std::vec![0xc0, 5, 0x90, 48, 100, 0x90, 55, 100, 0x90, 59, 100]),
        (30_000, std::vec![0xb0, 0x7b, 0]),
        (34_000, std::vec![0x90, 40, 120, 0x90, 44, 120, 0x90, 47, 120, 0x90, 52, 120]),
        (60_000, std::vec![0x80, 40, 0]),
    ]
}

/// FNV-1a 64 에 표본 하나
fn feed(h: &mut u64, (l, r): (i32, i32)) {
    for b in l.to_le_bytes().into_iter().chain(r.to_le_bytes()) {
        *h ^= u64::from(b);
        *h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
}

/// 켜는 시간표 끝까지 + 연주 3 초의 모든 표본 해시. `render` 가 표본 하나를 낸다
fn run_hash(f: &Files, mut render: impl FnMut(&mut Xv3080, &BoardRoms<'_>) -> (i32, i32)) -> u64 {
    let roms = f.roms();
    let mut b = Box::new(Xv3080::new());
    assert!(b.setup(&roms, true));
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    while !b.booted() {
        feed(&mut h, render(&mut b, &roms));
    }
    let sc = script();
    let mut next = 0;
    let mut peak = 0;
    for t in 0..SAMPLE_RATE * 3 {
        while next < sc.len() && sc[next].0 == t {
            send(&mut b, &sc[next].1);
            next += 1;
        }
        let x = render(&mut b, &roms);
        peak = peak.max(x.0.abs());
        feed(&mut h, x);
    }
    assert!(peak > 0x1_0000, "소리가 안 난다: {peak}");
    h
}

/// 기록해 둔 기대 해시: 예전 길(DSP 풀이 길, 2026-12-13 빠른 이은 DSP 전)로 켜고 연주한 것
const XV_HASH: u64 = 0x54f0_43a7_5e44_95e0;

/// 이은 DSP 를 빠른 길·두 코어로 나눠도 소리가 비트까지 같다: 풀이 길(예전) · 혼자 빠른 길 · 도우미 0~3 개 (켜는 시간표부터 연주까지)
#[test]
#[ignore]
fn xv3080_split_hash_matches_reference() {
    big(|| {
        let Some(f) = load() else {
            return;
        };
        let t = Instant::now();
        let reference = run_hash(&f, |b, r| b.render_sample_reference(r));
        std::println!("HASH xv3080 풀이 길 = {reference:#018x} ({:.1} 초)", t.elapsed().as_secs_f64());
        if XV_HASH != 0 {
            assert_eq!(reference, XV_HASH, "풀이 길 출력이 기록과 다르다");
        }
        let t = Instant::now();
        let fast = run_hash(&f, |b, r| b.render_sample(r));
        std::println!("HASH xv3080 빠른 길 = {fast:#018x} ({:.1} 초)", t.elapsed().as_secs_f64());
        assert_eq!(fast, reference, "빠른 길이 다르다");
        for n in 0..=3 {
            let p = ThreadPar(n);
            let t = Instant::now();
            let got = run_hash(&f, |b, r| b.render_sample_par(r, &p));
            std::println!("HASH xv3080 도우미 {n} = {got:#018x} ({:.1} 초)", t.elapsed().as_secs_f64());
            assert_eq!(got, reference, "도우미 {n} 개로 나눈 길이 다르다");
        }
    });
}

/// 같은 노트(세기 127, 1 초)를 48 kHz 껍데기 둘에서 내어 SC-8850 과 크기를 견준다 (`GAIN_Q8` 고르기)
#[test]
#[ignore]
fn xv3080_level_vs_sc8850() {
    big(|| {
        let Some(f) = load() else {
            return;
        };
        let d = Path::new(SC8850_DIR);
        let (Ok(cpu), Ok(prog), Ok(data), Ok(wave)) = (
            std::fs::read(d.join("sc8850_internal.bin")),
            std::fs::read(d.join("sc8850_program.bin")),
            std::fs::read(d.join("sc8850_data.bin")),
            std::fs::read(d.join("sc8850_wave_unscrambled.bin")),
        ) else {
            std::println!("SC-8850 롬 없음: 건너뜀");
            return;
        };
        let mut p50 = Box::new(crate::sc8850::synth::Sc8850Synth::new());
        assert!(p50.start(Vec::leak(cpu), &prog, Vec::leak(data), Vec::leak(wave)));
        let mut xv = Box::new(Xv3080Synth::new());
        assert!(xv.start(f.cpu, f.program, f.wave));
        let (mut l, mut r) = ([0i32; 480], [0i32; 480]);
        while !xv.boot_run(512) {}
        for _ in 0..300 {
            p50.render(&mut l, &mut r);
        }
        p50.reset();
        xv.reset();
        for _ in 0..130 {
            p50.render(&mut l, &mut r);
            xv.render(&mut l, &mut r);
        }
        let level = |s: &mut dyn GsSynth, prog: u8, ch: u8, note: u8| {
            for &x in &[0xC0 | ch, prog, 0x90 | ch, note, 0x7f] {
                s.midi(x);
            }
            let (mut a, mut b) = ([0i32; 480], [0i32; 480]);
            let (mut peak, mut sum, mut n) = (0, 0f64, 0f64);
            for _ in 0..100 {
                s.render(&mut a, &mut b);
                for &x in a.iter().chain(b.iter()) {
                    peak = peak.max(x.abs());
                    sum += f64::from(x) * f64::from(x);
                    n += 1.0;
                }
            }
            for &x in &[0x80 | ch, note, 0] {
                s.midi(x);
            }
            for _ in 0..100 {
                s.render(&mut a, &mut b);
            }
            (peak, (sum / n).sqrt())
        };
        let mut ratios = Vec::new();
        for (prog, ch, note) in [(0u8, 0u8, 60u8), (48, 0, 60), (80, 0, 72), (0, 9, 38)] {
            let (xp, xr) = level(&mut *xv, prog, ch, note);
            let (sp, srms) = level(&mut *p50, prog, ch, note);
            let ratio = srms / xr.max(1.0);
            ratios.push(ratio);
            std::println!(
                "프로그램 {prog:3} 채널 {} 음 {note}: XV-3080 최고 {xp:6} RMS {xr:8.1} | SC-8850 최고 {sp:6} RMS {srms:8.1} | RMS 비 {ratio:.2} (GAIN_Q8 {GAIN_Q8})",
                ch + 1
            );
        }
        let geo = ratios.iter().map(|r| r.ln()).sum::<f64>() / ratios.len() as f64;
        std::println!("기하 평균 비 {:.2} → 맞추려면 GAIN_Q8 ≈ {:.0}", geo.exp(), f64::from(GAIN_Q8) * geo.exp());
    });
}

/// 빽빽한 곡(아홉 채널 화음 + 드럼)에서 부분마다 1 초어치 시간과 CPU 가 XP 창에 닿는 모양을 잰다 (`--release --ignored --nocapture`)
#[test]
#[ignore]
fn xv3080_profile_dense() {
    big(|| {
        let Some(f) = load() else {
            return;
        };
        let roms = f.roms();
        let (mut b, _) = boot(&f, true, None);
        let progs = [0u8, 48, 49, 89, 52, 24, 33, 61, 80];
        for (ch, &p) in progs.iter().enumerate() {
            send(&mut b, &[0xC0 | ch as u8, p]);
        }
        let sr = SAMPLE_RATE;
        let mut t = [0u128; 4];
        let mut touched = 0u32;
        let mut dsp_touched = 0u32;
        let mut kinds = [0u64; 6];
        let mut max_voices = 0u8;
        let _ = super::board::probe::take();
        crate::sc88::xp::dsp_link_rounds_take();
        let secs = 3;
        for s in 0..secs * sr {
            if s % (sr / 8) == 0 {
                send(&mut b, &[0x99, 36 + (s / (sr / 8) % 6) as u8, 110]);
            }
            if s % (sr / 2) == 0 {
                let base = 48 + (s / (sr / 2) % 4) as u8 * 2;
                for ch in 0..progs.len() as u8 {
                    for k in [0u8, 4, 7, 12] {
                        send(&mut b, &[0x90 | ch, base + k + ch, 90]);
                    }
                }
            }
            b.render_sample_prof(&roms, &mut t);
            let k = super::board::probe::take();
            if k.iter().any(|&x| x > 0) {
                touched += 1;
            }
            if k[2] + k[3] > 0 {
                dsp_touched += 1;
            }
            for i in 0..6 {
                kinds[i] += u64::from(k[i]);
            }
            max_voices = max_voices.max(b.active_voices());
        }
        let ms = |x: u128| x as f64 / 1e6 / f64::from(secs);
        std::println!(
            "1 초어치 (목소리 최대 {max_voices}): SH-2 {:.1} ms · XP0 목소리 {:.1} · XP1 목소리 {:.1} · 이은 DSP {:.1} · 합 {:.1}",
            ms(t[0]),
            ms(t[1]),
            ms(t[2]),
            ms(t[3]),
            ms(t.iter().sum())
        );
        std::println!(
            "XP 창에 닿은 표본 {touched}/{} · DSP 칸에 닿은 표본 {dsp_touched} · 종류 [목소리 읽기·쓰기, DSP 읽기·쓰기, 전역 읽기·쓰기] {kinds:?}",
            secs * sr
        );
        for (i, (r, w)) in b.link_points().into_iter().enumerate() {
            std::println!("XP{i} SDIA 읽는 칸 {r:?} · A 줄 내는 칸 {w:?}");
        }
        std::println!("이은 DSP 번갈아 돈 횟수 / 표본 = {:.2}", crate::sc88::xp::dsp_link_rounds_take() as f64 / f64::from(secs * sr));
        // 48 kHz 변환 몫
        let mut rs = crate::resample::Resampler::new();
        rs.design(SAMPLE_RATE);
        let t0 = Instant::now();
        let mut acc = 0i64;
        let mut frac = 0u32;
        let step = ((u64::from(SAMPLE_RATE) << 16) / 48_000) as u32;
        for i in 0..48_000 * secs {
            frac = frac.wrapping_add(step);
            while frac >= 0x10000 {
                frac -= 0x10000;
                rs.push((i as i32 * 7) & 0x7fff, (i as i32 * 3) & 0x7fff);
            }
            let (l, r) = rs.out(frac);
            acc += i64::from(l + r);
        }
        std::println!("48 kHz 변환 1 초어치 {:.2} ms ({acc})", t0.elapsed().as_secs_f64() * 1000.0 / f64::from(secs));
    });
}
