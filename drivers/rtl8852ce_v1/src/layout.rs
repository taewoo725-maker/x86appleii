// made in Kim.T.W. 수정일 : 2026-12-20
//! 원본 헤더(`core.h`·`pci.h`)의 구조체 크기 — 생성된 파일, 손으로 고치지 말 것 (`tools/gen_layout.py`가 멤버를 세어 적은 값).
//! 원본: 리눅스 rtw89, Copyright(c) 2019-2022 Realtek Corporation, SPDX GPL-2.0 OR BSD-3-Clause (BSD-3-Clause 쪽).

/// `struct rtw89_txwd_body_v1`: 멤버 8 개, 32 바이트
pub const TXWD_BODY_V1_BYTES: usize = 32;
/// `struct rtw89_txwd_body`: 멤버 6 개, 24 바이트
pub const TXWD_BODY_BYTES: usize = 24;
/// `struct rtw89_txwd_info`: 멤버 6 개, 24 바이트
pub const TXWD_INFO_BYTES: usize = 24;
/// `struct rtw89_rxdesc_short`: 멤버 4 개, 16 바이트
pub const RXDESC_SHORT_BYTES: usize = 16;
/// `struct rtw89_rxdesc_long`: 멤버 8 개, 32 바이트
pub const RXDESC_LONG_BYTES: usize = 32;
/// `struct rtw89_pci_tx_bd_32`: 멤버 3 개, 8 바이트
pub const PCI_TX_BD_32_BYTES: usize = 8;
/// `struct rtw89_pci_tx_wp_info`: 멤버 4 개, 8 바이트
pub const PCI_TX_WP_INFO_BYTES: usize = 8;
/// `struct rtw89_pci_tx_addr_info_32`: 멤버 3 개, 8 바이트
pub const PCI_TX_ADDR_INFO_32_BYTES: usize = 8;
/// `struct rtw89_pci_tx_addr_info_32_v1`: 멤버 3 개, 6 바이트
pub const PCI_TX_ADDR_INFO_32_V1_BYTES: usize = 6;
/// `struct rtw89_pci_rx_bd_32`: 멤버 3 개, 8 바이트
pub const PCI_RX_BD_32_BYTES: usize = 8;
/// `struct rtw89_pci_rpp_fmt`: 멤버 1 개, 4 바이트
pub const PCI_RPP_FMT_BYTES: usize = 4;
/// `RTW89_PCI_TXWD_PAGE_SIZE`: 리눅스가 WD 한 칸에 잡는 크기
pub const PCI_TXWD_PAGE_SIZE: usize = 128;
/// `RTW89_TXADDR_INFO_NR_V1`: 8852C 는 `fill_txaddr_info_v1` 이라 주소 정보를 최대 이만큼 늘어놓는다
pub const TXADDR_INFO_NR_V1: usize = 10;
