// made in Kim.T.W. 수정일 : 2026-12-19
//! 드라이버 블록 AC8265_v1 — 인텔 Wireless-AC **8265 · 8275 · 8260 · 4165** (8000 집안, PCI 8086:24FD·24F3~24F6) 무선랜 드라이버. **1 단계: 칩 켜기(`Ready`)까지.**
//!
//! `ac7265_v1`(7000 집안) 의 `iwl7` 을 바탕으로 8000 집안의 다른 점(보안 부팅 CPU1/CPU2 싣기·페이징·확장 NVM·APMG 없음·ADD_STA 판 10)을 더했다.
//! 스캔·연결은 2 단계(UMAC 스캔)가 필요해 아직 없다. 자세한 것은 `docs/드라이버 설계방안/Intel8000.md`. **실제 칩으로 시험하지 못했다.**
//!
//! [`abi`] 가 X86MSX 와의 약속(`drvabi` v1)을 맞추는 연결부다: 호스트 함수 표로 버스를 만들고, 드라이버 함수 표를 내준다.
//! 자료 파일 0 번 = `iwlwifi-8265-36.ucode`(24FD), 1 번 = `iwlwifi-8000C-36.ucode`(나머지), 2 번 = 펌웨어 LICENCE (읽지 않음). 호스트가 `Use=` 로 한 칸만 채워 준다.
//! CCMP 수신 PN 되풀이(replay) 방어(`wpa::RxPnWindow` — 복호가 성공한 프레임만 검사)는 아직 어디에도 나가지 않은 이 판 안에서 넣었다.
//! 고칠 일이 생기면 `ac8265_v2` 를 새로 만들어 `_v1` 옆에 둔다.
#![no_std]
#![deny(unsafe_code)]

#[cfg(test)]
extern crate std;

#[allow(unsafe_code)]
pub mod abi;
pub mod dev;
pub mod dot11;
pub mod iwl;
pub mod iwl8;
pub mod iwl8_cmd;
pub mod iwl_cmd;
pub mod iwl_fw;
pub mod rtw_io;
pub mod supp;
pub mod wpa;

#[cfg(test)]
mod iwl8_golden;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod wpa_golden;

/// 단계 로그. 이 블록은 늘 만든다(`diag` 기능으로 빌드) — 버릴지는 호스트가 정한다.
#[macro_export]
macro_rules! dnote {
    ($log:expr, $fmt:literal $(, $arg:expr)* $(,)?) => {{
        #[cfg(any(feature = "diag", test))]
        {
            // 인자를 먼저 계산하고(인자가 `$log` 를 쓰는 호출이어도 되게) 마지막에 `$log` 를 빌린다
            $crate::dev::emit(format_args!($fmt $(, $arg)*), &mut $log);
        }
        // 제품판: 문구(`$fmt`)는 코드에 들어가지 않는다. 인자는 값만 쓰는 척해 "안 쓴 변수" 경고를 막는다.
        #[cfg(not(any(feature = "diag", test)))]
        {
            let _ = &$log;
            $( let _ = &$arg; )*
        }
    }};
}
