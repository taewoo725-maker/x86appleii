// made in Kim.T.W. 수정일 : 2026-12-10
//! LP 시험 — gearmulator `lp_test.cpp` 를 그대로 옮긴 것 (파형 롬은 시험용 가짜 값).

use super::*;

const FNV_BASIS: u64 = 1469598103934665603;
const FNV_PRIME: u64 = 1099511628211;

fn fnv(hash: &mut u64, v: u32) {
    *hash ^= v as u64;
    *hash = hash.wrapping_mul(FNV_PRIME);
}

fn curve_hash(f: impl Fn(u8) -> i32) -> u64 {
    let mut h = FNV_BASIS;
    for i in 0..256u32 {
        fnv(&mut h, f(i as u8) as u32);
    }
    h
}

fn interpolation_rom_hash() -> u64 {
    let mut h = FNV_BASIS;
    for tap in 0..3 {
        for phase in 0..128u32 {
            fnv(&mut h, Lp::interpolation_weight(tap, phase as u8) as u32);
        }
    }
    h
}

fn programmed_immediate_envelope(lp: &mut Lp, voice: u8) {
    lp.write(0x1f, voice);
    lp.write(0x03, 0x00);
    lp.write(0x02, 0x00);
    lp.write(0x07, 0x30);
    lp.write(0x06, 0x7f);
}

fn write_current_volume(lp: &mut Lp, voice: u8, volume: u32) {
    lp.write(0x1f, voice);
    lp.write(0x03, (volume >> 24) as u8);
    lp.write(0x02, (volume >> 16) as u8);
    lp.write(0x01, (volume >> 8) as u8);
    lp.write(0x00, volume as u8);
}

fn read_current_volume(lp: &mut Lp, voice: u8) -> u32 {
    let rom: [u8; 0] = [];
    lp.write(0x10, voice);
    let mut r = lp.read(2, &rom) as u32 | ((lp.read(3, &rom) as u32) << 8);
    lp.write(0x12, voice);
    r |= (lp.read(2, &rom) as u32) << 16;
    r |= ((lp.read(3, &rom) & 3) as u32) << 24;
    r
}

/// 보드가 하듯 한 목소리를 0번 목소리에 짜 넣는다 (루프 시험용)
fn setup_voice0(lp: &mut Lp, mode: u8, step_hi: u8, end_hi: u8, end_lo: u8) {
    lp.write(0x1f, 0);
    lp.write(0x03, mode);
    lp.write(0x02, 0x00);
    lp.write(0x05, step_hi);
    lp.write(0x04, 0x00);
    lp.write(0x0b, 0x00);
    lp.write(0x0a, 0x00);
    lp.write(0x09, 0x00);
    lp.write(0x08, 0x00);
    lp.write(0x0d, end_hi);
    lp.write(0x0c, end_lo);
    lp.write(0x0f, 0x00);
    lp.write(0x0e, 0x00);
}

#[test]
fn envelope_commits() {
    let rom = [0u8; 16];
    let mut lp = Lp::new();
    write_current_volume(&mut lp, 0, Lp::envelope_level(0x70) as u32);
    lp.write(0x07, 0x70);
    lp.write(0x06, 0x81);
    lp.write(0x11, 0x01);
    lp.render_sample(&rom);
    assert!(lp.interrupt_active() && lp.read(0, &rom) == 0, "initial zero-distance completion");

    // 낮은 바이트를 써야만 새 구간이 시작된다. 같은 낱말을 또 써도 다시 끝나야 한다.
    lp.write(0x07, 0x70);
    lp.render_sample(&rom);
    assert!(!lp.interrupt_active(), "high-byte staging must not rearm an envelope");
    lp.write(0x06, 0x81);
    lp.render_sample(&rom);
    assert!(lp.interrupt_active(), "identical low-byte commit must rearm an envelope");
    assert!(lp.read(0, &rom) == 0 && !lp.interrupt_active(), "repeated segment must complete exactly once");
    lp.write(0x07, 0x70);
    lp.write(0x06, 0x81);
    lp.render_sample(&rom);
    assert!(lp.interrupt_active() && lp.read(0, &rom) == 0, "identical full-word commit must rearm an envelope");

    lp.write(0x11, 0);
    lp.write(0x06, 0x81);
    lp.render_sample(&rom);
    assert!(!lp.interrupt_active(), "disabled voice must not complete a committed segment");

    // 속도 0 은 목표가 같아도 붙든다. 켜거나 다시 써도 끝남 신호가 없어야 한다.
    for target in [0x70u8, 0x80, 0x90] {
        lp.reset();
        let held = Lp::envelope_level(0x80) as u32;
        write_current_volume(&mut lp, 0, held);
        lp.write(0x07, target);
        lp.write(0x06, 0);
        lp.write(0x11, 0x01);
        for _ in 0..16 {
            lp.render_sample(&rom);
            assert!(read_current_volume(&mut lp, 0) == held, "zero rate must hold the current volume");
            assert!(!lp.interrupt_active() && lp.queued_interrupts() == 0, "zero rate must not generate a completion IRQ");
            lp.write(0x07, 0x80);
            lp.write(0x06, 0);
        }
    }

    // FF 는 끝남 신호 없이 바로 올린다 (되풀이해도 같다)
    for _ in 0..2 {
        lp.write(0x07, 0xf0);
        lp.write(0x06, 0xff);
        lp.render_sample(&rom);
        assert!(read_current_volume(&mut lp, 0) == Lp::envelope_level(0xf0) as u32, "repeated FF commit must load the target immediately");
        assert!(!lp.interrupt_active() && lp.queued_interrupts() == 0, "repeated FF commit must not generate a completion IRQ");
    }
}

#[test]
fn curves_and_interpolation_table() {
    assert_eq!(curve_hash(Lp::envelope_level), 0x6a7dd43deb9e4f83, "envelope level generator differs from the measured LP curve");
    assert_eq!(curve_hash(Lp::envelope_increment), 0xb79d957849071db3, "envelope rate generator differs from the measured LP curve");
    assert_eq!(interpolation_rom_hash(), 0xfcc667b31638dea0, "interpolation ROM differs from the decoded LP contents");
    assert_eq!(Lp::interpolation_weight(0, 10), 3535);
    assert_eq!(Lp::interpolation_weight(1, 65), 2071);
    assert_eq!(Lp::interpolation_weight(3, 0), 0);
}

#[test]
fn interrupt_queue_and_line() {
    let rom = [0u8; 16];
    let mut lp = Lp::new();
    assert!(!lp.irq_level());
    programmed_immediate_envelope(&mut lp, 0);
    programmed_immediate_envelope(&mut lp, 1);
    lp.write(0x11, 0x03);
    lp.render_sample(&rom);
    assert!(lp.interrupt_active(), "first completion must assert the interrupt");
    assert!(lp.irq_level());
    assert!(lp.take_irq_rearm());
    assert!(!lp.take_irq_rearm());
    assert_eq!(lp.queued_interrupts(), 1, "second simultaneous completion must be queued");
    assert_eq!(lp.read(0, &rom), 0, "first completed voice");
    assert!(lp.interrupt_active() && lp.irq_level(), "queued completion must keep the interrupt active");
    assert!(lp.take_irq_rearm(), "promoting a queued completion re-asserts the line (edge)");
    assert_eq!(lp.queued_interrupts(), 0, "reading must promote exactly one queued completion");
    assert_eq!(lp.read(0, &rom), 1, "second completed voice");
    assert!(!lp.interrupt_active() && !lp.irq_level(), "final read must clear the interrupt");
    assert_eq!(lp.queued_interrupts(), 0, "final read must leave no phantom voice-zero completion");

    // 방향은 현재값과 목표값이 정하고, 속도 바이트는 크기만 정한다.
    lp.reset();
    write_current_volume(&mut lp, 0, Lp::envelope_level(0x80) as u32);
    lp.write(0x07, 0x70);
    lp.write(0x06, 0x7f);
    lp.write(0x11, 0x01);
    lp.render_sample(&rom);
    assert_eq!(read_current_volume(&mut lp, 0), Lp::envelope_level(0x70) as u32, "envelope direction must follow a lower target");
    assert!(lp.interrupt_active(), "completed downward envelope must interrupt");
    assert_eq!(lp.read(0, &rom), 0);
    lp.write(0x07, 0x70);
    lp.write(0x06, 0x81);
    lp.render_sample(&rom);
    assert!(lp.interrupt_active(), "armed zero-distance envelope must interrupt");
    assert_eq!(lp.read(0, &rom), 0);

    // 속도 FF 는 어떤 목표든 바로 올리는 명령
    write_current_volume(&mut lp, 0, 0);
    lp.write(0x07, 0xf0);
    lp.write(0x06, 0xff);
    lp.render_sample(&rom);
    assert_eq!(read_current_volume(&mut lp, 0), Lp::envelope_level(0xf0) as u32, "FF/F0 immediate envelope preset");
    assert!(!lp.interrupt_active(), "immediate envelope must not interrupt");
}

#[test]
fn predictor_wraps_in_loops() {
    let mut rom = std::vec![0u8; 0x400000];
    let mut lp = Lp::new();
    for b in rom.iter_mut().take(5) {
        *b = 0x70; // 풀면 +1024
    }
    setup_voice0(&mut lp, 0x00, 0x40, 0x00, 0x01); // 한 샘플에 롬 한 바이트, 끝 바이트 4
    assert_eq!(lp.lp1_ram_a()[2], 0x4000, "LP-1 RAM A must hold the host step word");
    assert!(lp.lp1_ram_b()[2] == 0x0001 && lp.lp1_ram_b()[3] == 0, "LP-1 RAM B must hold the host end and loop words");
    lp.write(0x11, 0x01);
    lp.render_sample(&rom);
    assert_eq!(lp.voice_state(0).predictor, 1024);
    assert_eq!(lp.lp2_ram()[0], 0x0400);
    lp.render_sample(&rom);
    assert_eq!(lp.voice_state(0).predictor, -2048, "DPCM predictor must wrap at signed 12 bits");
    assert_eq!(lp.lp2_ram()[0], 0x0800);
    lp.render_sample(&rom);
    lp.render_sample(&rom);
    assert_eq!(lp.voice_state(0).predictor, 0, "short loop must use the same wrapping predictor");
    lp.render_sample(&rom);
    assert_eq!(lp.voice_state(0).predictor, 1024, "looping must not restore a synthetic predictor anchor");
    lp.render_sample(&rom);
    assert_eq!(lp.voice_state(0).predictor, -2048, "looping must continue through the same accumulator");

    // 루프 바이트는 처음 한 번만 쓰이고, 왕복은 loop+1 과 end 사이를 오간다.
    lp.reset();
    rom[0] = 5;
    rom[1] = 1;
    rom[2] = 2;
    rom[3] = 3;
    rom[4] = (-6i8) as u8;
    setup_voice0(&mut lp, 0x80, 0x40, 0x00, 0x01);
    lp.write(0x11, 0x01);
    let expected = [5, 6, 8, 11, 5, -1, 2, 4, 5, 6, 8, 11, 5, -1, 2, 4, 5];
    for e in expected {
        lp.render_sample(&rom);
        assert_eq!(lp.voice_state(0).predictor, e, "alternate-loop predictor must repeat without endpoint drift");
    }
    assert_eq!(lp.voice_state(0).address, 0x4000, "alternate-loop round trip must restore its address phase");

    // 긴 루프도 같은 누적 경로
    lp.reset();
    for b in rom.iter_mut().take(520) {
        *b = 0x70;
    }
    setup_voice0(&mut lp, 0x00, 0x40, 0x00, 129); // 끝 바이트 516
    lp.write(0x11, 0x01);
    for _ in 0..3 {
        lp.render_sample(&rom);
    }
    assert_eq!(lp.voice_state(0).predictor, -1024, "ordinary PCM uses the same signed 12-bit predictor");
    for _ in 3..517 {
        lp.render_sample(&rom);
    }
    assert_eq!(lp.voice_state(0).predictor, 1024, "ordinary PCM loop must continue through the signed 12-bit accumulator");
}

#[test]
fn program18_alternate_loop() {
    let mut rom = std::vec![0u8; 0x100000];
    let loop_address = 0x80000 + 0x16ef * 4;
    let wave = [0x33u8, 0x3a, 0x20, 0x24, 0xd8];
    rom[loop_address..loop_address + 5].copy_from_slice(&wave);
    let mut lp = Lp::new();
    let program = |lp: &mut Lp, voice: u8, step: u16| {
        lp.write(0x1f, voice);
        lp.write(0x01, 0x00);
        lp.write(0x00, 0x00);
        lp.write(0x03, 0x8a);
        lp.write(0x02, 0x00); // 모드 88, 볼륨 02000000
        lp.write(0x05, (step >> 8) as u8);
        lp.write(0x04, step as u8);
        lp.write(0x07, 0xf0);
        lp.write(0x06, 0x00);
        lp.write(0x09, 0x00);
        lp.write(0x08, 0x00);
        lp.write(0x0b, 0x16);
        lp.write(0x0a, 0xef);
        lp.write(0x0d, 0x16);
        lp.write(0x0c, 0xf0);
        lp.write(0x0f, 0x16);
        lp.write(0x0e, 0xef);
    };
    program(&mut lp, 0, 0x218d);
    program(&mut lp, 1, 0x216f);
    lp.write(0x11, 0x03);
    let mut hash = FNV_BASIS;
    let mut peaks = [0i32; 2];
    for _ in 0..8192 {
        let v = lp.render_sample(&rom);
        for voice in 0..2 {
            peaks[voice] = peaks[voice].max(v[voice].abs());
            fnv(&mut hash, v[voice] as u32);
        }
    }
    assert_eq!(lp.active_voice_count(), 2);
    assert!(peaks[0] == 70816 && peaks[1] == 70816, "peaks {:?}", peaks);
    assert_eq!(hash, 0x275905e29f6cc683, "program 18 unified-loop waveform changed");
    assert!(lp.voice_state(0).predictor == -1892 && lp.voice_state(1).predictor == 1732);
    assert!(lp.voice_state(0).address == 0x16efe000 && lp.voice_state(1).address == 0x16efa000);
}

#[test]
fn small_helpers() {
    // 롬 레지스터 읽기: 범위 밖은 0xff, 안은 (주소 >> 6) + 2 번째 바이트
    let mut rom = std::vec![0u8; 0x1000];
    rom[2] = 0x42;
    let mut lp = Lp::new();
    assert_eq!(lp.read(1, &rom), 0x42);
    assert_eq!(lp.read(1, &[]), 0xff);
    // 범위 밖 목소리
    assert!(!lp.voice_enabled(32));
    assert_eq!(lp.voice_state(32), VoiceState::default());
    // 꺼진 목소리는 0
    assert_eq!(lp.render_sample(&rom), [0; 32]);
    assert_eq!(Lp::VOICE_COUNT, 32);
}

#[test]
fn render_time_32_voices() {
    // 32 목소리를 다 켜고 걸리는 시간만 알려 준다 (통과 조건은 없음, --nocapture 로 본다)
    let mut rom = std::vec![0u8; 0x400000];
    for (i, b) in rom.iter_mut().enumerate().take(0x10000) {
        *b = (i.wrapping_mul(37) >> 2) as u8;
    }
    let mut lp = Lp::new();
    for v in 0..32u8 {
        lp.write(0x1f, v);
        lp.write(0x03, 0x00);
        lp.write(0x02, 0x10);
        lp.write(0x05, 0x20 + v);
        lp.write(0x04, 0x00);
        lp.write(0x0d, 0x00);
        lp.write(0x0c, 0x80);
        lp.write(0x07, 0xf0);
        lp.write(0x06, 0xff);
    }
    for g in [0x11, 0x13, 0x15, 0x17] {
        lp.write(g, 0xff);
    }
    assert_eq!(lp.active_voice_count(), 32);
    let n = 32000;
    let t = std::time::Instant::now();
    let mut acc = 0i64;
    for _ in 0..n {
        for s in lp.render_sample(&rom) {
            acc += s as i64;
        }
    }
    let el = t.elapsed();
    std::println!("render_sample x32 voices: {:?} per sample (acc {})", el / n, acc);
}
