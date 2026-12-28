// made in Kim.T.W. 수정일 : 2026-12-19
//! 드라이버 블록 QCA6174_v2 — Qualcomm QCA6174 hw3.x (PCI 168C:003E, 같은 집안 QCA6164 168C:0041) 무선랜 드라이버(ath10k).
//!
//! `QCA6174_v1`(2026-12-18 붙박이 ath10k 를 얼린 판, QCA9377 파일로 켜려 했음)을 그대로 옮긴 뒤, 진짜 QCA6174 hw3.0 펌웨어
//! (linux-firmware `ath10k/QCA6174/hw3.0`: `firmware-6.bin` = WLAN.RM.4.4.1, `board-2.bin` = device=003e 항목들)에 맞춰 고친 판이다.
//! 고친 것(모두 `ath10k.rs` 머리 설명 "_v2 에서 더한 것"): 칩 판 확인·뱅크 수 표, 펌웨어 IE(WMI·HTT 판) 확인, 보드 항목 대신 찾기.
//! QCA9377(0042) 길은 _v1 과 같다 (붙박이와 버스 기록을 줄마다 비교하는 블록 시험이 그대로 지나간다 — `ATH.hw` 기록 줄만 더해짐).
//! QCA6174 실기 확인은 아직 없음 — 호스트 가짜 칩 시험과 진짜 파일 읽기 시험만 했다.
//!
//! [`abi`] 가 X86MSX 와의 약속(`drvabi` v1)을 맞추는 연결부다: 호스트 함수 표로 버스를 만들고, 드라이버 함수 표를 내준다.
//! 이 블록도 만든 뒤에는 고치지 않는다. 고칠 일이 생기면 `qca6174_v3` 를 새로 만든다.
#![no_std]
#![deny(unsafe_code)]

#[cfg(test)]
extern crate std;

#[allow(unsafe_code)]
pub mod abi;
pub mod ath10k;
pub mod dev;
pub mod dot11;
pub mod supp;
pub mod wpa;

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
