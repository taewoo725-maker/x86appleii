// made in Kim.T.W. 수정일 : 2026-12-12
//! 시험. 롬(저작권)은 저장소에 없다 — `X86MSX_MIDISOUND`(기본 `<저장소>/local/MidiSound`) 아래 `SC55/` 에서 읽고, 없으면 알리고 건너뛴다.
//! 기준(C) = `tools/sc55_ref/sc55_ref.c` 가 만든 `testdata/sc55_ref_expected.txt` (해시만 — 롬 내용 없음).
//! 한 장면 = 새 `Sc55` (C 는 장면마다 새 프로세스). 줄 하나 = 단계 하나라, 어긋나면 첫 어긋난 줄이 위치를 좁혀 준다.

use super::*;
use std::fmt::Write as _;
use std::path::PathBuf;
use std::time::Instant;

fn big_stack<F: FnOnce() + Send + 'static>(f: F) {
    std::thread::Builder::new().stack_size(256 << 20).spawn(f).unwrap().join().unwrap();
}

fn rom_dir() -> PathBuf {
    match std::env::var("X86MSX_MIDISOUND") {
        Ok(p) if !p.is_empty() => PathBuf::from(p).join("SC55"),
        _ => PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../local/MidiSound/SC55"),
    }
}

/// 롬을 읽어 새 에뮬레이터를 켠다. 롬이 없으면 None (알리고 건너뜀).
fn boot(model: Sc55Model) -> Option<Box<Sc55>> {
    let dir = rom_dir();
    let mut sc = Box::new(Sc55::new());
    for idx in 0..SC55_NFILE {
        let path = dir.join(SC55_FILES[model as usize][idx]);
        let data = match std::fs::read(&path) {
            Ok(d) => d,
            Err(_) => {
                eprintln!("SKIP: {} 없음 (X86MSX_MIDISOUND={:?}) — SC-55 롬 시험 건너뜀", path.display(), std::env::var("X86MSX_MIDISOUND").ok());
                return None;
            }
        };
        assert!(sc.load(model, idx, &data), "롬 크기 {}", path.display());
    }
    assert!(sc.start(model));
    Some(sc)
}

// ---------------------------------------------------------------------------------------------- 해시 (sc55_ref.c 와 같은 순서)
fn fnv(h: u32, b: u8) -> u32 {
    (h ^ u32::from(b)).wrapping_mul(16777619)
}
fn fnv32(mut h: u32, v: u32) -> u32 {
    for k in 0..4 {
        h = fnv(h, (v >> (8 * k)) as u8);
    }
    h
}
fn fnvb(mut h: u32, p: &[u8]) -> u32 {
    for &b in p {
        h = fnv(h, b);
    }
    h
}
fn fnv64(h: u32, v: u64) -> u32 {
    fnv32(fnv32(h, v as u32), (v >> 32) as u32)
}

fn state_hash(s: &Sc55) -> [u32; 6] {
    let mut o = [0u32; 6];
    let m = &s.mcu;
    let mut h = 2166136261u32;
    for i in 0..8 {
        h = fnv32(h, u32::from(m.r[i]));
    }
    h = fnv32(h, u32::from(m.pc));
    h = fnv32(h, u32::from(m.sr));
    h = fnv32(h, u32::from(m.cp));
    h = fnv32(h, u32::from(m.dp));
    h = fnv32(h, u32::from(m.ep));
    h = fnv32(h, u32::from(m.tp));
    h = fnv32(h, u32::from(m.br));
    h = fnv32(h, u32::from(m.sleep));
    h = fnv32(h, u32::from(m.ex_ignore));
    h = fnv32(h, m.exception_pending as u32);
    h = fnv64(h, m.cycles);
    h = fnvb(h, &m.interrupt_pending);
    h = fnvb(h, &m.trapa_pending);
    h = fnvb(h, &s.dev_register);
    o[0] = h;
    h = 2166136261;
    h = fnvb(h, &s.ram);
    h = fnvb(h, &s.sram);
    o[1] = h;
    h = 2166136261;
    for f in &s.frt {
        for v in [u32::from(f.tcr), u32::from(f.tcsr), u32::from(f.frc), u32::from(f.ocra), u32::from(f.ocrb), u32::from(f.icr), u32::from(f.status_rd)] {
            h = fnv32(h, v);
        }
    }
    let t = &s.timer;
    for v in [t.tcr, t.tcsr, t.tcora, t.tcorb, t.tcnt, t.status_rd] {
        h = fnv32(h, u32::from(v));
    }
    h = fnv64(h, s.timer_cycles);
    h = fnv32(h, u32::from(s.timer_tempreg));
    o[2] = h;
    h = 2166136261;
    let p = &s.pcm;
    for i in 0..32 {
        for j in 0..8 {
            h = fnv32(h, p.ram1[i][j]);
        }
    }
    for i in 0..32 {
        for j in 0..16 {
            h = fnv32(h, u32::from(p.ram2[i][j]));
        }
    }
    for i in 0..0x4000 {
        h = fnv32(h, u32::from(p.eram[i]));
    }
    for v in [
        p.select_channel,
        p.voice_mask,
        p.voice_mask_pending,
        p.voice_mask_updating,
        p.write_latch,
        p.wave_read_address,
        u32::from(p.wave_byte_latch),
        p.read_latch,
        u32::from(p.config_reg_3c),
        u32::from(p.config_reg_3d),
        p.irq_channel,
        p.irq_assert,
        p.nfs,
        p.tv_counter,
    ] {
        h = fnv32(h, v);
    }
    h = fnv64(h, p.cycles);
    for v in [p.accum_l, p.accum_r, p.rcsum[0], p.rcsum[1]] {
        h = fnv32(h, v as u32);
    }
    o[3] = h;
    h = 2166136261;
    let q = &s.sm;
    for v in [u32::from(q.pc), u32::from(q.a), u32::from(q.x), u32::from(q.y), u32::from(q.s), u32::from(q.sr)] {
        h = fnv32(h, v);
    }
    h = fnv64(h, q.cycles);
    h = fnv32(h, u32::from(q.sleep));
    h = fnvb(h, &s.sm_ram);
    h = fnvb(h, &s.sm_shared_ram);
    h = fnvb(h, &s.sm_access);
    h = fnvb(h, &s.sm_device_mode);
    h = fnv32(h, u32::from(s.sm_p0_dir));
    h = fnv32(h, u32::from(s.sm_p1_dir));
    h = fnv32(h, u32::from(s.sm_cts));
    h = fnv64(h, s.sm_timer_cycles);
    h = fnv32(h, u32::from(s.sm_timer_prescaler));
    h = fnv32(h, u32::from(s.sm_timer_counter));
    o[4] = h;
    h = 2166136261;
    h = fnvb(h, &s.lcd_data);
    h = fnvb(h, &s.lcd_cg);
    h = fnv32(h, u32::from(s.lcd_enable));
    h = fnv32(h, s.uart_write_ptr);
    h = fnv32(h, s.uart_read_ptr);
    o[5] = h;
    o
}

fn push_state(out: &mut String, s: &mut Sc55) {
    s.timer_sync();
    let h = state_hash(s);
    write!(out, " {:08x} {:08x} {:08x} {:08x} {:08x} {:08x}", h[0], h[1], h[2], h[3], h[4], h[5]).unwrap();
}

// ---------------------------------------------------------------------------------------------- 장면 (sc55_ref.c 와 같은 순서)
/// 검문소: 롬 켠 뒤 `mcu_step` 만 직접 돌리며 명령 수마다 상태 해시.
fn scene_cp(model: Sc55Model) -> Option<Vec<String>> {
    let mut sc = boot(model)?;
    let mut lines = Vec::new();
    let marks: [u32; 9] = [1000, 5000, 20000, 100000, 300000, 1000000, 2000000, 4000000, 8000000];
    let mut done = 0u32;
    for &m in &marks {
        while done < m {
            sc.mcu_step();
            done += 1;
        }
        let mut s = format!("cp{} {} {}", model as i32, done, sc.mcu.cycles);
        push_state(&mut s, &mut sc);
        lines.push(s);
    }
    Some(lines)
}

struct Run {
    sc: Box<Sc55>,
    bl: Vec<i32>,
    br: Vec<i32>,
    lines: Vec<String>,
}

impl Run {
    /// 48 kHz 표본 `n` 개 분량을 `render` 와 같은 박자(16.16 `frac`/`step`)로 돌리되, 해시는 PCM 이 낸 **원래 표본**(`cur`)으로 (2026-12-12):
    /// 48 kHz 로 잇는 방법은 [`crate::resample`] 시험이 따로 지키고, 여기서는 음원 코어만 C 와 견준다.
    fn stage(&mut self, name: &str, n: usize) {
        let mut hl = 2166136261u32;
        let mut hr = 2166136261u32;
        let mut peak: i64 = 0;
        let _ = (&self.bl, &self.br);
        let sc = &mut self.sc;
        for _ in 0..n {
            if !sc.ready {
                continue;
            }
            sc.frac = sc.frac.wrapping_add(sc.step);
            while sc.frac >= 0x10000 {
                sc.frac -= 0x10000;
                if !sc.pull() {
                    break;
                }
                let (cl, cr) = (i32::from(sc.cur[0]), i32::from(sc.cur[1]));
                peak = peak.max(i64::from(cl).abs()).max(i64::from(cr).abs());
                hl = fnv32(hl, cl as u32);
                hr = fnv32(hr, cr as u32);
            }
        }
        let t = self.sc.lcd_text();
        let mut s = format!("{} {:08x} {:08x} {} {} [{}]", name, hl, hr, peak, self.sc.steps(), core::str::from_utf8(&t).unwrap());
        push_state(&mut s, &mut self.sc);
        self.lines.push(s);
    }
    fn m1(&mut self, a: u8) {
        self.sc.midi(a);
    }
    fn m2(&mut self, a: u8, b: u8) {
        self.m1(a);
        self.m1(b);
    }
    fn m3(&mut self, a: u8, b: u8, c: u8) {
        self.m1(a);
        self.m1(b);
        self.m1(c);
    }
}

/// MIDI 장면: 부팅 → GS 리셋 → 건반·프로그램·음량·좌우·리버브·코러스·휨·서스테인·드럼 … 단계마다 해시.
fn scene_mid(model: Sc55Model) -> Option<Vec<String>> {
    let sc = boot(model)?;
    let mut r = Run { sc, bl: vec![0; 8192], br: vec![0; 8192], lines: Vec::new() };
    r.stage("boot", 144000);
    r.sc.reset();
    r.stage("gsreset", 144000);
    r.m2(0xC0, 0);
    r.m3(0x90, 60, 100);
    r.stage("piano", 14400);
    r.m3(0x80, 60, 0);
    r.stage("piano_off", 7200);
    r.m2(0xC1, 40);
    r.m2(0xC2, 33);
    r.m3(0x91, 64, 90);
    r.m3(0x91, 67, 90);
    r.m3(0x91, 71, 90);
    r.m3(0x92, 36, 110);
    r.stage("chord", 14400);
    r.m3(0x99, 36, 120);
    r.stage("kick", 4800);
    r.m3(0x99, 38, 110);
    r.m3(0x99, 42, 90);
    r.stage("snare_hat", 4800);
    r.m3(0x99, 46, 100);
    r.m3(0x99, 49, 100);
    r.stage("open_crash", 9600);
    r.m3(0xB1, 7, 60);
    r.m3(0xB1, 10, 0);
    r.stage("vol_pan", 4800);
    r.m3(0xB1, 91, 127);
    r.m3(0xB1, 93, 100);
    r.stage("rev_cho", 9600);
    r.m3(0xE1, 0, 96);
    r.stage("bend", 4800);
    r.m3(0xB1, 64, 127);
    r.m3(0x81, 64, 0);
    r.m3(0x81, 67, 0);
    r.stage("sustain", 9600);
    r.m3(0xB1, 64, 0);
    r.m3(0xB0, 123, 0);
    r.m3(0xB1, 123, 0);
    r.m3(0xB2, 123, 0);
    r.m3(0xB9, 123, 0);
    r.stage("alloff", 14400);
    for k in 0..8u8 {
        r.m2(0xC3 + k, 8 * k + 1);
        r.m3(0x93 + k, 48 + 3 * k, 100);
        r.m3(0x93 + k, 60 + 3 * k, 100);
    }
    r.stage("poly", 19200);
    Some(r.lines)
}

/// 기준 파일에서 `prefix` 로 시작하는 줄 (모델별 장면: cp0 / 장면 이름 순서대로 모델 블록).
fn expected_block(model: Sc55Model, mid: bool) -> Vec<&'static str> {
    let expected = include_str!("../../testdata/sc55_ref_expected.txt");
    let all: Vec<&str> = expected.lines().collect();
    // 파일 구성: [MK2 cp 9줄][MK2 mid 14줄][MK1 cp 9줄][MK1 mid 14줄]
    let base = model as usize * 23;
    if mid {
        all[base + 9..base + 23].to_vec()
    } else {
        all[base..base + 9].to_vec()
    }
}

fn check(model: Sc55Model, mid: bool) {
    big_stack(move || {
        let got = if mid { scene_mid(model) } else { scene_cp(model) };
        let Some(got) = got else { return };
        let exp = expected_block(model, mid);
        assert_eq!(got.len(), exp.len());
        for (i, (g, e)) in got.iter().zip(exp.iter()).enumerate() {
            assert_eq!(g.as_str(), *e, "{:?} {} 줄 {i}", model, if mid { "mid" } else { "cp" });
        }
    });
}

/// MK2 부팅·검문소: MCU 를 명령 수 1000 … 800 만 걸음마다 상태 해시가 C 와 같다.
#[test]
fn mk2_checkpoints_match_c() {
    check(Sc55Model::Mk2, false);
}

/// MK2 MIDI 장면: 부팅 3 초, GS 리셋, 건반·드럼·CC·휨·서스테인 … 표본·LCD·상태 해시가 C 와 같다.
#[test]
fn mk2_midi_match_c() {
    check(Sc55Model::Mk2, true);
}

/// MK1(SC-55) 검문소.
#[test]
fn mk1_checkpoints_match_c() {
    check(Sc55Model::Mk1, false);
}

/// MK1(SC-55) MIDI 장면.
#[test]
fn mk1_midi_match_c() {
    check(Sc55Model::Mk1, true);
}

/// 속도: 부팅·리셋 뒤 다성부(건반 16개)로 48 kHz 표본을 만들며 실시간 대비 배수를 잰다 (`cargo test --release sc55_speed -- --nocapture`).
#[test]
fn sc55_speed() {
    big_stack(|| {
        for model in [Sc55Model::Mk2, Sc55Model::Mk1] {
            let Some(mut sc) = boot(model) else { return };
            let mut l = vec![0i32; 4800];
            let mut r = vec![0i32; 4800];
            let t0 = Instant::now();
            for _ in 0..30 {
                sc.render(&mut l, &mut r); // 부팅 3 초
            }
            let boot_s = t0.elapsed().as_secs_f64();
            sc.reset();
            for _ in 0..30 {
                sc.render(&mut l, &mut r);
            }
            for k in 0..16u8 {
                sc.midi(0x90 + (k & 7));
                sc.midi(40 + 3 * k);
                sc.midi(100);
            }
            let steps0 = sc.steps();
            let t1 = Instant::now();
            let total = 20 * 4800;
            for _ in 0..20 {
                sc.render(&mut l, &mut r);
            }
            let dt = t1.elapsed().as_secs_f64();
            let rate = total as f64 / dt;
            eprintln!(
                "sc55 {:?}: boot 3 s = {:.2} s ({:.1}x real time); polyphonic: {} samples in {:.3} s = {:.0} samples/s = {:.2}x real time (48000/s), {} MCU steps",
                model,
                boot_s,
                3.0 / boot_s,
                total,
                dt,
                rate,
                rate / 48000.0,
                sc.steps() - steps0
            );
            // P0 벤치 도구(`rust\tools\bench`)가 읽는 줄: 다성부 2 초(96000 표본) 렌더링 시간
            println!("BENCH sc55_{:?}_poly2s {:.4} ms/2s", model, dt * 1000.0);
        }
    });
}

// ---------------------------------------------------------------------------------------------- 롬 없이 되는 시험
/// 웨이브 롬 풀기는 순열이다 (같은 주소가 두 번 나오지 않고 데이터 비트 뒤섞기는 1 의 개수를 지킨다).
#[test]
fn unscramble_is_permutation() {
    let mut src = vec![0u8; 0x100000];
    for (i, b) in src.iter_mut().enumerate() {
        *b = (i.wrapping_mul(2654435761) >> 13) as u8;
    }
    let mut dst = vec![0u8; 0x100000];
    unscramble(&src, &mut dst, 0x100000);
    // 데이터 비트 뒤섞기는 1 의 개수를 지킨다 (바이트 값 분포 대신 1 의 개수 분포가 같다)
    let mut h1 = [0u32; 9];
    let mut h2 = [0u32; 9];
    for i in 0..0x100000 {
        h1[src[i].count_ones() as usize] += 1;
        h2[dst[i].count_ones() as usize] += 1;
    }
    assert_eq!(h1, h2);
    // 주소 쪽: 주소를 표시한 원본을 풀면 모든 주소가 한 번씩
    let mut seen = vec![false; 0x100000];
    for i in 0..0x100000usize {
        let mut a = 0usize;
        for (j, &t) in [2usize, 0, 3, 4, 1, 9, 13, 10, 18, 17, 6, 15, 11, 16, 8, 5, 12, 7, 14, 19].iter().enumerate() {
            if i & (1 << j) != 0 {
                a |= 1 << t;
            }
        }
        assert!(!seen[a]);
        seen[a] = true;
    }
}

/// 크기가 틀린 롬은 거절, 파일이 모자라면 켜지지 않는다.
#[test]
fn load_checks_sizes() {
    big_stack(|| {
        let mut sc = Box::new(Sc55::new());
        assert!(!sc.load(Sc55Model::Mk2, 0, &[0; 100]));
        assert!(sc.load(Sc55Model::Mk2, 0, &vec![0; 0x8000]));
        assert!(!sc.load(Sc55Model::Mk2, 1, &vec![0; 0x20000]));
        assert!(sc.load(Sc55Model::Mk2, 1, &vec![0; 0x40000]));
        assert_eq!(sc.rom2_mask, 0x3ffff);
        assert!(!sc.load(Sc55Model::Mk1, 2, &vec![0; 0x200000]));
        assert!(!sc.start(Sc55Model::Mk2), "롬이 모자라면 시작 안 함");
        assert!(!sc.ready());
        let mut l = [1i32; 4];
        let mut r = [1i32; 4];
        sc.render(&mut l, &mut r);
        assert_eq!((l, r), ([0; 4], [0; 4]), "꺼져 있으면 무음");
    });
}

/// LCD 제어기: 지우기·주소 지정·글자 쓰기 (HD44780 꼴).
/// 전면 단추: 안 누르면 아무 일도 없고, INSTRUMENT ▶ 를 누르면 LCD 의 음색 이름이 바뀐다 (롬이 없으면 건너뜀)
#[test]
fn front_button_changes_lcd() {
    big_stack(|| {
        let Some(mut sc) = boot(Sc55Model::Mk2) else { return };
        let (mut l, mut r) = ([0i32; 800], [0i32; 800]);
        let mut run = |sc: &mut Sc55, frames: usize| {
            for _ in 0..frames {
                sc.render(&mut l, &mut r);
            }
        };
        run(&mut sc, 3000); // 시작 화면이 끝날 때까지
        let before = sc.lcd_text();
        run(&mut sc, 100);
        assert_eq!(sc.lcd_text(), before, "안 누르면 그대로");
        sc.set_buttons(1 << button::INST_R);
        run(&mut sc, 30);
        sc.set_buttons(0);
        run(&mut sc, 100);
        assert_ne!(sc.lcd_text(), before, "INSTRUMENT ▶ 를 눌러도 LCD 가 안 바뀜: {:?}", core::str::from_utf8(&sc.lcd_text()));
    });
}

#[test]
fn lcd_writes_text() {
    big_stack(|| {
    let mut sc = Box::new(Sc55::new());
    sc.lcd_write(0, 0x01); // clear
    sc.lcd_write(0, 0x38); // 2 lines
    sc.lcd_write(0, 0x80 | 3);
    for &c in b"Piano 1" {
        sc.lcd_write(1, c);
    }
    let t = sc.lcd_text();
    assert_eq!(&t[..7], b"Piano 1");
    assert_eq!(t[7], b' ');
    sc.lcd_write(0, 0x40); // CGRAM 0
    for row in 0..8u8 {
        sc.lcd_write(1, row);
    }
    assert_eq!(sc.lcd_cg[3], 3);
    sc.lcd_write(0, 0x80 | 20);
    sc.lcd_write(1, 0x00); // 사용자 글자 0 (줄 7 = 7: 아래 3 비트)
    let d = sc.lcd_dots();
    assert_eq!(d[7], 0x7 << 11);
    });
}

/// `init_zeroed` 가 `new()` 에서 0 이 아닌 두 필드를 되돌린다 (나머지는 0 이라 0 으로 채운 자리와 같음 — 바이트 비교는 `forbid(unsafe_code)` 라 못 하므로,
/// 두 필드를 0 으로 만든 뒤 부르면 `new()` 와 같은 값이 되고 롬으로 켠 소리가 같은지로 확인한다)
#[test]
fn init_zeroed_equals_new() {
    big_stack(|| {
        let mut z = Box::new(Sc55::new());
        z.rom2_mask = 0;
        z.lcd_enable = 0;
        z.init_zeroed();
        let n = Box::new(Sc55::new());
        assert_eq!((z.rom2_mask, z.lcd_enable), (n.rom2_mask, n.lcd_enable));
        let (Some(mut a), Some(mut b)) = (boot(Sc55Model::Mk2), boot(Sc55Model::Mk2)) else { return };
        b.rom2_mask = 0;
        b.lcd_enable = 0;
        b.init_zeroed();
        let (mut la, mut ra, mut lb, mut rb) = ([0i32; 2400], [0i32; 2400], [0i32; 2400], [0i32; 2400]);
        a.render(&mut la, &mut ra);
        b.render(&mut lb, &mut rb);
        assert!(la == lb && ra == rb);
    });
}

// ---------------------------------------------------------------------------------------------- P6 최적화 전후 비교 (롬 없이)
/// 결정적 의사 난수 (xorshift64*).
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn u8(&mut self) -> u8 {
        (self.next() >> 32) as u8
    }
    fn u16(&mut self) -> u16 {
        (self.next() >> 32) as u16
    }
}

/// 옛 판 `timer_clock` (P6 전, 원본 `TIMER_Clock` 을 줄 단위로 옮긴 것 — 틱마다 타이머 넷을 나눗수 검사) 을 그대로 둔 기준.
fn timer_clock_ref(s: &mut Sc55, cycles: u64) {
    while s.timer_cycles * 2 < cycles {
        for i in 0..3usize {
            let skip = match s.frt[i].tcr & 3 {
                0 => s.timer_cycles & 3 != 0,
                1 => s.timer_cycles & 7 != 0,
                2 => s.timer_cycles & 31 != 0,
                _ => {
                    if s.mk1 {
                        s.timer_cycles & 3 != 0
                    } else {
                        s.timer_cycles & 1 != 0
                    }
                }
            };
            if skip {
                continue;
            }
            let timer = &mut s.frt[i];
            let mut value = u32::from(timer.frc);
            let matcha = u32::from(value == u32::from(timer.ocra));
            let matchb = u32::from(value == u32::from(timer.ocrb));
            if (timer.tcsr & 1) != 0 && matcha != 0 {
                value = 0;
            } else {
                value += 1;
            }
            let of = (value >> 16) & 1;
            value &= 0xffff;
            timer.frc = value as u16;
            if of != 0 {
                timer.tcsr |= 0x10;
            }
            if matcha != 0 {
                timer.tcsr |= 0x20;
            }
            if matchb != 0 {
                timer.tcsr |= 0x40;
            }
            let (tcr, tcsr) = (timer.tcr, timer.tcsr);
            if (tcr & 0x10) != 0 && (tcsr & 0x10) != 0 {
                s.mcu.interrupt_pending[INTERRUPT_SOURCE_FRT0_FOVI + i * 4] = 1;
            }
            if (tcr & 0x20) != 0 && (tcsr & 0x20) != 0 {
                s.mcu.interrupt_pending[INTERRUPT_SOURCE_FRT0_OCIA + i * 4] = 1;
            }
            if (tcr & 0x40) != 0 && (tcsr & 0x40) != 0 {
                s.mcu.interrupt_pending[INTERRUPT_SOURCE_FRT0_OCIB + i * 4] = 1;
            }
        }
        let step = match s.timer.tcr & 7 {
            0 | 4 => false,
            1 => s.timer_cycles & 7 == 0,
            2 => s.timer_cycles & 63 == 0,
            3 => s.timer_cycles & 1023 == 0,
            _ => {
                if s.mk1 {
                    s.timer_cycles & 3 == 0
                } else {
                    s.timer_cycles & 1 == 0
                }
            }
        };
        if step {
            let timer = &mut s.timer;
            let mut value = u32::from(timer.tcnt);
            let matcha = u32::from(value == u32::from(timer.tcora));
            let matchb = u32::from(value == u32::from(timer.tcorb));
            if (timer.tcr & 24) == 8 && matcha != 0 {
                value = 0;
            } else if (timer.tcr & 24) == 16 && matchb != 0 {
                value = 0;
            } else {
                value += 1;
            }
            let of = (value >> 8) & 1;
            value &= 0xff;
            timer.tcnt = value as u8;
            if of != 0 {
                timer.tcsr |= 0x20;
            }
            if matcha != 0 {
                timer.tcsr |= 0x40;
            }
            if matchb != 0 {
                timer.tcsr |= 0x80;
            }
            let (tcr, tcsr) = (timer.tcr, timer.tcsr);
            if (tcr & 0x20) != 0 && (tcsr & 0x20) != 0 {
                s.mcu.interrupt_pending[INTERRUPT_SOURCE_TIMER_OVI] = 1;
            }
            if (tcr & 0x40) != 0 && (tcsr & 0x40) != 0 {
                s.mcu.interrupt_pending[INTERRUPT_SOURCE_TIMER_CMIA] = 1;
            }
            if (tcr & 0x80) != 0 && (tcsr & 0x80) != 0 {
                s.mcu.interrupt_pending[INTERRUPT_SOURCE_TIMER_CMIB] = 1;
            }
        }
        s.timer_cycles += 1;
    }
}

type TimerState = ([(u8, u8, u16); 3], (u8, u8), [u8; INTERRUPT_SOURCE_MAX], u64);

fn timer_state(s: &Sc55) -> TimerState {
    let f = |i: usize| (s.frt[i].tcr, s.frt[i].tcsr, s.frt[i].frc);
    ([f(0), f(1), f(2)], (s.timer.tcsr, s.timer.tcnt), s.mcu.interrupt_pending, s.timer_cycles)
}

/// P6: 묶어 돌리는 `timer_clock` 이 옛 판(틱마다)과 무작위 상태·걸음 폭에서 비트까지 같다 (MK1·MK2 갈래, 비교값이 곧 걸리는 경우를 많이 섞음).
#[test]
fn timer_clock_batched_equals_ref() {
    big_stack(|| {
        let mut a = Box::new(Sc55::new());
        let mut b = Box::new(Sc55::new());
        let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
        for round in 0..20000u32 {
            let mk1 = rng.next() & 1 != 0;
            let tc = rng.next() & 0xffff;
            let mut frt = [Frt::new(); 3];
            for f in frt.iter_mut() {
                f.tcr = rng.u8();
                f.tcsr = rng.u8() & 0x0f;
                f.frc = rng.u16();
                // 몇 틱 안에 비교값에 닿게 (일치·CCLRA·넘침 갈래를 자주 타게)
                f.ocra = f.frc.wrapping_add(u16::from(rng.u8() & 7));
                f.ocrb = if rng.next() & 1 != 0 { f.frc.wrapping_add(u16::from(rng.u8() & 7)) } else { rng.u16() };
                if rng.next() & 3 == 0 {
                    f.frc = 0xfffe;
                }
            }
            let mut tm = Tmr::new();
            tm.tcr = rng.u8();
            tm.tcnt = rng.u8();
            tm.tcora = tm.tcnt.wrapping_add(rng.u8() & 3);
            tm.tcorb = tm.tcnt.wrapping_add(rng.u8() & 3);
            for s in [&mut a, &mut b] {
                s.mk1 = mk1;
                s.timer_cycles = tc;
                s.frt = frt;
                s.timer = tm;
                s.mcu.interrupt_pending = [0; INTERRUPT_SOURCE_MAX];
                s.timer_rebase();
            }
            // 걸음 몇 번 (12 사이클씩 = mcu_step 과 같은 폭, 가끔 큰 폭·0 폭)
            let mut cyc = tc * 2 + (rng.next() & 3);
            for _ in 0..(1 + rng.next() % 40) {
                cyc += match rng.next() % 8 {
                    0 => 0,
                    1 => rng.next() % 3000,
                    _ => 12,
                };
                timer_clock_ref(&mut a, cyc);
                b.timer_clock(cyc);
                // 게으른 판: 인터럽트 요청은 늘 같은 걸음에 서야 하고, 나머지 상태는 따라잡은 뒤(가끔·끝에)에 같아야 함
                assert!(a.mcu.interrupt_pending == b.mcu.interrupt_pending, "회 {round}: 인터럽트 요청이 옛 판과 다름");
                if rng.next().is_multiple_of(3) {
                    b.timer_sync();
                    assert!(timer_state(&a) == timer_state(&b), "회 {round}: 옛 판과 다름");
                }
            }
            b.timer_sync();
            assert!(timer_state(&a) == timer_state(&b), "회 {round}: 끝에서 옛 판과 다름");
        }
    });
}

/// P6: 명령 바이트 빠른 길(`read_code`·`sm_read_advance` 의 롬 갈래)이 일반 읽기(`mcu_read`·`sm_read`)와 같은 값을 낸다
/// — 롬을 무작위로 채우고 모든 페이지(MK1·MK2, rom2 256/512 KiB)의 무작위 주소에서.
#[test]
fn code_fetch_fast_path_equals_read() {
    big_stack(|| {
        let mut s = Box::new(Sc55::new());
        let mut rng = Rng(0x1234_5678_9ABC_DEF1);
        for b in s.rom1.iter_mut() {
            *b = rng.u8();
        }
        for b in s.rom2.iter_mut() {
            *b = rng.u8();
        }
        for b in s.sm_rom.iter_mut() {
            *b = rng.u8();
        }
        let mut hits = 0u32;
        for round in 0..400000u32 {
            s.mk1 = round & 1 != 0;
            s.rom2_mask = if round & 2 != 0 { 0x3ffff } else { 0x7ffff };
            let cp = rng.u8();
            let pc = rng.u16();
            let page = cp & 0xf;
            // 롬 갈래만 비교 (그 밖은 빠른 길이 `mcu_read` 를 그대로 부르고, 장치 읽기는 부수 효과가 있음)
            let rom = (page == 0 && pc & 0x8000 == 0) || matches!(page, 1..=4 | 8 | 9 | 14 | 15);
            if rom {
                s.mcu.cp = cp;
                s.mcu.pc = pc;
                let want = s.mcu_read(Sc55::get_address(cp, pc));
                assert_eq!(s.read_code(), want, "cp {cp:02x} pc {pc:04x}");
                hits += 1;
            }
            let spc = rng.u16() | 0x1000;
            s.sm.pc = spc;
            let want = s.sm_read(spc);
            assert_eq!(s.sm_read_advance(), want, "sm pc {spc:04x}");
            assert_eq!(s.sm.pc, spc.wrapping_add(1));
        }
        assert!(hits > 100000);
    });
}

/// 롬 판별: 쓰는 롬 묶음의 파일이 모두 자기 칸의 알려진 롬으로 알아봐지고, 한 칸 어긋나게 보면 다른 칸 것으로 걸러진다 (롬이 없으면 건너뜀).
#[test]
fn real_roms_are_recognised_by_content() {
    use crate::sc55::romid::{RomId, rom_id};
    use crate::sha256::sha256;
    for model in [Sc55Model::Mk2, Sc55Model::Mk1] {
        for idx in 0..SC55_NFILE {
            let path = rom_dir().join(SC55_FILES[model as usize][idx]);
            let Ok(data) = std::fs::read(&path) else {
                eprintln!("SKIP: {} 없음 — 롬 판별 시험 건너뜀", path.display());
                continue;
            };
            let d = sha256(&data);
            assert!(matches!(rom_id(model as u8, idx, &d), RomId::Known(_)), "{} 가 표에 없음", path.display());
            let other = (idx + 1) % SC55_NFILE;
            assert!(!matches!(rom_id(model as u8, other, &d), RomId::Known(_)), "{} 가 다른 칸에서도 맞음", path.display());
        }
    }
}

/// VOICES: 화음을 누르면 늘고, 떼고 꼬리가 끝나면 0 으로 돌아온다 (롬이 없으면 건너뜀)
#[test]
fn active_voices_follow_notes() {
    big_stack(|| {
        let Some(mut sc) = boot(Sc55Model::Mk2) else { return };
        let (mut l, mut r) = ([0i32; 800], [0i32; 800]);
        let mut run = |sc: &mut Sc55, frames: usize| {
            for _ in 0..frames {
                sc.render(&mut l, &mut r);
            }
        };
        run(&mut sc, 3000);
        let idle = sc.active_voices();
        for b in [0x90u8, 60, 100, 64, 100, 67, 100] {
            sc.midi(b);
        }
        run(&mut sc, 20);
        let held = sc.active_voices();
        for b in [0x80u8, 60, 0, 64, 0, 67, 0] {
            sc.midi(b);
        }
        let mut after = Vec::new();
        for _ in 0..12 {
            run(&mut sc, 50);
            after.push(sc.active_voices());
        }
        eprintln!("VOICES idle {idle} held {held} after {after:?}");
        assert_eq!(idle, 0, "조용할 때 0");
        assert!((3..=12).contains(&held), "세 음 화음: {held}");
        assert_eq!(*after.last().unwrap(), 0, "꼬리가 끝나면 0: {after:?}");
    });
}
