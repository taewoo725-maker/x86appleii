// made in Kim.T.W. 수정일 : 2026-12-16
//! 세 보드(SC-88 · SC-88Pro · SC-8850)의 출력 해시 회귀 시험. 최적화가 소리를 한 비트도 바꾸지 않았는지 본다.
//! 롬을 부팅해 5 초 돌리고, 겹친 음·드럼·리버브/코러스를 눌러 3 초 더 돌린 뒤, 나온 모든 표본(왼쪽·오른쪽)의 FNV-1a 해시를 센다.
//! 롬이 없으면 건너뛴다. 기대값이 0 이면 (처음 기록 때) 해시만 찍는다 (`--nocapture`).

use super::board::{Sc88, WAVE_CHIP_SIZE};
use super::descramble::{descramble_block, BLOCK};
use super::pro::{Sc88Pro, WAVE_SIZE, WAVE_WINDOW};
use super::xp::WaveRoms;
use crate::sc8850::board::{BoardRoms, Sc8850, CPU_ROM_SIZE, DATA_ROM_SIZE, PROGRAM_ROM_SIZE, WAVE_SIZE as WAVE_8850};
use std::path::Path;

/// 기록해 둔 기대 해시 (최적화 전 기준)
const SC88_HASH: u64 = 0x9ab21fbb27e51eed; // 2026-12-15: 웨이브 롬을 풀어 읽게 고친 뒤 다시 기록
const PRO_HASH: u64 = 0xa1021e5453c84bf0;
const SC8850_HASH: u64 = 0xa9748ded41537894;

const BOOT_SAMPLES: u32 = 32_000 * 5;
const PLAY_SAMPLES: u32 = 32_000 * 3;

fn big<F: FnOnce() + Send + 'static>(f: F) {
    std::thread::Builder::new().stack_size(64 << 20).spawn(f).unwrap().join().unwrap();
}

/// FNV-1a (64비트) 에 표본 하나를 먹인다
fn feed(h: &mut u64, l: i32, r: i32) {
    for b in l.to_le_bytes().into_iter().chain(r.to_le_bytes()) {
        *h ^= u64::from(b);
        *h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
}

const FNV_START: u64 = 0xcbf2_9ce4_8422_2325;

/// 정해진 연주: (표본 번호, MIDI 바이트들). 겹친 음, 드럼, 리버브·코러스 보냄, 음색 바꿈, 음 떼기를 넣었다.
fn script() -> std::vec::Vec<(u32, std::vec::Vec<u8>)> {
    std::vec![
        (0, std::vec![0xc0, 49, 0xb0, 0x5b, 0x7f, 0xb0, 0x5d, 0x7f, 0xb0, 0x07, 0x7f]),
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

/// 연주를 표본 번호에 맞춰 넣으면서 `PLAY_SAMPLES` 개를 돌려 해시를 낸다
fn play<F: FnMut(&[u8]), R: FnMut() -> (i32, i32)>(name: &str, mut send: F, mut render: R) -> u64 {
    let sc = script();
    let mut next = 0usize;
    let mut h = FNV_START;
    let mut peak = 0i32;
    let mut pcm = std::vec::Vec::new();
    for t in 0..PLAY_SAMPLES {
        while next < sc.len() && sc[next].0 == t {
            send(&sc[next].1);
            next += 1;
        }
        let (l, r) = render();
        feed(&mut h, l, r);
        peak = peak.max(l.abs()).max(r.abs());
        pcm.push((l, r));
    }
    std::println!("재생 구간 최대 크기 {peak}");
    assert!(peak > 1000, "소리가 안 난다: {peak}");
    if let Ok(dir) = std::env::var("MSX_WAV_DIR") {
        write_wav(&std::path::Path::new(&dir).join(std::format!("{name}.wav")), &pcm, peak);
    }
    h
}

/// 듣기용: 환경변수 `MSX_WAV_DIR` 가 있을 때만 쓴다. 가장 큰 표본을 16비트의 80% 로 맞춘 32 kHz 스테레오 WAV.
fn write_wav(path: &std::path::Path, pcm: &[(i32, i32)], peak: i32) {
    let scale = 26_000.0 / peak.max(1) as f64;
    let mut data = std::vec::Vec::with_capacity(pcm.len() * 4);
    for &(l, r) in pcm {
        for v in [l, r] {
            data.extend(((f64::from(v) * scale) as i16).to_le_bytes());
        }
    }
    let mut f = std::vec::Vec::new();
    f.extend(b"RIFF");
    f.extend((36 + data.len() as u32).to_le_bytes());
    f.extend(b"WAVEfmt ");
    f.extend(16u32.to_le_bytes());
    f.extend(1u16.to_le_bytes());
    f.extend(2u16.to_le_bytes());
    f.extend(32_000u32.to_le_bytes());
    f.extend((32_000u32 * 4).to_le_bytes());
    f.extend(4u16.to_le_bytes());
    f.extend(16u16.to_le_bytes());
    f.extend(b"data");
    f.extend((data.len() as u32).to_le_bytes());
    f.extend(data);
    std::fs::write(path, f).unwrap();
    std::println!("WAV 씀: {}", path.display());
}

fn check(name: &str, expected: u64, got: u64) {
    std::println!("HASH {name} = {got:#018x}");
    if expected != 0 {
        assert_eq!(got, expected, "{name} 출력이 바뀌었다");
    }
}

#[test]
fn hash_sc88() {
    let d = Path::new("H:/msx/####USB X86MSX/midirom/sc88");
    let Ok(rom) = std::fs::read(d.join("ControlROMSC88.bin")) else { return };
    let mut wave = std::vec::Vec::new();
    for n in 325..=328 {
        let Ok(raw) = std::fs::read(d.join(std::format!("PCM_IC_{n}.bin"))) else { return };
        // 기기가 읽을 때와 같게 핀 순서를 풀어서 (2026-12-15: 풀지 않은 롬으로 잰 예전 값은 잡음이었다)
        let mut w = std::vec![0u8; raw.len()];
        for (r, t) in raw.as_chunks::<BLOCK>().0.iter().zip(w.as_chunks_mut::<BLOCK>().0.iter_mut()) {
            assert!(descramble_block(r, t));
        }
        wave.extend(w);
    }
    big(move || {
        let mut b = std::boxed::Box::new(Sc88::new());
        assert!(b.setup(&rom, wave.len(), false));
        let roms = WaveRoms::from_chunks(&wave, WAVE_CHIP_SIZE);
        let mut h = FNV_START;
        for _ in 0..BOOT_SAMPLES {
            let (l, r) = b.render_sample(&rom, &roms);
            feed(&mut h, l, r);
        }
        let boot = h;
        let b = std::cell::RefCell::new(b);
        let play_hash = play(
            "sc88",
            |bytes| {
                for &x in bytes {
                    b.borrow_mut().midi_in(0, x);
                }
            },
            || b.borrow_mut().render_sample(&rom, &roms),
        );
        std::println!("HASH sc88 boot = {boot:#018x}");
        check("sc88", SC88_HASH, play_hash ^ boot.rotate_left(1));
    });
}

#[test]
fn hash_sc88pro() {
    let d = Path::new("H:/msx/####USB X86MSX/midirom/sc88pro");
    let Ok(rom) = std::fs::read(d.join("sc88pro_valid.bin")) else { return };
    let mut raw = std::vec::Vec::new();
    for n in [
        "Roland VE-GSPro_Sample_ROM_A_R01567167 301_Roland XP-GS_v1.01.BIN",
        "Roland VE-GSPro_Sample_ROM_B_R01567178 302_Roland SC-GS_v1.00.BIN",
        "Roland VE-GSPro_Sample_ROM_C_R01233667 314_Roland SC-GS_v1.00.BIN",
    ] {
        let Ok(w) = std::fs::read(d.join(n)) else { return };
        raw.extend(w);
    }
    assert_eq!(raw.len(), WAVE_SIZE);
    let mut wave = std::vec![0u8; raw.len()];
    for (r, w) in raw.as_chunks::<BLOCK>().0.iter().zip(wave.as_chunks_mut::<BLOCK>().0.iter_mut()) {
        assert!(descramble_block(r, w));
    }
    big(move || {
        let mut b = std::boxed::Box::new(Sc88Pro::new());
        assert!(b.setup(&rom, wave.len()));
        let roms = WaveRoms::from_chunks(&wave, WAVE_WINDOW);
        let mut h = FNV_START;
        for _ in 0..BOOT_SAMPLES {
            let (l, r) = b.render_sample(&rom, &roms);
            feed(&mut h, l, r);
        }
        let boot = h;
        let b = std::cell::RefCell::new(b);
        let play_hash = play(
            "sc88pro",
            |bytes| {
                for &x in bytes {
                    b.borrow_mut().midi_in(0, x);
                }
            },
            || b.borrow_mut().render_sample(&rom, &roms),
        );
        std::println!("HASH pro boot = {boot:#018x}");
        check("pro", PRO_HASH, play_hash ^ boot.rotate_left(1));
    });
}

#[test]
fn hash_sc8850() {
    let d = Path::new("H:/msx/####USB X86MSX/midirom/sc8850");
    let (Ok(cpu), Ok(program), Ok(data), Ok(wave)) = (
        std::fs::read(d.join("8850CPU.bin")),
        std::fs::read(d.join("8850.bin")),
        std::fs::read(d.join("8850Flash.bin")),
        std::fs::read(d.join("SC8850WaveROMUnscrambled.bin")),
    ) else {
        return;
    };
    assert_eq!((cpu.len(), program.len(), data.len(), wave.len()), (CPU_ROM_SIZE, PROGRAM_ROM_SIZE, DATA_ROM_SIZE, WAVE_8850));
    big(move || {
        let roms = BoardRoms::new(&cpu, &data, &wave);
        let mut b = std::boxed::Box::new(Sc8850::new());
        assert!(b.setup(&roms, &program, false));
        let mut h = FNV_START;
        for _ in 0..BOOT_SAMPLES {
            let (l, r) = b.render_sample(&roms);
            feed(&mut h, l, r);
        }
        let boot = h;
        let b = std::cell::RefCell::new(b);
        let play_hash = play(
            "sc8850",
            |bytes| {
                let mut i = 0;
                while i < bytes.len() {
                    let n = if bytes[i] & 0xe0 == 0xc0 { 2 } else { 3 };
                    b.borrow_mut().usb_midi_in(0, &bytes[i..i + n]);
                    i += n;
                }
            },
            || b.borrow_mut().render_sample(&roms),
        );
        std::println!("HASH 8850 boot = {boot:#018x}");
        check("8850", SC8850_HASH, play_hash ^ boot.rotate_left(1));
    });
}
