// made in Kim.T.W. 수정일 : 2026-12-13
//! MV-30 진짜 롬 시험 (`MIDI관련 ROM,패널/mv30` + CM-32P 웨이브 롬 A~C `mt32_cm32/cm32p_wave0~2`, 없으면 건너뜀).
//! 무거운 것은 `#[ignore]` — `cargo test --release -p msx-synth --lib mv30 -- --ignored --nocapture`.

use super::board::{descramble_wave, Mv30, Roms, SAMPLE_RATE, WAVE_SPACE};
use super::lcd;
use super::synth::Mv30Synth;
use crate::gs::GsSynth;
use std::path::PathBuf;
use std::time::Instant;
use std::vec::Vec;

fn rom_dir() -> PathBuf {
    PathBuf::from("H:/msx/NEWmsx/MIDI관련 ROM,패널")
}

struct Set {
    boot: &'static [u8],
    disk: &'static [u8],
    waves: &'static [u8],
    font: &'static [u8],
}

fn load(disk_name: &str) -> Option<Set> {
    let d = rom_dir();
    let rd = |p: PathBuf| std::fs::read(p).ok();
    let boot = rd(d.join("mv30/mv30_boot_1.03.bin"))?;
    let disk = rd(d.join("mv30").join(disk_name))?;
    let font = rd(d.join("mv30/mv30_lcd_font.bin")).unwrap_or_default();
    let mut space = std::vec![0xffu8; WAVE_SPACE];
    let names = ["mt32_cm32/cm32p_wave0.bin", "mt32_cm32/cm32p_wave1.bin", "mt32_cm32/cm32p_wave2.bin", "mv30/mv30_wave_d.bin", "mv30/mv30_wave_e.bin", "mv30/mv30_wave_f.bin"];
    for (i, n) in names.iter().enumerate() {
        let raw = rd(d.join(n))?;
        assert!(descramble_wave(i, &raw, &mut space));
    }
    Some(Set { boot: boot.leak(), disk: disk.leak(), waves: space.leak(), font: font.leak() })
}

fn big_stack(f: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new().stack_size(256 << 20).spawn(f).unwrap().join().unwrap();
}

fn peak_rms(s: &[i32]) -> (i32, f64) {
    let peak = s.iter().map(|v| v.abs()).max().unwrap_or(0);
    let rms = (s.iter().map(|&v| f64::from(v) * f64::from(v)).sum::<f64>() / s.len().max(1) as f64).sqrt();
    (peak, rms)
}

/// 부팅해 OS 가 켜지는지, 파트·음색 이름, 음 하나가 소리 나는지, 걸린 시간 (1.091 디스크)
#[test]
#[ignore]
fn boots_from_system_disk_and_plays() {
    let Some(set) = load("mv30_system_1.091.img") else {
        eprintln!("SKIP: MV-30 롬 없음");
        return;
    };
    big_stack(move || {
        let roms = Roms { boot: set.boot, disk: set.disk, waves: set.waves, font: set.font };
        let mut b = Box::new(Mv30::new());
        assert!(b.setup(&roms));
        let t = Instant::now();
        let mut os_at = None;
        let mut last_sectors = 0;
        let mut disk_start = None;
        while !b.booted() && !b.boot_progress().failed {
            b.boot_step(&roms, SAMPLE_RATE / 10);
            let p = b.boot_progress();
            if disk_start.is_none() && p.sectors > 0 {
                disk_start = Some(p.emulated_ms);
            }
            if os_at.is_none() && p.os_running {
                os_at = Some((p.emulated_ms, p.sectors));
            }
            last_sectors = p.sectors;
        }
        let host_ms = t.elapsed().as_secs_f64() * 1000.0;
        let p = b.boot_progress();
        eprintln!(
            "부팅: 디스크 읽기 시작 {:?} ms, OS 로 넘어감 {:?} (ms, 섹터), 준비 {} ms (에뮬), 섹터 {}, 호스트 {:.0} ms, PC {:04x}, 뱅크 i {:03x} {:03x} {:03x} {:03x} d {:03x} {:03x} {:03x} {:03x}",
            disk_start, os_at, p.emulated_ms, last_sectors, host_ms, b.pc(),
            b.bank(0), b.bank(1), b.bank(2), b.bank(3), b.bank(4), b.bank(5), b.bank(6), b.bank(7)
        );
        assert!(b.booted(), "OS 가 켜져야 한다: {p:?}");
        assert!(b.os_running());
        let parts = b.parts().expect("파트");
        for (i, pt) in parts.iter().enumerate() {
            let name = if pt.timbre < 128 { String::from_utf8_lossy(&b.timbre_name(usize::from(pt.timbre))).into_owned() } else { "(리듬)".into() };
            eprintln!("파트 {}: 채널 {} 음색 {} {name} 레벨 {} 팬 {} 출력 {} 예약 {}", i + 1, pt.channel + 1, pt.timbre, pt.level, pt.pan, pt.output, pt.voice_reserve);
        }
        assert_eq!(parts[0].channel, 0);
        assert_eq!(parts[0].timbre, 0);
        assert_eq!(parts[7].timbre, super::board::RHYTHM_TIMBRE);
        assert_eq!(parts[7].channel, 9);
        assert_eq!(&b.timbre_name(0)[..9], b"A.Piano 1");
        let names: Vec<String> = (0..16).map(|t| String::from_utf8_lossy(&b.timbre_name(t)).trim_end().to_string()).collect();
        eprintln!("음색 1~16: {names:?}");

        // 쉬는 소리 → 음 하나 (파트 1, 채널 1)
        let mut quiet = 0;
        for _ in 0..SAMPLE_RATE / 4 {
            let (l, r) = b.render_sample(&roms);
            quiet = quiet.max(l.abs()).max(r.abs());
        }
        for x in [0x90, 60, 100] {
            b.midi_in(x);
        }
        let mut note = 0;
        let t = Instant::now();
        for _ in 0..SAMPLE_RATE {
            let (l, r) = b.render_sample(&roms);
            note = note.max(l.abs()).max(r.abs());
        }
        let play_ms = t.elapsed().as_secs_f64() * 1000.0;
        for x in [0x80, 60, 0] {
            b.midi_in(x);
        }
        eprintln!("음 전 최대 {quiet}, 음 최대 {note} (꽉 찬 값 {}), 1 초 소리 만드는 데 {play_ms:.1} ms, 목소리 {}", 1 << 23, b.active_voices());
        assert!(note > 0x10000, "소리가 나야 한다");

        // 채널마다 무엇이 나는지 (2·3·4·5·9·10·11·16)
        for ch in [1u8, 2, 3, 4, 8, 9, 10, 15] {
            for _ in 0..SAMPLE_RATE / 2 {
                b.render_sample(&roms);
            }
            let key = if ch == 9 { 36 } else { 60 };
            for x in [0x90 | ch, key, 100] {
                b.midi_in(x);
            }
            let mut pk = 0;
            for _ in 0..SAMPLE_RATE / 2 {
                let (l, r) = b.render_sample(&roms);
                pk = pk.max(l.abs()).max(r.abs());
            }
            for x in [0x80 | ch, key, 0] {
                b.midi_in(x);
            }
            eprintln!("채널 {} 음 {key}: 최대 {pk}", ch + 1);
        }
        // 프로그램 체인지: 채널 2 를 음색 6 으로 → 파트 2 의 음색이 5
        for x in [0xc1, 5, 0xb1, 7, 0x40] {
            b.midi_in(x);
        }
        for _ in 0..SAMPLE_RATE / 5 {
            b.render_sample(&roms);
        }
        let parts = b.parts().unwrap();
        eprintln!("PC 뒤 파트 2: 음색 {} 레벨 {}", parts[1].timbre, parts[1].level);
        assert_eq!(parts[1].timbre, 5);
        assert_eq!(parts[1].level, 0x40);
        assert_eq!(b.midi_dropped(), 0);
    });
}

fn write_png(path: &str, w: usize, h: usize, gray: &[u8]) {
    fn crc(data: &[u8]) -> u32 {
        let mut c = 0xffff_ffffu32;
        for &b in data {
            c ^= u32::from(b);
            for _ in 0..8 {
                c = if c & 1 != 0 { 0xedb8_8320 ^ (c >> 1) } else { c >> 1 };
            }
        }
        !c
    }
    let mut raw = Vec::new();
    for y in 0..h {
        raw.push(0);
        raw.extend_from_slice(&gray[y * w..(y + 1) * w]);
    }
    // zlib 저장(압축 없음) 블록
    let mut z = std::vec![0x78, 0x01];
    for (i, chunk) in raw.chunks(65535).enumerate() {
        let last = (i + 1) * 65535 >= raw.len();
        z.push(u8::from(last));
        let n = chunk.len() as u16;
        z.extend_from_slice(&n.to_le_bytes());
        z.extend_from_slice(&(!n).to_le_bytes());
        z.extend_from_slice(chunk);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for &x in &raw {
        a = (a + u32::from(x)) % 65521;
        b = (b + a) % 65521;
    }
    z.extend_from_slice(&((b << 16) | a).to_be_bytes());
    let mut png = std::vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
    let mut chunk = |t: &[u8], d: &[u8]| {
        png.extend_from_slice(&(d.len() as u32).to_be_bytes());
        let mut c = t.to_vec();
        c.extend_from_slice(d);
        png.extend_from_slice(&c);
        png.extend_from_slice(&crc(&c).to_be_bytes());
    };
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&(w as u32).to_be_bytes());
    ihdr.extend_from_slice(&(h as u32).to_be_bytes());
    ihdr.extend_from_slice(&[8, 0, 0, 0, 0]);
    chunk(b"IHDR", &ihdr);
    chunk(b"IDAT", &z);
    chunk(b"IEND", &[]);
    std::fs::write(path, png).unwrap();
}

fn write_wav(path: &str, rate: u32, lr: &[i16]) {
    let bytes = (lr.len() * 2) as u32;
    let mut f = Vec::new();
    f.extend_from_slice(b"RIFF");
    f.extend_from_slice(&(36 + bytes).to_le_bytes());
    f.extend_from_slice(b"WAVEfmt ");
    f.extend_from_slice(&16u32.to_le_bytes());
    f.extend_from_slice(&1u16.to_le_bytes());
    f.extend_from_slice(&2u16.to_le_bytes());
    f.extend_from_slice(&rate.to_le_bytes());
    f.extend_from_slice(&(rate * 4).to_le_bytes());
    f.extend_from_slice(&4u16.to_le_bytes());
    f.extend_from_slice(&16u16.to_le_bytes());
    f.extend_from_slice(b"data");
    f.extend_from_slice(&bytes.to_le_bytes());
    for s in lr {
        f.extend_from_slice(&s.to_le_bytes());
    }
    std::fs::write(path, f).unwrap();
}

/// 껍데기(48 kHz)로: 부팅을 나눠 돌리고, LCD 그림 PNG 와 4 초 WAV 를 저장소 밖에 쓴다. 1.08 디스크도 켜지는지
#[test]
#[ignore]
fn synth_wrapper_writes_lcd_png_and_wav() {
    let Some(set) = load("mv30_system_1.091.img") else {
        eprintln!("SKIP: MV-30 롬 없음");
        return;
    };
    big_stack(move || {
        let mut s = Box::new(Mv30Synth::new());
        assert!(s.start(set.boot, set.disk, set.waves, set.font));
        // 한 번에 10 ms 어치씩 (셸이 시간 예산으로 나눠 부르는 모양)
        let mut calls = 0;
        let mut worst = 0f64;
        loop {
            let t = Instant::now();
            let done = s.boot_step(SAMPLE_RATE / 100);
            worst = worst.max(t.elapsed().as_secs_f64() * 1000.0);
            calls += 1;
            if done {
                break;
            }
            assert!(s.ready(), "부팅 실패");
            assert!(calls < 10_000);
        }
        eprintln!("나눠 부팅: {calls} 번 (10 ms 어치씩), 한 번 최대 {worst:.2} ms");
        // 화면이 자리 잡을 시간
        let mut l = std::vec![0i32; 4800];
        let mut r = std::vec![0i32; 4800];
        for _ in 0..5 {
            s.render(&mut l, &mut r);
        }
        let mut bits = [0u8; lcd::BYTES];
        assert!(s.lcd_bitmap(&mut bits));
        let lit = bits.iter().map(|b| b.count_ones()).sum::<u32>();
        eprintln!("LCD 켜진 점 {lit}");
        assert!(lit > 100, "화면에 무엇이 있어야 한다");
        // 2 배로 키우고 녹색 LCD 느낌 대신 흑백 (켜짐 = 검정)
        let (w, h) = (lcd::WIDTH * 2, lcd::HEIGHT * 2);
        let mut g = std::vec![0u8; w * h];
        for y in 0..h {
            for x in 0..w {
                let on = bits[(y / 2) * lcd::STRIDE + (x / 2) / 8] & (0x80 >> ((x / 2) % 8)) != 0;
                g[y * w + x] = if on { 0x20 } else { 0xd8 };
            }
        }
        write_png("D:/에뮬만들기/msx/NEWmsx/MV30_LCD_20261213.png", w, h, &g);
        // 아스키로도
        for y in (0..lcd::HEIGHT).step_by(2) {
            let line: String = (0..lcd::WIDTH).step_by(2).map(|x| if bits[y * lcd::STRIDE + x / 8] & (0x80 >> (x % 8)) != 0 { '#' } else { '.' }).collect();
            eprintln!("{line}");
        }

        // 4 초: 피아노 아르페지오 → 화음, 그리고 리듬(채널 10)
        let mut out: Vec<i16> = Vec::new();
        let mut cost = 0f64;
        let mut block = |s: &mut Mv30Synth, n: usize, out: &mut Vec<i16>| {
            let mut l = std::vec![0i32; n];
            let mut r = std::vec![0i32; n];
            let t = Instant::now();
            s.render(&mut l, &mut r);
            cost += t.elapsed().as_secs_f64();
            for i in 0..n {
                out.push(l[i] as i16);
                out.push(r[i] as i16);
            }
        };
        let send = |s: &mut Mv30Synth, m: &[u8]| m.iter().for_each(|&b| s.midi(b));
        block(&mut s, 4800, &mut out);
        for n in [60u8, 64, 67, 72] {
            send(&mut s, &[0x90, n, 100, 0x99, 36, 110]);
            block(&mut s, 12000, &mut out);
            send(&mut s, &[0x80, n, 0, 0x89, 36, 0]);
        }
        send(&mut s, &[0x90, 48, 100, 0x90, 60, 100, 0x90, 64, 100, 0x90, 67, 100, 0x99, 42, 100]);
        block(&mut s, 48000, &mut out);
        send(&mut s, &[0x80, 48, 0, 0x80, 60, 0, 0x80, 64, 0, 0x80, 67, 0]);
        block(&mut s, 91200, &mut out);
        let secs = out.len() as f64 / 2.0 / 48000.0;
        let peak = out.iter().map(|&v| i32::from(v).abs()).max().unwrap();
        eprintln!("WAV {secs:.2} 초, 최대 {peak}, 1 초 소리에 {:.1} ms (48 kHz 껍데기, 릴리스)", cost * 1000.0 / secs);
        assert!(peak > 1000);
        write_wav("D:/에뮬만들기/msx/NEWmsx/MV30_첫소리_20261213.wav", 48000, &out);
    });
    // 1.08 디스크도
    let Some(set) = load("mv30_system_1.08.img") else { return };
    big_stack(move || {
        let roms = Roms { boot: set.boot, disk: set.disk, waves: set.waves, font: set.font };
        let mut b = Box::new(Mv30::new());
        assert!(b.setup(&roms));
        b.boot_step(&roms, 40 * SAMPLE_RATE);
        eprintln!("1.08: {:?}", b.boot_progress());
        assert!(b.booted());
    });
}

/// 크기 맞추기: 같은 음(채널의 첫 피아노, 60, 세기 100)을 CM-64 의 PCM 쪽(CM-32P, 채널 11 A.Piano)과 비교
#[test]
#[ignore]
fn loudness_vs_cm64() {
    let Some(set) = load("mv30_system_1.091.img") else {
        eprintln!("SKIP: MV-30 롬 없음");
        return;
    };
    let d = rom_dir().join("mt32_cm32");
    let Ok(cp) = std::fs::read(d.join("cm32p_program_1.0.0.bin")) else {
        eprintln!("SKIP: CM-32P 프로그램 롬 없음 ({:?})", std::fs::read_dir(&d).map(|r| r.filter_map(|e| e.ok()).map(|e| e.file_name()).collect::<Vec<_>>()));
        return;
    };
    big_stack(move || {
        // MV-30 (껍데기 이득 전, 보드 24비트 >> 8)
        let roms = Roms { boot: set.boot, disk: set.disk, waves: set.waves, font: set.font };
        let mut b = Box::new(Mv30::new());
        assert!(b.setup(&roms));
        b.boot_step(&roms, 40 * SAMPLE_RATE);
        assert!(b.booted());
        for _ in 0..SAMPLE_RATE / 2 {
            b.render_sample(&roms);
        }
        for x in [0x90, 60, 100] {
            b.midi_in(x);
        }
        let mut mv = Vec::new();
        for _ in 0..SAMPLE_RATE {
            let (l, r) = b.render_sample(&roms);
            mv.push(l >> 8);
            mv.push(r >> 8);
        }
        // CM-32P: 웨이브 공간은 MV-30 것의 A~C 자리와 같다 (0·1·2 MiB)
        let mut pcm = Box::new(crate::cm32p::board::Cm32p::new());
        assert!(pcm.setup(&cp));
        for _ in 0..SAMPLE_RATE * 6 {
            pcm.render_sample(set.waves);
        }
        for x in [0x9a, 60, 100] {
            pcm.midi_in(x);
        }
        let mut cm = Vec::new();
        for _ in 0..SAMPLE_RATE {
            let (l, r) = pcm.render_sample(set.waves);
            cm.push(l >> 8);
            cm.push(r >> 8);
        }
        let (mp, mr) = peak_rms(&mv);
        let (cpk, cr) = peak_rms(&cm);
        eprintln!("MV-30 최대 {mp} RMS {mr:.0} / CM-32P 최대 {cpk} RMS {cr:.0} → 비 {:.2}", cr / mr.max(1.0));
        assert!(mp > 0 && cpk > 0);
    });
}

/// 전면창 단추 길: 그림의 PLAY 는 MV-30 의 PLAY 모드 키(재생 화면)일 뿐 곡을 돌리지 않고, 그림의 STOP(= START/STOP)이 시퀀서를 돌린다.
/// 시스템 디스크만 넣으면 곡이 비어 1 마디(120 BPM 으로 2 초)를 소리 없이 지나 끝(마디 2)에서 선다
#[test]
#[ignore]
fn front_start_stop_runs_sequencer() {
    use super::synth::btn;
    let Some(set) = load("mv30_system_1.091.img") else {
        eprintln!("SKIP: MV-30 롬 없음");
        return;
    };
    big_stack(move || {
        let mut s = Box::new(Mv30Synth::new());
        assert!(s.start(set.boot, set.disk, set.waves, set.font));
        while !s.boot_step(SAMPLE_RATE / 10) {}
        // 100 ms 덩어리 n 개, 가장 큰 소리
        fn go(s: &mut Mv30Synth, n: usize) -> i32 {
            let mut l = std::vec![0i32; 4800];
            let mut r = std::vec![0i32; 4800];
            let mut pk = 0;
            for _ in 0..n {
                s.render(&mut l, &mut r);
                pk = pk.max(l.iter().chain(r.iter()).map(|v| v.abs()).max().unwrap());
            }
            pk
        }
        let measure = |s: &Mv30Synth| -> std::string::String {
            let row = s.board().lcd().text_row(0);
            let i = row.find("Measure").expect("재생 화면이어야 한다");
            row[i + 7..].trim_matches(|c: char| c == ' ' || c == '~').to_string()
        };
        let press = |s: &mut Mv30Synth, b: u8| {
            GsSynth::set_buttons(s, 1 << b);
            go(s, 2);
            GsSynth::set_buttons(s, 0);
            go(s, 5);
        };
        go(&mut s, 20);
        for row in 0..8 {
            eprintln!("|{}|", s.board().lcd().text_row(row));
        }
        assert_eq!(measure(&s), "1");
        press(&mut s, btn::PLAY);
        assert_eq!(measure(&s), "1", "PLAY 는 화면 키 — 곡을 돌리지 않는다");
        press(&mut s, btn::STOP);
        let pk = go(&mut s, 30);
        eprintln!("START/STOP 뒤 3 초: 마디 {} 최대 {pk}", measure(&s));
        assert_eq!(measure(&s), "2", "빈 곡은 1 마디를 지나 끝에서 선다");
        assert_eq!(pk, 0, "빈 곡은 소리가 없다");
    });
}

/// 한 표본 튐(딸깍) 찾기: 앞뒤 평균과 꽉 찬 값의 1/5 넘게 다르고 앞뒤 둘 다보다 세 배 넘게 큰 표본 수 (왼쪽·오른쪽).
/// 나이퀴스트 가까이 출렁이는 밝은 음색(+ − + 로 오가는 파형)은 앞뒤도 커서 걸리지 않는다. 고친 딸깍은 0.8 이었고,
/// 파형 자체의 뾰족한 곳(102 Fanta Bell·리듬 키 94, 왼쪽·오른쪽 같은 값)은 0.11 까지라 1/5 로 가른다
fn count_clicks(b: &mut Mv30, roms: &Roms, n: u32, prev: &mut [(i32, i32); 2], what: &str) -> u32 {
    let mut hits = 0;
    for i in 0..n {
        let cur = b.render_sample(roms);
        let (a, m) = (prev[0], prev[1]);
        for (x, y, z) in [(a.0, m.0, cur.0), (a.1, m.1, cur.1)] {
            if (y - (x + z) / 2).abs() > (1 << 23) / 5 && y.abs() > 3 * x.abs().max(z.abs()) {
                hits += 1;
                eprintln!("{what}: 표본 {i} 둘레 튐 {x} → {y} → {z}");
            }
        }
        *prev = [m, cur];
    }
    hits
}

/// 음색 128 개의 첫 음에 한 표본 딸깍이 없어야 한다: (1) 프로그램 체인지 뒤 0.2 초 쉬고 음 (처음 찾은 14번 Pipe Organ 1 의 오른쪽 딸깍 —
/// 펌웨어가 31번 목소리를 쉬는 자리에서 쓰는 자리로 옮기는 두 쓰기가 표본 경계에 걸린 것) (2) 음색마다 새로 켜서 바로 음, 리듬 키도
#[test]
#[ignore]
fn no_single_sample_clicks_on_first_notes() {
    let Some(set) = load("mv30_system_1.091.img") else {
        eprintln!("SKIP: MV-30 롬 없음");
        return;
    };
    big_stack(move || {
        let roms = Roms { boot: set.boot, disk: set.disk, waves: set.waves, font: set.font };
        let boot = || {
            let mut b = Box::new(Mv30::new());
            assert!(b.setup(&roms));
            b.boot_step(&roms, 40 * SAMPLE_RATE);
            assert!(b.booted());
            b
        };
        let send = |b: &mut Mv30, m: &[u8]| m.iter().for_each(|&x| b.midi_in(x));
        let t0 = Instant::now();
        let mut total = 0;
        // (1) 한 번 켜서 차례로
        let mut b = boot();
        let mut prev = [(0, 0); 2];
        total += count_clicks(&mut b, &roms, SAMPLE_RATE, &mut prev, "켬");
        for t in 0..128u8 {
            send(&mut b, &[0xc0, t]);
            total += count_clicks(&mut b, &roms, SAMPLE_RATE / 5, &mut prev, &format!("음색 {} 고름", t + 1));
            send(&mut b, &[0x90, 60, 100]);
            total += count_clicks(&mut b, &roms, SAMPLE_RATE, &mut prev, &format!("음색 {} 음", t + 1));
            send(&mut b, &[0x80, 60, 0]);
            total += count_clicks(&mut b, &roms, SAMPLE_RATE * 6 / 10, &mut prev, &format!("음색 {} 뗌", t + 1));
        }
        for key in 35u8..=98 {
            send(&mut b, &[0x99, key, 100]);
            total += count_clicks(&mut b, &roms, SAMPLE_RATE / 4, &mut prev, &format!("리듬 {key}"));
            send(&mut b, &[0x89, key, 0]);
        }
        eprintln!("(1) 끝 {:.0} 초, 튐 {total}", t0.elapsed().as_secs_f64());
        // (2) 음색마다 새로 켜서 프로그램 체인지 → 바로 음
        for t in 0..128u8 {
            let mut b = boot();
            let mut prev = [(0, 0); 2];
            send(&mut b, &[0xc0, t, 0x90, 60, 100]);
            total += count_clicks(&mut b, &roms, SAMPLE_RATE / 2, &mut prev, &format!("새로 켜 음색 {}", t + 1));
        }
        eprintln!("(2) 끝 {:.0} 초, 튐 {total}", t0.elapsed().as_secs_f64());
        assert_eq!(total, 0, "한 표본 딸깍이 없어야 한다");
    });
}
