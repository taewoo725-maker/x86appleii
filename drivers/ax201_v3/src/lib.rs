// made in Kim.T.W. 수정일 : 2026-12-19
//! 드라이버 블록 AX201_v3 — AX201_v1 (인텔 Wi-Fi 6 AX201, CNVi Qu/QuZ + Hr 라디오, PCI 8086:02F0·06F0·34F0·3DF0·4DF0·43F0·A0F0) 에
//! **JF 라디오 = 인텔 Wireless-AC 9560·9461·9462** 를 더한 판. 칩(CNVi Qu/QuZ)과 켜는 순서는 같고, 라디오가 JF 면 펌웨어가 `iwlwifi-{QuZ-a0,Qu-b0,Qu-c0}-jf-b0-77` 이다.
//!
//! 칩을 만지는 부분(`iwl`·`iwl_cmd`·`iwl_fw`)과 공통 부품(`dev`·`dot11`·`wpa`·`supp`·`rtw_io` 의 `Bus`)은 `ax201_v1`(= 커밋 4cb55aba 의 붙박이 파일)과 같다.
//! 바꾼 것: (1) `iwl_cmd::fw_index` — JF 면 칸 번호에 3 을 더한다 (2) 칩 표 `fw_files`·`Files::fw` 가 3 → 6 칸 (3~5 = JF) (3) 빈 OTP 때 CRF 0x201·0x202 → JF1·JF2
//! (4) `abi` 의 Data= 에 jf 파일 셋 · 판 2 (5) `iwl_tests` 에 JF 시험. 칩에 보내는 레지스터·DMA·명령 순서는 그대로다 (시험: Hr 와 JF 의 켜기 명령 순서가 같음).
//! 이 칩은 아직 실기 확인 전이다 (Hr·JF 모두).
//!
//! [`abi`] 가 X86MSX 와의 약속(`drvabi` v1)을 맞추는 연결부다: 호스트 함수 표로 버스를 만들고, 드라이버 함수 표를 내준다.
//! AX201_v3 = AX201_v2 + CCMP 수신 PN 되풀이(replay) 방어를 더한 판 (`wpa::RxPnWindow` — 복호가 성공한 프레임만 검사, 칩에 보내는 것은 그대로).
//! 이 블록은 고치지 않는다. 고칠 일이 생기면 `ax201_v4` 를 새로 만들어 옆에 둔다.
#![no_std]
#![deny(unsafe_code)]

#[cfg(test)]
extern crate std;

#[allow(unsafe_code)]
pub mod abi;
pub mod dev;
pub mod dot11;
pub mod iwl;
pub mod iwl_cmd;
pub mod iwl_fw;
pub mod rtw_io;
pub mod supp;
pub mod wpa;

#[cfg(test)]
mod tests;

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
