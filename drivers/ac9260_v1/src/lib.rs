// made in Kim.T.W. 수정일 : 2026-12-19
//! 드라이버 블록 AC9260_v1 — 인텔 Wireless-AC **9260 · 9461 · 9462 · 9560** (옛 9000 집안, PCI 8086:2526·271B·271C·30DC·31DC·9DF0·A370) 무선랜 드라이버.
//!
//! 8000 집안 드라이버(`iwl9`)를 바탕으로 9000 에서 달라진 것(지속 비트 지우기·다중 큐 수신(RFH)·새 수신 머리·PHY_CONTEXT 새 채널 정보·스캔 v8·SOC 설정·CSR 의 MAC 주소)을 더했다.
//! 갈래 B(Quasar, AX201 과 같은 번호)는 `ax201_v2/v3` 가 맡으므로 여기서 다루지 않는다. 설계·진행 상태: `docs/드라이버 설계방안/Intel9000.md`.
//! **실제 칩으로 시험하지 못했다** (호스트 가짜 칩 시험뿐). 리눅스 사본에 `cfg/9000.c` 가 없어 칩별 값 일부는 기억에 기댄다 — 문서의 "대조 못 함" 목록 참조.
//!
//! [`abi`] 가 X86MSX 와의 약속(`drvabi` v1)을 맞추는 연결부다. 자료 파일 0 번 = `iwlwifi-9000-pu-b0-jf-b0-46.ucode`(hw_rev 형 0x31), 1 번 = `iwlwifi-9260-th-b0-jf-b0-46.ucode`(0x32), 2 번 = 펌웨어 LICENCE (읽지 않음).
//! CCMP 수신 PN 되풀이(replay) 방어(`wpa::RxPnWindow`)가 들어 있다. 고칠 일이 생기면 `ac9260_v2` 를 새로 만들어 `_v1` 옆에 둔다.
#![no_std]
#![deny(unsafe_code)]

#[cfg(test)]
extern crate std;

#[allow(unsafe_code)]
pub mod abi;
pub mod dev;
pub mod dot11;
pub mod iwl;
pub mod iwl9;
pub mod iwl9_cmd;
pub mod iwl9_rx;
pub mod iwl_cmd;
pub mod iwl_fw;
pub mod rtw_io;
pub mod supp;
pub mod wpa;

#[cfg(test)]
mod iwl9_golden;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod iwl9_rx_tests;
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
