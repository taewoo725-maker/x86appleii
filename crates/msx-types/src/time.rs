// made in Kim.T.W. 수정일 : 2026-11-28
//! 시간: Z80 클럭 수 [`Cycles`], TSC 눈금 [`Ticks`], 소리 표본 수 [`Samples`].
//!
//! 지금 코드에서의 모습(P3-1 조사, 2026-11-28):
//! - Z80 시각은 `now: u64`(msx-core 51곳·msx-audio 4곳·shell 12곳), `cycles: u64`(msx-core 12곳), `frame_start`·`line_start`·`vdp_busy_until` 같은 `u64` 필드,
//!   칩의 `sync(now: u64)`·`reset(now: u64)`(PSG·SN76489), 경과 시간 `sync(el: u64)`(FM Towns 칩·Makoto).
//! - 다른 클럭으로 바꾸는 곱셈·나눗셈 `el * MK_CLOCK / MSX_HZ`(spcart), `(now - frame_start) * 48_000 / 3_579_545`(msx.rs 믹서),
//!   `now.saturating_sub(since) * PIT_HZ / CPU_HZ`·`(ticks * CPU_HZ).div_ceil(PIT_HZ)`(pit), `u64::from(ns) * 3_579_545 / 48_000`(sn76489).
//! - 감아 도는 뺄셈 `now.wrapping_sub(self.mouse_t)`(msx-core 10곳·shell 17곳).
//! - `3_579_545` 상수가 msx-core 15곳·msx-audio 21곳·shell 6곳에 흩어져 있고(`Z80_HZ`·`CPU_HZ`·`MSX_HZ` 세 이름), `48_000` 이 msx-core 19곳·msx-audio 18곳·msx-synth 14곳.
//! - TSC 는 hal(`tsc_calibrate`·`tsc_skew`, 49곳)·io-usb(27곳)·usb-host(12곳)·셸 프레임 시간에서 맨 `u64`.

/// MSX Z80 클럭 (3.579545 MHz, NTSC 색 부반송파). 지금 `Z80_HZ`(rtc)·`CPU_HZ`(pit)·`MSX_HZ`(msx·spcart)로 흩어진 값
pub const MSX_CLOCK_HZ: u64 = 3_579_545;
/// 에뮬 소리 표본률 (48 kHz). 지금 `psg::RATE` 와 맨 `48_000`
pub const SAMPLE_RATE_HZ: u32 = 48_000;

newtype! {
    /// Z80 클럭 수 (3.579545 MHz 단위). 기계 시각(`Ctx::now`, `Z80::cycles`)과 두 시각의 차(경과 클럭) 모두 이것.
    /// 시각 − 시각 = 경과 클럭, 시각 + 경과 클럭 = 시각 — 같은 타입이라 지금 `u64` 산술을 그대로 옮길 수 있다.
    Cycles(u64)
}
arith!(Cycles);

newtype! {
    /// TSC 눈금 수 (`rdtsc`, 기계마다 주파수가 다름 — hal 의 `tsc_calibrate` 가 잰 Hz). 셸·hal·USB 의 실제 시간. Z80 [`Cycles`] 와 섞이지 않는다.
    Ticks(u64)
}
arith!(Ticks);

newtype! {
    /// 소리 표본 수 (한 채널 기준, 보통 [`SAMPLE_RATE_HZ`]). 칩의 `run_samples(n: u32)`·SN76489 `ns: u32` 와 같은 폭.
    Samples(u32)
}
arith!(Samples);

/// `v * num / den` (u64 곱셈 그대로 — 지금 코드의 식과 넘침까지 같다). `den == 0` 이면 0 (panic 금지)
#[inline]
const fn mul_div(v: u64, num: u64, den: u64) -> u64 {
    match (v * num).checked_div(den) {
        Some(q) => q,
        None => 0,
    }
}

impl Cycles {
    /// 다른 클럭으로 바꾼 값 `self * num / den` (예: Makoto `el * MK_CLOCK / MSX_HZ` → `el.mul_div(MK_CLOCK, MSX_CLOCK_HZ)`).
    /// 곱셈은 지금 코드처럼 u64 그대로(넘침 동작 같음). `den == 0` 이면 0
    #[inline]
    pub const fn mul_div(self, num: u64, den: u64) -> u64 {
        mul_div(self.0, num, den)
    }

    /// `n` 번 다른 클럭의 눈금이 지나는 데 드는 Z80 클럭, 올림 (`(n * MSX_CLOCK_HZ).div_ceil(hz)` — pit 의 `cycles_for`). `hz == 0` 이면 0
    #[inline]
    pub const fn from_ticks_of_ceil(n: u64, hz: u64) -> Self {
        if hz == 0 { Self(0) } else { Self((n * MSX_CLOCK_HZ).div_ceil(hz)) }
    }

    /// 다 지난 초 (`self / MSX_CLOCK_HZ` — rtc 의 경과 초)
    #[inline]
    pub const fn whole_secs(self) -> u64 {
        self.0 / MSX_CLOCK_HZ
    }

    /// 초 → Z80 클럭 (`s * MSX_CLOCK_HZ`, rtc 의 `10 * Z80_HZ`)
    #[inline]
    pub const fn from_secs(s: u64) -> Self {
        Self(s * MSX_CLOCK_HZ)
    }
}

impl Ticks {
    /// 다른 단위로 바꾼 값 `self * num / den` (예: 마이크로초 = `t.mul_div(1_000_000, tsc_hz)`). `den == 0` 이면 0
    #[inline]
    pub const fn mul_div(self, num: u64, den: u64) -> u64 {
        mul_div(self.0, num, den)
    }
}

impl Samples {
    /// 경과 Z80 클럭 → 표본 수 (`c * rate_hz / MSX_CLOCK_HZ`, 내림 — msx.rs 믹서의 `(now - frame_start) * 48_000 / 3_579_545`).
    /// u32 를 넘으면 `u32::MAX` 에서 멈춘다(지금 코드는 곧바로 버퍼 길이로 `min` 하므로 결과 같음)
    #[inline]
    pub fn from_cycles(c: Cycles, rate_hz: u32) -> Self {
        let n = c.mul_div(u64::from(rate_hz), MSX_CLOCK_HZ);
        Self(u32::try_from(n).unwrap_or(u32::MAX))
    }

    /// 표본 수 → 그동안의 Z80 클럭 (`n * MSX_CLOCK_HZ / rate_hz`, 내림 — sn76489 의 `u64::from(ns) * 3_579_545 / 48_000`). `rate_hz == 0` 이면 0
    #[inline]
    pub fn to_cycles(self, rate_hz: u32) -> Cycles {
        Cycles(mul_div(u64::from(self.0), MSX_CLOCK_HZ, u64::from(rate_hz)))
    }

    /// 버퍼 길이·첨자로 쓸 수 (`usize` 가 32 비트 이상인 타깃만 — x86_64·UEFI 둘 다 64 비트라 잘림 없음)
    #[inline]
    pub fn len(self) -> usize {
        usize::try_from(self.0).unwrap_or(usize::MAX)
    }

    /// 0 개인가
    #[inline]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }
}

/// 버퍼 길이(`out.len()`)에서 — u32 를 넘으면 잘리므로 `TryFrom`
impl TryFrom<usize> for Samples {
    type Error = core::num::TryFromIntError;
    #[inline]
    fn try_from(n: usize) -> Result<Self, Self::Error> {
        u32::try_from(n).map(Self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cycles_arith_is_u64_arith() {
        let a = Cycles::new(1000);
        let b = Cycles::from(250u64);
        assert_eq!((a + b).get(), 1250);
        assert_eq!((a - b).get(), 750);
        let mut c = a;
        c += b;
        c -= Cycles::new(50);
        assert_eq!(u64::from(c), 1200);
        assert!(b < a && a >= a && Cycles::ZERO < b && Cycles::default() == Cycles::ZERO);
        assert_eq!(a.min(b), b);
        assert_eq!(b.wrapping_sub(a).get(), 250u64.wrapping_sub(1000));
        assert_eq!(b.saturating_sub(a), Cycles::ZERO);
        assert_eq!(b.checked_sub(a), None);
        assert_eq!(a.checked_sub(b), Some(Cycles::new(750)));
        assert_eq!(Cycles::MAX.saturating_add(a), Cycles::MAX);
        assert_eq!(Cycles::MAX.checked_add(a), None);
        assert_eq!(Cycles::MAX.wrapping_add(Cycles::new(1)), Cycles::ZERO);
        // 스케줄러의 "예약 없음" = u64::MAX
        assert_eq!(Cycles::MAX.get(), u64::MAX);
    }

    #[test]
    fn cycles_clock_conversion_matches_current_code() {
        const MK_CLOCK: u64 = 8_000_000;
        const PIT_HZ: u64 = 1_996_800;
        for el in [0u64, 1, 59_659, 3_579_545, 123_456_789] {
            // spcart: el * MK_CLOCK / MSX_HZ
            assert_eq!(Cycles::new(el).mul_div(MK_CLOCK, MSX_CLOCK_HZ), el * MK_CLOCK / 3_579_545);
            // pit: (ticks * CPU_HZ).div_ceil(PIT_HZ)
            assert_eq!(Cycles::from_ticks_of_ceil(el, PIT_HZ).get(), (el * 3_579_545).div_ceil(PIT_HZ));
            // rtc: el / Z80_HZ
            assert_eq!(Cycles::new(el).whole_secs(), el / 3_579_545);
        }
        assert_eq!(Cycles::from_secs(10).get(), 10 * 3_579_545);
        assert_eq!(Cycles::new(5).mul_div(7, 0), 0);
        assert_eq!(Cycles::from_ticks_of_ceil(5, 0), Cycles::ZERO);
    }

    #[test]
    fn ticks_are_their_own_unit() {
        let t0 = Ticks::new(1_000);
        let t1 = Ticks::new(3_001_000);
        let d = t1 - t0;
        assert_eq!(d.get(), 3_000_000);
        // 3 GHz TSC 에서 1 ms
        assert_eq!(d.mul_div(1_000_000, 3_000_000_000), 1_000);
        assert_eq!(t0.wrapping_sub(t1).get(), 1_000u64.wrapping_sub(3_001_000));
        assert!(t0 < t1);
    }

    #[test]
    fn samples_cycles_round_trip_matches_current_code() {
        // msx.rs 믹서: (now - frame_start) * 48_000 / 3_579_545
        for el in [0u64, 74, 59_659, 59_736, 71_590, 3_579_545] {
            let s = Samples::from_cycles(Cycles::new(el), SAMPLE_RATE_HZ);
            assert_eq!(u64::from(s.get()), el * 48_000 / 3_579_545);
        }
        // sn76489: u64::from(ns) * 3_579_545 / 48_000
        for ns in [0u32, 1, 800, 1200, 48_000] {
            assert_eq!(Samples::new(ns).to_cycles(SAMPLE_RATE_HZ).get(), u64::from(ns) * 3_579_545 / 48_000);
        }
        assert_eq!(Samples::new(3).to_cycles(0), Cycles::ZERO);
        // 넘치면 u32::MAX 에서 멈춤
        assert_eq!(Samples::from_cycles(Cycles::new(u64::MAX / 48_000), SAMPLE_RATE_HZ), Samples::MAX);
    }

    #[test]
    fn samples_len_and_try_from() {
        let s = Samples::new(800);
        assert_eq!(s.len(), 800);
        assert!(!s.is_empty() && Samples::ZERO.is_empty());
        assert_eq!(Samples::try_from(1200usize), Ok(Samples::new(1200)));
        assert!(Samples::try_from(usize::MAX).is_err());
        assert_eq!((s + Samples::new(400)).get(), 1200);
        assert_eq!(Samples::new(100).saturating_sub(s), Samples::ZERO);
    }

    #[test]
    fn repr_transparent_sizes() {
        use core::mem::size_of;
        assert_eq!(size_of::<Cycles>(), 8);
        assert_eq!(size_of::<Ticks>(), 8);
        assert_eq!(size_of::<Samples>(), 4);
        assert_eq!(size_of::<Option<Cycles>>(), size_of::<Option<u64>>());
    }
}
