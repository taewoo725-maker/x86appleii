// made in Kim.T.W. 수정일 : 2026-12-20
//! (8852C) PCIe 쪽: 처음 설정(`rtw89_pci_ops_mac_pre_init_ax`), TX/RX BD 링(`rtw89_pci_reset_trx_rings`), H2C 보내기(`rtw89_pci_fwcmd_submit`).
//! 원본: 리눅스 rtw89 `pci.c`·`pci.h`·`rtw8852ce.c`(`rtw8852c_pci_info`)·`core.c`(`rtw89_core_fill_txdesc_fwcmd_v1`), Copyright(c) 2019-2022 Realtek Corporation, SPDX GPL-2.0 OR BSD-3-Clause (BSD-3-Clause 쪽).
//!
//! 8852B 와 다른 점(원본에서 다시 확인한 것): ① 레지스터가 `HAXI`(`R_AX_HAXI_INIT_CFG1`·`R_AX_HAXI_DMA_STOP1/2`·`R_AX_HAXI_DMA_BUSY1~3`) 이고 BD 주소·BD RAM·RX 링은 `_V1` 줄이다(`rtw89_pci_ch_dma_addr_set_v1`),
//! ② TX 채널이 13 개 전부 쓰임(`tx_dma_ch_mask = 0`, BD RAM 표 `rtw89_bd_ram_table_dual`), ③ H2C(FWCMD) 서술자는 TX 서술자 몸통이 아니라 **16 바이트 `rtw89_rxdesc_short`** 이고
//! 첫 dword 에 `길이(13:0)` 와 `종류(27:24) = 13(H2C) / 14(FWDL)` 만 넣는다(`rtw89_core_fill_txdesc_fwcmd_v1`), ④ `mac_pre_init` 의 칩별 갈래가 다르다(아래 주석), ⑤ 버스트·태그·WD 간격 값이 `V1` 값이다.
//!
//! 1단계는 **H2C 길(FWCMD 채널 12) 하나만** 쓴다. 나머지 TX 채널은 링 레지스터만 리눅스처럼 넣어 두고 `B_AX_TX_STOP1_MASK`·`B_AX_TX_STOP2_ALL` 로 멈춰 둔다.
//! 받기 링은 리눅스(256칸·큰 버퍼)보다 작게(32칸·2 KiB) 했다 (1단계는 펌웨어 쪽 C2H 몇 개만 받는다) — **실기에서 확인 전**.

use crate::io::{ffs as ffs_, Bus, RegIo};
use crate::regs::*;

/// TX BD 칸 수 (`RTW89_PCI_TXBD_NUM_MAX`)
pub const TXBD_NUM: usize = 256;
/// RX BD 칸 수 (리눅스 256 → 32) 와 버퍼 크기
pub const RXBD_NUM: usize = 32;
pub const RX_BUF: usize = 2048;
/// TX 링 수 (`RTW89_TXCH_NUM` = 13, 8852C 는 하나도 가리지 않는다)
pub const TXCH_NUM: usize = 13;
/// DMA 영역 배치 (바이트 오프셋). TX 링 13개 × 0x800, RX 링 2개, RX 버퍼, TX 꾸러미 칸 16개 × 0x1000
pub const OFF_TXBD: usize = 0;
pub const OFF_RXBD: usize = 0x7000;
pub const OFF_RXBUF: usize = 0x8000;
pub const OFF_TXPKT: usize = 0x30000;
pub const TXPKT_SLOTS: usize = 16;
pub const TXPKT_SLOT_SIZE: usize = 0x1000;
/// 필요한 DMA 영역 크기
pub const DMA_NEED: usize = OFF_TXPKT + TXPKT_SLOTS * TXPKT_SLOT_SIZE;
/// H2C 서술자 크기: `chip->h2c_desc_size = sizeof(struct rtw89_rxdesc_short)` = 4 dword (8852B 의 24 바이트 TX 서술자 몸통이 아니다)
pub const H2C_DESC: usize = 16;

/// TX 채널 하나의 레지스터 (`DEF_TXCHADDRS`, `DEF_TXCHADDRS_TYPE1`)
pub(crate) struct TxCh {
    pub(crate) num: u32,
    pub(crate) idx: u32,
    pub(crate) bdram: u32,
    pub(crate) desa_l: u32,
    /// BD RAM (시작, 최대, 최소) — `rtw89_bd_ram_table_dual`
    ram: (u32, u32, u32),
}

/// 리눅스 채널 번호 순서 (ACH0~7, CH8, CH9, CH10, CH11, CH12) — `rtw89_pci_ch_dma_addr_set_v1`
pub(crate) const TXCHS: [TxCh; TXCH_NUM] = [
    TxCh { num: R_AX_ACH0_TXBD_NUM, idx: R_AX_ACH0_TXBD_IDX, bdram: R_AX_ACH0_BDRAM_CTRL_V1, desa_l: R_AX_ACH0_TXBD_DESA_L_V1, ram: (0, 5, 2) },
    TxCh { num: R_AX_ACH1_TXBD_NUM, idx: R_AX_ACH1_TXBD_IDX, bdram: R_AX_ACH1_BDRAM_CTRL_V1, desa_l: R_AX_ACH1_TXBD_DESA_L_V1, ram: (5, 5, 2) },
    TxCh { num: R_AX_ACH2_TXBD_NUM, idx: R_AX_ACH2_TXBD_IDX, bdram: R_AX_ACH2_BDRAM_CTRL_V1, desa_l: R_AX_ACH2_TXBD_DESA_L_V1, ram: (10, 5, 2) },
    TxCh { num: R_AX_ACH3_TXBD_NUM, idx: R_AX_ACH3_TXBD_IDX, bdram: R_AX_ACH3_BDRAM_CTRL_V1, desa_l: R_AX_ACH3_TXBD_DESA_L_V1, ram: (15, 5, 2) },
    TxCh { num: R_AX_ACH4_TXBD_NUM, idx: R_AX_ACH4_TXBD_IDX, bdram: R_AX_ACH4_BDRAM_CTRL_V1, desa_l: R_AX_ACH4_TXBD_DESA_L_V1, ram: (20, 5, 2) },
    TxCh { num: R_AX_ACH5_TXBD_NUM, idx: R_AX_ACH5_TXBD_IDX, bdram: R_AX_ACH5_BDRAM_CTRL_V1, desa_l: R_AX_ACH5_TXBD_DESA_L_V1, ram: (25, 5, 2) },
    TxCh { num: R_AX_ACH6_TXBD_NUM, idx: R_AX_ACH6_TXBD_IDX, bdram: R_AX_ACH6_BDRAM_CTRL_V1, desa_l: R_AX_ACH6_TXBD_DESA_L_V1, ram: (30, 5, 2) },
    TxCh { num: R_AX_ACH7_TXBD_NUM, idx: R_AX_ACH7_TXBD_IDX, bdram: R_AX_ACH7_BDRAM_CTRL_V1, desa_l: R_AX_ACH7_TXBD_DESA_L_V1, ram: (35, 5, 2) },
    TxCh { num: R_AX_CH8_TXBD_NUM, idx: R_AX_CH8_TXBD_IDX, bdram: R_AX_CH8_BDRAM_CTRL_V1, desa_l: R_AX_CH8_TXBD_DESA_L_V1, ram: (40, 5, 1) },
    TxCh { num: R_AX_CH9_TXBD_NUM, idx: R_AX_CH9_TXBD_IDX, bdram: R_AX_CH9_BDRAM_CTRL_V1, desa_l: R_AX_CH9_TXBD_DESA_L_V1, ram: (45, 5, 1) },
    TxCh { num: R_AX_CH10_TXBD_NUM_V1, idx: R_AX_CH10_TXBD_IDX_V1, bdram: R_AX_CH10_BDRAM_CTRL_V1, desa_l: R_AX_CH10_TXBD_DESA_L_V1, ram: (50, 5, 1) },
    TxCh { num: R_AX_CH11_TXBD_NUM_V1, idx: R_AX_CH11_TXBD_IDX_V1, bdram: R_AX_CH11_BDRAM_CTRL_V1, desa_l: R_AX_CH11_TXBD_DESA_L_V1, ram: (55, 5, 1) },
    TxCh { num: R_AX_CH12_TXBD_NUM, idx: R_AX_CH12_TXBD_IDX, bdram: R_AX_CH12_BDRAM_CTRL_V1, desa_l: R_AX_CH12_TXBD_DESA_L_V1, ram: (60, 4, 1) },
];
impl TxCh {
    /// BD RAM 시작·최대·최소 (시험이 원본 표와 대조한다)
    #[cfg(test)]
    pub(crate) fn ram_start(&self) -> u32 {
        self.ram.0
    }
    #[cfg(test)]
    pub(crate) fn ram_max(&self) -> u32 {
        self.ram.1
    }
    #[cfg(test)]
    pub(crate) fn ram_min(&self) -> u32 {
        self.ram.2
    }
}

/// FWCMD 채널은 위 표의 마지막 (`RTW89_TXCH_CH12`)
pub(crate) const FWCMD_RING: usize = 12;
/// RX 링 (RXQ, RPQ): num, idx, desa_l — 모두 `_V1` (`DEF_RXCHADDRS(AX, RXQ, RXQ, _V1)`)
pub(crate) const RXCHS: [(u32, u32, u32); 2] = [(R_AX_RXQ_RXBD_NUM_V1, R_AX_RXQ_RXBD_IDX_V1, R_AX_RXQ_RXBD_DESA_L_V1), (R_AX_RPQ_RXBD_NUM_V1, R_AX_RPQ_RXBD_IDX_V1, R_AX_RPQ_RXBD_DESA_L_V1)];

/// PCIe 쪽 실패
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PciErr {
    DmaBusy,
    BdramReset,
    /// DMA 영역이 모자람
    NoDma,
    /// 보낼 칸이 없음 (곧 비니 다음에 다시)
    Full,
}

/// 리눅스 enum 값 (`pci.h`, `rtw8852c_pci_info`): 보내기 버스트 `V1_256B` = 2, 받기 버스트 `V1_128B` = 1, WD 간격 256NS = 1, 태그 8개 = 7, IO 복구 타이머 6MS = 72000
pub(crate) const MAC_AX_TX_BURST_V1_256B: u32 = 2;
pub(crate) const MAC_AX_RX_BURST_V1_128B: u32 = 1;
pub(crate) const MAC_AX_WD_DMA_INTVL_256NS: u32 = 1;
pub(crate) const MAC_AX_TAG_NUM_8: u32 = 7;
pub(crate) const MAC_AX_IO_RCY_ANA_TMR_6MS: u32 = 72_000;

/// PCIe 쪽 상태 (H2C 링 쓰기 위치)
pub struct Pci {
    /// FWCMD 링 호스트 쓰기 위치
    pub wp: u16,
    /// 칩 판 (CAV 에만 쓰는 갈래: `l12_vmain`·`gen2_force_ib`)
    pub cv: u8,
}

impl Default for Pci {
    fn default() -> Self {
        Self::new()
    }
}

impl Pci {
    pub fn new() -> Self {
        Self { wp: 0, cv: 0 }
    }

    /// `rtw89_pci_ops_reset` → `rtw89_pci_reset_trx_rings`: 링 번호·BD RAM·주소를 레지스터에 넣는다 (그리고 RX BD 를 버퍼로 채운다) + `rtw89_pci_init_wp_16sel`
    pub fn reset_rings<B: Bus>(&mut self, b: &mut B) {
        self.wp = 0;
        for (k, ch) in TXCHS.iter().enumerate() {
            let base = b.dma_addr(OFF_TXBD + k * TXBD_NUM * 8);
            b.w16(ch.num, TXBD_NUM as u16);
            let v = ((ch.ram.0 << ffs_(BDRAM_SIDX_MASK)) & BDRAM_SIDX_MASK) | ((ch.ram.1 << ffs_(BDRAM_MAX_MASK)) & BDRAM_MAX_MASK) | ((ch.ram.2 << ffs_(BDRAM_MIN_MASK)) & BDRAM_MIN_MASK);
            b.w32(ch.bdram, v);
            b.w32(ch.desa_l, base as u32);
            b.w32(ch.desa_l + 4, (base >> 32) as u32);
        }
        for (r, (num, _idx, desa)) in RXCHS.iter().enumerate() {
            let ring_off = OFF_RXBD + r * 0x100;
            let base = b.dma_addr(ring_off);
            // RX BD 채우기: 버퍼 크기, 위쪽 주소 비트, 아래 주소
            for i in 0..RXBD_NUM {
                let buf = b.dma_addr(OFF_RXBUF + r * RXBD_NUM * RX_BUF + i * RX_BUF);
                let mut bd = [0u8; 8];
                bd[0..2].copy_from_slice(&(RX_BUF as u16).to_le_bytes());
                bd[2..4].copy_from_slice(&((((buf >> 32) as u16) << ffs_(RTW89_PCI_RXBD_OPT_DMA_HI)) & RTW89_PCI_RXBD_OPT_DMA_HI as u16).to_le_bytes());
                bd[4..8].copy_from_slice(&(buf as u32).to_le_bytes());
                b.dma_write(ring_off + i * 8, &bd);
            }
            b.w16(*num, RXBD_NUM as u16);
            b.w32(*desa, base as u32);
            b.w32(*desa + 4, (base >> 32) as u32);
        }
        // rtw89_pci_init_wp_16sel (`wp_sel_addr` = R_AX_WP_ADDR_H_SEL0_3): 4 개씩 (0,1,2,3) (4,5,6,7) ...
        for i in (0u32..16).step_by(4) {
            let v = i | ((i + 1) << 8) | ((i + 2) << 16) | ((i + 3) << 24);
            b.w32(R_AX_WP_ADDR_H_SEL0_3 + i, v);
        }
        b.fence();
    }

    /// `rtw89_pci_ops_mac_pre_init_ax` (8852C 에 해당하는 줄만, 순서 그대로). 줄마다 원본 함수 이름을 적었다. 안 한 줄은 이유와 함께.
    pub fn mac_pre_init<B: Bus>(&mut self, b: &mut B) -> Result<(), PciErr> {
        if b.dma_size() < DMA_NEED {
            return Err(PciErr::NoDma);
        }
        // rtw89_pci_ber: DMI 로 고른 Dell 두 기종(Vostro/Inspiron 16 5640)의 quirk — 이 블록은 DMI 를 못 봐서 안 함 (해당 기종이면 BER 값이 빠짐)
        // rtw89_pci_rxdma_prefth·l1off_pwroff·l2_rxen_lat·aphy_pwrcut·dphy_delay·autok_x·auto_refclk_cal: 8852A/885xb 만
        // rtw89_pci_deglitch_setting (8852C)
        b.clr16(R_RAC_DIRECT_OFFSET_G1 + RAC_ANA24 * 2, B_AX_DEGLITCH as u16);
        b.clr16(R_RAC_DIRECT_OFFSET_G2 + RAC_ANA24 * 2, B_AX_DEGLITCH as u16);
        // rtw89_pci_hci_ldo (8852C)
        b.clr32(R_AX_SYS_SDIO_CTRL, B_AX_PCIE_DIS_L2_CTRL_LDO_HCI);
        // rtw89_pci_power_wake_ax(true)
        b.set32(R_AX_HCI_OPT_CTRL, BIT_WAKE_CTRL);
        // rtw89_pci_autoload_hang (8852C)
        b.set32(R_AX_PCIE_BG_CLR, B_AX_BG_CLR_ASYNC_M3);
        b.clr32(R_AX_PCIE_BG_CLR, B_AX_BG_CLR_ASYNC_M3);
        // rtw89_pci_l12_vmain (8852C CAV)
        if self.cv == crate::pwr::CV_CAV {
            b.set32(R_AX_SYS_SDIO_CTRL, B_AX_PCIE_FORCE_PWR_NGAT);
            // rtw89_pci_gen2_force_ib (8852C CAV)
            b.set32(R_AX_PMC_DBG_CTRL2, B_AX_SYSON_DIS_PMCR_AX_WRMSK);
            b.set32(R_AX_HCI_BG_CTRL, B_AX_BG_CLR_ASYNC_M3);
            b.clr32(R_AX_PMC_DBG_CTRL2, B_AX_SYSON_DIS_PMCR_AX_WRMSK);
        }
        // rtw89_pci_l1_ent_lat, rtw89_pci_wd_exit_l1 (8852C)
        b.clr32(R_AX_PCIE_PS_CTRL_V1, B_AX_SEL_REQ_ENTR_L1);
        b.set32(R_AX_PCIE_PS_CTRL_V1, B_AX_DMAC0_EXIT_L1_EN);
        // rtw89_pci_set_sic·set_lbc·set_dbg·set_keep_reg: 8852C 는 건너뜀 (원본이 8852C 면 return)
        // rtw89_pci_set_io_rcy (8852C, io_rcy_en = ENABLE)
        let t = (MAC_AX_IO_RCY_ANA_TMR_6MS << ffs_(B_AX_PCIE_WDT_TIMER_M1_MASK)) & B_AX_PCIE_WDT_TIMER_M1_MASK;
        b.w32(R_AX_PCIE_WDT_TIMER_M1, t);
        b.w32(R_AX_PCIE_WDT_TIMER_M2, t);
        b.w32(R_AX_PCIE_WDT_TIMER_E0, t);
        b.set32(R_AX_PCIE_IO_RCY_M1, B_AX_PCIE_IO_RCY_WDT_MODE_M1);
        b.set32(R_AX_PCIE_IO_RCY_M2, B_AX_PCIE_IO_RCY_WDT_MODE_M2);
        b.set32(R_AX_PCIE_IO_RCY_E0, B_AX_PCIE_IO_RCY_WDT_MODE_E0);
        b.clr32(R_AX_PCIE_IO_RCY_S1, B_AX_PCIE_IO_RCY_WDT_MODE_S1);
        b.set32(R_AX_HAXI_DMA_STOP1, B_AX_STOP_WPDMA); // dma_stop1.addr
        self.ctrl_dma_all(b, false);
        self.poll_dma_idle(b)?;
        self.clr_idx_all(b);
        self.mode_op(b);
        self.reset_rings(b);
        // rtw89_pci_rst_bdram_ax
        b.set32(R_AX_PCIE_INIT_CFG1, B_AX_RST_BDRAM);
        b.poll32(R_AX_PCIE_INIT_CFG1, 1, RTW89_PCI_POLL_BDRAM_RST_CNT, |v| v & B_AX_RST_BDRAM == 0).map_err(|_| PciErr::BdramReset)?;
        // rtw89_pci_ctrl_txdma_ch_ax(false) + rtw89_pci_ctrl_txdma_fw_ch_ax(true): FWCMD 채널(12)만 켜고 나머지 TX 채널은 멈춘다
        b.set32(R_AX_HAXI_DMA_STOP1, B_AX_TX_STOP1_MASK);
        b.set32(R_AX_HAXI_DMA_STOP2, B_AX_TX_STOP2_ALL);
        b.clr32(R_AX_HAXI_DMA_STOP1, B_AX_STOP_CH12);
        self.ctrl_dma_all(b, true);
        Ok(())
    }

    /// `rtw89_pci_ctrl_dma_all`: PCIe IO(`dma_io_stop`) 와 TX/RX HCI(`init_cfg_reg`) 를 한꺼번에
    pub fn ctrl_dma_all<B: Bus>(&mut self, b: &mut B, enable: bool) {
        if enable {
            b.clr32(R_AX_HAXI_INIT_CFG1, B_AX_STOP_AXI_MST);
            b.set32(R_AX_HAXI_INIT_CFG1, B_AX_RXHCI_EN_V1 | B_AX_TXHCI_EN_V1);
        } else {
            b.set32(R_AX_HAXI_INIT_CFG1, B_AX_STOP_AXI_MST);
            b.clr32(R_AX_HAXI_INIT_CFG1, B_AX_RXHCI_EN_V1 | B_AX_TXHCI_EN_V1);
        }
    }

    /// `rtw89_pci_poll_dma_all_idle`: TX(busy1, busy2) 다음 RX(busy3). 10 µs 간격 100 µs
    fn poll_dma_idle<B: Bus>(&mut self, b: &mut B) -> Result<(), PciErr> {
        b.poll32(R_AX_HAXI_DMA_BUSY1, 10, 100, |v| v & DMA_BUSY1_CHECK == 0).map_err(|_| PciErr::DmaBusy)?;
        b.poll32(R_AX_HAXI_DMA_BUSY2, 10, 100, |v| v & (B_AX_CH10_BUSY | B_AX_CH11_BUSY) == 0).map_err(|_| PciErr::DmaBusy)?;
        b.poll32(R_AX_HAXI_DMA_BUSY3, 10, 100, |v| v & (B_AX_RXQ_BUSY | B_AX_RPQ_BUSY) == 0).map_err(|_| PciErr::DmaBusy)?;
        Ok(())
    }

    /// `rtw89_pci_clr_idx_all_ax` (8852C: ACH4~7 와 CH10·CH11 도)
    fn clr_idx_all<B: Bus>(&mut self, b: &mut B) {
        let v = B_AX_CLR_ACH0_IDX | B_AX_CLR_ACH1_IDX | B_AX_CLR_ACH2_IDX | B_AX_CLR_ACH3_IDX | B_AX_CLR_CH8_IDX | B_AX_CLR_CH9_IDX | B_AX_CLR_CH12_IDX | B_AX_CLR_ACH4_IDX | B_AX_CLR_ACH5_IDX | B_AX_CLR_ACH6_IDX | B_AX_CLR_ACH7_IDX;
        b.set32(R_AX_TXBD_RWPTR_CLR1, v);
        b.set32(R_AX_TXBD_RWPTR_CLR2_V1, B_AX_CLR_CH10_IDX | B_AX_CLR_CH11_IDX);
        b.set32(R_AX_RXBD_RWPTR_CLR_V1, B_AX_CLR_RXQ_IDX | B_AX_CLR_RPQ_IDX);
    }

    /// `rtw89_pci_mode_op` (8852C: TRUNC 모드는 칩 판 조건 줄이 8852A 뿐이라 건너뜀, 받기 BD = 한 덩어리, 버스트·WD 간격은 HAXI 쪽, 태그는 `exp_ctrl_reg`)
    fn mode_op<B: Bus>(&mut self, b: &mut B) {
        b.clr32(R_AX_HAXI_INIT_CFG1, B_AX_RXBD_MODE_V1);
        b.mask32(R_AX_HAXI_INIT_CFG1, B_AX_HAXI_MAX_TXDMA_MASK, MAC_AX_TX_BURST_V1_256B);
        b.mask32(R_AX_HAXI_INIT_CFG1, B_AX_HAXI_MAX_RXDMA_MASK, MAC_AX_RX_BURST_V1_128B);
        // tag_mode 갈래(`LATENCY_CONTROL`)는 8852A/885xb 만
        b.mask32(R_AX_HAXI_EXP_CTRL, B_AX_MAX_TAG_NUM_V1_MASK, MAC_AX_TAG_NUM_8);
        b.mask32(R_AX_HAXI_INIT_CFG1, B_AX_WD_ITVL_IDLE_V1_MASK, MAC_AX_WD_DMA_INTVL_256NS);
        b.mask32(R_AX_HAXI_INIT_CFG1, B_AX_WD_ITVL_ACT_V1_MASK, MAC_AX_WD_DMA_INTVL_256NS);
        b.set32(R_AX_TX_ADDRESS_INFO_MODE_SETTING, B_AX_HOST_ADDR_INFO_8B_SEL);
        b.clr32(R_AX_PKTIN_SETTING, B_AX_WD_ADDR_INFO_LENGTH);
    }

    /// FWCMD 링에서 아직 하드웨어가 안 가져간 칸 수 (보낸 것 − `HW_IDX`)
    pub fn fwcmd_outstanding<B: Bus>(&mut self, b: &mut B) -> usize {
        let hw = b.get32(TXCHS[FWCMD_RING].idx, TXBD_HW_IDX_MASK) as usize;
        (usize::from(self.wp) + TXBD_NUM - hw % TXBD_NUM) % TXBD_NUM
    }

    /// H2C 꾸러미 하나 보내기 (`rtw89_h2c_tx` → `rtw89_pci_fwcmd_submit` → kick off).
    /// 꾸러미 = H2C 서술자 16 바이트(`rtw89_rxdesc_short`, dword0 만) + `hdr`(H2C 머리 8 바이트 또는 없음) + `payload`. `fw_dl` 이면 종류가 `FWDL`(14), 아니면 `H2C`(13).
    pub fn fwcmd_submit<B: Bus>(&mut self, b: &mut B, hdr: Option<[u8; 8]>, payload: &[u8], fw_dl: bool) -> Result<(), PciErr> {
        let hlen = if hdr.is_some() { 8 } else { 0 };
        let pkt = hlen + payload.len();
        if H2C_DESC + pkt > TXPKT_SLOT_SIZE {
            return Err(PciErr::NoDma);
        }
        // 꾸러미 칸은 16개 — 하드웨어가 못 가져간 칸이 15개 이상이면 다음에 (칸을 되쓰기 전에 가져갔는지 확인)
        if self.fwcmd_outstanding(b) >= TXPKT_SLOTS - 1 {
            return Err(PciErr::Full);
        }
        let slot = usize::from(self.wp) % TXPKT_SLOTS;
        let off = OFF_TXPKT + slot * TXPKT_SLOT_SIZE;
        // rtw89_core_fill_txdesc_fwcmd_v1: dword0 = RPKT_LEN(13:0) = 꾸러미 크기, RPKT_TYPE(27:24) = FWDL(14) 또는 H2C(13); 나머지 dword 는 0
        let ty = if fw_dl { RTW89_CORE_RX_TYPE_FWDL } else { RTW89_CORE_RX_TYPE_H2C };
        let d0 = (((pkt as u32) << ffs_(AX_RXD_RPKT_LEN_MASK)) & AX_RXD_RPKT_LEN_MASK) | ((ty << ffs_(AX_RXD_RPKT_TYPE_MASK)) & AX_RXD_RPKT_TYPE_MASK);
        let mut wd = [0u8; H2C_DESC];
        wd[0..4].copy_from_slice(&d0.to_le_bytes());
        b.dma_write(off, &wd);
        if let Some(h) = hdr {
            b.dma_write(off + H2C_DESC, &h);
        }
        b.dma_write(off + H2C_DESC + hlen, payload);
        // BD: 길이 = 서술자 + 꾸러미, 마지막 조각(LS), 주소
        let dma = b.dma_addr(off);
        let mut bd = [0u8; 8];
        bd[0..2].copy_from_slice(&((H2C_DESC + pkt) as u16).to_le_bytes());
        let opt: u16 = (RTW89_PCI_TXBD_OPT_LS as u16) | ((((dma >> 32) as u16) << ffs_(RTW89_PCI_TXBD_OPT_DMA_HI)) & RTW89_PCI_TXBD_OPT_DMA_HI as u16);
        bd[2..4].copy_from_slice(&opt.to_le_bytes());
        bd[4..8].copy_from_slice(&(dma as u32).to_le_bytes());
        b.dma_write(OFF_TXBD + FWCMD_RING * TXBD_NUM * 8 + usize::from(self.wp) * 8, &bd);
        b.fence();
        self.wp = ((usize::from(self.wp) + 1) % TXBD_NUM) as u16;
        b.w16(TXCHS[FWCMD_RING].idx, self.wp); // __rtw89_pci_tx_kick_off
        Ok(())
    }
}

/// `rtw89_h2c_pkt_set_hdr_fwdl`: H2C 머리 8 바이트 (`len` = 뒤에 붙는 자료 길이, 머리 8 바이트는 더해서 총 길이로 적는다)
pub fn h2c_hdr_fwdl(ty: u32, cat: u32, class: u32, func: u32, seq: u32, len: u32) -> [u8; 8] {
    let h0 = ((ty << ffs_(H2C_HDR_DEL_TYPE)) & H2C_HDR_DEL_TYPE)
        | ((cat << ffs_(H2C_HDR_CAT)) & H2C_HDR_CAT)
        | ((class << ffs_(H2C_HDR_CLASS)) & H2C_HDR_CLASS)
        | ((func << ffs_(H2C_HDR_FUNC)) & H2C_HDR_FUNC)
        | ((seq << ffs_(H2C_HDR_H2C_SEQ)) & H2C_HDR_H2C_SEQ);
    let h1 = ((len + H2C_HEADER_LEN) << ffs_(H2C_HDR_TOTAL_LEN)) & H2C_HDR_TOTAL_LEN;
    let mut o = [0u8; 8];
    o[0..4].copy_from_slice(&h0.to_le_bytes());
    o[4..8].copy_from_slice(&h1.to_le_bytes());
    o
}

/// 펌웨어 올리기에 쓰는 H2C 값 (`FWCMD_TYPE_H2C`·`H2C_CAT_MAC`·`H2C_CL_MAC_FWDL`·`H2C_FUNC_MAC_FWHDR_DL`)
pub fn fwhdr_dl_hdr(len: u32) -> [u8; 8] {
    h2c_hdr_fwdl(FWCMD_TYPE_H2C, H2C_CAT_MAC, H2C_CL_MAC_FWDL, H2C_FUNC_MAC_FWHDR_DL, 0, len)
}
