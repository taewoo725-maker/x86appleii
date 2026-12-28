// made in Kim.T.W. 수정일 : 2026-11-28
//! `gunzip` 시험: 9.0.23 `gz_inflate`(`tools/mvsnd_ref/gz_ref.c`)와 같은 자료·같은 변형(자르기·비트 뒤집기·버퍼 크기)에서 같은 결과 줄(반환 코드·길이·해시)을 내는가 + 원본과 바이트 일치.
use super::*;

static FILES: [(&str, &[u8]); 7] = [
    ("empty.gz", include_bytes!("../../testdata/gz/empty.gz")),
    ("fixed.gz", include_bytes!("../../testdata/gz/fixed.gz")),
    ("text.gz", include_bytes!("../../testdata/gz/text.gz")),
    ("rand.gz", include_bytes!("../../testdata/gz/rand.gz")),
    ("zeros.gz", include_bytes!("../../testdata/gz/zeros.gz")),
    ("fields.gz", include_bytes!("../../testdata/gz/fields.gz")),
    ("multi.gz", include_bytes!("../../testdata/gz/multi.gz")),
];

fn fnv(b: &[u8]) -> u32 {
    let mut h = 2_166_136_261u32;
    for &x in b {
        h ^= u32::from(x);
        h = h.wrapping_mul(16_777_619);
    }
    h
}

fn one(lines: &mut Vec<String>, name: &str, var: &str, src: &[u8], cap: usize) {
    let mut out = std::vec![0xAAu8; cap.max(1)];
    let r = gunzip(src, &mut out[..cap]);
    let (rc, len, hash) = match r {
        Ok(n) => (0, n, fnv(&out[..n])),
        Err(e) => (e.code(), 0, 0),
    };
    lines.push(format!("{name} {var} rc {rc} len {len} hash {hash:08x}"));
}

#[test]
fn same_as_c_gz_inflate() {
    let expect = include_str!("../../testdata/gz_expected.txt");
    let mut lines: Vec<String> = Vec::new();
    for (name, src) in FILES {
        let n = src.len() as u32;
        let isz = if n >= 4 { u32::from_le_bytes([src[n as usize - 4], src[n as usize - 3], src[n as usize - 2], src[n as usize - 1]]) } else { 0 };
        one(&mut lines, name, "full", src, 1_000_000);
        one(&mut lines, name, "cap=isize", src, isz as usize);
        one(&mut lines, name, "cap=isize-1", src, if isz != 0 { isz - 1 } else { 0 } as usize);
        one(&mut lines, name, "cap=isize/2", src, (isz / 2) as usize);
        let cuts = [0, 10, 17, 18, n / 2, n.saturating_sub(8), n.saturating_sub(1)];
        for c in cuts {
            one(&mut lines, name, &format!("cut{c}"), &src[..c as usize], 1_000_000);
        }
        let flips = [3, 10, 12, 14, 20, n / 3, n / 2, n.saturating_sub(12), n.saturating_sub(6)];
        for f in flips {
            if f >= n {
                continue;
            }
            for b in (0..8).step_by(3) {
                let mut m = src.to_vec();
                m[f as usize] ^= 1u8 << b;
                one(&mut lines, name, &format!("flip{f}.{b}"), &m, 1_000_000);
            }
        }
        let mut m = src.to_vec();
        if n >= 4 {
            let l = m.len();
            m[l - 4] = 10;
            m[l - 3] = 0;
            m[l - 2] = 0;
            m[l - 1] = 0;
        }
        one(&mut lines, name, "isize10", &m, 1_000_000);
    }
    let want: Vec<&str> = expect.lines().collect();
    assert_eq!(lines.len(), want.len());
    for (g, w) in lines.iter().zip(want) {
        assert_eq!(g, w);
    }
}

/// 풀린 내용이 실제 원본(파이썬이 만든 자료의 알려진 규칙)과 같은가
#[test]
fn decodes_known_content() {
    let mut out = std::vec![0u8; 400_000];
    let n = gunzip(FILES[4].1, &mut out).unwrap();
    assert_eq!(n, 300_000);
    assert!(out[..n].iter().all(|&b| b == 0));
    let n = gunzip(FILES[1].1, &mut out).unwrap();
    assert_eq!(&out[..n], b"abcabcabcabc hello hello");
    let n = gunzip(FILES[0].1, &mut out).unwrap();
    assert_eq!(n, 0);
    // 머리 선택 필드(추가·이름·설명·머리 CRC)가 모두 있어도 풀림
    let n = gunzip(FILES[5].1, &mut out).unwrap();
    assert_eq!(n, 3000);
    // 여러 블록(저장 + 동적 + 고정 + 허프만만)
    let n = gunzip(FILES[6].1, &mut out).unwrap();
    assert_eq!(n, 4200);
}

#[test]
fn error_kinds() {
    let mut out = [0u8; 16];
    assert_eq!(gunzip(&[], &mut out), Err(GzError::Bad));
    assert_eq!(gunzip(&[0x1F, 0x8B, 8, 0, 0, 0, 0, 0, 0, 3, 0, 0, 0, 0, 0, 0, 0, 0], &mut out), Err(GzError::Bad), "빈 줄기");
    assert_eq!(gunzip(FILES[4].1, &mut out), Err(GzError::Big), "끝에 적힌 크기가 버퍼보다 큼");
    assert_eq!(GzError::Bad.code(), -1);
    assert_eq!(GzError::Big.code(), -3);
}
