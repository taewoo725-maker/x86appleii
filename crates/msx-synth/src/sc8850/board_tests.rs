// made in Kim.T.W. 수정일 : 2026-12-11
//! SC-8850 보드 시험 (gearmulator `88emu` 의 `boards/sc8850.cpp` 이식 확인). 플래시·게이트 어레이·앞면 이벤트는 롬 없이,
//! 부팅·소리·속도는 진짜 롬이 있어야 돌아가므로 롬이 없으면 건너뛴다 (롬은 저장소에 없다).

use super::board::*;
use super::lcd::Tc160g22af;
use std::boxed::Box;
use std::path::Path;
use std::string::String;
use std::vec::Vec;

const DIR: &str = "H:/msx/####USB X86MSX/midirom/sc8850";

fn big<F: FnOnce() + Send + 'static>(f: F) {
    std::thread::Builder::new().stack_size(64 << 20).spawn(f).unwrap().join().unwrap();
}

struct Files {
    cpu: Vec<u8>,
    program: Vec<u8>,
    data: Vec<u8>,
    wave: Vec<u8>,
}

fn load() -> Option<Files> {
    let d = Path::new(DIR);
    let f = Files {
        cpu: std::fs::read(d.join("8850CPU.bin")).ok()?,
        program: std::fs::read(d.join("8850.bin")).ok()?,
        data: std::fs::read(d.join("8850Flash.bin")).ok()?,
        wave: std::fs::read(d.join("SC8850WaveROMUnscrambled.bin")).ok()?,
    };
    assert_eq!(f.cpu.len(), CPU_ROM_SIZE);
    assert_eq!(f.program.len(), PROGRAM_ROM_SIZE);
    assert_eq!(f.data.len(), DATA_ROM_SIZE);
    assert_eq!(f.wave.len(), WAVE_SIZE);
    Some(f)
}

/// 화면을 가로 160 x 세로 64 글자로 그린다 (켜짐 `#`, 꺼짐 `.`). 켜진 점 수도 돌려준다.
fn lcd_art(b: &Sc8850) -> (String, usize) {
    let mut px = std::vec![0u8; LCD_WIDTH * LCD_HEIGHT];
    b.render_lcd(&mut px);
    let mut s = String::new();
    let mut on = 0;
    for y in 0..LCD_HEIGHT {
        for x in 0..LCD_WIDTH {
            let v = px[y * LCD_WIDTH + x];
            on += usize::from(v != 0);
            s.push(if v != 0 { '#' } else { '.' });
        }
        s.push('\n');
    }
    (s, on)
}

fn run(b: &mut Sc8850, roms: &BoardRoms<'_>, n: u32) -> i32 {
    let mut peak = 0i32;
    for _ in 0..n {
        let (l, r) = b.render_sample(roms);
        peak = peak.max(l.abs()).max(r.abs());
    }
    peak
}

// ---- 롬 없이 ---------------------------------------------------------------------------

#[test]
fn flash_command_state_machine() {
    let mut prog = std::vec![0xffu8; PROGRAM_ROM_SIZE];
    let mut f = Flash::new();
    // 상태 읽기: 0x70 쓰고 읽으면 0x0080
    f.write8(&mut prog, 0, 0x00);
    f.write8(&mut prog, 1, 0x70);
    assert_eq!(f.read8(&prog, 0), 0x00);
    assert_eq!(f.read8(&prog, 1), 0x80);
    // ID 읽기
    f.write8(&mut prog, 0, 0x00);
    f.write8(&mut prog, 1, 0x90);
    assert_eq!((f.read8(&prog, 0), f.read8(&prog, 1)), (0x00, 0xb0));
    assert_eq!((f.read8(&prog, 2), f.read8(&prog, 3)), (0x00, 0x50));
    assert_eq!(f.read8(&prog, 4), 0xff);
    // 배열 읽기로 돌아감
    f.write8(&mut prog, 0, 0x00);
    f.write8(&mut prog, 1, 0xff);
    assert_eq!(f.mode, FlashMode::ReadArray);
    // 프로그램: 1 을 0 으로만 바꾼다
    prog[0x1000] = 0xf0;
    prog[0x1001] = 0xff;
    f.write8(&mut prog, 0x1000, 0x00);
    f.write8(&mut prog, 0x1001, 0x40); // 프로그램 설정
    f.write8(&mut prog, 0x1000, 0x3c);
    f.write8(&mut prog, 0x1001, 0xa5); // 데이터 0x3ca5
    assert_eq!((prog[0x1000], prog[0x1001]), (0x30, 0xa5));
    assert_eq!(f.mode, FlashMode::ReadStatus);
    assert_eq!(f.read8(&prog, 0x1001), 0x80);
    // 지우기: 20 → D0 은 64 KiB 블록을 모두 0xff 로
    prog[0x2_0000] = 0x12;
    prog[0x2_ffff] = 0x34;
    prog[0x3_0000] = 0x56;
    f.write8(&mut prog, 0x2_0000, 0x00);
    f.write8(&mut prog, 0x2_0001, 0x20);
    f.write8(&mut prog, 0x2_0000, 0x00);
    f.write8(&mut prog, 0x2_0001, 0xd0);
    assert_eq!((prog[0x2_0000], prog[0x2_ffff], prog[0x3_0000]), (0xff, 0xff, 0x56));
    // 모르는 명령은 오류 상태 0x00a0
    f.write8(&mut prog, 0, 0x00);
    f.write8(&mut prog, 1, 0x12);
    assert_eq!(f.read8(&prog, 1), 0xa0);
    // 상태 지우기 0x50
    f.write8(&mut prog, 0, 0x00);
    f.write8(&mut prog, 1, 0x50);
    assert_eq!(f.read8(&prog, 1), 0x80);
    // 짝수 주소만 쓰고 홀수를 안 쓰면 명령이 안 된다
    f.write8(&mut prog, 0, 0x00);
    f.write8(&mut prog, 1, 0xff);
    f.write8(&mut prog, 4, 0x40);
    assert_eq!(f.mode, FlashMode::ReadArray);
}

#[test]
fn panel_packets_and_leds() {
    let mut io = Io::new();
    // 키 원인이 막혀 있으면 이벤트가 없다
    io.set_button(0, true);
    assert!(!io.gate_irq_pending);
    io.set_button(0, false);
    // 키·인코더 원인 허용 (0x10, 0x11)
    io.gate.write(0x10, 1);
    io.gate.write(0x11, 1);
    // EDIT = (SS 1, PD 0): 누름은 비트 7 = 0 → 0x08
    io.set_button(0, true);
    assert!(io.gate_irq_pending);
    assert_eq!(io.gate.read(u16::from(Tc160g22af::REGISTER_IRQ_SOURCE)), Tc160g22af::IRQ_SOURCE_KEY);
    assert_eq!(io.pins.irq[2], Some(true));
    assert_eq!(io.gate_read(Tc160g22af::REGISTER_KEY_DATA), 0x08);
    assert!(!io.gate_irq_pending);
    // 놓으면 비트 7 = 1
    io.pins = super::sh2::Pins::NONE;
    io.set_button(0, false);
    assert_eq!(io.gate_read(Tc160g22af::REGISTER_KEY_DATA), 0x88);
    // 직결 핀(값 누름 = SS 0, PD 7)은 반대 극성: 누르면 0x87
    io.set_button(19, true);
    assert_eq!(io.gate_read(Tc160g22af::REGISTER_KEY_DATA), 0x87);
    io.set_button(19, false);
    assert_eq!(io.gate_read(Tc160g22af::REGISTER_KEY_DATA), 0x07);
    // 줄 서기: 인터럽트가 걸려 있는 동안 온 이벤트는 차례대로 나온다
    io.set_button(1, true); // 0x10
    io.set_button(2, true); // 0x18
    io.turn_encoder(-3);
    assert_eq!(io.gate_read(Tc160g22af::REGISTER_KEY_DATA), 0x10);
    assert_eq!(io.gate_read(Tc160g22af::REGISTER_KEY_DATA), 0x18);
    assert_eq!(io.gate.read(u16::from(Tc160g22af::REGISTER_IRQ_SOURCE)), Tc160g22af::IRQ_SOURCE_ENCODER);
    assert_eq!(io.gate_read(Tc160g22af::REGISTER_ENCODER_DELTA), (-3i8) as u8);
    assert!(!io.gate_irq_pending);
    assert_eq!(io.pins.irq[2], Some(false));
    // LED: 포트를 쓰기 전에는 0, 낮을 때 켜짐
    let mut io = Io::new();
    assert_eq!(io.leds(), 0);
    io.gate_write(Tc160g22af::REGISTER_LCD_DATA, 0xff);
    io.gate_write(Tc160g22af::REGISTER_LCD_COMMAND, 0xff);
    assert_eq!(io.leds(), 0);
    io.gate_write(Tc160g22af::REGISTER_LCD_DATA, 0xfe); // EDIT
    io.gate_write(Tc160g22af::REGISTER_LCD_COMMAND, 0xfb); // SHIFT
    assert_eq!(io.leds(), (1 << Led::Edit as u8) | (1 << Led::Shift as u8));
}

#[test]
fn gate_timers_arm_and_refire() {
    let mut io = Io::new();
    io.gate.write(0x12, 1);
    io.now = 1000;
    io.gate_write(0x1a, 1);
    assert_eq!(io.timer_due[0], 1000 + 282_240);
    io.gate_write(0x1b, 1);
    assert_eq!(io.timer_due[1], 1000 + 28_224);
    // 타이머 켜기 쓰기(0x1b)가 곧 원인 11 허용이라 한 번 돌면 인터럽트가 걸리고 시각이 이어진다
    io.gate_timer_fired(1, 29_224);
    assert_eq!(io.timer_due[1], 29_224 + 28_224);
    assert!(io.gate_irq_pending);
    assert_eq!(io.gate.read(u16::from(Tc160g22af::REGISTER_IRQ_SOURCE)), 11);
    // 이미 하나가 걸려 있으면 줄을 선다 (확인 때 이어서 나온다)
    io.gate_timer_fired(0, 1000 + 282_240);
    assert_eq!(io.gate_read(Tc160g22af::REGISTER_IRQ_SOURCE), 11);
    assert_eq!(io.gate.read(u16::from(Tc160g22af::REGISTER_IRQ_SOURCE)), 10);
    // 끄면 선다
    io.gate_write(0x1b, 0);
    io.gate_timer_fired(1, 85_672);
    assert_eq!(io.timer_due[1], u64::MAX);
}

#[test]
fn size_report() {
    std::println!("Sc8850 size_of = {} bytes ({:.2} MiB)", size_of::<Sc8850>(), size_of::<Sc8850>() as f64 / 1048576.0);
}

// ---- 진짜 롬으로 -------------------------------------------------------------------------

/// 부팅 약 10 초: 화면을 찍고, USB 로 노트 온을 보내 소리가 나는지 본다.
#[test]
fn boots_shows_lcd_and_plays() {
    let Some(f) = load() else { return };
    big(move || {
        let roms = BoardRoms::new(&f.cpu, &f.data, &f.wave);
        let mut b = Box::new(Sc8850::new());
        let t = std::time::Instant::now();
        assert!(b.setup(&roms, &f.program, false));
        for sec in 1..=10 {
            run(&mut b, &roms, 32_000);
            let (art, on) = lcd_art(&b);
            if sec == 3 || sec == 10 {
                std::println!("--- {sec} s LCD: lit pixels {on}, LEDs {:#04x}, CPU states {}\n{art}", b.leds(), b.cycles());
            }
            std::println!("{sec} s: lit {on}, usb backlog {}", b.midi_in_backlog());
        }
        std::println!("boot wall time {:.1}s, RAM extent [cs1, cs2, cs3, work] = {:x?}", t.elapsed().as_secs_f64(), b.ram_extent());
        let (_, on) = lcd_art(&b);
        assert!(on > 0, "화면이 비어 있다");

        // USB 케이블 0 으로 노트 온 (채널 1, 가온 다, 세기 100)
        b.usb_midi_in(0, &[0x90, 60, 100]);
        let peak = run(&mut b, &roms, 32_000 * 2);
        std::println!("peak after note-on: {peak}");
        assert!(peak > 1000, "소리가 안 난다: {peak}");
    });
}

/// 전면창이 읽는 값: 목소리 수는 0 → 노트 → 0 으로, 점 화면은 한 점 한 비트로 줄여도 켜진 점 수가 같다
#[test]
fn front_window_values() {
    let Some(f) = load() else { return };
    big(move || {
        let roms = BoardRoms::new(&f.cpu, &f.data, &f.wave);
        let mut b = Box::new(Sc8850::new());
        assert!(b.setup(&roms, &f.program, false));
        run(&mut b, &roms, 32_000 * 10);
        assert_eq!(b.active_voices(), 0, "조용할 때");
        let (_, on) = lcd_art(&b);
        let mut px = std::vec![0u8; LCD_WIDTH * LCD_HEIGHT];
        b.render_lcd(&mut px);
        let mut bits = [0u8; crate::gs::GFX_BYTES];
        crate::gs::pack_bits(&px, LCD_WIDTH, LCD_HEIGHT, &mut bits);
        let packed: usize = bits.iter().map(|x| x.count_ones() as usize).sum();
        assert_eq!(packed, on);
        b.usb_midi_in(0, &[0x90, 60, 100]);
        run(&mut b, &roms, 32_000);
        let n = b.active_voices();
        std::println!("SC-8850 소리 내는 목소리 {n}");
        assert!(n > 0, "노트를 눌렀는데 0");
        b.usb_midi_in(0, &[0x80, 60, 0]);
        run(&mut b, &roms, 32_000 * 15);
        assert_eq!(b.active_voices(), 0, "꼬리까지 끝나면 0");
    });
}

/// 공장 초기화(원본 생성자 기본값)를 돌린 뒤 다시 부팅해서 화면과 소리를 확인한다.
#[test]
fn factory_reset_boot_and_play() {
    let Some(f) = load() else { return };
    big(move || {
        let roms = BoardRoms::new(&f.cpu, &f.data, &f.wave);
        let mut b = Box::new(Sc8850::new());
        let t = std::time::Instant::now();
        assert!(b.setup(&roms, &f.program, true));
        std::println!("factory reset wall time {:.1}s, flash changed: {}", t.elapsed().as_secs_f64(), b.program_flash() != &f.program[..]);
        run(&mut b, &roms, 32_000 * 8);
        let (art, on) = lcd_art(&b);
        std::println!("--- after factory reset + 8 s: lit {on}\n{art}");
        assert!(on > 0);
        b.usb_midi_in(0, &[0x90, 64, 110]);
        let peak = run(&mut b, &roms, 32_000 * 2);
        std::println!("peak: {peak}");
        assert!(peak > 1000, "소리가 안 난다: {peak}");
    });
}

/// 속도 재기 (`--ignored --nocapture`): 표본 533 개(= 16.7 ms) 한 묶음에 걸리는 시간
#[test]
#[ignore]
fn speed_533_sample_frames() {
    let Some(f) = load() else { return };
    big(move || {
        let roms = BoardRoms::new(&f.cpu, &f.data, &f.wave);
        let mut b = Box::new(Sc8850::new());
        assert!(b.setup(&roms, &f.program, false));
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
        // CPU 만 (두 XP 와 LSP 쉼)
        b.set_xp_enabled(false);
        b.set_lsp_enabled(false);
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

/// "SHIFT + PART<" 를 누르면 화면이 바뀐다 (공장 초기화 확인 창). 길이 확인용으로 화면을 찍는다.
#[test]
fn factory_reset_chord_changes_lcd() {
    let Some(f) = load() else { return };
    big(move || {
        let roms = BoardRoms::new(&f.cpu, &f.data, &f.wave);
        let mut b = Box::new(Sc8850::new());
        assert!(b.setup(&roms, &f.program, false));
        b.set_xp_enabled(false);
        run(&mut b, &roms, 32_000 * 8);
        let (idle, on0) = lcd_art(&b);
        b.set_button(Button::Shift, true);
        run(&mut b, &roms, 1600);
        b.set_button(Button::PartLeft, true);
        run(&mut b, &roms, 3200);
        b.set_button(Button::PartLeft, false);
        run(&mut b, &roms, 1600);
        b.set_button(Button::Shift, false);
        run(&mut b, &roms, 8000);
        let (after, on1) = lcd_art(&b);
        std::println!("lit before {on0}, after chord {on1}, LEDs {:#04x}\n{after}", b.leds());
        assert_ne!(idle, after, "SHIFT+PART< 에 화면이 안 바뀐다");
        b.set_button(Button::Enter, true);
        run(&mut b, &roms, 3200);
        b.set_button(Button::Enter, false);
        run(&mut b, &roms, 32_000 * 2);
        let (done, on2) = lcd_art(&b);
        std::println!("lit after enter {on2}, flash changed: {}\n{done}", b.program_flash() != &f.program[..]);
    });
}

// ---------------------------------------------------------------------------------------------
// 두 XP 나란히 돌리기 (`ParRun`) — 소리가 혼자 할 때와 비트까지 같아야 한다
// ---------------------------------------------------------------------------------------------

use super::par::{ParRun, SerialRun};
use std::time::{Duration, Instant};

/// 일을 정말 다른 스레드에서 돌리는 시험용 `ParRun` (표본마다 `thread::scope` — 느리지만 안전한 코드만 쓴다)
struct ThreadRun(std::sync::atomic::AtomicU32);

impl ParRun for ThreadRun {
    fn par2(&self, job: &mut (dyn FnMut() + Send), main: &mut dyn FnMut()) {
        self.0.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        std::thread::scope(|s| {
            let h = s.spawn(job);
            main();
            h.join().unwrap();
        });
    }
}

/// 거꾸로 하는 시험용 `ParRun`: `main` 을 먼저, `job` 을 나중에 (일꾼이 늦게 잡은 경우와 같다)
struct ReverseRun;

impl ParRun for ReverseRun {
    fn par2(&self, job: &mut (dyn FnMut() + Send), main: &mut dyn FnMut()) {
        main();
        job();
    }
}

/// 차례로 하되 `job`(XP0+LSP) 과 `main`(XP1) 이 각각 얼마나 걸리는지 잰다
struct TimedRun {
    job: std::cell::Cell<Duration>,
    main: std::cell::Cell<Duration>,
}

impl ParRun for TimedRun {
    fn par2(&self, job: &mut (dyn FnMut() + Send), main: &mut dyn FnMut()) {
        let t = Instant::now();
        job();
        self.job.set(self.job.get() + t.elapsed());
        let t = Instant::now();
        main();
        self.main.set(self.main.get() + t.elapsed());
    }
}

const FNV_START: u64 = 0xcbf2_9ce4_8422_2325;
const BOOT_SAMPLES: u32 = 32_000 * 5;
const PLAY_SAMPLES: u32 = 32_000 * 3;
/// `sc88/regress_tests.rs` 의 `SC8850_HASH` 와 같은 값 (그 파일은 건드리지 않고 같은 연주·같은 식을 되풀이한다)
const SC8850_HASH: u64 = 0xa9748ded41537894;

fn feed(h: &mut u64, l: i32, r: i32) {
    for b in l.to_le_bytes().into_iter().chain(r.to_le_bytes()) {
        *h ^= u64::from(b);
        *h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
}

/// `regress_tests.rs` 의 `script()` 와 똑같은 연주
fn script() -> Vec<(u32, Vec<u8>)> {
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

/// 부팅 5 초 + 연주 3 초의 회귀 해시를 `par` 길로 낸다 (`regress_tests::hash_sc8850` 과 같은 식)
fn regress_hash(f: &Files, par: &dyn ParRun) -> u64 {
    let roms = BoardRoms::new(&f.cpu, &f.data, &f.wave);
    let mut b = Box::new(Sc8850::new());
    assert!(b.setup(&roms, &f.program, false));
    let mut h = FNV_START;
    for _ in 0..BOOT_SAMPLES {
        let (l, r) = b.render_sample_par(&roms, par);
        feed(&mut h, l, r);
    }
    let boot = h;
    let sc = script();
    let mut next = 0usize;
    let mut h = FNV_START;
    for t in 0..PLAY_SAMPLES {
        while next < sc.len() && sc[next].0 == t {
            let bytes = &sc[next].1;
            let mut i = 0;
            while i < bytes.len() {
                let n = if bytes[i] & 0xe0 == 0xc0 { 2 } else { 3 };
                b.usb_midi_in(0, &bytes[i..i + n]);
                i += n;
            }
            next += 1;
        }
        let (l, r) = b.render_sample_par(&roms, par);
        feed(&mut h, l, r);
    }
    h ^ boot.rotate_left(1)
}

/// 두 XP 를 진짜 다른 스레드에서 나란히 돌려도, 거꾸로 돌려도, 기본(혼자) 길과 회귀 해시가 같다
#[test]
fn parallel_xp_matches_regress_hash() {
    let Some(f) = load() else { return };
    big(move || {
        let serial = regress_hash(&f, &SerialRun);
        std::println!("HASH 8850 serial   = {serial:#018x}");
        assert_eq!(serial, SC8850_HASH, "혼자 길이 기록한 해시와 다르다");
        let rev = regress_hash(&f, &ReverseRun);
        assert_eq!(rev, SC8850_HASH, "거꾸로 길이 다르다");
        let threads = ThreadRun(std::sync::atomic::AtomicU32::new(0));
        let par = regress_hash(&f, &threads);
        std::println!("HASH 8850 parallel = {par:#018x} (par2 {} 번)", threads.0.load(std::sync::atomic::Ordering::Relaxed));
        assert!(threads.0.load(std::sync::atomic::Ordering::Relaxed) > 100_000, "나란히 길이 안 불렸다");
        assert_eq!(par, SC8850_HASH, "나란히 길이 다르다");
    });
}

/// 한 쪽 XP 만 켜진 때(쉼)는 나란히 길을 타지 않고 그대로 차례로 한다
#[test]
fn single_xp_enabled_skips_par() {
    let Some(f) = load() else { return };
    big(move || {
        let roms = BoardRoms::new(&f.cpu, &f.data, &f.wave);
        let mut b = Box::new(Sc8850::new());
        assert!(b.setup(&roms, &f.program, false));
        let threads = ThreadRun(std::sync::atomic::AtomicU32::new(0));
        b.set_xp_enabled(false);
        for _ in 0..2000 {
            b.render_sample_par(&roms, &threads);
        }
        assert_eq!(threads.0.load(std::sync::atomic::Ordering::Relaxed), 0);
    });
}

/// 속도 재기 (`--ignored --nocapture`): 혼자 길 / 나란히 길(표본마다 스레드 새로 — 아주 비관적) / 두 일 길이 따로 재기
#[test]
#[ignore]
fn speed_parallel_xp() {
    let Some(f) = load() else { return };
    big(move || {
        let roms = BoardRoms::new(&f.cpu, &f.data, &f.wave);
        let mut b = Box::new(Sc8850::new());
        assert!(b.setup(&roms, &f.program, false));
        let warm = |b: &mut Sc8850, par: &dyn ParRun, n: u32| {
            for _ in 0..n {
                b.render_sample_par(&roms, par);
            }
        };
        warm(&mut b, &SerialRun, 32_000 * 10);
        for k in 0..16u8 {
            b.usb_midi_in(0, &[0x90, 36 + k * 3, 100]);
        }
        warm(&mut b, &SerialRun, 3200);
        let frames = 150u32;
        let frame = |b: &mut Sc8850, par: &dyn ParRun| {
            let mut worst = 0.0f64;
            let t = Instant::now();
            for _ in 0..frames {
                let t1 = Instant::now();
                for _ in 0..533 {
                    b.render_sample_par(&roms, par);
                }
                worst = worst.max(t1.elapsed().as_secs_f64() * 1000.0);
            }
            (t.elapsed().as_secs_f64() * 1000.0 / f64::from(frames), worst)
        };
        let (a, w) = frame(&mut b, &SerialRun);
        std::println!("16음 혼자(기본): 평균 {a:.2} ms/프레임, 최악 {w:.2} ms");
        let timed = TimedRun { job: Default::default(), main: Default::default() };
        let (a2, _) = frame(&mut b, &timed);
        let per = f64::from(frames);
        std::println!(
            "16음 혼자(시간재기): 평균 {a2:.2} ms — 그중 XP0+LSP {:.2} ms, XP1 {:.2} ms (프레임당)  → 나뉘면 이상적으로 {:.2} ms 줄어든다",
            timed.job.get().as_secs_f64() * 1000.0 / per,
            timed.main.get().as_secs_f64() * 1000.0 / per,
            (timed.job.get().min(timed.main.get())).as_secs_f64() * 1000.0 / per
        );
        let threads = ThreadRun(std::sync::atomic::AtomicU32::new(0));
        let (a3, w3) = frame(&mut b, &threads);
        std::println!("16음 나란히(표본마다 새 스레드, 느린 시험용): 평균 {a3:.2} ms/프레임, 최악 {w3:.2} ms");
    });
}
