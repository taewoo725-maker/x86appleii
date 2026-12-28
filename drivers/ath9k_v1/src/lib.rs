// made in Kim.T.W. 수정일 : 2026-12-19
//! 드라이버 블록 ATH9K_v1 — 1단계. 리눅스 `ath9k` 가 다루는 Atheros 802.11n PCIe 무선랜(펌웨어 파일 없이 호스트가 MAC·기저대역을 직접 움직임) 중
//! AR9003 집안(AR9565 = PCI 168C:0036 부터)을 깨우는 데까지: PCI 설정 → 칩 판 읽기 → 전원 켜기 리셋 → 레지스터 시험 → OTP/EEPROM 읽기(MAC 주소).
//!
//! 출처: Linux v6.6.60 `drivers/net/wireless/ath/ath9k/{pci.c,hw.c,reg.h,ar9003_eeprom.c,ar9003_eeprom.h,phy.h}` 와 `ath/reg.h`
//! (모두 ISC 허가, "Copyright (c) 2008-2011 Atheros Communications Inc." — 이 허가문은 [`hw`]·[`regs`]·[`otp`] 에 그대로 이어진다).
//! 자세한 설계·남은 일은 `docs/드라이버 설계방안/ATH9K.md`.
//!
//! 송신·키·접속·`abi.rs`(블록 만들기)까지 포함. 호스트 시험(가짜 칩)으로만 검증됐다. 실제 칩에서 돌려 본 적 없다.
#![no_std]
#![deny(unsafe_code)]

#[cfg(test)]
extern crate std;

#[allow(unsafe_code)]
pub mod abi;
pub mod board;
pub mod bus;
pub mod cal;
pub mod eep;
pub mod eep_layout;
pub mod eep_tmpl;
pub mod hw;
pub mod ini;
pub mod regdefs;
pub mod txpower;
pub mod dev;
pub mod dma;
pub mod dot11;
pub mod initvals;
pub mod keys;
pub mod mac;
pub mod ids;
pub mod otp;
pub mod phy;
pub mod regs;
pub mod supp;
pub mod tx;
pub mod wdev;
pub mod wpa;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_mac;
#[cfg(test)]
mod tests_join;
#[cfg(test)]
mod wpa_golden;
#[cfg(test)]
mod tests_wpa;
#[cfg(test)]
#[allow(unsafe_code)]
mod tests_abi;

/// 단계 로그. `dev.rs`(접속 계층 사본)가 쓴다 — 제품판은 아무것도 만들지 않는다.
#[macro_export]
macro_rules! dnote {
    ($log:expr, $fmt:literal $(, $arg:expr)* $(,)?) => {{
        #[cfg(any(feature = "diag", test))]
        {
            $crate::dev::emit(format_args!($fmt $(, $arg)*), &mut $log);
        }
        #[cfg(not(any(feature = "diag", test)))]
        {
            let _ = &$log;
            $( let _ = &$arg; )*
        }
    }};
}
