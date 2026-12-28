// made in Kim.T.W. 수정일 : 2026-12-12
//! SC-88Pro 보드 시험. 진짜 롬이 있어야 돌아가므로 롬이 없으면 건너뛴다 (롬은 저장소에 없다).

use super::descramble::{BLOCK, descramble_block};
use super::pro::{Sc88Pro, WAVE_SIZE, WAVE_WINDOW};
use super::xp::WaveRoms;
use std::path::Path;

const DIR: &str = "H:/msx/####USB X86MSX/midirom/sc88pro";

fn load() -> Option<(std::vec::Vec<u8>, std::vec::Vec<u8>)> {
    let d = Path::new(DIR);
    let rom = std::fs::read(d.join("sc88pro_valid.bin")).ok()?;
    let mut raw = std::vec::Vec::new();
    for n in [
        "Roland VE-GSPro_Sample_ROM_A_R01567167 301_Roland XP-GS_v1.01.BIN",
        "Roland VE-GSPro_Sample_ROM_B_R01567178 302_Roland SC-GS_v1.00.BIN",
        "Roland VE-GSPro_Sample_ROM_C_R01233667 314_Roland SC-GS_v1.00.BIN",
    ] {
        raw.extend(std::fs::read(d.join(n)).ok()?);
    }
    assert_eq!(raw.len(), WAVE_SIZE);
    let mut wave = std::vec![0u8; raw.len()];
    for (r, w) in raw.as_chunks::<BLOCK>().0.iter().zip(wave.as_chunks_mut::<BLOCK>().0.iter_mut()) {
        assert!(descramble_block(r, w));
    }
    Some((rom, wave))
}

fn big<F: FnOnce() + Send + 'static>(f: F) {
    std::thread::Builder::new().stack_size(64 << 20).spawn(f).unwrap().join().unwrap();
}

fn text(b: &Sc88Pro) -> std::string::String {
    b.lcd().ddram().iter().map(|&c| if (0x20..0x7f).contains(&c) { c as char } else { '.' }).collect()
}

#[test]
fn pro_boots_and_plays() {
    let Some((rom, wave)) = load() else { return };
    big(move || {
        let mut b = std::boxed::Box::new(Sc88Pro::new());
        assert!(b.setup(&rom, wave.len()));
        let roms = WaveRoms::from_chunks(&wave, WAVE_WINDOW);
        for sec in 1..=10 {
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
        std::println!("Pro peak {peak}");
        assert!(peak > 1000, "소리가 안 난다: {peak}");
    });
}

#[test]
fn pro_synth_48k_boot_and_note() {
    use super::synth::Sc88ProSynth;
    use crate::gs::GsSynth;
    let Some((rom, wave)) = load() else { return };
    big(move || {
        let rom: &'static [u8] = std::vec::Vec::leak(rom);
        let wave: &'static [u8] = std::vec::Vec::leak(wave);
        let mut s = std::boxed::Box::new(Sc88ProSynth::new());
        assert!(s.start(rom, wave));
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
        std::println!("pro synth peak {peak}");
        assert!(peak > 300 && peak <= 32767, "peak {peak}");
    });
}

/// 속도 재기 (`--ignored --nocapture`): 48 kHz 800 표본 한 프레임에 걸리는 시간
#[test]
#[ignore]
fn pro_synth_speed() {
    use super::synth::Sc88ProSynth;
    use crate::gs::GsSynth;
    let Some((rom, wave)) = load() else { return };
    big(move || {
        let rom: &'static [u8] = std::vec::Vec::leak(rom);
        let wave: &'static [u8] = std::vec::Vec::leak(wave);
        let mut s = std::boxed::Box::new(Sc88ProSynth::new());
        assert!(s.start(rom, wave));
        let (mut l, mut r) = ([0i32; 800], [0i32; 800]);
        for _ in 0..300 {
            s.render(&mut l, &mut r);
        }
        for k in 0..16u8 {
            for &x in &[0x90u8, 36 + k * 3, 0x70] {
                s.midi(x);
            }
        }
        for _ in 0..30 {
            s.render(&mut l, &mut r);
        }
        let mut worst = 0.0f64;
        let t = std::time::Instant::now();
        for _ in 0..120 {
            let t1 = std::time::Instant::now();
            s.render(&mut l, &mut r);
            worst = worst.max(t1.elapsed().as_secs_f64() * 1000.0);
        }
        std::println!("Pro 16음: 평균 {:.2} ms/프레임, 최악 {worst:.2} ms", t.elapsed().as_secs_f64() * 1000.0 / 120.0);
    });
}

/// VE-GS Pro (머리 없는 SC-88Pro: 같은 보드에 "SC-GS" 1997 펌웨어, MIDI 는 SCI 로) — 부팅하고 노트에 소리가 나는지
#[test]
fn vegspro_firmware_boots_and_plays() {
    let Some((_, wave)) = load() else { return };
    let Ok(rom) = std::fs::read("H:/msx/NEWmsx/MIDI관련 ROM,패널/vegspro/vegspro_control.bin") else { return };
    big(move || {
        let mut b = std::boxed::Box::new(Sc88Pro::new());
        assert!(b.setup(&rom, wave.len()));
        assert!(b.uses_serial_midi());
        let roms = WaveRoms::from_chunks(&wave, WAVE_WINDOW);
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
        std::println!("VE-GS Pro peak {peak}");
        assert!(peak > 1000, "소리가 안 난다: {peak}");
    });
}

/// 일반 SC-88Pro 펌웨어는 서브 MCU 길을 쓴다
#[test]
fn normal_pro_firmware_uses_submcu() {
    let Some((rom, wave)) = load() else { return };
    let mut b = std::boxed::Box::new(Sc88Pro::new());
    assert!(b.setup(&rom, wave.len()));
    assert!(!b.uses_serial_midi());
}

// ---- SC-880 · SK-88Pro ----

use super::pro::{LCD_HEIGHT, LCD_WIDTH, ROM_SIZE_2M, Variant, build_sk88pro_image};

const ROM_DIR: &str = "H:/msx/NEWmsx/MIDI관련 ROM,패널";

/// 글자 짝이 뒤집힌 덤프를 바로잡는다 (원본 `normalizeH8WordOrder`: 앞 60 개 예외 벡터 점수가 더 높은 쪽)
fn fix_order(d: &mut [u8]) {
    let score = |swap: bool| {
        (0..60)
            .filter(|&v| {
                let b = |i: usize| d[(v * 4 + i) ^ usize::from(swap)];
                !(b(0) == 0xff && b(1) == 0xff && b(2) == 0xff && b(3) == 0xff) && b(0) == 0 && b(1) <= 0x0f && b(2) <= 0x0f
            })
            .count()
    };
    if score(true) > score(false) {
        for p in d.as_chunks_mut::<2>().0 {
            p.swap(0, 1);
        }
    }
}

/// 변종별 펌웨어 이미지 (없으면 `None`). SK-88Pro 는 프로그램 EPROM + SC-88Pro 컨트롤 롬으로 짠다.
fn variant_rom(v: Variant, pro_rom: &[u8]) -> Option<std::vec::Vec<u8>> {
    let d = Path::new(ROM_DIR);
    match v {
        Variant::Sc88Pro => Some(pro_rom.to_vec()),
        Variant::Sc880 => {
            let mut r = std::fs::read(d.join("sc880/sc880_control_1.04.bin")).ok()?;
            fix_order(&mut r);
            Some(r)
        }
        Variant::Sk88Pro => {
            let mut p = std::fs::read(d.join("sk88pro/sk88pro_program_1.01.bin")).ok()?;
            fix_order(&mut p);
            let mut out = std::vec![0u8; ROM_SIZE_2M];
            assert!(build_sk88pro_image(&p, pro_rom, &mut out));
            Some(out)
        }
    }
}

fn lcd_art(b: &Sc88Pro) -> std::string::String {
    let mut px = std::vec![0u8; LCD_WIDTH * LCD_HEIGHT];
    b.render_lcd(&mut px);
    let mut s = std::string::String::new();
    for row in px.chunks(LCD_WIDTH) {
        s.extend(row.iter().map(|&p| if p != 0 { '#' } else { '.' }));
        s.push('\n');
    }
    s
}

fn lit(b: &Sc88Pro) -> usize {
    let mut px = std::vec![0u8; LCD_WIDTH * LCD_HEIGHT];
    b.render_lcd(&mut px);
    px.iter().filter(|&&p| p != 0).count()
}

/// 보드로 부팅해서 화면을 찍고 노트를 눌러 최대 소리를 잰다
fn boot_and_play(v: Variant, name: &'static str, reset_first: bool) -> Option<i32> {
    let (pro_rom, wave) = load()?;
    let rom = variant_rom(v, &pro_rom)?;
    big(move || {
        let mut b = std::boxed::Box::new(Sc88Pro::new());
        assert!(b.setup_variant(&rom, wave.len(), v));
        assert_eq!(b.variant(), v);
        let roms = WaveRoms::from_chunks(&wave, WAVE_WINDOW);
        if reset_first {
            b.factory_reset(&rom, &roms);
        }
        for sec in 1..=10 {
            for _ in 0..32_000 {
                b.render_sample(&rom, &roms);
            }
            std::println!("{name} {sec}s: 켜진 점 {} / 글자판 {} / 램프 {:03x}", lit(&b), text(&b).trim_end(), b.lamps());
        }
        if v == Variant::Sc880 {
            std::println!("{}", lcd_art(&b));
            std::println!("화면 켜짐 {} 밝기 {}", b.graphic_lcd().is_display_on(), b.graphic_lcd().contrast());
            std::println!("숫자 {:02x?}", b.graphic_lcd().digit_segments());
        }
        for &x in &[0x90u8, 0x3c, 0x7f] {
            b.midi_in(0, x);
        }
        let mut p = 0i32;
        for _ in 0..(32_000 * 3) {
            let (l, r) = b.render_sample(&rom, &roms);
            p = p.max(l.abs()).max(r.abs());
        }
        std::println!("{name} peak {p}");
        PEAK.store(p, std::sync::atomic::Ordering::SeqCst);
    });
    Some(PEAK.swap(0, std::sync::atomic::Ordering::SeqCst))
}

static PEAK: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);

#[test]
fn sc880_boots_and_plays() {
    if let Some(p) = boot_and_play(Variant::Sc880, "SC-880", false) {
        assert!(p > 1000, "소리가 안 난다: {p}");
    }
}

#[test]
fn sk88pro_boots_and_plays() {
    if let Some(p) = boot_and_play(Variant::Sk88Pro, "SK-88Pro", false) {
        assert!(p > 1000, "소리가 안 난다: {p}");
    }
}

/// 공장 초기화 단추 순서를 거친 뒤 부팅 (화면·소리 확인용)
#[test]
#[ignore]
fn sc880_factory_reset_then_plays() {
    if let Some(p) = boot_and_play(Variant::Sc880, "SC-880 reset", true) {
        assert!(p > 1000, "소리가 안 난다: {p}");
    }
}

#[test]
#[ignore]
fn sk88pro_factory_reset_then_plays() {
    if let Some(p) = boot_and_play(Variant::Sk88Pro, "SK-88Pro reset", true) {
        assert!(p > 1000, "소리가 안 난다: {p}");
    }
}

/// 48 kHz 껍데기로: 부팅하고 노트를 누르면 소리가 난다
fn synth_48k(v: Variant, name: &'static str) {
    use super::synth::Sc88ProSynth;
    use crate::gs::GsSynth;
    let Some((pro_rom, wave)) = load() else { return };
    let Some(rom) = variant_rom(v, &pro_rom) else { return };
    big(move || {
        let rom: &'static [u8] = std::vec::Vec::leak(rom);
        let wave: &'static [u8] = std::vec::Vec::leak(wave);
        let mut s = std::boxed::Box::new(Sc88ProSynth::new());
        assert!(s.start_variant(rom, wave, v));
        assert_eq!(s.model_name(), name);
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
        std::println!("{name} synth peak {peak}");
        assert!(peak > 300 && peak <= 32767, "peak {peak}");
    });
}

#[test]
fn sc880_synth_48k_boot_and_note() {
    synth_48k(Variant::Sc880, "SC-880");
}

#[test]
fn sk88pro_synth_48k_boot_and_note() {
    synth_48k(Variant::Sk88Pro, "SK-88Pro");
}

#[test]
fn start_still_means_plain_pro_and_rejects_wrong_sizes() {
    use super::synth::Sc88ProSynth;
    let Some((rom, wave)) = load() else { return };
    big(move || {
        let rom: &'static [u8] = std::vec::Vec::leak(rom);
        let wave: &'static [u8] = std::vec::Vec::leak(wave);
        let mut s = std::boxed::Box::new(Sc88ProSynth::new());
        // 1 MiB 롬은 2 MiB 제품으로 시작할 수 없다
        assert!(!s.start_variant(rom, wave, Variant::Sc880));
        assert!(s.start(rom, wave));
        use crate::gs::GsSynth;
        assert_eq!(s.model_name(), "SC-88Pro");
    });
}

fn speed(v: Variant, name: &'static str) {
    use super::synth::Sc88ProSynth;
    use crate::gs::GsSynth;
    let Some((pro_rom, wave)) = load() else { return };
    let Some(rom) = variant_rom(v, &pro_rom) else { return };
    big(move || {
        let rom: &'static [u8] = std::vec::Vec::leak(rom);
        let wave: &'static [u8] = std::vec::Vec::leak(wave);
        let mut s = std::boxed::Box::new(Sc88ProSynth::new());
        assert!(s.start_variant(rom, wave, v));
        let (mut l, mut r) = ([0i32; 800], [0i32; 800]);
        for _ in 0..300 {
            s.render(&mut l, &mut r);
        }
        for k in 0..16u8 {
            for &x in &[0x90u8, 36 + k * 3, 0x70] {
                s.midi(x);
            }
        }
        for _ in 0..30 {
            s.render(&mut l, &mut r);
        }
        let mut worst = 0.0f64;
        let t = std::time::Instant::now();
        for _ in 0..120 {
            let t1 = std::time::Instant::now();
            s.render(&mut l, &mut r);
            worst = worst.max(t1.elapsed().as_secs_f64() * 1000.0);
        }
        std::println!("{name} 16음: 평균 {:.2} ms/프레임, 최악 {worst:.2} ms", t.elapsed().as_secs_f64() * 1000.0 / 120.0);
    });
}

/// 속도 재기 (`--ignored --nocapture`)
#[test]
#[ignore]
fn sc880_synth_speed() {
    speed(Variant::Sc880, "SC-880");
}

#[test]
#[ignore]
fn sk88pro_synth_speed() {
    speed(Variant::Sk88Pro, "SK-88Pro");
}

// ---- 전면창이 읽는 값 (GsSynth::panel · voices) ----

/// 변종마다: 글자 화면이 있는 제품만 `panel` 이 글자를 주고, 모두 `voices` 는 0 → 노트 → 0 으로 움직인다
fn panel_and_voices(v: Variant, has_text: bool) {
    use super::synth::Sc88ProSynth;
    use crate::gs::GsSynth;
    let Some((pro_rom, wave)) = load() else { return };
    let Some(rom) = variant_rom(v, &pro_rom) else { return };
    big(move || {
        let rom: &'static [u8] = std::vec::Vec::leak(rom);
        let wave: &'static [u8] = std::vec::Vec::leak(wave);
        let mut s = std::boxed::Box::new(Sc88ProSynth::new());
        assert!(s.start_variant(rom, wave, v));
        let (mut l, mut r) = ([0i32; 480], [0i32; 480]);
        for _ in 0..1000 {
            s.render(&mut l, &mut r);
        }
        let idle = s.voices().unwrap();
        for &x in &[0x90u8, 0x3c, 0x7f, 0x91, 0x40, 0x7f] {
            s.midi(x);
        }
        let mut text = None;
        let mut most = 0;
        for _ in 0..200 {
            s.render(&mut l, &mut r);
            most = most.max(s.voices().unwrap());
            if let Some((t, _)) = s.panel() {
                text = Some(t);
            }
        }
        std::println!("{v:?} 놀 때 {idle} 노트 중 최대 {most} 글자 {:?}", text.map(|t| std::string::String::from_utf8_lossy(&t).into_owned()));
        assert!(most > idle && most <= 64, "{idle} -> {most}");
        assert_eq!(text.is_some(), has_text);
        if let Some(t) = text {
            assert!(t.iter().all(|c| (0x20..0x7f).contains(c)));
            assert!(t.iter().any(u8::is_ascii_alphanumeric));
        }
    });
}

#[test]
fn pro_panel_and_voices() {
    panel_and_voices(Variant::Sc88Pro, true);
}

#[test]
fn sk88pro_panel_and_voices() {
    panel_and_voices(Variant::Sk88Pro, true);
}

#[test]
fn sc880_panel_and_voices() {
    panel_and_voices(Variant::Sc880, false);
}

/// 전면 단추가 펌웨어에 닿는다 (진짜 롬, 없으면 건너뜀): SC-88Pro 는 SC-55 계열 번호표(INSTRUMENT ▶ = 4), SK-88Pro 는 자기 번호표(INSTRUMENT ▶ = 16, PART ▶ = 8).
/// 전면창(`shell::midifront`)의 단추 표가 쓰는 번호와 같아야 한다.
#[test]
fn front_buttons_reach_the_lcd_on_pro_and_sk88pro() {
    let Some((pro_rom, wave)) = load() else { return };
    for (v, bit, want) in [(Variant::Sc88Pro, 4u8, "A01002"), (Variant::Sk88Pro, 16, "A01002"), (Variant::Sk88Pro, 8, "A02001")] {
        let Some(rom) = variant_rom(v, &pro_rom) else { continue };
        let wave = wave.clone();
        big(move || {
            let mut b = std::boxed::Box::new(Sc88Pro::new());
            assert!(b.setup_variant(&rom, wave.len(), v));
            let roms = WaveRoms::from_chunks(&wave, WAVE_WINDOW);
            let run = |b: &mut Sc88Pro, n: u32| (0..n).for_each(|_| {
                let _ = b.render_sample(&rom, &roms);
            });
            run(&mut b, 32_000 * 9);
            assert!(text(&b).starts_with("A01001"), "{v:?} 처음: {}", text(&b));
            b.set_buttons(1 << bit);
            run(&mut b, 32_000 / 3);
            b.set_buttons(0);
            run(&mut b, 32_000 / 3);
            assert!(text(&b).starts_with(want), "{v:?} 단추 {bit}: {}", text(&b));
        });
    }
}

/// 아래 줄 흔들단추·PREVIEW·MUTE·SC-88 MAP 이 펌웨어에 닿는다 (진짜 롬, 없으면 건너뜀, 2026-12-12 비트를 하나씩 눌러 찾은 번호):
/// SC-88Pro — EFX(24) 를 누르면 EFX 화면("Thru"), 그 화면에서 26·27 = EFX TYPE ◀▶ ("Stereo-EQ"); SELECT(25) 편집 화면에서 27 = 첫 값 +1;
/// PREVIEW(7) 은 견본 음; MUTE(5) 는 1 채널 음을 끔; SC-88 MAP(1) 은 이름 앞 `'`(SC-88 맵 음색). SK-88Pro — MUTE 5, SC-88 MAP 7, EFX 30.
#[test]
fn lower_row_preview_mute_and_eq_on_pro_and_sk88pro() {
    use super::pro::{pro_button as pb, sk_button as sk};
    let Some((pro_rom, wave)) = load() else { return };
    // (기종, 먼저 누를 단추, 다음 단추, 첫 줄이 이것으로 시작, 그 뒤 1 채널 음이 들리나)
    let cases: [(Variant, Option<u8>, u8, &str, bool); 8] = [
        (Variant::Sc88Pro, None, pb::EFX, "A0100 Thru", true),
        (Variant::Sc88Pro, Some(pb::EFX), pb::LOW2_R, "A0101 Stereo-EQ", true),
        (Variant::Sc88Pro, Some(pb::SELECT), pb::LOW2_R, "A01Vib.|+ 1", true),
        (Variant::Sc88Pro, None, pb::MUTE, "A01001 Piano 1", false),
        (Variant::Sc88Pro, None, pb::SC88_MAP, "A01001 'Piano 1", true),
        (Variant::Sk88Pro, None, sk::MUTE, "A01001 Piano 1", false),
        (Variant::Sk88Pro, None, sk::SC88_MAP, "A01001 'Piano 1", true),
        (Variant::Sk88Pro, None, sk::EFX, "A0100 Thru", true),
    ];
    let mut hs = std::vec::Vec::new();
    for (v, first, bit, want, sound) in cases {
        let Some(rom) = variant_rom(v, &pro_rom) else { continue };
        let wave = wave.clone();
        hs.push(std::thread::Builder::new().stack_size(64 << 20).spawn(move || {
            let mut b = std::boxed::Box::new(Sc88Pro::new());
            assert!(b.setup_variant(&rom, wave.len(), v));
            let roms = WaveRoms::from_chunks(&wave, WAVE_WINDOW);
            let run = |b: &mut Sc88Pro, n: u32| {
                let mut e = 0i64;
                for _ in 0..n {
                    let (l, r) = b.render_sample(&rom, &roms);
                    e = e.max(i64::from(l).abs()).max(i64::from(r).abs());
                }
                e
            };
            let tap = |b: &mut Sc88Pro, x: u8| {
                b.set_buttons(1 << x);
                let e = run(b, 32_000 / 3);
                b.set_buttons(0);
                e.max(run(b, 32_000 / 3))
            };
            run(&mut b, 32_000 * 9);
            if let Some(f) = first {
                tap(&mut b, f);
            }
            tap(&mut b, bit);
            assert!(text(&b).starts_with(want), "{v:?} {first:?} → {bit}: {}", text(&b));
            for x in [0x90, 60, 100] {
                b.midi_in(0, x);
            }
            let e = run(&mut b, 16_000);
            assert_eq!(e > 10_000, sound, "{v:?} {bit}: 1 채널 음 크기 {e}");
        }).unwrap());
    }
    for h in hs {
        h.join().unwrap();
    }
}

/// PREVIEW(7) 은 MIDI 없이도 견본 음을 낸다 (SC-88Pro 진짜 롬)
#[test]
fn preview_button_plays_a_sample_note() {
    let Some((rom, wave)) = load() else { return };
    big(move || {
        let mut b = std::boxed::Box::new(Sc88Pro::new());
        assert!(b.setup_variant(&rom, wave.len(), Variant::Sc88Pro));
        let roms = WaveRoms::from_chunks(&wave, WAVE_WINDOW);
        let run = |b: &mut Sc88Pro, n: u32| (0..n).fold(0i64, |e, _| {
            let (l, r) = b.render_sample(&rom, &roms);
            e.max(i64::from(l).abs()).max(i64::from(r).abs())
        });
        run(&mut b, 32_000 * 9);
        assert!(run(&mut b, 32_000 / 3) < 100, "조용함");
        b.set_buttons(1 << super::pro::pro_button::PREVIEW);
        assert!(run(&mut b, 32_000 / 3) > 10_000, "PREVIEW 를 누르면 소리");
        b.set_buttons(0);
    });
}

/// SC-880 실물 단추가 펌웨어에 닿는다 (진짜 롬, 없으면 건너뜀, 2026-12-12): 처음 화면에서 메뉴 단추·WRITE(0 번)·INFO 를 누르면 화면이 바뀐다.
/// 번호는 88emu `sc88pro.h` 표 (전면창 SC-880 칸들이 이 번호를 씀). ENTER·EXIT·커서·PART·DIAL PUSH 는 처음 화면에서 할 일이 없어 안 본다
#[test]
fn sc880_menu_buttons_reach_the_firmware() {
    use super::pro::sc880_button as k;
    let Some((pro_rom, wave)) = load() else { return };
    let Some(rom) = variant_rom(Variant::Sc880, &pro_rom) else { return };
    big(move || {
        let mut b = std::boxed::Box::new(Sc88Pro::new());
        assert!(b.setup_variant(&rom, wave.len(), Variant::Sc880));
        let roms = WaveRoms::from_chunks(&wave, WAVE_WINDOW);
        let run = |b: &mut Sc88Pro, n: u32| {
            for _ in 0..n {
                b.render_sample(&rom, &roms);
            }
        };
        let tap = |b: &mut Sc88Pro, x: u8| {
            b.set_buttons(1 << x);
            run(b, 32_000 / 8);
            b.set_buttons(0);
            run(b, 32_000 / 3);
        };
        run(&mut b, 32_000 * 9);
        for (n, x) in [("WRITE", k::WRITE), ("INFO", k::INFO), ("TONE", k::TONE), ("SYSTEM", k::SYSTEM), ("RHYTHM", k::RHYTHM), ("UTILITY", k::UTILITY), ("PERF", k::PERF), ("MFX", k::MFX), ("EDIT", k::EDIT)] {
            let before = lcd_art(&b);
            tap(&mut b, x);
            assert_ne!(lcd_art(&b), before, "SC-880 {n}({x}) 를 눌러도 화면 그대로");
            for _ in 0..3 {
                tap(&mut b, k::EXIT);
            }
        }
    });
}
