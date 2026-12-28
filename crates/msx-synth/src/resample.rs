// made in Kim.T.W. 수정일 : 2026-12-16
//! 롬 음원의 제 표본률 → 48 kHz 변환기 (SC-55 66207·64000 Hz 를 내리고, SC-88·SC-8820·SC-8850 32000 Hz 를 올림).
//!
//! 예전에는 이웃한 두 표본을 선을 그어 이었다(선형 보간). 그러면 내릴 때는 24 kHz 위 소리가 접혀 들리는 소리(앨리어싱)로,
//! 올릴 때는 16 kHz 위에 거울 소리(이미징)로 남는다. Nuked-SC55-P256 은 Speex 변환기를 쓴다.
//! 여기서는 Kaiser 창을 씌운 sinc 를 [`TAPS`] 칸·[`PHASES`] 단계 표로 만들어(다상 FIR) 두 이웃 단계 사이를 다시 선으로 잇는다.
//!
//! - 정수 계산만 한다(표 i16 Q15, 합은 i64) — 어느 PC 에서나 결과가 비트까지 같다.
//! - 표는 미리 만들어 코드에 넣어 두었다(`resample_tab.rs`, 표본률 66207·64000·32000). UEFI 판은 부동소수점을 소프트웨어로 해서
//!   켤 때 만들면 수백 ms 걸릴 수 있다(CLAUDE.md 1번) — 그래서 켤 때는 표를 고르기만 한다. 만드는 식은 시험(`tables_match_generator`)이 지킨다.
//! - 표본을 꺼내는 박자(`frac`·`step`)는 예전 그대로다 — 음원이 도는 걸음 수·MIDI 시각이 바뀌지 않는다. 바뀌는 것은 표본을 잇는 방법뿐.
//! - 늦음: [`TAPS`]/2 표본(SC-55 약 0.73 ms, 32 kHz 음원 약 1.5 ms). 계산량: 음원 하나에 코어의 약 0.4 % (개발 PC).
//! - 값이 모두 0 인 상태가 그대로 "빈 변환기"다(`Sc55::init_zeroed` 처럼 0 으로 채운 자리에 그대로 둘 수 있음). [`Resampler::design`] 이 표를 고른다.
//!   표가 없는 표본률이면 예전처럼 선형 보간으로 잇는다.

#[path = "resample_tab.rs"]
mod tab;

/// 표 한 줄의 칸 수 (창 너비, 들어오는 표본 기준). 2026-12-16 48 → 96: 48 칸이면 넘어가는 띠가 약 3.4 kHz 라
/// 32 kHz 음원의 14~16 kHz 가 88emu(MameHq)보다 7~28 dB 덜 나왔다 — 96 칸이면 −6 dB 점이 약 15.1 kHz
pub const TAPS: usize = 96;
#[cfg(test)]
const HALF: usize = TAPS / 2;
/// 한 표본 사이를 나눈 단계 수 (`frac` 의 위 8 비트)
pub const PHASES: usize = 256;
/// Kaiser 창 β (막힘 띠 약 -80 dB)
#[cfg(test)]
const BETA: f64 = 8.0;
/// 나가는 표본률
#[cfg(test)]
const OUT_HZ: f64 = 48_000.0;

/// `표[단계][칸]` — 단계 [`PHASES`] 는 다음 표본의 단계 0 과 같은 자리(이웃 단계 사이 잇기용)
pub type Table = [[i16; TAPS]; PHASES + 1];

/// 48 kHz 변환기 하나 (스테레오)
pub struct Resampler {
    /// 지난 표본들 (같은 값을 두 번 적어 창이 늘 한 덩어리로 보이게)
    hl: [i32; 2 * TAPS],
    hr: [i32; 2 * TAPS],
    /// 가장 새 표본 자리
    pos: usize,
    /// 고른 표: 0 = 없음(선형 보간), 1 = 66207 Hz, 2 = 64000 Hz, 3 = 32000 Hz
    which: u8,
}

impl Default for Resampler {
    fn default() -> Self {
        Self::new()
    }
}

impl core::fmt::Debug for Resampler {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Resampler").field("which", &self.which).finish_non_exhaustive()
    }
}

/// 표를 만드는 식 (시험·표 만들기에서만 — 실행 판은 미리 만든 `resample_tab.rs` 를 쓴다).
/// 거르는 곳(차단 주파수)은 내릴 때 24 kHz, 올릴 때 입력의 절반에서 막힘 띠가 시작하도록 잡는다.
#[cfg(test)]
fn make_table(in_hz: u32) -> std::boxed::Box<Table> {
    extern crate std;
    let mut t = std::boxed::Box::new([[0i16; TAPS]; PHASES + 1]);
    let fs = f64::from(in_hz);
    // Kaiser 창의 넘어가는 띠 너비 (Kaiser 공식: 칸 수 = (감쇠 - 7.95) / (14.36 · 띠 너비))
    let atten = BETA / 0.1102 + 8.7;
    let tw = (atten - 7.95) / (14.36 * TAPS as f64) * fs;
    let stop = if fs > OUT_HZ { OUT_HZ / 2.0 } else { fs / 2.0 };
    let fc = (stop - tw / 2.0) / fs; // 입력 표본 기준 차단 주파수 (한 표본당 주기)
    let i0b = bessel_i0(BETA);
    for p in 0..=PHASES {
        let mut h = [0f64; TAPS];
        let mut sum = 0f64;
        for (i, hv) in h.iter_mut().enumerate() {
            // 칸 i 의 표본(가장 오래된 것이 0)에서 나갈 자리까지의 거리 (표본 단위)
            let x = (HALF as f64 - 1.0 - i as f64) + p as f64 / PHASES as f64;
            let u = x / HALF as f64;
            let w = if u.abs() >= 1.0 { 0.0 } else { bessel_i0(BETA * sqrt(1.0 - u * u)) / i0b };
            *hv = 2.0 * fc * sinc(2.0 * fc * x) * w;
            sum += *hv;
        }
        // 칸들의 합이 정확히 1(Q15 32768)이 되게 — 낮은 소리 크기가 단계마다 같도록
        let mut isum = 0i32;
        let mut big = 0usize;
        for i in 0..TAPS {
            let q = round(h[i] / sum * 32768.0);
            t[p][i] = q as i16;
            isum += q;
            if h[i] > h[big] {
                big = i;
            }
        }
        t[p][big] = (i32::from(t[p][big]) + 32768 - isum) as i16;
    }
    t
}

impl Resampler {
    /// 빈 변환기 (모두 0 — 표 없음)
    pub const fn new() -> Self {
        Self { hl: [0; 2 * TAPS], hr: [0; 2 * TAPS], pos: 0, which: 0 }
    }

    /// 입력 표본률 `in_hz` 에 맞는 표를 고르고 지난 표본을 비운다 (계산 없음). 표가 없는 표본률이면 선형 보간.
    pub fn design(&mut self, in_hz: u32) {
        self.clear();
        self.which = match in_hz {
            66_207 => 1,
            64_000 => 2,
            32_000 => 3,
            _ => 0,
        };
    }

    fn table(&self) -> Option<&'static Table> {
        match self.which {
            1 => Some(&tab::T66207),
            2 => Some(&tab::T64000),
            3 => Some(&tab::T32000),
            _ => None,
        }
    }

    /// 지난 표본을 비운다 (표는 그대로)
    pub fn clear(&mut self) {
        self.hl = [0; 2 * TAPS];
        self.hr = [0; 2 * TAPS];
        self.pos = 0;
    }

    /// 들어오는 표본 하나
    #[inline]
    pub fn push(&mut self, l: i32, r: i32) {
        self.pos = if self.pos + 1 >= TAPS { 0 } else { self.pos + 1 };
        self.hl[self.pos] = l;
        self.hl[self.pos + TAPS] = l;
        self.hr[self.pos] = r;
        self.hr[self.pos + TAPS] = r;
    }

    /// 나가는 표본 하나: `frac` = 가장 새 두 표본 사이 자리(16.16 의 아래 16 비트, 예전 선형 보간의 `f` 와 같은 뜻).
    /// 실제로는 [`TAPS`]/2 - 1 표본 앞의 자리를 낸다(늦음). 값은 ±32767 로 자른다.
    #[inline]
    pub fn out(&self, frac: u32) -> (i32, i32) {
        let s = self.pos + 1;
        let Some(t) = self.table() else {
            // 표 없음: 예전 선형 보간 (가장 새 두 표본 사이)
            let f = i64::from(frac & 0xffff);
            let (pl, cl) = (i64::from(self.hl[s + TAPS - 2]), i64::from(self.hl[s + TAPS - 1]));
            let (pr, cr) = (i64::from(self.hr[s + TAPS - 2]), i64::from(self.hr[s + TAPS - 1]));
            return ((pl + (((cl - pl) * f) >> 16)) as i32, (pr + (((cr - pr) * f) >> 16)) as i32);
        };
        let p = ((frac >> 8) as usize).min(PHASES - 1);
        let w = i64::from(frac & 0xff);
        let (a, b) = (&t[p], &t[p + 1]);
        let (wl, wr) = (&self.hl[s..s + TAPS], &self.hr[s..s + TAPS]);
        let (mut la, mut lb, mut ra, mut rb) = (0i64, 0i64, 0i64, 0i64);
        for i in 0..TAPS {
            let (ca, cb) = (i64::from(a[i]), i64::from(b[i]));
            let (xl, xr) = (i64::from(wl[i]), i64::from(wr[i]));
            la += xl * ca;
            lb += xl * cb;
            ra += xr * ca;
            rb += xr * cb;
        }
        let l = la + (((lb - la) * w) >> 8);
        let r = ra + (((rb - ra) * w) >> 8);
        (((l + (1 << 14)) >> 15).clamp(-32767, 32767) as i32, ((r + (1 << 14)) >> 15).clamp(-32767, 32767) as i32)
    }
}

#[cfg(test)]
/// 반올림 (`f64::round` 는 core 에 없음)
fn round(x: f64) -> i32 {
    if x >= 0.0 { (x + 0.5) as i32 } else { -((-x + 0.5) as i32) }
}

#[cfg(test)]
/// sin(πx)/(πx)
fn sinc(x: f64) -> f64 {
    if x.abs() < 1e-12 {
        return 1.0;
    }
    let a = core::f64::consts::PI * x;
    sin(a) / a
}

#[cfg(test)]
/// sin (core 에 없음): -π..π 로 줄인 뒤 테일러 급수 (오차 1e-15 아래)
fn sin(x: f64) -> f64 {
    let tau = 2.0 * core::f64::consts::PI;
    let k = round(x / tau);
    let x = x - f64::from(k) * tau;
    let x2 = x * x;
    let (mut term, mut sum) = (x, x);
    let mut n = 1.0;
    while n < 40.0 {
        term *= -x2 / ((n + 1.0) * (n + 2.0));
        sum += term;
        n += 2.0;
    }
    sum
}

#[cfg(test)]
/// 제곱근 (core 에 없음): 뉴턴 방법
fn sqrt(x: f64) -> f64 {
    if x <= 0.0 {
        return 0.0;
    }
    let mut g = if x > 1.0 { x } else { 1.0 };
    for _ in 0..60 {
        g = 0.5 * (g + x / g);
    }
    g
}

#[cfg(test)]
/// 0 차 변형 베셀 함수 I0 (급수)
fn bessel_i0(x: f64) -> f64 {
    let (mut sum, mut term) = (1.0, 1.0);
    let q = x * x / 4.0;
    let mut k = 1.0;
    while k < 60.0 {
        term *= q / (k * k);
        sum += term;
        k += 1.0;
    }
    sum
}

#[cfg(test)]
mod tests {
    use super::*;
    extern crate std;
    use std::vec::Vec;

    /// 입력 표본률 `in_hz` 의 사인파(주파수 `f`, 크기 16000)를 예전 박자(16.16 `step`)로 48 kHz 로 바꾼 결과
    fn run(in_hz: u32, f: f64, n_out: usize) -> Vec<i32> {
        let mut rs = std::boxed::Box::new(Resampler::new());
        rs.design(in_hz);
        let step = ((u64::from(in_hz) << 16) / 48_000) as u32;
        let (mut frac, mut k) = (0u32, 0u64);
        let mut out = Vec::new();
        for _ in 0..n_out {
            frac += step;
            while frac >= 0x10000 {
                frac -= 0x10000;
                let x = round(16000.0 * sin(2.0 * core::f64::consts::PI * f * k as f64 / f64::from(in_hz)));
                rs.push(x, -x);
                k += 1;
            }
            out.push(rs.out(frac).0);
        }
        out
    }

    /// 결과에서 주파수 `f` 성분의 크기 (앞쪽 2000 표본은 버림)
    fn level(y: &[i32], f: f64) -> f64 {
        let y = &y[2000..];
        let (mut c, mut s) = (0f64, 0f64);
        for (i, &v) in y.iter().enumerate() {
            let a = 2.0 * core::f64::consts::PI * f * i as f64 / 48_000.0;
            c += f64::from(v) * sin(a + core::f64::consts::PI / 2.0);
            s += f64::from(v) * sin(a);
        }
        2.0 * sqrt(c * c + s * s) / y.len() as f64
    }

    fn db(x: f64) -> f64 {
        // 20·log10(x / 16000): log 이 core 에 없어 시험에서만 std 를 씀
        20.0 * (x / 16000.0).max(1e-12).log10()
    }

    #[test]
    fn dc_gain_is_exact_in_every_phase() {
        for hz in [66_207u32, 64_000, 32_000] {
            let mut rs = std::boxed::Box::new(Resampler::new());
            rs.design(hz);
            let t = rs.table().unwrap();
            for (p, row) in t.iter().enumerate() {
                let s: i32 = row.iter().map(|&c| i32::from(c)).sum();
                assert_eq!(s, 32768, "{hz} 단계 {p}");
            }
            for _ in 0..TAPS {
                rs.push(1234, -777);
            }
            for f in [0u32, 0x4000, 0x8000, 0xffff] {
                assert_eq!(rs.out(f), (1234, -777));
            }
        }
    }

    /// 들리는 소리는 그대로(1 kHz·10 kHz ±0.1 dB), 접히는 소리(SC-55 의 26~30 kHz)·거울 소리(32 kHz 음원의 1~14 kHz 를 올릴 때 생기는 18~31 kHz)는 크게 깎인다.
    #[test]
    fn passband_flat_and_aliases_removed() {
        for hz in [66_207u32, 64_000] {
            for f in [1000.0, 10_000.0] {
                let g = db(level(&run(hz, f, 24_000), f));
                assert!(g.abs() < 0.1, "{hz} Hz 입력, {f} Hz: {g:.3} dB");
            }
            // 30 kHz 는 48 kHz 로 내리면 18 kHz 로 접힌다: 예전 선형 보간은 이것이 크게 남았다
            let a = db(level(&run(hz, 30_000.0, 24_000), 18_000.0));
            assert!(a < -60.0, "{hz} Hz: 30 kHz 접힘 {a:.1} dB");
        }
        // 32 kHz 음원: 10 kHz 를 올리면 거울 소리가 22 kHz(= 32 - 10)에 생긴다
        let y = run(32_000, 10_000.0, 24_000);
        let g = db(level(&y, 10_000.0));
        assert!(g.abs() < 0.1, "32 kHz 입력 10 kHz: {g:.3} dB");
        let img = db(level(&y, 22_000.0));
        assert!(img < -60.0, "32 kHz 입력 거울 소리 {img:.1} dB");
        // 32 kHz 음원의 고음 끝: 88emu(MameHq) 는 16 kHz 까지 평평 — 14 kHz 는 거의 그대로 나와야 한다 (48 칸 때는 약 −7 dB)
        let hi = db(level(&run(32_000, 14_000.0, 24_000), 14_000.0));
        assert!(hi > -1.0, "32 kHz 입력 14 kHz: {hi:.2} dB");
    }

    /// 미리 만든 표(`resample_tab.rs`)가 만드는 식과 같다 — 식을 바꾸면 `write_tables` 로 다시 만들 것
    #[test]
    fn tables_match_generator() {
        for (hz, t) in [(66_207u32, &tab::T66207), (64_000, &tab::T64000), (32_000, &tab::T32000)] {
            assert!(*make_table(hz) == *t, "{hz} Hz 표가 식과 다름 — `cargo test -p msx-synth write_tables -- --ignored`");
        }
    }

    /// 표 파일을 다시 만든다 (`cargo test --release -p msx-synth write_tables -- --ignored`)
    #[test]
    #[ignore]
    fn write_tables() {
        use std::fmt::Write as _;
        let mut o = std::string::String::new();
        o.push_str("// made in Kim.T.W. 수정일 : 2026-12-16\n");
        o.push_str("//! 48 kHz 변환기 표 — `resample.rs` 의 시험 `write_tables` 가 만든 것 (손으로 고치지 말 것). Kaiser 창 sinc, 96 칸 × 257 단계, Q15.\n\n");
        o.push_str("use super::Table;\n");
        for (name, hz) in [("T66207", 66_207u32), ("T64000", 64_000), ("T32000", 32_000)] {
            let t = make_table(hz);
            writeln!(o, "\n/// 입력 {hz} Hz → 48000 Hz").unwrap();
            writeln!(o, "#[rustfmt::skip]\npub static {name}: Table = [").unwrap();
            for row in t.iter() {
                o.push_str("    [");
                for (i, c) in row.iter().enumerate() {
                    if i > 0 {
                        o.push(',');
                    }
                    write!(o, "{c}").unwrap();
                }
                o.push_str("],\n");
            }
            o.push_str("];\n");
        }
        std::fs::write(concat!(env!("CARGO_MANIFEST_DIR"), "/src/resample_tab.rs"), o).unwrap();
    }

    /// 계산량 (참고, `cargo test --release -p msx-synth resample_speed -- --ignored --nocapture`): 48 kHz 스테레오 1 초를 만드는 데 드는 시간
    #[test]
    #[ignore]
    fn resample_speed() {
        let mut rs = std::boxed::Box::new(Resampler::new());
        rs.design(66_207);
        let step = ((66_207u64 << 16) / 48_000) as u32;
        let (mut frac, mut acc, mut k) = (0u32, 0i64, 0i32);
        let t = std::time::Instant::now();
        for _ in 0..48_000 * 20 {
            frac += step;
            while frac >= 0x10000 {
                frac -= 0x10000;
                k = k.wrapping_mul(1103515245).wrapping_add(12345);
                rs.push(k >> 17, -(k >> 17));
            }
            let (l, r) = rs.out(frac);
            acc += i64::from(l ^ r);
        }
        let per_sec = t.elapsed().as_secs_f64() / 20.0;
        std::println!("resample 66207->48000: 1 초 소리에 {:.3} ms (코어의 {:.2} %) [{acc}]", per_sec * 1000.0, per_sec * 100.0);
        let t = std::time::Instant::now();
        let _ = std::hint::black_box(make_table(32_000));
        std::println!("표 만들기 {:.2} ms", t.elapsed().as_secs_f64() * 1000.0);
    }

    /// 0 으로 채운 자리 = 빈 변환기 (껍데기가 0 으로 채워 두는 음원에 넣을 수 있게)
    #[test]
    fn zeroed_is_empty() {
        let rs = std::boxed::Box::new(Resampler::new());
        assert_eq!(rs.which, 0);
        assert_eq!(rs.out(0x8000), (0, 0));
    }
}
