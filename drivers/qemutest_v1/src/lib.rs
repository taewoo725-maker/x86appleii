// made in Kim.T.W. 수정일 : 2026-12-19
//! QEMU 시험 블록 `QEMUTEST` (무선랜 종류) — 실기가 없어도 드라이버 관리자(drvmgr) 전체를 QEMU 에서 시험하려는 가짜 무선 칩 드라이버.
//!
//! - **칩** = QEMU 의 `edu` 시험 장치 (PCI 1234:11E8). 켜기(`start`)에서 BAR0 레지스터(이름표 0x010000ED·살아 있나 칸)와
//!   DMA 엔진(장치 메모리 ↔ 호스트 DMA 영역 왕복)을 **진짜로** 만져, 본체의 호스트 함수 표(MMIO·DMA·시계·기록)를 거친다.
//! - **공유기** = 블록 안의 가짜 하나 (`QEMUTEST-AP`, WPA2-PSK). 본체의 `WifiLink`·신청자(supplicant)가 4-way 악수를 진짜로 하고,
//!   본체가 수동 주소(`NetWifiManual=1`)를 쓰면 "IP 받음" → 관리자가 `PCMEM.INI` 에 `good` 을 쓴다.
//! - 파일마다 동작([`Mode`])·표(종류·ABI 판)가 다르다 — `src/bin/v<N>.rs` 한 줄씩. 바이트가 달라 지문도 다르다.
//!
//! 시험 전용이다: 제품 USB·릴리스에 넣지 않는다. 이 블록이 맡는 장치(edu)는 시험판(`diag`) 본체만 무선 장치로 본다.
#![no_std]
#![deny(unsafe_code)]

#[cfg(test)]
extern crate std;

#[allow(unsafe_code)]
pub mod abi;
pub mod ap;
pub mod edu;
#[allow(dead_code, clippy::all)]
#[path = "../../../crates/wifi/src/wpa.rs"]
mod wpa;

#[cfg(test)]
#[allow(unsafe_code)]
mod tests;

/// 파일마다의 동작
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Mode {
    /// 켜기 됨 (edu 확인 + DMA 왕복), 공유기와 4-way 까지
    Ok = 0,
    /// edu 확인은 하되 켜기 실패를 돌려준다 (`DEV_FAILED` 77)
    FailStart = 1,
    /// 켜기 안에서 영영 돌아오지 않는다 (지킴이·시도 표시 시험 — 본체는 다시 켜야 한다)
    HangStart = 2,
    /// `open` 이 실패를 돌려준다 (-7)
    OpenFail = 3,
}

impl Mode {
    pub fn word(self) -> &'static str {
        match self {
            Mode::Ok => "ok",
            Mode::FailStart => "fail-start",
            Mode::HangStart => "hang-start",
            Mode::OpenFail => "open-fail",
        }
    }
}

/// 이 블록이 맡는 장치: QEMU `edu` (BAR0 MMIO 1 MiB, DMA 엔진)
pub const EDU_ID: drvabi::PciId = drvabi::PciId { vendor: 0x1234, device: 0x11E8 };
