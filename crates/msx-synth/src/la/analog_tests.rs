// made in Kim.T.W. 수정일 : 2026-12-16
//! 정수 FIR 표의 주파수 응답이 원본 회로(256 kHz 필터 + 32 kHz 붙들기)의 계산값과 같은가.

use super::analog::{Analog, Circuit};

/// 32 kHz 사인파를 넣고 48 kHz 출력에서 같은 주파수의 크기를 잰다 (왼쪽, 입력 크기에 대한 비)
fn gain(circuit: Circuit, f: f64) -> f64 {
    const AMP: f64 = 8000.0 * 256.0;
    let mut a = Analog::new(circuit);
    let mut n = 0u32;
    let mut next = || {
        let v = (AMP * (std::f64::consts::TAU * f * f64::from(n) / 32000.0).sin()).round() as i32;
        n += 1;
        (v, v)
    };
    // 직류 차단이 자리 잡을 때까지 2 초 버리고 1 초를 잰다
    for _ in 0..96000 {
        a.render(&mut next);
    }
    let (mut re, mut im) = (0.0, 0.0);
    for m in 0..48000 {
        let v = f64::from(a.render(&mut next).0);
        let w = std::f64::consts::TAU * f * f64::from(m) / 48000.0;
        re += v * w.cos();
        im += v * w.sin();
    }
    (re * re + im * im).sqrt() * 2.0 / 48000.0 / (AMP / 256.0)
}

#[test]
fn response_matches_the_circuit() {
    // (Hz, CM-32L 출력단, CM-64 의 PCM 쪽) — coeffs.txt 로 계산한 값
    const WANT: [(f64, f64, f64); 6] = [
        (200.0, 1.676301, 3.301421),
        (1000.0, 1.680548, 3.297632),
        (5000.0, 1.788838, 3.168316),
        (9000.0, 2.058065, 2.856918),
        (13000.0, 2.230056, 2.552509),
        (15000.0, 1.912187, 1.841538),
    ];
    let db = |a: f64, b: f64| 20.0 * (a / b).log10();
    for (f, la, pcm) in WANT {
        let (a, b) = (db(gain(Circuit::La, f), la), db(gain(Circuit::Cm64Pcm, f), pcm));
        let flat = db(gain(Circuit::Flat, f), 1.676301);
        eprintln!("{f:>7} Hz: LA {a:+.3} dB, PCM {b:+.3} dB, 회로 없음 {flat:+.3} dB");
        assert!(a.abs() < 0.15 && b.abs() < 0.15 && flat.abs() < 0.15, "{f} Hz");
    }
}
