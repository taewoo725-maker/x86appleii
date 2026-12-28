// made in Kim.T.W. 수정일 : 2026-12-19
//! 칩 표 — 붙박이 `rust/crates/wifi/src/iwl.rs` 에서 이 블록이 쓰는 것만 옮겼다 (`Kind`·`Chip`·`VENDOR`·`find_chip` 은 글자 그대로,
//! [`CHIPS`] 는 이 블록이 맡는 줄 둘만: 8265 계열 · 8260 계열). 8000 집안 드라이버는 [`crate::iwl8`] 이 맡는다.

use crate::iwl_cmd::Latency;

/// 칩 갈래
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// AX200: 떨어진 PCIe 카드, BISR 우회(켜기 전 2 ms), LTR 은 CSR
    Ax200,
    /// AX201: CNVi(칩셋 안 MAC), 전원 묶기 강제, LTR 은 PRPH, SOC 설정은 결정 지연 갈래대로
    Ax201,
    /// AX210: 떨어진 PCIe 카드 "ty" + Gf — 문맥 정보 v2 · IML · PNVM, LTR 은 CSR
    Ax210,
    /// AX211: CNVi "so"(11·12세대)·"ma"(메테오 레이크) + Gf — 문맥 정보 v2 · IML · PNVM, IML 끝날 때까지 바쁘게 기다림(LTR 우회)
    Ax211,
    /// AC 8260·8265 (8000 집안): 옛 전송 + 보안 부팅(CPU1·CPU2) + 페이징 — [`crate::iwl8`] 드라이버가 맡는다
    Ac8000,
}

impl Kind {
    /// AX210 집안 (문맥 정보 v2 · 새 수신 칸 · TX_CMD v10)
    pub const fn gen3(self) -> bool {
        matches!(self, Kind::Ax210 | Kind::Ax211)
    }

    /// 8000 집안 ([`crate::iwl8::Iwl8`] 이 맡는다)
    pub const fn gen1(self) -> bool {
        matches!(self, Kind::Ac8000)
    }
}

/// 칩 표 한 줄
#[derive(Debug)]
pub struct Chip {
    pub devices: &'static [u16],
    pub name: &'static str,
    pub label: &'static str,
    pub kind: Kind,
    pub lat: Latency,
    /// USB 의 파일 이름 (기록에만 쓴다 — 블록은 파일 내용을 호스트에게서 받는다). 빈 이름 = 없음
    pub fw_files: [&'static str; 3],
    /// 같은 칸의 PNVM 파일 (Gf 라디오만; Hr 은 리눅스도 PNVM 이 없다)
    pub pnvm_files: [&'static str; 3],
    /// IMR 디버그 비트 (`imr_enabled` — 7A70·51F1)
    pub imr: bool,
}

/// 인텔 PCI 제조사 번호
pub const VENDOR: u16 = 0x8086;

const NO3: [&str; 3] = ["", "", ""];

/// **칩 표** — 붙박이 칩 표의 이 블록 줄 (리눅스 `pcie/drv.c` 의 8000 집안 줄. 8265 = `iwl8265_2ac_cfg`·`iwlwifi-8265-36`, 8260 = `iwl8260_2ac_cfg`·`iwlwifi-8000C-36`)
/// 24FB 는 3168 (7000 집안)이라 넣지 않는다.
pub const CHIPS: [Chip; 2] = [
    Chip { devices: &[0x24FD], name: "Intel Dual Band Wireless-AC 8265", label: "Intel Dual Band Wireless-AC 8265 (Wi-Fi)", kind: Kind::Ac8000, lat: Latency::Discrete, fw_files: FILES_8265, pnvm_files: NO3, imr: false },
    Chip { devices: &[0x24F3, 0x24F4, 0x24F5, 0x24F6], name: "Intel Dual Band Wireless-AC 8260", label: "Intel Dual Band Wireless-AC 8260 (Wi-Fi)", kind: Kind::Ac8000, lat: Latency::Discrete, fw_files: FILES_8000C, pnvm_files: NO3, imr: false },
];
const FILES_8265: [&str; 3] = ["DRV\\IWLWIFI\\iwlwifi-8265-36.ucode", "", ""];
const FILES_8000C: [&str; 3] = ["DRV\\IWLWIFI\\iwlwifi-8000C-36.ucode", "", ""];

/// PCI 번호로 칩 표 줄 찾기
pub fn find_chip(vendor: u16, device: u16) -> Option<&'static Chip> {
    if vendor != VENDOR {
        return None;
    }
    CHIPS.iter().find(|c| c.devices.contains(&device))
}
