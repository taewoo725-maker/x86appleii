// made in Kim.T.W. 수정일 : 2026-12-19
//! WPA2 값이 드라이버와 다른 구현(파이썬 hashlib/hmac + OpenSSL, `rust/tools/audit8265/gen_wpa_vectors.py`)과 같은지 본다.
//! 이 블록이 복사해 쓰는 `wpa.rs` 가 다른 블록과 같은 바이트이므로 같은 표를 쓴다. 기준 값: 802.11i H.4 · RFC 3610 · RFC 3394 · RFC 6070.

use std::string::String;
use std::vec::Vec;

use crate::wpa;
use crate::wpa_golden as wg;

fn unhex(s: &str) -> Vec<u8> {
    (0..s.len() / 2).map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap()).collect()
}
fn hx(b: &[u8]) -> String {
    b.iter().map(|x| std::format!("{x:02x}")).collect()
}

#[test]
fn wpa_values_equal_independent_implementation() {
    for (pw, ssid, want) in wg::PMK {
        assert_eq!(hx(&wpa::pmk(pw, ssid)), *want);
    }
    for (pm, aa, spa, an, sn, want) in wg::PTK {
        let to = |s: &str| unhex(s);
        let got = wpa::ptk(&to(pm).try_into().unwrap(), &to(aa).try_into().unwrap(), &to(spa).try_into().unwrap(), &to(an).try_into().unwrap(), &to(sn).try_into().unwrap());
        assert_eq!(hx(&got), *want);
    }
    for (kck, fr, want) in wg::MIC {
        assert_eq!(hx(&wpa::mic(&unhex(kck), &unhex(fr))), *want);
    }
    for (kek, wrapped, plain) in wg::UNWRAP {
        let kek: [u8; 16] = unhex(kek).try_into().unwrap();
        let w = unhex(wrapped);
        let mut out = [0u8; 64];
        let n = wpa::unwrap(&kek, &w, &mut out).unwrap();
        assert_eq!(hx(&out[..n]), *plain);
        let mut bad = w.clone();
        bad[5] ^= 0x10;
        assert!(wpa::unwrap(&kek, &bad, &mut out).is_none());
    }
}
