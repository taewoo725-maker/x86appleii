// made in Kim.T.W. 수정일 : 2026-12-13
//! XP 시험. 원본 C++ 에는 XP 단위 시험이 없어서(보드 시험뿐), 원본 주석에 적힌 "실기(SC-88 XP)에서 잰 값"과
//! 손으로 계산한 값을 기준으로 삼았다.

use super::chip::{apply_tva, step_paired_voice_filter, step_tva_gain, step_voice_filter};
use super::common::*;
use super::dsp::{encode_bcd_packet, Dsp, MixerFrame, MixerSend, SerialBus, StepRequest};
use super::voice::{decode_voice_delta, interpolate_voice};
use super::{
    filter_config as fc, irq_reason as reason, wave_control as wc, PhysicalWaveRomWidth, Regs, SampleFormat, VoicePhase,
    VoiceState, WaveRoms, Xp,
};

fn new_xp() -> Box<Xp> {
    Box::new(Xp::new())
}

fn new_dsp() -> Box<Dsp> {
    Box::new(Dsp::new())
}

/// 넓은(32비트 쓰기) 레지스터에 두 낱말을 쓴다
fn write_wide(xp: &mut Xp, address: u16, value: u32) {
    xp.host_write(address, (value >> 16) as u16);
    xp.host_write(address + 2, value as u16);
}

fn run_program(dsp: &mut Dsp, slots: usize) {
    let request = StepRequest { execute_program: true, execution_slots: slots, ..StepRequest::new() };
    dsp.step(&request, None);
}

// ---------------------------------------------------------------------------------------------
// 표와 고정소수점 도우미
// ---------------------------------------------------------------------------------------------

#[test]
fn pitch_mantissa_table_matches_exp2() {
    for (i, &value) in PITCH_MANTISSA.iter().enumerate() {
        let exact = (0x4000 as f64 * (i as f64 / 256.0).exp2()).round() as u16;
        assert_eq!(value, exact, "index {i}");
    }
    assert_eq!(PITCH_MANTISSA[0], 0x4000);
    assert_eq!(PITCH_MANTISSA[1], 16428);
}

#[test]
fn interpolation_table_corners() {
    use super::interp::INTERPOLATION;
    assert_eq!(INTERPOLATION[0][0], 3385);
    assert_eq!(INTERPOLATION[0][127], 4095);
    assert_eq!(INTERPOLATION[1][0], 710);
    assert_eq!(INTERPOLATION[1][127], 3370);
    assert_eq!(INTERPOLATION[2][0], 0);
    assert_eq!(INTERPOLATION[2][127], 694);
    // 세 탭의 합은 ratio 0 에서 4095 쯤이다 (3385 + 710 + 0)
    assert_eq!(INTERPOLATION[0][0] + INTERPOLATION[1][0] + INTERPOLATION[2][0], 4095);
}

#[test]
fn decode_pitch_octaves() {
    assert_eq!(decode_pitch(0), 0);
    // 위 4비트(옥타브) = 15 이면 이동 0: (64 * 0x4000 / 4) >> 1 = 0x20000
    assert_eq!(decode_pitch(0x3c000), 0x20000);
    assert_eq!(decode_pitch(0x38000), 0x10000);
    assert_eq!(decode_pitch(0x34000), 0x8000);
    // 소수부 32: a = 131072, b = 131424, (a + b) / 2 = 131248, 옥타브 이동 1
    assert_eq!(decode_pitch(0x38020), 65624);
}

#[test]
fn decode_tvf_coefficient_matches_measured_values() {
    // xp_voice_common.h 주석: SC-88 XP 에서 잰 값
    assert_eq!(decode_tvf_coefficient(0x3ffff), 0xf_ffd2);
    assert_eq!(decode_tvf_coefficient(0x3fffe), 0xf_ffa6);
    assert_eq!(decode_tvf_coefficient(0x39b1a), 0x55d54);
    assert_eq!(decode_tvf_coefficient(0x39b1d), 0x55d82);
    assert_eq!(decode_tvf_coefficient(0), 0);
}

#[test]
fn address_phase_pack_roundtrip() {
    assert_eq!(pack_address_phase(0x2abcd), 0x2bcda);
    assert_eq!(unpack_address_phase(0x2bcda), 0x2abcd);
    for linear in [0u32, 1, 0x3fff, 0x4000, 0x3ffff, 0x12345] {
        assert_eq!(unpack_address_phase(pack_address_phase(linear)), linear);
    }
}

#[test]
fn sign_extend_and_helpers() {
    assert_eq!(sign_extend(0x3ffff, 18), -1);
    assert_eq!(sign_extend(0x20000, 18), -0x20000);
    assert_eq!(sign_extend(0x1ffff, 18), 0x1ffff);
    assert_eq!(saturate_signed24(0x900000), 0x7fffff);
    assert_eq!(saturate_signed24(-0x900000), -0x800000);
    assert_eq!(saturate_signed16(40000), 32767);
    assert_eq!(reverse_two_bits(1), 2);
    assert_eq!(reverse_two_bits(2), 1);
    assert_eq!(reverse_two_bits(3), 3);
    assert_eq!(ramp_divider_mask(0x0000), 0);
    assert_eq!(ramp_divider_mask(0x1000), 7);
    assert_eq!(ramp_divider_mask(0x2000), 31);
    assert_eq!(ramp_divider_mask(0x3000), 127);
    assert_eq!(ramp_service_count(0x2000, 0x40), 2);
}

#[test]
fn linear_ramp_step_and_walk() {
    // 현재 0, 목표 0x800, 비율 0x100: (0x800 >> 3) * 0x100 >> 10 = 64 → 걸음 = 64*2 + 1 = 129
    let step = calculate_linear_ramp_step(0, 0x800, 0x100);
    assert_eq!(step, 129);
    let mut cur = 0u32;
    // 올라가는 중, parity 0: (129 + 0) >> 1 = 64, parity 1: (129 + 1) >> 1 = 65
    step_linear_ramp(&mut cur, 0x800, step, 0);
    assert_eq!(cur, 64);
    step_linear_ramp(&mut cur, 0x800, step, 1);
    assert_eq!(cur, 64 + 65);
    // 목표를 넘으면 목표에 멈춘다
    let mut near = 0x7ff;
    step_linear_ramp(&mut near, 0x800, step, 0);
    assert_eq!(near, 0x800);
}

#[test]
fn log_ramp_step_values() {
    // 비율 0x400, 현재 0, 목표 0x800: step = ((0x800 >> 3) * 0x400) >> 10 = 256; 앞으로 가므로 보정 없음 (next >= target 아님? 256 < 2048 → 보정 parity)
    let mut cur = 0u32;
    step_log_ramp(&mut cur, 0x800, 0x400, 1, 0);
    assert_eq!(cur, 256);
    let mut cur = 0u32;
    step_log_ramp(&mut cur, 0x800, 0x400, 1, 1);
    assert_eq!(cur, 257);
    // 비율 0 이면 보정만큼씩 (parity)
    let mut cur = 5u32;
    step_log_ramp(&mut cur, 0x800, 0, 1, 1);
    assert_eq!(cur, 6);
    // TVF-Q (quantum 4): 짝수로 맞춘다
    let mut cur = 0u32;
    step_log_ramp(&mut cur, 0x800, 0x400, 4, 0);
    assert_eq!(cur & 1, 0);
    // 내려가는 쪽: 0x800 → 0, 음수로 안 간다
    let mut cur = 0x800u32;
    step_log_ramp(&mut cur, 0, 0xfff, 1, 0);
    assert!(cur < 0x800);
}

#[test]
fn combine_amp_modes() {
    let mut v = VoiceState::new();
    v.amp_current_1e00 = 0x3ffff;
    v.amp_mod_current_1d00 = 0x3ffff;
    // 곱셈 모드: ((0x7fff) * (0x3fff)) >> 8 = 0x1fff...; 맨 아래 비트 지움
    let product = ((0x3ffffu64 >> 3) * (0x3ffffu64 >> 4)) >> 8;
    assert_eq!(combine_amp(&v) as u64, (product & !1).min(0xffffe));
    // 더하기 모드 (amp mod 램프 비트 14): (a + b) << 2, 0xffffe 로 막음
    v.amp_mod_ramp_1900 = 0x04000;
    assert_eq!(combine_amp(&v), 0xffffe);
    v.amp_current_1e00 = 0x100;
    v.amp_mod_current_1d00 = 0x20;
    assert_eq!(combine_amp(&v), 0x120 << 2);
}

// ---------------------------------------------------------------------------------------------
// 목소리: 디코드, 보간, 필터, TVA
// ---------------------------------------------------------------------------------------------

#[test]
fn decode_delta_formats() {
    let mut v = VoiceState::new();
    // FCE-DPCM: 가수 부호 있는 8비트 x 2^지수
    v.format = SampleFormat::FceDpcm;
    assert_eq!(decode_voice_delta(&v, (2 << 8) | 0xff), -4);
    assert_eq!(decode_voice_delta(&v, (10 << 8) | 0x01), 1024);
    // 예약 지수 11 이상은 0
    assert_eq!(decode_voice_delta(&v, (11 << 8) | 0x7f), 0);
    // 지수 0 형식: 지수 니블을 무시
    v.format = SampleFormat::FceDpcmExponent0;
    assert_eq!(decode_voice_delta(&v, (7 << 8) | 0x05), 5);
    // LDPCM: 코드 0x10 → 16 << 6 = 1024, 코드 -16 → -1024, 코드 5 → 5 << 6
    v.format = SampleFormat::Ldpcm;
    assert_eq!(decode_voice_delta(&v, 0x10), 1024);
    assert_eq!(decode_voice_delta(&v, 0xf0), -1024);
    assert_eq!(decode_voice_delta(&v, 5), 320);
    // 0x7f: 크기 127, 이동 7, ((15 + 16) << 6) << 6 = 31 << 12
    assert_eq!(decode_voice_delta(&v, 0x7f), 31 << 12);
    // -128 (0x80) 은 크기 128, 이동 8: (0 + 16) << 7 << 6
    assert_eq!(decode_voice_delta(&v, 0x80), -(16 << 13));
}

#[test]
fn interpolate_exponent0_hand_computed() {
    let mut v = VoiceState::new();
    v.format = SampleFormat::FceDpcmExponent0;
    v.wave_circular_buffer_0800 = [64, 64, 0, 0, 0, 0, 0, 0];
    // 탭0: (3385*64*64 >> 8) = 54160, *4 >> 10 = 211. 탭1: (710*4096 >> 8) = 11360, *4 >> 10 = 44. 합 255.
    assert_eq!(interpolate_voice(&v, 0), 255 >> 3);
    // 이득 비트 (1000 의 비트 3,4) = 3 이면 이동 0
    v.playback_state_config_1000 = 3 << 3;
    assert_eq!(interpolate_voice(&v, 0), 255);
    // 이득 2 → 이동 1
    v.playback_state_config_1000 = 2 << 3;
    assert_eq!(interpolate_voice(&v, 0), 127);
}

#[test]
fn interpolate_fce_dpcm_uses_exponent() {
    let mut v = VoiceState::new();
    v.format = SampleFormat::FceDpcm;
    v.wave_circular_buffer_0800 = [(3 << 8) | 64, 0, 0, 0, 0, 0, 0, 0];
    // 탭0: 54160 * 4 >> (10 - 3) = 1692 → >> 3 = 211
    assert_eq!(interpolate_voice(&v, 0), 211);
    // 지수 11 은 탭을 뺀다
    v.wave_circular_buffer_0800[0] = (11 << 8) | 64;
    assert_eq!(interpolate_voice(&v, 0), 0);
    // 누산 18비트 -1 → 확장 x4 = -4, 산술 밀기로 -1
    v.dpcm_accumulator_0c00 = 0x3ffff;
    assert_eq!(interpolate_voice(&v, 0), -1);
}

#[test]
fn interpolate_ldpcm_hand_computed() {
    let mut v = VoiceState::new();
    v.format = SampleFormat::Ldpcm;
    v.wave_circular_buffer_0800[0] = 0x10; // 변화량 1024
    // 탭0: (3385 * 1024 >> 8) = 13540, *4 >> 4 = 3385. >> 3 = 423
    assert_eq!(interpolate_voice(&v, 0), 423);
    // 위상 0x4000 이면 소비자 1 번 칸부터 읽는다 (0 번은 읽지 않음)
    assert_eq!(interpolate_voice(&v, 0x4000), 0);
    // 소수부 위상: ratio = (phase & 0x3fff) >> 7
    let with_ratio = interpolate_voice(&v, 0x80 * 5);
    let c = super::interp::INTERPOLATION[0][5] as i64;
    let expect = ((((c * 1024) >> 8) * 4) >> 4) >> 3;
    assert_eq!(with_ratio as i64, expect);
}

#[test]
fn voice_filter_zero_coefficients_hand_computed() {
    let mut v = VoiceState::new();
    v.filter_lp_2900 = 0x100;
    // 계수 0: lp 는 그대로, 하이패스 = 입력 - lp
    assert_eq!(step_voice_filter(&mut v, 0x1000, 0), 0x100);
    assert_eq!(step_voice_filter(&mut v, 0x1000, 1), 0);
    assert_eq!(step_voice_filter(&mut v, 0x1000, 2), 0xf00);
    assert_eq!(step_voice_filter(&mut v, 0x1000, 3), 0xe00);
}

#[test]
fn voice_filter_unit_frequency_integrates() {
    let mut v = VoiceState::new();
    v.tvf_f_coefficient_2200 = 0x80000; // Q19 의 1.0
    // 첫 걸음: lp = 0 + bp(0)*1 = 0, hp = 입력, bp = 0 + hp * 1
    let out = step_voice_filter(&mut v, 1000, 1);
    assert_eq!(out, 1000);
    assert_eq!(v.filter_bp_2800, 1000);
    assert_eq!(v.filter_lp_2900, 0);
    // 다음 걸음: lp = 0 + 1000, 하이패스 = 입력 - lp = -1000 + 입력(0) → bp = 1000 + (-1000)
    let out = step_voice_filter(&mut v, 0, 0);
    assert_eq!(out, 1000);
    assert_eq!(v.filter_lp_2900, 1000);
    assert_eq!(v.filter_bp_2800, 0);
}

#[test]
fn filter_multiplier_truncates_toward_zero_and_ignores_low_bits() {
    let mut v = VoiceState::new();
    // bp = -1 (24비트), 계수 0x80000 → -1 * 0x80000 / 2^19 = -1 (0 쪽으로 버리면 -1)
    v.filter_bp_2800 = 0xffffff;
    v.tvf_f_coefficient_2200 = 0x80000;
    step_voice_filter(&mut v, 0, 0);
    assert_eq!(sign_extend(v.filter_lp_2900, 24), -1);
    // 계수의 아래 4비트는 곱에 닿지 않는다: 0x8000f 와 0x80000 이 같은 결과
    let mut a = VoiceState::new();
    let mut b = VoiceState::new();
    a.filter_bp_2800 = 0x1234;
    b.filter_bp_2800 = 0x1234;
    a.tvf_f_coefficient_2200 = 0x80000;
    b.tvf_f_coefficient_2200 = 0x8000f;
    step_voice_filter(&mut a, 77, 0);
    step_voice_filter(&mut b, 77, 0);
    assert_eq!(a.filter_lp_2900, b.filter_lp_2900);
    assert_eq!(a.filter_bp_2800, b.filter_bp_2800);
    // 음수 곱에서 0 쪽 버림: -3 * 0x40000 / 2^19 = -1.5 → -1 (산술 밀기면 -2)
    let mut c = VoiceState::new();
    c.filter_bp_2800 = (-3i32 as u32) & 0xffffff;
    c.tvf_f_coefficient_2200 = 0x40000;
    step_voice_filter(&mut c, 0, 0);
    assert_eq!(sign_extend(c.filter_lp_2900, 24), -1);
}

#[test]
fn tva_gain_converges_to_measured_resting_points() {
    // step_tva_gain 주석: 0 → 1933 은 192F 에서, 다시 0 으로 가면 3 에서 쉰다.
    let mut v = VoiceState::new();
    v.combined_amp_2300 = 0x1933 << 4;
    for _ in 0..200 {
        step_tva_gain(&mut v);
    }
    assert_eq!(v.tva_gain_2700, 0x192f);
    v.combined_amp_2300 = 0;
    for _ in 0..200 {
        step_tva_gain(&mut v);
    }
    assert_eq!(v.tva_gain_2700, 3);
    // 첫 걸음: (0x1933 - 0) * 2 + 7 >> 4
    let mut w = VoiceState::new();
    w.combined_amp_2300 = 0x1933 << 4;
    step_tva_gain(&mut w);
    assert_eq!(w.tva_gain_2700, ((0x1933 * 2 + 7) >> 4) as u16);
}

#[test]
fn apply_tva_is_q19_gain() {
    let mut v = VoiceState::new();
    v.tva_gain_2700 = 0x8000; // << 4 = 0x80000 = 1.0
    assert_eq!(apply_tva(&v, 1000), 1000);
    assert_eq!(apply_tva(&v, -1000), -1000);
    v.tva_gain_2700 = 0x4000;
    assert_eq!(apply_tva(&v, 1001), 500); // 0 쪽으로 버림
    assert_eq!(apply_tva(&v, -1001), -500);
}

#[test]
fn paired_filter_structure_two_and_five() {
    let mut owner = VoiceState::new();
    let mut partner = VoiceState::new();
    owner.tva_gain_2700 = 0x8000;
    partner.tva_gain_2700 = 0x8000;
    // 구조 2 (필드 1), 두 필터 모두 하이패스(모드 2), 계수 0 → 입력 그대로 지난다
    owner.filter_config_2000 = fc::PAIR_ROLE | (1 << 12) | (2 << 10) | (2 << 8);
    step_paired_voice_filter(&mut owner, &mut partner, 1000, 24);
    assert_eq!(owner.filter_output_2a00, 1024);
    assert_eq!(partner.filter_output_2a00, 0);
    // 구조 5 (필드 4): 링 변조 = 1000 * 16384 / 32768 = 500
    let mut owner = VoiceState::new();
    let mut partner = VoiceState::new();
    owner.tva_gain_2700 = 0x8000;
    partner.tva_gain_2700 = 0x8000;
    owner.filter_config_2000 = fc::PAIR_ROLE | (4 << 12) | (2 << 10) | (2 << 8);
    step_paired_voice_filter(&mut owner, &mut partner, 1000, 16384);
    assert_eq!(owner.filter_output_2a00, 500);
}

// ---------------------------------------------------------------------------------------------
// 램프·사건
// ---------------------------------------------------------------------------------------------

#[test]
fn amp_trunk_entry_matches_measured_destinations() {
    // 줄기 진입: 현재의 절반에서 비트 1·2 를 지운다 — 실기값 5 쌍
    for (current, dest) in [(0x1fe72u32, 0xff39u32), (0x1fcee, 0xfe75), (0x1fb6f, 0xfdb5), (0x1f9f6, 0xfcf9), (0x1f599, 0xfacd)] {
        let mut regs = Regs::new();
        let mut v = VoiceState::new();
        v.playback_state_config_1000 = 0x30001; // 홀수 카운터 = 앰프 칸
        v.amp_current_1e00 = current;
        v.amp_ramp_1a00 = 0x0c000; // 곡선 3 (줄기)
        v.amp_curve2_entry_pending = true;
        v.amp_step_2600 = 0x123;
        regs.step_voice_ramps(0, &mut v);
        assert_eq!(v.amp_destination_1500, dest, "current {current:x}");
        assert!(!v.amp_curve2_entry_pending);
        assert_eq!(v.amp_step_2600, 0); // 분주 0 이라 매 칸이 서비스, 잡히지 않음
    }
}

#[test]
fn pitch_terminal_event_raises_interrupt() {
    let mut regs = Regs::new();
    regs.irq_config_mask = 1 << reason::PITCH_TERMINAL;
    let mut v = VoiceState::new();
    v.playback_state_config_1000 = 0x30006; // 카운터 6 = 음높이
    v.pitch_current_1b00 = 0x1000;
    v.pitch_destination_1200 = 0x1000;
    v.pitch_ramp_1700 = RAMP_EVENT_ARM;
    regs.step_voice_ramps(7, &mut v);
    assert!(regs.interrupt);
    assert_eq!(regs.irq_status, 0x0702);
    assert_ne!(v.pitch_ramp_1700 & RAMP_HOLD, 0);
    // 같은 램프는 잡혀서 더 알리지 않는다
    regs.interrupt = false;
    regs.irq_event_accepted_this_step = false;
    regs.step_voice_ramps(7, &mut v);
    assert!(!regs.interrupt);
}

#[test]
fn second_voice_event_is_blocked_while_line_is_up() {
    let mut regs = Regs::new();
    regs.irq_config_mask = 1 << reason::PITCH_TERMINAL;
    let mut a = VoiceState::new();
    let mut b = VoiceState::new();
    for v in [&mut a, &mut b] {
        v.playback_state_config_1000 = 0x30006;
        v.pitch_current_1b00 = 0x1000;
        v.pitch_destination_1200 = 0x1000;
        v.pitch_ramp_1700 = RAMP_EVENT_ARM;
    }
    regs.step_voice_ramps(1, &mut a);
    regs.step_voice_ramps(2, &mut b);
    assert_eq!(regs.irq_status, 0x0102);
    assert!(regs.irq_blocked_event);
    assert_eq!(b.pitch_ramp_1700 & RAMP_HOLD, 0); // 막힌 쪽은 잡히지 않고 다시 시도한다
}

#[test]
fn masked_ramp_event_does_nothing() {
    let mut regs = Regs::new();
    let mut v = VoiceState::new();
    v.playback_state_config_1000 = 0x30006;
    v.pitch_ramp_1700 = RAMP_EVENT_ARM;
    regs.step_voice_ramps(0, &mut v);
    assert!(!regs.interrupt);
    assert_eq!(v.pitch_ramp_1700 & RAMP_HOLD, 0);
}

#[test]
fn linear_ramp_acknowledges_and_steps() {
    // 선형(곡선 1) 음높이 램프: 첫 서비스는 목적지 확인과 걸음 잡기만 한다.
    let mut regs = Regs::new();
    let mut v = VoiceState::new();
    v.playback_state_config_1000 = 0x30006;
    v.pitch_current_1b00 = 0x1000;
    v.pitch_destination_1200 = 0x2000; // 확인 비트 0 = 대기
    v.pitch_ramp_1700 = 0x04100; // 곡선 1, 비율 0x100
    regs.step_voice_ramps(0, &mut v);
    assert_eq!(v.pitch_destination_1200, 0x2001);
    assert_eq!(v.pitch_step_2400, calculate_linear_ramp_step(0x1000, 0x2000, 0x04100));
    assert_eq!(v.pitch_current_1b00, 0x1000);
    // 다음 서비스는 한 걸음 나아간다 (표본 시계 0: 분주 0, parity = ((0 >> 3) ^ 1) & 1 = 1)
    regs.step_voice_ramps(0, &mut v);
    assert!(v.pitch_current_1b00 > 0x1000);
    assert_eq!(v.pitch_increment_0d00, decode_pitch(0x1000));
}

#[test]
fn loop_marker_event_two_stages() {
    let mut regs = Regs::new();
    regs.irq_config_mask = 1 << reason::PLAYBACK_MARKER;
    let mut v = VoiceState::new();
    v.wave_control_0000 = wc::IRQ_ENABLE;
    v.sample_loop_0200 = 8;
    v.sample_end_0300 = 0xf;
    v.sample_current_0100 = 0xf;
    // 이 호출들은 (끝 칸 → 루프 점으로 뜀)
    assert!(regs.advance_voice_address(3, &mut v));
    assert!(regs.interrupt);
    assert_eq!(regs.irq_status, 0x0305);
    assert_eq!(v.wave_control_0000 & wc::LOOP_STATUS, wc::LOOP_MARKER_FIRST_STAGE);
    assert_eq!(v.sample_current_0100, 8);
    // 같은 목소리의 연속 표지는 그 사건에 합쳐지며 두 번째 단계가 선다 (사건을 막음)
    v.sample_current_0100 = 0xf;
    assert!(regs.advance_voice_address(3, &mut v));
    assert_ne!(v.wave_control_0000 & wc::LOOP_EVENT_INHIBIT, 0);
    // 막힌 뒤에는 표지가 더 서지 않는다
    regs.interrupt = false;
    regs.irq_event_accepted_this_step = false;
    v.sample_current_0100 = 0xf;
    regs.advance_voice_address(3, &mut v);
    assert!(!regs.interrupt);
}

#[test]
fn alternate_loop_bounces_direction() {
    let mut regs = Regs::new();
    let mut v = VoiceState::new();
    v.wave_control_0000 = wc::ALTERNATE_LOOP;
    v.sample_loop_0200 = 4;
    v.sample_end_0300 = 8;
    v.sample_current_0100 = 8;
    // 끝에서 방향만 뒤집고 주소는 그대로
    assert!(!regs.advance_voice_address(0, &mut v));
    assert_ne!(v.wave_control_0000 & wc::DIRECTION_STATE, 0);
    assert_eq!(v.sample_current_0100, 8);
    // 이제 내려간다
    regs.advance_voice_address(0, &mut v);
    assert_eq!(v.sample_current_0100, 7);
    for _ in 0..3 {
        regs.advance_voice_address(0, &mut v);
    }
    assert_eq!(v.sample_current_0100, 4);
    // 루프 점에서 다시 뒤집힌다
    regs.advance_voice_address(0, &mut v);
    assert_eq!(v.wave_control_0000 & wc::DIRECTION_STATE, 0);
    regs.advance_voice_address(0, &mut v);
    assert_eq!(v.sample_current_0100, 5);
}

#[test]
fn forward_advance_wraps_to_loop_and_one_shot_parks() {
    let mut regs = Regs::new();
    let mut v = VoiceState::new();
    v.sample_loop_0200 = 8;
    v.sample_end_0300 = 0xf;
    v.sample_current_0100 = 3;
    assert!(!regs.advance_voice_address(0, &mut v));
    assert_eq!(v.sample_current_0100, 4);
    v.sample_current_0100 = 0xf;
    assert!(regs.advance_voice_address(0, &mut v));
    assert_eq!(v.sample_current_0100, 8);
    // 루프 == 끝: 끝에 선다
    v.sample_loop_0200 = 0xf;
    v.sample_current_0100 = 0xf;
    assert!(!regs.advance_voice_address(0, &mut v));
    assert_eq!(v.sample_current_0100, 0xf);
}

#[test]
fn mute_request_event_sets_status() {
    let mut regs = Regs::new();
    let mut v = VoiceState::new();
    v.wave_control_0000 = wc::MUTE_REQUEST;
    // 가려져 있으면 상태가 서지 않는다
    regs.raise_voice_mute_event(4, &mut v);
    assert_eq!(v.wave_control_0000 & wc::MUTE_STATUS, 0);
    regs.irq_config_mask = 1 << reason::MUTE_TRANSITION;
    regs.raise_voice_mute_event(4, &mut v);
    assert_ne!(v.wave_control_0000 & wc::MUTE_STATUS, 0);
    assert_eq!(regs.irq_status, 0x0408);
    assert!(regs.interrupt);
}

// ---------------------------------------------------------------------------------------------
// 목소리 걸음 (롬 읽기 포함)
// ---------------------------------------------------------------------------------------------

/// 코드 0x10(LDPCM 변화량 1024) 만 가득한 롬 2 MiB
fn ldpcm_rom() -> Vec<u8> {
    vec![0x10u8; 0x20_0000]
}

fn running_voice() -> VoiceState {
    let mut v = VoiceState::new();
    v.format = SampleFormat::Ldpcm;
    v.phase = VoicePhase::Running;
    v.wave_circular_buffer_0800 = [0x10; 8];
    v.pitch_increment_0d00 = 0x10000; // 한 표본에 한 칸
    v.playback_state_config_1000 = 0x30000;
    v.wave_control_0000 = wc::LDPCM_FORMAT;
    v.sample_current_0100 = 8;
    v.sample_loop_0200 = 0x10;
    v.sample_end_0300 = 0xfff;
    v.wave_fetch_state_0400 = 8 << 16;
    v
}

#[test]
fn running_voice_two_steps_hand_computed() {
    let rom = ldpcm_rom();
    let roms = WaveRoms::from_chunks(&rom, 0x20_0000);
    let mut regs = Regs::new();
    regs.wave_rom_config[0] = 1; // 16비트 버스
    regs.rom_cfg[0].wide = true;
    let mut v = running_voice();

    // 첫 걸음: 탭 셋 = 변화량 1024 x (3385 + 710 + 0) 계수. 3385 + 710 = 4095 → >> 3 = 511
    let r = regs.step_voice_source(0, &mut v, &roms);
    assert!(r.filter_due);
    assert_eq!(r.sample, 511);
    assert_eq!(v.address_fraction_0e00, 1); // 위상 0x4000 → 쪼개 담으면 1
    assert_eq!(v.dpcm_accumulator_0c00, 1024);
    assert_eq!(v.playback_state_config_1000, 0x30001);
    // 소비자보다 포인터가 일곱 칸 앞서 있으므로(>6) 보충하지 않는다
    assert_eq!(v.wave_fetch_state_0400 >> 16, 8);
    assert_eq!(v.sample_current_0100, 8);

    // 둘째 걸음: 누산 1024 x 4 + 4095 = 8191 → >> 3 = 1023, 그다음 보충 한 번 (낱말 두 칸)
    regs.sample_clock = 1;
    let r = regs.step_voice_source(0, &mut v, &roms);
    assert_eq!(r.sample, 1023);
    assert_eq!(v.dpcm_accumulator_0c00, 2048);
    assert_eq!(v.address_fraction_0e00, 2);
    assert_eq!(v.sample_current_0100, 10);
    assert_eq!(v.wave_fetch_state_0400 >> 16, 10);
}

#[test]
fn preload_fills_eight_cells_on_a_16bit_bus() {
    let rom = ldpcm_rom();
    let roms = WaveRoms::from_chunks(&rom, 0x20_0000);
    let mut regs = Regs::new();
    regs.wave_rom_config[0] = 1;
    regs.rom_cfg[0].wide = true;
    let mut v = VoiceState::new();
    v.reset_released = true;
    v.phase = VoicePhase::Preload;
    v.wave_control_0000 = wc::LDPCM_FORMAT;
    v.sample_loop_0200 = 0x10;
    v.sample_end_0300 = 0xfff;
    let r = regs.step_voice_source(0, &mut v, &roms);
    assert!(!r.filter_due);
    assert_eq!(v.phase, VoicePhase::Initialize);
    assert_eq!(v.format, SampleFormat::Ldpcm);
    assert_eq!(v.wave_fetch_state_0400 >> 16, 8);
    assert_eq!(v.sample_current_0100, 8);
    assert_eq!(v.wave_circular_buffer_0800, [0x10; 8]);
    assert_ne!(v.wave_control_0000 & wc::FCE_DPCM_EXPONENT0_OR_PRODUCER_LIVE, 0);
    // 그다음 두 걸음으로 running
    regs.step_voice_source(0, &mut v, &roms);
    assert_eq!(v.phase, VoicePhase::Starting);
    assert_eq!(v.playback_state_config_1000, 0x10000);
    regs.step_voice_source(0, &mut v, &roms);
    assert_eq!(v.phase, VoicePhase::Running);
    assert_eq!(v.playback_state_config_1000, 0x30000);
}

#[test]
fn preload_on_8bit_bus_fills_seven_cells_and_halt_skips_it() {
    let rom = ldpcm_rom();
    let roms = WaveRoms::from_chunks(&rom, 0x20_0000);
    let mut regs = Regs::new();
    let mut v = VoiceState::new();
    v.phase = VoicePhase::Preload;
    v.wave_control_0000 = wc::LDPCM_FORMAT;
    v.sample_loop_0200 = 0x10;
    v.sample_end_0300 = 0xfff;
    regs.step_voice_source(0, &mut v, &roms);
    assert_eq!(v.wave_fetch_state_0400 >> 16, 7);
    assert_eq!(v.sample_current_0100, 7);
    // 파형 엔진 정지로 시작하면 미리 채우지 않는다
    let mut h = VoiceState::new();
    h.phase = VoicePhase::Preload;
    h.wave_control_0000 = wc::LDPCM_FORMAT | wc::WAVE_ENGINE_HALT;
    regs.step_voice_source(0, &mut h, &roms);
    assert_eq!(h.phase, VoicePhase::Initialize);
    assert_eq!(h.wave_fetch_state_0400, 0);
    assert_eq!(h.sample_current_0100, 0);
}

#[test]
fn preload_blocked_by_consumer_position() {
    let rom = ldpcm_rom();
    let roms = WaveRoms::from_chunks(&rom, 0x20_0000);
    let mut regs = Regs::new();
    regs.wave_rom_config[0] = 1;
    regs.rom_cfg[0].wide = true;
    let mut v = VoiceState::new();
    v.phase = VoicePhase::Preload;
    v.wave_control_0000 = wc::LDPCM_FORMAT;
    v.address_fraction_0e00 = 3; // 소비자 위치 1~9 는 생산자 자리가 없다
    regs.step_voice_source(0, &mut v, &roms);
    assert_eq!(v.wave_control_0000 & wc::PRODUCER_BLOCKED, wc::PRODUCER_BLOCKED);
    assert_eq!(v.wave_fetch_state_0400, 0);
    // 위치 0xa 는 낱말 하나(두 칸)만
    let mut w = VoiceState::new();
    w.phase = VoicePhase::Preload;
    w.wave_control_0000 = wc::LDPCM_FORMAT;
    w.sample_loop_0200 = 0x10;
    w.sample_end_0300 = 0xfff;
    w.address_fraction_0e00 = 0xa;
    regs.step_voice_source(0, &mut w, &roms);
    assert_eq!(w.wave_fetch_state_0400 >> 16, 2);
}

#[test]
fn rom_byte_read_respects_bank_chip_select_and_bounds() {
    let mut rom = vec![0u8; 0x40_0000];
    rom[0x10_0123] = 0xab; // 뱅크 1
    rom[0x123] = 0xcd;
    let roms = WaveRoms::from_chunks(&rom, 0x20_0000);
    let mut regs = Regs::new();
    regs.rom_cfg[0].wide = true;
    regs.wave_rom_config[0] = 1;
    let mut v = VoiceState::new();
    v.wave_control_0000 = 0; // cs 0, 뱅크 0
    assert_eq!(regs.read_voice_wave_byte(&v, 0x123, &roms), 0xcd);
    v.wave_control_0000 = 1; // 뱅크 1 = + 0x100000
    assert_eq!(regs.read_voice_wave_byte(&v, 0x123, &roms), 0xab);
    // 칩 선택 1 은 두 번째 2 MiB 조각, 거기 뱅크 0
    rom[0x20_0005] = 0x77;
    let roms = WaveRoms::from_chunks(&rom, 0x20_0000);
    v.wave_control_0000 = 1 << 4;
    assert_eq!(regs.read_voice_wave_byte(&v, 5, &roms), 0x77);
    // 안 꽂힌 칩 선택선은 0
    v.wave_control_0000 = 5 << 4;
    assert_eq!(regs.read_voice_wave_byte(&v, 5, &roms), 0);
    // 뱅크 밀기 (SC-8850): 뱅크 2 >> 1 = 1
    regs.rom_cfg[0].voice_bank_shift = 1;
    v.wave_control_0000 = 2;
    assert_eq!(regs.read_voice_wave_byte(&v, 0x123, &roms), 0xab);
    // 8비트 목소리가 16비트 롬을 읽으면 주소 아래 비트를 지운다
    regs.wave_rom_config[0] = 0;
    regs.rom_cfg[0].voice_bank_shift = 0;
    rom[0x124] = 0x55;
    let roms = WaveRoms::from_chunks(&rom, 0x20_0000);
    v.wave_control_0000 = 0;
    assert_eq!(regs.read_voice_wave_byte(&v, 0x125, &roms), 0x55);
}

#[test]
fn wave_roms_from_chunks_splits_and_trims() {
    let rom = [1u8, 2, 3, 4, 5];
    let roms = WaveRoms::from_chunks(&rom, 2);
    assert_eq!(roms.cs[0], &[1, 2]);
    assert_eq!(roms.cs[1], &[3, 4]);
    assert_eq!(roms.cs[2], &[5]);
    assert!(roms.cs[3].is_empty());
    assert!(WaveRoms::EMPTY.cs[0].is_empty());
}

// ---------------------------------------------------------------------------------------------
// 믹서
// ---------------------------------------------------------------------------------------------

#[test]
fn prepare_mixer_computes_sends() {
    let mut xp = new_xp();
    xp.voices[0].filter_output_2a00 = 0x10_0000;
    xp.voices[0].mixer_3a00 = [(64 << 6) | 3, 5, (512 << 6) | 7, (1 << 6) | 7];
    xp.prepare_mixer(1);
    let f = xp.frame[0];
    assert_eq!(f[0], MixerSend { destination: 3, contribution: 0x10_0000 * 64 / 512 });
    assert_eq!(f[1], MixerSend { destination: 5, contribution: 0 });
    // C 와 D 가 같은 칸이면 C 는 더하는 것이 없다
    assert_eq!(f[2], MixerSend { destination: 7, contribution: 0 });
    assert_eq!(f[3], MixerSend { destination: 7, contribution: 0x10_0000 / 512 });
}

#[test]
fn prepare_mixer_truncates_toward_zero_and_silent_voice_claims_slots() {
    let mut xp = new_xp();
    xp.voices[0].filter_output_2a00 = 0xffffff; // -1
    xp.voices[0].mixer_3a00 = [(1 << 6) | 9, 0, 0, 0];
    xp.voices[1].filter_output_2a00 = 0xf0_0000; // -1048576
    xp.voices[1].mixer_3a00 = [(64 << 6) | 2, 0, 0, 0];
    xp.voices[2].mixer_3a00 = [(99 << 6) | 11, 0, 0, 0]; // 조용한 목소리
    xp.prepare_mixer(3);
    assert_eq!(xp.frame[0][0], MixerSend { destination: 9, contribution: 0 }); // -1/512 → 0 (밀기면 -1)
    assert_eq!(xp.frame[1][0], MixerSend { destination: 2, contribution: -131072 });
    assert_eq!(xp.frame[2][0], MixerSend { destination: 11, contribution: 0 });
}

// ---------------------------------------------------------------------------------------------
// DSP 프로그램
// ---------------------------------------------------------------------------------------------

#[test]
fn dsp_immediate_ops_and_frame_bookkeeping() {
    let mut d = new_dsp();
    d.write_pram(0, 0x0f); // 함수 15 모드 0: acc + 즉값
    d.write_cram(0, 5);
    d.write_pram(1, 0x3f); // 함수 15 모드 3: -acc + 즉값
    d.write_cram(1, 2);
    run_program(&mut d, 2);
    assert_eq!(d.state.r.accumulator, -3);
    assert_eq!(d.eram_pos(), 0xffff);
    assert!(d.iram_sel_phase());
    // 한 프레임 더: 프로그램을 안 돌리면 ERAM 위치는 그대로, IRAM 쪽만 뒤집힌다
    d.step(&StepRequest { execution_slots: 4, ..StepRequest::new() }, None);
    assert_eq!(d.eram_pos(), 0xffff);
    assert!(!d.iram_sel_phase());
}

#[test]
fn dsp_logic_min_max_and_negate() {
    let mut d = new_dsp();
    let prog: [(u32, u16); 8] = [
        (0x0f, 0xff),   // acc = 0xff
        (0x1d, 0x0f),   // 함수 13 모드 1 (AND) 0x0f → 0x0f
        (0x3d, 0xff),   // 모드 3 (XOR) 0xff → 0xf0
        (0x2d, 0x100),  // 모드 2 (OR) 0x100 → 0x1f0
        (0x0e, 0x10),   // 함수 14 모드 0: min(acc, 0x10) → 0x10
        (0x1e, 0x20),   // 모드 1: max → 0x20
        (0x06, 0),      // 부호 뒤집기 → -0x20
        (0x0f, 0x8001), // 비트 15: 즉값 = 1 << 13 → -0x20 + 0x2000
    ];
    for (i, (word, cram)) in prog.iter().enumerate() {
        d.write_pram(i, *word);
        d.write_cram(i, *cram);
    }
    run_program(&mut d, 4);
    assert_eq!(d.state.r.accumulator, 0x1f0);
    let mut d2 = new_dsp();
    for (i, (word, cram)) in prog.iter().enumerate() {
        d2.write_pram(i, *word);
        d2.write_cram(i, *cram);
    }
    run_program(&mut d2, 5);
    assert_eq!(d2.state.r.accumulator, 0x10);
    let mut d3 = new_dsp();
    for (i, (word, cram)) in prog.iter().enumerate() {
        d3.write_pram(i, *word);
        d3.write_cram(i, *cram);
    }
    run_program(&mut d3, 8);
    assert_eq!(d3.state.r.accumulator, -0x20 + 0x2000);
}

#[test]
fn dsp_accumulator_wraps_at_29_bits_and_negative_immediate() {
    let mut d = new_dsp();
    d.write_pram(0, 0x0f);
    d.write_cram(0, 0x7fff); // 15비트 부호 확장 → -1
    run_program(&mut d, 1);
    assert_eq!(d.state.r.accumulator, -1);
    // 큰 즉값 0x7fff << 13 을 반복해 더하면 29비트에서 돌아 감긴다
    let mut d = new_dsp();
    for i in 0..3 {
        d.write_pram(i, 0x0f);
        d.write_cram(i, 0x8000 | 0x3fff); // 0x3fff << 13 = 0x7ffe000
    }
    run_program(&mut d, 3);
    let expect = sign_extend_i64(3 * (0x3fffi64 << 13), 29);
    assert_eq!(d.state.r.accumulator, expect);
}

fn sign_extend_i64(v: i64, bits: u32) -> i64 {
    let mask = (1i64 << bits) - 1;
    let x = v & mask;
    if x & (1 << (bits - 1)) != 0 {
        x - (1 << bits)
    } else {
        x
    }
}

#[test]
fn dsp_iram_store_load_and_multiply() {
    let mut d = new_dsp();
    // 슬롯0: acc = 256
    d.write_pram(0, 0x0f);
    d.write_cram(0, 0x100);
    // 슬롯1: acc 를 IRAM(memaddr 5)에 쓴다 (store 3). 위상 0 이면 쪽 = IRAM1.
    d.write_pram(1, (3 << 14) | (5 << 6));
    // 슬롯2: IRAM(memaddr 5)을 읽는다 (store 1)
    d.write_pram(2, (1 << 14) | (5 << 6));
    // 슬롯3: 곱 입력 = IRAM 읽기 래치 (모드 2), 함수 1, 계수 0x1000 = 4096 → 256 * 4096 / 8192 = 128
    d.write_pram(3, 0x21);
    d.write_cram(3, 0x1000);
    // 슬롯4: 함수 5 → acc = 곱 결과 래치
    d.write_pram(4, 0x05);
    run_program(&mut d, 5);
    assert_eq!(d.state.iram[0][5], 256);
    assert_eq!(d.state.r.iram_read_latch, 256);
    // 함수 5 도 곱을 발행하므로(입력 되먹임 0) 슬롯 4 가 끝나면 곱 래치는 0 이 되고, acc 는 그 앞의 128 을 받았다
    assert_eq!(d.state.r.multiply_result_latch, 0);
    assert_eq!(d.state.r.accumulator, 128);
}

#[test]
fn dsp_multiply_negative_fraction_and_saturation() {
    let mut d = new_dsp();
    // acc = -1: 즉값 0x7fff
    d.write_pram(0, 0x0f);
    d.write_cram(0, 0x7fff);
    // 곱: 입력 모드 1 (포화 acc = -1), 계수 1 → -1 * 1 / 8192 = 0 (0 쪽으로 버림), 음수 소수부 표시
    d.write_pram(1, 0x11);
    d.write_cram(1, 1);
    run_program(&mut d, 2);
    assert_eq!(d.state.r.multiply_result_latch, 0);
    assert_eq!(d.state.r.multiply_negative_fraction, 1);
    // 큰 입력 x 큰 계수: 입력은 24비트로 포화한 뒤 곱한다 (0x7ffe000 → 0x7fffff)
    let mut d = new_dsp();
    d.write_pram(0, 0x0f);
    d.write_cram(0, 0x8000 | 0x3fff); // acc = 0x7ffe000 (29비트 안)
    d.write_pram(1, 0x11);
    d.write_cram(1, 0xc000 | 0x1fff); // 계수 0x1fff << 4 = 0x1fff0
    run_program(&mut d, 2);
    assert_eq!(d.state.r.multiply_result_latch, (0x7f_ffffi64 * 0x1fff0) / 8192);
}

#[test]
fn dsp_eram_write_then_read_pair() {
    let mut d = new_dsp();
    d.write_pram(0, 0x0f); // acc = 0x321
    d.write_cram(0, 0x321);
    d.write_pram(1, 0x180 << 16); // 첫 낱말: 쓰기 + 누산기 값
    d.write_pram(2, 0x005 << 16); // 둘째 낱말: 아래 오프셋 5 → ERAM[0 + 5] 에 쓴다
    d.write_pram(3, 0x080 << 16); // 첫 낱말: 읽기
    d.write_pram(4, 0x005 << 16); // 둘째 낱말: 읽기 예약 (한 칸 뒤 도착)
    d.write_pram(5, 0);
    run_program(&mut d, 6);
    assert_eq!(d.state.eram[5], 0x321);
    assert_eq!(d.state.r.eram_read_latch, 0x321);
}

#[test]
fn dsp_eram_indexed_read_uses_accumulator() {
    let mut d = new_dsp();
    d.state.eram[3] = 0xfff000; // -4096
    // acc = 3 << 12 = 0x3000 : 즉값 비트 15 가 켜지면 << 13 이므로 0x3000 은 직접 못 만든다 → 0x1800 << 1 대신 두 번 더한다
    d.write_pram(0, 0x0f);
    d.write_cram(0, 0x1800);
    d.write_pram(1, 0x0f);
    d.write_cram(1, 0x1800); // 0x3000
    d.write_pram(2, 0x20); // 색인 읽기: (acc >> 12) & 0xffff = 3, 두 칸 뒤 도착
    d.write_pram(3, 0);
    d.write_pram(4, 0);
    run_program(&mut d, 5);
    assert_eq!(d.state.r.eram_indexed_offset, 3);
    assert_eq!(d.state.r.eram_read_latch, -4096);
}

#[test]
fn dsp_branch_skips_slots() {
    let mut d = new_dsp();
    // 슬롯0: 항상 분기 (조건 3), 절대 목표 2. branchControl = cram >> 8: 조건 << 2 → 3 << 2 = 0xc
    d.write_pram(0, 0x10);
    d.write_cram(0, (0xc << 8) | 2);
    d.write_pram(1, 0x0f); // 건너뛴다
    d.write_cram(1, 100);
    d.write_pram(2, 0x0f);
    d.write_cram(2, 7);
    run_program(&mut d, 3);
    assert_eq!(d.state.r.accumulator, 7);
    // 상대 분기 (비트 1): pc + 1 + 오프셋
    let mut d = new_dsp();
    d.write_pram(0, 0x10);
    d.write_cram(0, (0xe << 8) | 2);
    d.write_pram(1, 0x0f);
    d.write_cram(1, 100);
    d.write_pram(2, 0x0f);
    d.write_cram(2, 100);
    d.write_pram(3, 0x0f);
    d.write_cram(3, 9);
    run_program(&mut d, 3);
    assert_eq!(d.state.r.accumulator, 9);
}

#[test]
fn dsp_mixer_deposits_follow_send_order_and_saturate() {
    let mut d = new_dsp();
    let mut frame: MixerFrame = [[MixerSend::default(); 4]; 64];
    frame[0] = [
        MixerSend { destination: 3, contribution: 1000 },
        MixerSend { destination: 3, contribution: 500 },
        MixerSend { destination: 4, contribution: 7 },
        MixerSend { destination: 3, contribution: -100 },
    ];
    // 두 번째 목소리: 한계를 넘어 포화
    frame[1] = [
        MixerSend { destination: 9, contribution: 0x7f_ffff },
        MixerSend { destination: 9, contribution: 10 },
        MixerSend { destination: 9, contribution: -20 },
        MixerSend { destination: 10, contribution: -0x80_0000 },
    ];
    d.state.iram[0][3] = 0x12_3456; // 프레임의 첫 보내기가 이 칸을 지운다
    d.begin_mixer_frame();
    d.step(&StepRequest { execution_slots: 8, ..StepRequest::new() }, Some(&frame));
    assert_eq!(d.state.iram[0][3], 1400);
    assert_eq!(d.state.iram[0][4], 7);
    // 0x7fffff + 10 은 0x7fffff 로 막히고, 그다음 -20 → 0x7fffeb
    assert_eq!(d.state.iram[0][9], 0x7f_ffeb);
    assert_eq!(d.state.iram[0][10], 0x80_0000);
}

#[test]
fn dsp_serial_a_output_words() {
    let mut d = new_dsp();
    d.state.iram[1][0] = 0x80_0001; // 위상 0 의 처리 쪽은 IRAM2
    d.state.iram[1][1] = 5;
    d.write_pram(0, 1 << 25);
    d.write_pram(1, 1 << 25);
    let req = StepRequest {
        execute_program: true,
        serial_input_enabled: true,
        serial_output_enabled: true,
        execution_slots: 2,
        ..StepRequest::new()
    };
    d.step(&req, None);
    assert_eq!(d.serial_output_count(SerialBus::A), 2);
    assert_eq!(d.serial_output(SerialBus::A)[0], -0x7f_ffff);
    assert_eq!(d.serial_output(SerialBus::A)[1], 5);
    // 출력이 꺼져 있으면 낱말은 안 나간다
    let mut d = new_dsp();
    d.write_pram(0, 1 << 25);
    let req = StepRequest { execute_program: true, serial_input_enabled: true, execution_slots: 1, ..StepRequest::new() };
    d.step(&req, None);
    assert_eq!(d.serial_output_count(SerialBus::A), 0);
}

#[test]
fn dsp_outp_pins() {
    let mut d = new_dsp();
    d.write_pram(0, 7 << 25); // OUTP0·OUTP1 = 1
    d.write_pram(1, 4 << 25); // OUTP0 떨어짐 → 래치 비트 2
    run_program(&mut d, 2);
    assert_eq!(d.output_pins(), 4);
    // 다음 프레임 시작에 비트 2 가 지워진다
    d.step(&StepRequest { execute_program: true, execution_slots: 0, ..StepRequest::new() }, None);
    assert_eq!(d.output_pins(), 0);
}

#[test]
fn dsp_linked_passes_word_to_peer() {
    let mut a = new_dsp();
    let mut b = new_dsp();
    a.state.iram[1][0] = 0x1234;
    a.write_pram(0, 1 << 25);
    let ra = StepRequest {
        execute_program: true,
        serial_input_enabled: true,
        serial_output_enabled: true,
        execution_slots: 1,
        ..StepRequest::new()
    };
    let rb = StepRequest { serial_input_enabled: true, execution_slots: 1, ..StepRequest::new() };
    Dsp::step_linked(&mut a, &ra, None, &mut b, &rb, None);
    assert_eq!(b.serial_input_node(SerialBus::A), 0x1234);
    assert_eq!(a.serial_input_node(SerialBus::A), 0);
}

#[test]
fn dsp_set_serial_input_and_consume() {
    let mut d = new_dsp();
    d.set_serial_input(SerialBus::A, &[0x7f_ffff, 0xff_ffff, 5]);
    assert_eq!(d.serial_input_count(SerialBus::A), 3);
    assert_eq!(d.serial_input(SerialBus::A)[1], -1); // 24비트 부호 확장
    // ioCtrl 1 마다 한 낱말씩 받는 자리로 들인다
    d.write_pram(0, 1 << 25);
    d.write_pram(1, 1 << 25);
    let req = StepRequest { execute_program: true, serial_input_enabled: true, execution_slots: 2, ..StepRequest::new() };
    d.step(&req, None);
    assert_eq!(d.serial_input_node(SerialBus::A), -1);
    // 함수 C 모드 0 은 SDIA 받는 자리를 곱 입력으로 쓴다: 4096 * 4096 / 8192 = 2048
    let mut d = new_dsp();
    d.state.r.serial_input_node[0] = 4096;
    d.write_pram(0, 0x0c);
    d.write_cram(0, 0x1000);
    run_program(&mut d, 1);
    assert_eq!(d.state.r.multiply_result_latch, 2048);
}

#[test]
fn dsp_iram3_ramp_step_hand_computed() {
    let mut d = new_dsp();
    // 현재 0, 목표 부호 0x040 (= 64 * 64 = 4096), 비율 0x8000, 위상 0
    d.state.iram[2][0x20] = 0x40;
    let rates = [0x8000u16, 0, 0, 0];
    d.step_iram3_ramps(&rates, 0, 0);
    // 차이 4097 (양수·최대 아님이라 +1), 곱 = 4097 * 0x8000 → 위 몫 1024, 소수 4 > 문턱 0 이므로 +1 → 1025
    assert_eq!(d.state.iram[2][0x20], (1025 << 10) | 0x40);
    // 변수 칸 수(파티션) 안쪽은 건드리지 않는다
    let mut d = new_dsp();
    d.state.iram[2][0x20] = 0x40;
    d.step_iram3_ramps(&rates, 1, 0);
    assert_eq!(d.state.iram[2][0x20], 0x40);
    // 목표를 넘지 않는다: 충분히 큰 비율은 목표에 멈춘다
    let mut d = new_dsp();
    d.state.iram[2][0x20] = 0x40;
    d.step_iram3_ramps(&[0xffff, 0, 0, 0], 0, 0);
    d.step_iram3_ramps(&[0xffff, 0, 0, 0], 0, 0);
    d.step_iram3_ramps(&[0xffff, 0, 0, 0], 0, 0);
    let current = sign_extend_i64((d.state.iram[2][0x20] >> 10) as i64, 16);
    assert!(current <= 4096);
    // 안 쓰는 목표 부호 0x200 은 그대로
    let mut d = new_dsp();
    d.state.iram[2][0x21] = 0x200;
    d.step_iram3_ramps(&rates, 0, 0);
    assert_eq!(d.state.iram[2][0x21], 0x200);
}

#[test]
fn dsp_set_iram3_target_partition_rules() {
    let mut d = new_dsp();
    d.set_iram3_target(1, 0xff12, 2); // 변수 칸: 통째로 바꾼다 (목표 10비트만 남김)
    assert_eq!(d.state.iram[2][0x21], 0x312);
    d.state.iram[2][0x25] = (0xabc << 10) | 0x3ff;
    d.set_iram3_target(5, 0x12, 2); // 그 밖: 아래 10비트만
    assert_eq!(d.state.iram[2][0x25], (0xabc << 10) | 0x12);
    d.set_iram3_target(33, 7, 2); // 위쪽 절반은 아래쪽과 같은 칸 (5 → 0x21... 33 & 0x1f = 1)
    assert_eq!(d.state.iram[2][0x21], 7);
    d.set_iram3_target(64, 1, 2); // 범위 밖은 무시
}

#[test]
fn encode_bcd_packet_values() {
    assert_eq!(encode_bcd_packet(0x80_0000u32 as i32, 0), 0xe0000);
    assert_eq!(encode_bcd_packet(0x80_0000u32 as i32, 0x20), 0x90000);
    assert_eq!(encode_bcd_packet(0x0100_0000 | 0x40, 0), 0x1);
}

#[test]
fn dsp_reset_and_clear() {
    let mut d = new_dsp();
    d.write_pram(3, 0xfff_ffff);
    d.state.eram[9] = 1;
    d.state.r.accumulator = 5;
    d.reset();
    assert_eq!(d.pram[3], 0);
    assert_eq!(d.state.eram[9], 0);
    assert_eq!(d.state.r.accumulator, 0);
    assert_eq!(d.state.r.eram_read_latch, -0x80_0000); // `Dsp::reset()` 의 값
    d.clear();
    assert_eq!(d.state.r.eram_read_latch, 0);
    // PRAM 은 28비트만 남는다
    d.write_pram(0, 0xffff_ffff);
    assert_eq!(d.pram[0], 0x0fff_ffff);
    d.write_pram(288, 1); // 범위 밖 무시
    d.write_cram(288, 1);
}

// ---------------------------------------------------------------------------------------------
// 호스트 레지스터 창
// ---------------------------------------------------------------------------------------------

#[test]
fn host_wide_register_write_and_readback() {
    let mut xp = new_xp();
    let roms = WaveRoms::EMPTY;
    // 목소리 2 의 0x0100 (20비트)
    xp.host_write(0x0108, 0x000a);
    xp.host_write(0x010a, 0xbcde);
    assert_eq!(xp.voices[2].sample_current_0100, 0xabcde);
    // 위 낱말 읽기가 값을 읽기 래치에 올리고, 0x3910/0x3912 로 읽는다
    assert_eq!(xp.host_read(0x0108, &roms), 0);
    xp.host_read(0x010a, &roms);
    assert_eq!(xp.host_read(0x3910, &roms), 0xbcde);
    assert_eq!(xp.host_read(0x3912, &roms), 0x000a);
    // 20비트 폭으로 잘린다
    xp.host_write(0x0108, 0xffff);
    xp.host_write(0x010a, 0xffff);
    assert_eq!(xp.voices[2].sample_current_0100, 0xfffff);
    // 18비트 레지스터 (현재 음높이 0x1b00), 24비트 (필터 BP 0x2800)
    write_wide(&mut xp, 0x1b00, 0xffff_ffff);
    assert_eq!(xp.voices[0].pitch_current_1b00, 0x3ffff);
    write_wide(&mut xp, 0x2800 + 4 * 63, 0xffff_ffff);
    assert_eq!(xp.voices[63].filter_bp_2800, 0xff_ffff);
    // 홀수 주소는 무시
    xp.host_write(0x0109, 5);
    assert_eq!(xp.host_read(0x0109, &roms), 0);
}

#[test]
fn host_narrow_registers() {
    let mut xp = new_xp();
    let roms = WaveRoms::EMPTY;
    // 파형 버퍼 (12비트): 칸 3, 목소리 5 → 0x0800 + 3 * 0x80 + 5 * 2
    xp.host_write(0x0800 + 3 * 0x80 + 10, 0xffff);
    assert_eq!(xp.voices[5].wave_circular_buffer_0800[3], 0x0fff);
    xp.host_read(0x0800 + 3 * 0x80 + 10, &roms);
    assert_eq!(xp.host_read(0x3910, &roms), 0x0fff);
    // TVA 이득: 낱말 하나, slot+2
    xp.host_write(0x2700 + 4 * 9 + 2, 0x1933);
    assert_eq!(xp.voices[9].tva_gain_2700, 0x1933);
    xp.host_read(0x2700 + 4 * 9 + 2, &roms);
    assert_eq!(xp.host_read(0x3910, &roms), 0x1933);
    // 믹서 보내기
    xp.host_write(0x3a00 + 2 * 0x80 + 2 * 7, 0xabcd);
    assert_eq!(xp.voices[7].mixer_3a00[2], 0xabcd);
    // CRAM
    xp.host_write(0x2c00 + 2 * 100, 0x1234);
    assert_eq!(xp.dsp.cram[100], 0x1234);
    xp.host_read(0x2c00 + 2 * 100, &roms);
    assert_eq!(xp.host_read(0x3910, &roms), 0x1234);
    // 일반 레지스터
    xp.host_write(0x3914, 7);
    assert_eq!(xp.host_read(0x3914, &roms), 7);
    xp.host_write(0x3920, 0x55);
    xp.host_write(0x3922, 0x12);
    xp.host_write(0x3924, 0x5040);
    xp.host_write(0x3926, 0x10d2);
    assert_eq!(xp.host_read(0x3920, &roms), 0x55);
    assert_eq!(xp.host_read(0x3922, &roms), 0x12);
    assert_eq!(xp.host_read(0x3924, &roms), 0x5040);
    assert_eq!(xp.host_read(0x3926, &roms), 0x10d2);
    for i in 0..4u16 {
        xp.host_write(0x3928 + 2 * i, 0x100 + i);
        assert_eq!(xp.host_read(0x3928 + 2 * i, &roms), 0x100 + i);
    }
    // 롬 설명자: 낱말 하나가 칩 선택 둘의 바이트
    xp.host_write(0x3908, 0x0201);
    assert_eq!(xp.regs.wave_rom_config[0], 1);
    assert_eq!(xp.regs.wave_rom_config[1], 2);
    assert_eq!(xp.host_read(0x3908, &roms), 0x0201);
    // 읽기 상태 0x391c: 진단 선택 0x5a0 이상이면 0x40
    assert_eq!(xp.host_read(0x391c, &roms), 0);
    xp.host_write(0x3930, 0x05a0);
    assert_eq!(xp.host_read(0x391c, &roms), 0x40);
    // 모르는 레지스터는 0
    assert_eq!(xp.host_read(0x3938, &roms), 0);
    xp.host_write(0x3938, 5);
}

#[test]
fn host_dsp_memories_pram_iram() {
    let mut xp = new_xp();
    let roms = WaveRoms::EMPTY;
    // PRAM 28비트
    write_wide(&mut xp, 0x3400 + 4 * 287, 0xffff_ffff);
    assert_eq!(xp.dsp.pram[287], 0x0fff_ffff);
    // PRAM 의 앞 낱말만 쓰면 바뀌지 않는다
    xp.host_write(0x3400, 0x0abc);
    assert_eq!(xp.dsp.pram[0], 0);
    // IRAM1/2 24비트, IRAM3 26비트
    write_wide(&mut xp, 0x3000 + 4 * 5, 0xffff_ffff);
    write_wide(&mut xp, 0x3100 + 4 * 6, 0xffff_ffff);
    write_wide(&mut xp, 0x3200 + 4 * 7, 0xffff_ffff);
    assert_eq!(xp.dsp.state.iram[0][5], 0xff_ffff);
    assert_eq!(xp.dsp.state.iram[1][6], 0xff_ffff);
    assert_eq!(xp.dsp.state.iram[2][7], 0x03ff_ffff);
    xp.host_read(0x3200 + 4 * 7 + 2, &roms);
    assert_eq!(xp.host_read(0x3912, &roms), 0x03ff);
    // IRAM3 목표 창 (파티션 0 이면 목표 10비트만)
    xp.host_write(0x3300 + 2 * 3, 0x1ff);
    assert_eq!(xp.dsp.state.iram[2][0x23] & 0x3ff, 0x1ff);
}

#[test]
fn host_voice_window_and_mixer_window() {
    let mut xp = new_xp();
    xp.host_write(0x3934, 0x45); // 아래 6비트만: 5
    // 0x3940 → 뱅크 0x0000 의 앞 낱말, 0x3942 → 뒤 낱말
    xp.host_write(0x3940, 0x0001);
    xp.host_write(0x3942, 0x0000);
    assert_eq!(xp.voices[5].wave_control_0000, 0x10000);
    // 0x3944/0x3946 → 뱅크 0x0100
    write_wide(&mut xp, 0x3944, 0x0002_0003);
    assert_eq!(xp.voices[5].sample_current_0100, 0x20003);
    // 믹서 창: 보내기 0 → 0x3a00 + 0 * 0x80 + 5 * 2, 보내기 1 → + 0x80
    xp.host_write(0x39f8, 0x1234);
    xp.host_write(0x39fa, 0x5678);
    assert_eq!(xp.voices[5].mixer_3a00[0], 0x1234);
    assert_eq!(xp.voices[5].mixer_3a00[1], 0x5678);
    // 선택은 쓰기 전용 (읽으면 0)
    assert_eq!(xp.host_read(0x3934, &WaveRoms::EMPTY), 0);
}

#[test]
fn host_byte_access_pairs_bytes() {
    let mut xp = new_xp();
    let roms = WaveRoms::EMPTY;
    xp.host_write8(0x3924, 0x12);
    assert_eq!(xp.regs.serial_audio_config[0], 0); // 홀수 바이트가 와야 낱말로 쓴다
    xp.host_write8(0x3925, 0x34);
    assert_eq!(xp.regs.serial_audio_config[0], 0x1234);
    assert_eq!(xp.host_read8(0x3924, &roms), 0x12);
    assert_eq!(xp.host_read8(0x3925, &roms), 0x34);
    // 주소는 0x3fff 로 접힌다
    assert_eq!(xp.host_read8(0xb924, &roms), 0x12);
    // 읽은 낱말을 다시 쓰고 홀수 바이트만 읽어도 새로 읽는다
    xp.host_write8(0x3924, 0x56);
    xp.host_write8(0x3925, 0x78);
    assert_eq!(xp.host_read8(0x3925, &roms), 0x78);
}

#[test]
fn host_wave_rom_aperture_16bit_and_8bit() {
    let mut rom = vec![0u8; 0x20_0000];
    rom[0x410] = 0x34;
    rom[0x411] = 0x12;
    rom[0x10_0410] = 0x99;
    rom[0x10_0411] = 0x88;
    let roms = WaveRoms::from_chunks(&rom, 0x20_0000);
    let mut xp = new_xp();
    xp.map_wave_rom(0, PhysicalWaveRomWidth::Bits16, 0, 0);
    xp.host_write(0x3920, 1); // 쪽 1 → << 10
    xp.host_read(0x3c10, &roms);
    assert_eq!(xp.host_read(0x3910, &roms), 0x1234);
    // 8비트 롬은 한 바이트씩
    xp.map_wave_rom(0, PhysicalWaveRomWidth::Bits8, 0, 0);
    xp.host_read(0x3c11, &roms); // 홀수 주소는 16비트 읽기에서 무시
    assert_eq!(xp.host_read(0x3910, &roms), 0x1234);
    xp.host_read8(0x3c11, &roms);
    assert_eq!(xp.host_read(0x3910, &roms), 0x12);
    assert_eq!(xp.host_read8(0x3c10, &roms), 0); // 8비트 롬은 바이트 읽기 자체는 0 을 돌려주고 결과는 0x3910
    assert_eq!(xp.host_read(0x3910, &roms), 0x34);
    // 뱅크 밀기 2 (SC-8850): 뱅크 0x4 → 1 MB
    xp.map_wave_rom(0, PhysicalWaveRomWidth::Bits16, 2, 0);
    xp.host_write(0x3922, 0x0004);
    xp.host_read(0x3c10, &roms);
    assert_eq!(xp.host_read(0x3910, &roms), 0x8899);
    // 안 꽂힌 칩 선택선은 0
    xp.host_write(0x3922, 0x0010);
    xp.host_read(0x3c10, &roms);
    assert_eq!(xp.host_read(0x3910, &roms), 0);
    xp.host_write(0x3922, 0);
    xp.host_write(0x3920, 0x3ff);
    xp.host_read(0x3fff - 1, &roms);
    assert_eq!(xp.host_read(0x3910, &roms), 0);
}

#[test]
fn host_voice_release_mask_commits_on_read() {
    let mut xp = new_xp();
    let roms = WaveRoms::EMPTY;
    xp.host_write(0x3900, 0x0005);
    assert!(xp.voices[0].reset_shadow && !xp.voices[0].reset_released);
    assert_eq!(xp.voices[0].phase, VoicePhase::Parked);
    xp.host_read(0x3900, &roms);
    assert!(xp.voices[0].reset_released && xp.voices[2].reset_released);
    assert_eq!(xp.voices[0].phase, VoicePhase::Preload);
    assert!(!xp.voices[1].reset_released);
    // 비트를 내리면 다시 잡힌다
    xp.host_write(0x3900, 0x0004);
    assert!(!xp.voices[0].reset_released);
    assert_eq!(xp.voices[0].phase, VoicePhase::Parked);
    assert!(xp.voices[2].reset_released);
    // 둘째 낱말 = 목소리 16~31
    xp.host_write(0x3902, 0x0001);
    xp.host_read(0x3902, &roms);
    assert!(xp.voices[16].reset_released);
}

#[test]
fn host_write_of_wave_control_keeps_live_bits_on_running_voice() {
    let mut xp = new_xp();
    xp.voices[1].phase = VoicePhase::Running;
    xp.voices[1].wave_control_0000 = wc::FCE_DPCM_EXPONENT0_OR_PRODUCER_LIVE | wc::LOOP_MARKER_FIRST_STAGE | 1;
    write_wide(&mut xp, 0x0004, 0x0008_0001); // 뮤트 요청 + 뱅크 1
    assert_eq!(xp.voices[1].wave_control_0000, 0xa_0081);
    // 정지 비트를 쓰면 지키지 않는다
    write_wide(&mut xp, 0x0004, wc::WAVE_ENGINE_HALT);
    assert_eq!(xp.voices[1].wave_control_0000, wc::WAVE_ENGINE_HALT);
}

#[test]
fn host_amp_control_curve2_becomes_curve3() {
    let mut xp = new_xp();
    write_wide(&mut xp, 0x1a00 + 4 * 3, 0x8001); // 곡선 2 (비트 15)
    assert_eq!(xp.voices[3].amp_ramp_1a00, 0x8001 | 0x4000);
    assert!(xp.voices[3].amp_curve2_entry_pending);
    write_wide(&mut xp, 0x1a00, 0x4001); // 곡선 1 은 그대로
    assert_eq!(xp.voices[0].amp_ramp_1a00, 0x4001);
    assert!(!xp.voices[0].amp_curve2_entry_pending);
}

#[test]
fn irq_line_acknowledge_and_change_reports() {
    let mut xp = new_xp();
    let roms = WaveRoms::EMPTY;
    assert_eq!(xp.take_irq_change(), None);
    xp.regs.interrupt = true;
    assert!(xp.interrupt_state());
    assert!(!xp.irq_level()); // 선은 다음 호스트 접근/걸음에서 갱신된다
    xp.host_write(0x3914, 63);
    assert!(xp.irq_level());
    assert_eq!(xp.take_irq_change(), Some(true));
    assert_eq!(xp.take_irq_change(), None);
    xp.regs.irq_acknowledge = 0x1234;
    assert_eq!(xp.host_read(0x391a, &roms), 0x1234);
    assert!(!xp.interrupt_state());
    assert_eq!(xp.take_irq_change(), Some(false));
    assert_eq!(xp.take_irq_change(), None);
    // 리셋도 서 있던 선을 내린다
    xp.regs.interrupt = true;
    xp.host_write(0x3914, 63);
    assert_eq!(xp.take_irq_change(), Some(true));
    xp.reset();
    assert_eq!(xp.take_irq_change(), Some(false));
}

#[test]
fn reset_restores_state_but_keeps_rom_wiring() {
    let mut xp = new_xp();
    xp.map_wave_rom(2, PhysicalWaveRomWidth::Bits16, 9, 1);
    xp.host_write(0x3914, 5);
    xp.host_write(0x0100, 1);
    xp.dsp.write_pram(1, 0x123);
    xp.regs.sample_clock = 99;
    xp.reset();
    assert_eq!(xp.regs.highest_voice, 63);
    assert_eq!(xp.voices[0].sample_current_0100, 0);
    assert_eq!(xp.dsp.pram[1], 0);
    assert_eq!(xp.regs.sample_clock, 0);
    assert!(xp.regs.rom_cfg[2].wide);
    assert_eq!(xp.regs.rom_cfg[2].aperture_bank_shift, 3); // 3 이하로 줄여 둔다
    assert_eq!(xp.regs.rom_cfg[2].voice_bank_shift, 1);
    assert!(!xp.regs.rom_cfg[0].wide);
}

// ---------------------------------------------------------------------------------------------
// 칩 전체 걸음
// ---------------------------------------------------------------------------------------------

#[test]
fn full_step_routes_serial_c_to_output_frame() {
    let mut xp = new_xp();
    let roms = WaveRoms::EMPTY;
    xp.host_write(0x3914, 1); // 목소리 둘 → DSP 칸 8
    xp.host_write(0x3916, 7); // 프로그램 돎 + 직렬 입력 + 직렬 출력
    xp.host_write(0x3924, 0xc000); // 설명자 B
    xp.host_write(0x3926, 0x00c0); // 설명자 C·D
    for slot in 0..6 {
        xp.dsp.write_pram(slot, 2 << 25); // ioCtrl 2: B, C, D, B, C, D
    }
    // 위상 0 의 처리 쪽은 IRAM2. 낱말 1 → C 첫째, 낱말 4 → C 둘째
    write_wide(&mut xp, 0x3100 + 4, 0x100);
    write_wide(&mut xp, 0x3100 + 4 * 4, 0xffff00);
    xp.step(&roms);
    assert_eq!(xp.dsp.serial_output_count(SerialBus::C), 2);
    assert_eq!(xp.output_frame(), (256, -256));
    assert_eq!(xp.dsp.serial_output(SerialBus::B)[0], 0);
    assert_eq!(xp.regs.sample_clock, 1);
    // 프로그램이 돌았으므로 위상이 뒤집혀 다음 프레임의 처리 쪽은 IRAM1 (비어 있음)
    xp.step(&roms);
    assert_eq!(xp.output_frame(), (0, 0));
}

#[test]
fn full_step_voice_to_dsp_through_mixer() {
    // 목소리 0 을 직접 달리는 상태로 두고, 믹서 → IRAM1 → (다음 프레임 위상 뒤집힘) → 직렬 C 까지 흘려 본다.
    let rom = ldpcm_rom();
    let roms = WaveRoms::from_chunks(&rom, 0x20_0000);
    let mut xp = new_xp();
    xp.map_wave_rom(0, PhysicalWaveRomWidth::Bits16, 0, 0);
    xp.host_write(0x3908, 1);
    xp.host_write(0x3914, 0);
    xp.host_write(0x3916, 7);
    xp.host_write(0x3924, 0xc000);
    xp.host_write(0x3926, 0x00c0);
    // 슬롯 0..: ioCtrl 2 세 번 (B, C, D), 위 낱말 1 번이 C
    for slot in 0..3 {
        xp.dsp.write_pram(slot, 2 << 25);
    }
    {
        let v = &mut xp.voices[0];
        v.wave_control_0000 = wc::LDPCM_FORMAT;
        v.sample_loop_0200 = 0x10;
        v.sample_end_0300 = 0xfff;
        v.pitch_current_1b00 = 0x38000;
        v.pitch_destination_1200 = 0x38000;
        v.tvf_f_current_1c00 = 0x3c000;
        v.tvf_f_destination_1300 = 0x3c000;
        v.filter_config_2000 = 1 << 10; // 밴드패스
        v.tva_gain_2700 = 0x8000;
        v.amp_current_1e00 = 0x3ffff;
        v.amp_destination_1500 = 0x3ffff;
        v.amp_mod_current_1d00 = 0x3ffff;
        v.amp_mod_destination_1400 = 0x3ffff;
        v.mixer_3a00 = [(512 << 6) | 1, 0, 0, 0]; // 보내기 A: 칸 1, 레벨 512 (= x1.0)
    }
    xp.host_write(0x3900, 1);
    xp.host_read(0x3900, &roms);
    assert_eq!(xp.voices[0].phase, VoicePhase::Preload);
    let mut peak = 0;
    let mut mixed = false;
    for _ in 0..40 {
        xp.step(&roms);
        peak = peak.max(xp.voices[0].filter_output_2a00 as i32 & 0xff_ffff);
        mixed |= xp.dsp.state.iram[0][1] != 0 || xp.dsp.state.iram[1][1] != 0;
    }
    assert_eq!(xp.voices[0].phase, VoicePhase::Running);
    assert!(peak > 0, "목소리가 필터 출력을 만들어야 한다");
    // 믹서가 IRAM 칸 1 에 넣은 값은 어느 한쪽 IRAM 에 보인다
    assert!(mixed);
}

#[test]
fn highest_voice_limits_prepared_voices() {
    let rom = ldpcm_rom();
    let roms = WaveRoms::from_chunks(&rom, 0x20_0000);
    let mut xp = new_xp();
    xp.host_write(0x3914, 3);
    xp.step(&roms);
    assert_eq!(xp.frame_voices, 4);
    xp.host_write(0x3914, 0xffff); // 아래 6비트만 쓴다 → 64 목소리
    xp.step(&roms);
    assert_eq!(xp.frame_voices, 64);
    assert_eq!(xp.dsp_step_request().execution_slots, 256);
}

#[test]
fn parked_voice_zeroes_filter_state() {
    let roms = WaveRoms::EMPTY;
    let mut xp = new_xp();
    xp.voices[0].filter_bp_2800 = 5;
    xp.voices[0].filter_lp_2900 = 6;
    xp.voices[0].filter_output_2a00 = 7;
    xp.step(&roms);
    assert_eq!(xp.voices[0].filter_bp_2800, 0);
    assert_eq!(xp.voices[0].filter_lp_2900, 0);
    assert_eq!(xp.voices[0].filter_output_2a00, 0);
}

#[test]
fn irq_event_from_full_step_reaches_status_register() {
    let roms = WaveRoms::EMPTY;
    let mut xp = new_xp();
    xp.host_write(0x3914, 0);
    xp.host_write(0x3918, 1 << reason::PITCH_TERMINAL);
    {
        let v = &mut xp.voices[0];
        v.reset_released = true;
        v.reset_shadow = true;
        v.phase = VoicePhase::Running;
        v.format = SampleFormat::Ldpcm;
        v.pitch_ramp_1700 = RAMP_EVENT_ARM;
        v.pitch_current_1b00 = 0x1000;
        v.pitch_destination_1200 = 0x1000;
        v.playback_state_config_1000 = 0x30005; // 다음 걸음에서 카운터 6
        v.wave_control_0000 = wc::LDPCM_FORMAT;
    }
    xp.step(&roms);
    assert!(xp.interrupt_state());
    assert_eq!(xp.take_irq_change(), Some(true));
    assert_eq!(xp.host_read(0x3918, &roms), 0x0002);
    xp.host_read(0x391a, &roms);
    assert_eq!(xp.take_irq_change(), Some(false));
}

#[test]
fn xp_struct_sizes_are_in_place_friendly() {
    // 보고용: 칩 본체 크기가 ERAM 256 KB 와 비슷해야 한다.
    let size = core::mem::size_of::<Xp>();
    assert!(size > 256 * 1024 && size < 320 * 1024, "size = {size}");
}

/// 느린 시험: 64 목소리 + 256 칸 DSP 프로그램으로 표본당 시간을 잰다.
/// `cargo test --release -p msx-synth --lib sc88::xp::tests::bench_render_cost -- --ignored --nocapture`
#[test]
#[ignore]
fn bench_render_cost() {
    let mut rom = vec![0u8; 0x20_0000];
    let mut s = 0x1234_5678u32;
    for b in rom.iter_mut() {
        s ^= s << 13;
        s ^= s >> 17;
        s ^= s << 5;
        *b = (s >> 24) as u8;
    }
    let roms = WaveRoms::from_chunks(&rom, 0x20_0000);
    let mut xp = new_xp();
    xp.map_wave_rom(0, PhysicalWaveRomWidth::Bits16, 0, 0);
    xp.host_write(0x3908, 1);
    xp.host_write(0x3914, 63);
    xp.host_write(0x3916, 7);
    xp.host_write(0x3924, 0xc000);
    xp.host_write(0x3926, 0x00c0);
    for slot in 0..256usize {
        let mut word = ((slot as u32 & 0x3f) << 6) | (1 << 14);
        word |= if slot % 8 == 0 { 2 << 25 } else { 0x21 };
        xp.dsp.write_pram(slot, word);
        xp.dsp.write_cram(slot, 0x2000);
    }
    for (i, v) in xp.voices.iter_mut().enumerate() {
        v.wave_control_0000 = wc::LDPCM_FORMAT;
        v.sample_current_0100 = (i as u32) * 4000;
        v.sample_loop_0200 = (i as u32) * 4000 + 100;
        v.sample_end_0300 = (i as u32) * 4000 + 3000;
        v.pitch_current_1b00 = 0x38000 + (i as u32) * 0x40;
        v.pitch_destination_1200 = v.pitch_current_1b00;
        v.tvf_f_current_1c00 = 0x34000;
        v.tvf_f_destination_1300 = 0x34000;
        v.tvf_q_current_2100 = 0x8000;
        v.tva_gain_2700 = 0x4000;
        v.amp_current_1e00 = 0x3ffff;
        v.amp_destination_1500 = 0x3ffff;
        v.amp_mod_current_1d00 = 0x3ffff;
        v.amp_mod_destination_1400 = 0x3ffff;
        v.mixer_3a00 = [(300 << 6) | (i as u16 % 8), (100 << 6) | 8, (50 << 6) | 9, (20 << 6) | 10];
    }
    for w in 0..4u16 {
        xp.host_write(0x3900 + 2 * w, 0xffff);
    }
    xp.host_read(0x3900, &roms);
    for _ in 0..2000 {
        xp.step(&roms);
    }
    let n = 20000u32;
    let t = std::time::Instant::now();
    let mut acc = 0i64;
    for _ in 0..n {
        xp.step(&roms);
        let (l, r) = xp.output_frame();
        acc += l as i64 + r as i64;
    }
    let el = t.elapsed();
    println!(
        "XP 64 voices + 256-slot DSP: {:.0} ns / sample ({:.2} us), size_of Xp = {} bytes (checksum {acc})",
        el.as_nanos() as f64 / n as f64,
        el.as_nanos() as f64 / n as f64 / 1000.0,
        core::mem::size_of::<Xp>()
    );
    let running = xp.voices.iter().filter(|v| v.phase == VoicePhase::Running).count();
    println!("running voices: {running}");
    assert_eq!(running, 64);
}


// ---------------------------------------------------------------------------------------------
// 빠른 길 = 풀이 길 (비트까지)
// ---------------------------------------------------------------------------------------------

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        // xorshift64*
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    /// 부호 있는 `bits` 비트 값
    fn signed(&mut self, bits: u32) -> i64 {
        (self.next() as i64) >> (64 - bits)
    }
}

/// 무작위 프로그램·상태·믹서 보내기로 `step`(빠른 길)과 `step_reference`(풀이 길)를 여러 프레임 돌려 모든 상태가 같은지 본다.
#[test]
fn fast_frame_matches_reference_on_random_programs() {
    for seed in 1..=400u64 {
        let mut rng = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
        let mut a = new_dsp();
        for slot in 0..288 {
            // 낱말을 흔한 명령 쪽으로 치우쳐 뽑는다: 입출력·ERAM 접두·곱 연산을 자주 넣는다
            let mut word = (rng.next() as u32) & 0x0fff_ffff;
            if rng.next().is_multiple_of(3) {
                word &= !(7 << 25);
            }
            if rng.next().is_multiple_of(3) {
                word &= !0x0180_0000;
            }
            a.write_pram(slot, word);
            a.write_cram(slot, rng.next() as u16);
        }
        let s = &mut a.state;
        let r = &mut s.r;
        r.accumulator = rng.signed(29);
        r.iram_read_latch = rng.signed(24);
        r.multiply_result_latch = rng.signed(29);
        r.multiply_feedback_latch = rng.signed(24);
        r.eram_read_latch = rng.signed(24);
        r.eram_pending_write_value = rng.signed(24);
        r.iram3_parameter_latch = rng.next() as u16;
        r.eram_prefix_pending = (rng.next() & 1) as u8;
        r.eram_pending_write = (rng.next() & 1) as u8;
        r.eram_offset_high = (rng.next() & 0x7f) as u8;
        r.iram_sel_phase = (rng.next() & 1) as u8;
        r.eram_pos = (rng.next() & 0xffff) as u32;
        r.serial_input_node = [rng.signed(24), rng.signed(24)];
        r.serial_input_count = [(rng.next() % 33) as u32, (rng.next() % 33) as u32];
        for words in r.serial_input.iter_mut() {
            for w in words.iter_mut() {
                *w = rng.signed(24) as i32;
            }
        }
        r.output_pins = (rng.next() & 7) as u8;
        for p in r.pending_eram_reads.iter_mut() {
            if rng.next() & 1 == 0 {
                *p = super::dsp::PendingEramRead { countdown: (rng.next() % 3) as i32, value: rng.signed(24) as i32 };
            }
        }
        for page in s.iram.iter_mut().take(2) {
            for v in page.iter_mut() {
                *v = (rng.next() as u32) & 0xff_ffff;
            }
        }
        for v in s.iram[2].iter_mut() {
            *v = (rng.next() as u32) & 0x03ff_ffff;
        }
        for v in s.eram.iter_mut() {
            *v = (rng.next() as u32) & 0xff_ffff;
        }
        let mut b = a.clone();

        let mut frame: MixerFrame = [[MixerSend { destination: 0, contribution: 0 }; 4]; 64];
        for _ in 0..4 {
            for sends in frame.iter_mut() {
                for send in sends.iter_mut() {
                    let contribution = match rng.next() % 4 {
                        0 => 0,
                        1 => rng.signed(20),
                        _ => rng.signed(26),
                    };
                    *send = MixerSend { destination: (rng.next() % 70) as usize, contribution };
                }
            }
            let slots = match rng.next() % 4 {
                0 => 256,
                1 => (rng.next() % 257) as usize,
                _ => 4 * (1 + (rng.next() % 64) as usize),
            };
            let request = StepRequest {
                execute_program: !rng.next().is_multiple_of(8),
                serial_input_enabled: !rng.next().is_multiple_of(4),
                serial_audio0_config: rng.next() as u16,
                serial_audio1_config: rng.next() as u16,
                serial_output_enabled: !rng.next().is_multiple_of(4),
                execution_slots: slots,
            };
            let mixer = if rng.next().is_multiple_of(5) { None } else { Some(&frame) };
            a.begin_mixer_frame();
            b.begin_mixer_frame();
            a.step(&request, mixer);
            b.step_reference(&request, mixer);
            assert!(a.state.r == b.state.r, "seed {seed}: 레지스터가 다르다");
            assert!(a.state.iram == b.state.iram, "seed {seed}: IRAM");
            assert!(a.state.eram[..] == b.state.eram[..], "seed {seed}: ERAM");
        }
    }
}

/// 전부 0 인 처음 상태의 미리 푼 값은 0 낱말·0 계수를 푼 것과 같다 (`Dsp::new` 가 상수로 만든다)
#[test]
fn zero_pre_decode_matches_decode_of_zero() {
    assert_eq!(super::dsp::Pre::ZERO, super::dsp::Pre::decode(0, 0));
}

/// 쓰기로 바꾼 낱말은 미리 푼 값에도 반영되어 (낱말 쓰기 → 다시 0 쓰기) 칩 리셋과 같은 모습이 된다
#[test]
fn predecode_follows_writes_and_clear() {
    let mut d = new_dsp();
    d.write_pram(5, 0x0f);
    d.write_cram(5, 7);
    assert_ne!(d.pre_for_test(5), super::dsp::Pre::ZERO);
    d.write_pram(5, 0);
    d.write_cram(5, 0);
    assert_eq!(d.pre_for_test(5), super::dsp::Pre::ZERO);
    d.write_pram(9, 0x1234);
    d.clear();
    assert_eq!(d.pre_for_test(9), super::dsp::Pre::ZERO);
}

/// 무작위 DSP 하나 (이은 두 칩 시험용): A 줄 내기(ioCtrl 1)와 SDIA 읽기(op 0x0c)를 자주 넣는다
fn random_linked_dsp(rng: &mut Rng) -> Box<Dsp> {
    let mut a = new_dsp();
    for slot in 0..288 {
        let mut word = (rng.next() as u32) & 0x0fff_ffff;
        match rng.next() % 6 {
            0 => word = (word & !(7 << 25)) | (1 << 25),
            1 => word = (word & !0x3f) | 0x0c,
            2 => word &= !(7 << 25),
            _ => {}
        }
        if rng.next().is_multiple_of(3) {
            word &= !0x0180_0000;
        }
        a.write_pram(slot, word);
        a.write_cram(slot, rng.next() as u16);
    }
    let s = &mut a.state;
    let r = &mut s.r;
    r.accumulator = rng.signed(29);
    r.iram_read_latch = rng.signed(24);
    r.multiply_result_latch = rng.signed(29);
    r.multiply_feedback_latch = rng.signed(24);
    r.eram_read_latch = rng.signed(24);
    r.iram_sel_phase = (rng.next() & 1) as u8;
    r.eram_pos = (rng.next() & 0xffff) as u32;
    r.serial_input_node = [rng.signed(24), rng.signed(24)];
    r.serial_input_count = [(rng.next() % 33) as u32, (rng.next() % 33) as u32];
    for words in r.serial_input.iter_mut() {
        for w in words.iter_mut() {
            *w = rng.signed(24) as i32;
        }
    }
    for page in s.iram.iter_mut().take(2) {
        for v in page.iter_mut() {
            *v = (rng.next() as u32) & 0xff_ffff;
        }
    }
    for v in s.iram[2].iter_mut() {
        *v = (rng.next() as u32) & 0x03ff_ffff;
    }
    for v in s.eram.iter_mut().take(4096) {
        *v = (rng.next() as u32) & 0xff_ffff;
    }
    a
}

fn random_frame(rng: &mut Rng) -> MixerFrame {
    let mut frame: MixerFrame = [[MixerSend { destination: 0, contribution: 0 }; 4]; 64];
    for sends in frame.iter_mut() {
        for send in sends.iter_mut() {
            let contribution = if rng.next().is_multiple_of(3) { 0 } else { rng.signed(24) };
            *send = MixerSend { destination: (rng.next() % 70) as usize, contribution };
        }
    }
    frame
}

fn random_link_request(rng: &mut Rng) -> StepRequest {
    let slots = match rng.next() % 4 {
        0 => 256,
        1 => (rng.next() % 257) as usize,
        _ => 4 * (1 + (rng.next() % 64) as usize),
    };
    StepRequest {
        execute_program: !rng.next().is_multiple_of(8),
        serial_input_enabled: !rng.next().is_multiple_of(4),
        serial_audio0_config: rng.next() as u16,
        serial_audio1_config: rng.next() as u16,
        serial_output_enabled: !rng.next().is_multiple_of(4),
        execution_slots: slots,
    }
}

fn same_dsp(x: &Dsp, y: &Dsp) -> bool {
    x.state.r == y.state.r && x.state.iram == y.state.iram && x.state.eram[..] == y.state.eram[..]
}

/// 이은 두 칩: 빠른 길(혼자 번갈아)·두 스레드 길이 풀이 길(한 칸씩 나란히)과 비트까지 같다
#[test]
fn linked_fast_and_threaded_match_reference_on_random_programs() {
    for seed in 1..=150u64 {
        let mut rng = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
        let a0 = random_linked_dsp(&mut rng);
        let b0 = random_linked_dsp(&mut rng);
        let (mut ra, mut rb) = (a0.clone(), b0.clone());
        let (mut fa, mut fb) = (a0.clone(), b0.clone());
        let (mut ta, mut tb) = (a0, b0);
        let board = super::dsp::LinkBoard::new();
        for _ in 0..4 {
            let (fra, frb) = (random_frame(&mut rng), random_frame(&mut rng));
            let (qa, qb) = (random_link_request(&mut rng), random_link_request(&mut rng));
            let ma = if rng.next().is_multiple_of(5) { None } else { Some(&fra) };
            let mb = if rng.next().is_multiple_of(5) { None } else { Some(&frb) };
            for d in [&mut ra, &mut rb, &mut fa, &mut fb, &mut ta, &mut tb] {
                d.begin_mixer_frame();
            }
            Dsp::step_linked_reference(&mut ra, &qa, ma, &mut rb, &qb, mb);
            Dsp::step_linked(&mut fa, &qa, ma, &mut fb, &qb, mb);
            board.clear();
            let (ha, hb) = std::thread::scope(|s| {
                let ta = &mut ta;
                let j = s.spawn(|| ta.linked_half(&qa, ma, &board, 0));
                let hb = tb.linked_half(&qb, mb, &board, 1);
                (j.join().unwrap(), hb)
            });
            Dsp::linked_half_finish(&mut ta, &ha, &mut tb, &hb, &board);
            assert!(same_dsp(&ra, &fa) && same_dsp(&rb, &fb), "seed {seed}: 빠른 길이 다르다");
            assert!(same_dsp(&ra, &ta) && same_dsp(&rb, &tb), "seed {seed}: 두 스레드 길이 다르다");
        }
    }
}
