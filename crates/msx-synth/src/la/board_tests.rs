// made in Kim.T.W. 수정일 : 2026-12-16
//! 진짜 롬으로 LA 보드 네 기종을 켜 본다 (롬이 없으면 건너뜀). 롬 폴더: `X86MSX_LA_ROMS` 또는 local/롬모음_20261214.

use super::board::{LaBoard, Model, SAMPLE_RATE};
use std::path::PathBuf;

fn dir() -> PathBuf {
    match std::env::var_os("X86MSX_LA_ROMS") {
        Some(p) => PathBuf::from(p),
        None => PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../local/롬모음_20261214/1_MIDI_음원롬/mt32_cm32"),
    }
}

struct Set {
    model: Model,
    control: Vec<u8>,
    pcm: Vec<u8>,
    reverb: Vec<u8>,
}

fn load(model: Model) -> Option<Set> {
    let d = dir();
    let read = |n: &str| std::fs::read(d.join(n)).ok();
    let (control, reverb) = match model {
        Model::Mt32Old => ("mt32_control_1.0.7.bin", "mt32old_reverb_r15179857.bin"),
        Model::Mt32New => ("mt32_control_2.0.7.bin", "mt32new_reverb_r15179917.bin"),
        Model::Cm32l => ("cm32l_control_1.02.bin", "mt32new_reverb_r15179917.bin"),
        Model::Cm32ln => ("cm32ln_control_1.00.bin", "mt32new_reverb_r15179917.bin"),
    };
    let mut pcm = read("mt32_wave_r15449121.bin")?;
    if model.pcm_size() > pcm.len() {
        pcm.extend(read("cm32l_wave_ext_r15179945.bin")?);
    }
    Some(Set { model, control: read(control)?, pcm, reverb: read(reverb)? })
}

fn text(board: &LaBoard) -> String {
    board.lcd().text().iter().map(|&c| if (0x20..0x7f).contains(&c) { c as char } else { '#' }).collect()
}

/// `seconds` 만큼 돌려 (최대 크기, 제곱평균제곱근) 을 준다
fn run(board: &mut LaBoard, pcm: &[u8], seconds: f32) -> (f32, f32) {
    let mut peak = 0.0f32;
    let mut sum = 0.0f64;
    let n = (SAMPLE_RATE as f32 * seconds) as u32;
    for _ in 0..n {
        let (l, r) = board.render_sample(pcm);
        peak = peak.max(l.abs()).max(r.abs());
        sum += f64::from(l * l + r * r);
    }
    (peak, (sum / f64::from(n) / 2.0).sqrt() as f32)
}

#[test]
fn every_model_boots_and_plays() {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            for model in [Model::Mt32Old, Model::Mt32New, Model::Cm32l, Model::Cm32ln] {
                let Some(set) = load(model) else {
                    eprintln!("SKIP {model:?}: 롬 없음");
                    continue;
                };
                let mut board = Box::new(LaBoard::new());
                assert!(board.setup(set.model, &set.control, &set.reverb), "{model:?}: 롬 크기");
                let start = std::time::Instant::now();
                let mut shown = String::new();
                for half in 1..=16 {
                    run(&mut board, &set.pcm, 0.5);
                    let now = text(&board);
                    if now != shown {
                        eprintln!("{model:?} {:>4.1}s |{now}|", half as f32 * 0.5);
                        shown = now;
                    }
                }
                let quiet = run(&mut board, &set.pcm, 0.5);
                // 채널 2 (파트 1) 에 화음
                for b in [0x91, 60, 100, 0x91, 64, 100, 0x91, 67, 100] {
                    assert!(board.midi_in(b));
                }
                let loud = run(&mut board, &set.pcm, 2.0);
                let spent = start.elapsed().as_secs_f32();
                eprintln!("{model:?}: 조용할 때 {quiet:?}, 화음 {loud:?}, 10.5 초 분량 계산 {spent:.2} s |{}|", text(&board));
                assert!(loud.1 > quiet.1 + 50.0, "{model:?}: 소리가 안 남");
            }
        })
        .unwrap()
        .join()
        .unwrap();
}

// ---- 원본 보드와 비트 비교 (기준값: rust/tools/la_ref/board.cpp) ----

const SONG: &[u8] = &[
    0xf0, 0x41, 0x10, 0x16, 0x12, 0x10, 0x00, 0x01, 0x00, 0x05, 0x05, 0x65, 0xf7,
    0xc1, 0x30, 0xc2, 0x44, 0xc3, 0x19,
    0x91, 60, 100, 0x91, 64, 90, 0x91, 67, 80,
    0x92, 48, 110, 0x93, 72, 70,
    0x99, 36, 120, 0x99, 42, 90, 0x99, 38, 100,
    0xb1, 64, 127, 0xe1, 0, 80, 0xb2, 1, 100,
    0x81, 60, 0, 0x81, 64, 0, 0x81, 67, 0,
    0x94, 36, 127, 0x95, 84, 127, 0x96, 55, 127, 0x97, 79, 100, 0x98, 43, 100,
];

/// 10 초~15 초의 (DAC 값 요약, VCA 뒤 값 요약)
fn hashes(set: &Set) -> Vec<(u64, u64)> {
    let mut board = Box::new(LaBoard::new());
    assert!(board.setup(set.model, &set.control, &set.reverb));
    let (mut acc, mut sent) = (0u32, 0usize);
    let mut out = Vec::new();
    for second in 0..16u32 {
        let mut dac = 0xcbf2_9ce4_8422_2325u64;
        let mut analog = dac;
        let mix = |h: &mut u64, v: u32| *h = (*h ^ u64::from(v)).wrapping_mul(0x100_0000_01b3);
        for _ in 0..SAMPLE_RATE {
            // 원본 도구와 같은 시각에 같은 바이트: 보드의 줄은 넣은 바로 그 표본에 나간다
            acc += 3125;
            if acc >= 32000 {
                acc -= 32000;
                if second >= 10 && sent < SONG.len() {
                    board.hw_feed(SONG[sent]);
                    sent += 1;
                }
            }
            let (l, r) = board.render_sample(&set.pcm);
            for v in board.dac_buses() {
                mix(&mut dac, v as u32);
            }
            mix(&mut analog, l.to_bits());
            mix(&mut analog, r.to_bits());
        }
        if second >= 10 {
            out.push((dac, analog));
        }
    }
    out
}

#[test]
fn boards_match_original_bit_for_bit() {
    #[rustfmt::skip]
    const EXPECTED: [(Model, [(u64, u64); 6]); 4] = [
        (Model::Mt32Old, [(0x36043d710460e499, 0x2487e99a55f22f25), (0xa46388bebbba620f, 0x0e0d9cef0d3b3b25), (0x7d4a595b79bc3b23, 0xdd6345aeadbacb25), (0x2a41bb79df5b5b79, 0x81775afbe9ccc325), (0x4cdd732553601fdf, 0xb8e260b753ee1b25), (0xf38b54eca87aac55, 0x2046b70330dc0b25)]),
        (Model::Mt32New, [(0x556a077f885357f1, 0x595ed6f3ee5fb3fe), (0x7a4218f70ed5ab25, 0x34bd63aa1fe916a9), (0x170b7565b6e53c7c, 0x90369e5ab09a0388), (0xa205138c667989b2, 0xb3680ee5db9ea945), (0x632faa402c86ae5f, 0x747d1e914cb7af75), (0x8b85b1e09d2636f7, 0x1ecf81461af18053)]),
        (Model::Cm32l, [(0xdb6983b8977c8ce6, 0x27efd8605105839d), (0xb360882c7b81812b, 0xa64e4c22502a9335), (0x1c09aa3ee30ed316, 0xa8b2cdef121bdbb6), (0xc530928ad5c87aa0, 0xb7678ceb1e0cd48a), (0xb23ae882b9f85bb6, 0xea289ab5252d6dda), (0x221a889c92d239ab, 0x58bcd93cac2127cb)]),
        (Model::Cm32ln, [(0x0182eb913e8e85b2, 0x78ee6c63eff2c6cc), (0x81d0018a8d58b78d, 0x5a591cd6048a1b56), (0xec827242fe189144, 0x3a88ae3db8472d02), (0xa1ace812fb2f2d09, 0x3effd25e97b86910), (0x48ebe0212d87cc00, 0x0e2b85bd43a7c22b), (0x6d241c8fb6d4b1f1, 0x31279e4e3e666e37)]),
    ];
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            let mut wrong = Vec::new();
            for (model, want) in EXPECTED {
                let Some(set) = load(model) else {
                    eprintln!("SKIP {model:?}: 롬 없음");
                    continue;
                };
                for (i, (got, want)) in hashes(&set).iter().zip(want).enumerate() {
                    if *got != want {
                        eprintln!("{model:?} {} 초: dac {} analog {}", 10 + i, got.0 == want.0, got.1 == want.1);
                        wrong.push((model, 10 + i));
                    }
                }
            }
            assert!(wrong.is_empty(), "원본과 다름: {wrong:?}");
        })
        .unwrap()
        .join()
        .unwrap();
}
