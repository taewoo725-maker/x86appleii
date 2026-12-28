// made in Kim.T.W. 수정일 : 2026-12-19
//! 칩 표 — 붙박이 `rust/crates/wifi/src/iwl.rs` 에서 이 블록이 쓰는 것만 옮겼다 (`Kind`·`Chip`·`VENDOR`·`find_chip` 은 글자 그대로,
//! [`CHIPS`] 는 이 블록이 맡는 옛 9000 집안 줄 넷). 옛 9000 집안 드라이버는 [`crate::iwl9`] 이 맡는다.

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
    /// AC 8260·8265 (8000 집안): 옛 전송 + 보안 부팅(CPU1·CPU2) + 페이징 — [`crate::iwl9`] 드라이버가 맡는다
    Ac8000,
}

impl Kind {
    /// AX210 집안 (문맥 정보 v2 · 새 수신 칸 · TX_CMD v10)
    pub const fn gen3(self) -> bool {
        matches!(self, Kind::Ax210 | Kind::Ax211)
    }

    /// 8000 집안 ([`crate::iwl9::Iwl9`] 이 맡는다)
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
    /// 칩셋 안에 든 것(`mac_cfg->integrated`) — 수신 RFH 덩이 크기를 정한다 (**대조 못 함**, 기억)
    pub integrated: bool,
}

/// 인텔 PCI 제조사 번호
pub const VENDOR: u16 = 0x8086;

const NO3: [&str; 3] = ["", "", ""];

/// **칩 표** — 옛 9000 집안 (리눅스 `pcie/drv.c` 9000 줄: 2526·271B·271C = `iwl9000_mac_cfg`, 30DC = `iwl9560_long_latency`, 31DC = `iwl9560_shared_clk`, 9DF0·A370 = `iwl9560_mac_cfg`).
/// 펌웨어는 PCI 번호가 아니라 칩 `hw_rev` 의 종류 칸(0x31 PU · 0x32 TH)으로 고른다 (`iwl_drv_get_fwname_pre`) — `fw_files` 0 = PU, 1 = TH.
/// **대조 못 함**: `lat`·`integrated` 값은 이 리눅스 사본에 `cfg/9000.c` 가 없어 기억에 기댄 가정이다.
pub const CHIPS: [Chip; 4] = [
    Chip { devices: &[0x2526, 0x271B, 0x271C], name: "Intel Wireless-AC 9260/9461/9462", label: "Intel Wireless-AC 9260 (Wi-Fi)", kind: Kind::Ac8000, lat: Latency::Discrete, fw_files: FILES_9000, pnvm_files: NO3, imr: false, integrated: false },
    Chip { devices: &[0x30DC], name: "Intel Wireless-AC 9560 (30DC)", label: "Intel Wireless-AC 9560 (Wi-Fi)", kind: Kind::Ac8000, lat: Latency::Long, fw_files: FILES_9000, pnvm_files: NO3, imr: false, integrated: true },
    Chip { devices: &[0x31DC], name: "Intel Wireless-AC 9560 (31DC)", label: "Intel Wireless-AC 9560 (Wi-Fi)", kind: Kind::Ac8000, lat: Latency::Low, fw_files: FILES_9000, pnvm_files: NO3, imr: false, integrated: true },
    Chip { devices: &[0x9DF0, 0xA370], name: "Intel Wireless-AC 9560", label: "Intel Wireless-AC 9560 (Wi-Fi)", kind: Kind::Ac8000, lat: Latency::Integrated, fw_files: FILES_9000, pnvm_files: NO3, imr: false, integrated: true },
];
const FILES_9000: [&str; 3] = ["DRV\\IWLWIFI\\iwlwifi-9000-pu-b0-jf-b0-46.ucode", "DRV\\IWLWIFI\\iwlwifi-9260-th-b0-jf-b0-46.ucode", ""];

/// PCI 번호로 칩 표 줄 찾기
pub fn find_chip(vendor: u16, device: u16) -> Option<&'static Chip> {
    if vendor != VENDOR {
        return None;
    }
    CHIPS.iter().find(|c| c.devices.contains(&device))
}
