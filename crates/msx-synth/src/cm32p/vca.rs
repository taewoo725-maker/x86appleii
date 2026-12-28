// made in Kim.T.W. 수정일 : 2026-12-10
//! CM-32P 출력단 VCA — 펌웨어가 PWM 으로 주는 음량 조절 전압(R63 82 kΩ · C89 0.1 µF 로 부드럽게 한 것)을 이득으로 바꿈.
//! gearmulator `88emu` 의 `analog/cmVca.h` 이식 (GPL-3.0).

/// PCM 쪽 VCA 의 작은 시작 전압 (255 분의 몇 칸)
pub const PCM_OFFSET_COUNTS: f32 = 3.79;
/// 매 표본(32 kHz) 따라가는 비율 = `1 - exp(-1 / (32000 × 82k × 0.1µ))` (float 로 계산한 값)
const ALPHA: f32 = 0.003_803_73;

/// 조절 전압 → 이득 (0~1)
#[inline]
pub fn gain(control: f32, offset_counts: f32) -> f32 {
    let offset = offset_counts / 255.0;
    ((control - offset) / (1.0 - offset)).clamp(0.0, 1.0)
}

/// 한 표본: PWM 듀티 `duty` 쪽으로 `control` 을 한 걸음 옮기고 이득을 돌려줌
#[inline]
pub fn process(control: &mut f32, duty: u8, offset_counts: f32) -> f32 {
    let target = 1.0 - f32::from(duty) / 255.0;
    *control += (target - *control) * ALPHA;
    gain(*control, offset_counts)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alpha_matches_formula() {
        let tc = 82e3_f64 * 0.1e-6;
        let a = 1.0 - (-1.0 / (32000.0 * tc)).exp();
        assert!((f64::from(ALPHA) - a).abs() < 1e-7);
    }

    #[test]
    fn full_duty_mutes_and_zero_duty_reaches_full() {
        let mut c = 0.5f32;
        for _ in 0..200_000 {
            process(&mut c, 255, PCM_OFFSET_COUNTS);
        }
        assert_eq!(gain(c, PCM_OFFSET_COUNTS), 0.0);
        for _ in 0..200_000 {
            process(&mut c, 0, PCM_OFFSET_COUNTS);
        }
        assert!(gain(c, PCM_OFFSET_COUNTS) > 0.999);
    }
}
