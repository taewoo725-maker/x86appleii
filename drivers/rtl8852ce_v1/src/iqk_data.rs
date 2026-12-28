// made in Kim.T.W. 수정일 : 2026-12-20
//! 8852C IQK 표·상수 (자동으로 만든 파일 — tools/gen_iqk.py). 값은 리눅스 `rtw8852c_rfk.c`·`rtw8852c_rfk_table.c`·`reg.h` 에서 그대로.
//! Copyright(c) 2019-2022  Realtek Corporation. SPDX GPL-2.0 OR BSD-3-Clause (BSD-3-Clause 쪽으로 옮김).
#![allow(dead_code)]

/// 표 한 줄 (`rtw89_reg5_def`): 종류(0 RF·1 BB 마스크 쓰기·2 BB 켜기·3 BB 끄기·4 지연)·RF 경로·주소·마스크·값 (지연은 값 = µs)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Op {
    pub kind: u8,
    pub path: u8,
    pub addr: u32,
    pub mask: u32,
    pub data: u32,
}

pub const ADC_1920M: u32 = 0x3;
pub const ADC_480M: u32 = 0x1;
pub const ADC_960M: u32 = 0x2;
pub const B_ACK_VAL: u32 = 0x60000000;
pub const B_ADCMOD_LP: u32 = 0xFFFF0000;
pub const B_ADC_FIFO_A0: u32 = 0x10000;
pub const B_ADC_FIFO_A1: u32 = 0x100000;
pub const B_ADC_FIFO_A2: u32 = 0x1000000;
pub const B_ADC_FIFO_A3: u32 = 0x10000000;
pub const B_ADC_FIFO_RXK: u32 = 0xFFFF0000;
pub const B_ANAPAR_15: u32 = 0xFFFF0000;
pub const B_ANAPAR_PW15: u32 = 0xFF000000;
pub const B_CFIR_LUT_G2: u32 = 0x4;
pub const B_CFIR_LUT_G3: u32 = 0x8;
pub const B_CFIR_LUT_GP: u32 = 0x3;
pub const B_CFIR_LUT_GP_V1: u32 = 0x7;
pub const B_CFIR_LUT_SEL: u32 = 0x100;
pub const B_CFIR_LUT_SET: u32 = 0x10;
pub const B_COEF_SEL_IQC: u32 = 0x1;
pub const B_DAC_VAL: u32 = 0x80000000;
pub const B_DPD_DIS: u32 = 0x4000;
pub const B_DPD_GDIS: u32 = 0x2000;
pub const B_DRCK_MUL: u32 = 0x3E0000;
pub const B_IQKCH_BAND: u32 = 0xF;
pub const B_IQKCH_BW: u32 = 0xF0;
pub const B_IQKCH_CH: u32 = 0xFF00;
pub const B_IQKINF2_FCNT: u32 = 0xFF0000;
pub const B_IQKINF2_KCNT: u32 = 0xFF00;
pub const B_IQKINF2_NCTLV: u32 = 0xFF;
pub const B_IQKINF_FAIL: u32 = 0xF;
pub const B_IQKINF_FCOR: u32 = 0x1;
pub const B_IQKINF_FFIN: u32 = 0x2;
pub const B_IQKINF_FTX: u32 = 0x4;
pub const B_IQKINF_F_RX: u32 = 0x8;
pub const B_IQKINF_VER: u32 = 0xFF000000;
pub const B_IQK_DIF4_TXT: u32 = 0xFFF;
pub const B_KIP_IQP_IQSW: u32 = 0x3F;
pub const B_NCTL_N1_CIP: u32 = 0xFF;
pub const B_P0_AGC_EN: u32 = 0x80000000;
pub const B_P0_CFCH_BW0: u32 = 0xC000000;
pub const B_P0_CFCH_BW1: u32 = 0x1E0;
pub const B_P0_CFCH_CTL: u32 = 0x780;
pub const B_P0_CFCH_EN: u32 = 0x7800;
pub const B_P0_NRBW_DBG: u32 = 0x40000000;
pub const B_P0_RXCK_ON: u32 = 0x80000;
pub const B_P0_RXCK_VAL: u32 = 0x70000;
pub const B_P0_TXCK_ON: u32 = 0x8000;
pub const B_P0_TXCK_VAL: u32 = 0x7000;
pub const B_P1_AGC_EN: u32 = 0x80000000;
pub const DAC_160M: u32 = 0x3;
pub const DAC_960M: u32 = 0x7;
pub const ID_A_FLOK_COARSE: u32 = 0x2;
pub const ID_A_FLOK_FINE: u32 = 0x4;
pub const ID_FLOK_VBUFFER: u32 = 0x5;
pub const ID_G_FLOK_COARSE: u32 = 0x1;
pub const ID_G_FLOK_FINE: u32 = 0x3;
pub const ID_NBRXK: u32 = 0xA;
pub const ID_NBTXK: u32 = 0x9;
pub const ID_RXAGC: u32 = 0x7;
pub const ID_RXK: u32 = 0x8;
pub const ID_TXAGC: u32 = 0x0;
pub const ID_TXK: u32 = 0x6;
pub const IQK_DF4_TXT_8_25MHZ: u32 = 0x21;
pub const MASKBYTE0: u32 = 0xFF;
pub const MASKDWORD: u32 = 0xFFFFFFFF;
pub const RFREG_MASK: u32 = 0xFFFFF;
pub const RF_A: u32 = 0x1;
pub const RF_AB: u32 = 0x3;
pub const RF_B: u32 = 0x2;
pub const RF_PATH_A: u32 = 0x0;
pub const RF_PATH_B: u32 = 0x1;
pub const RF_PATH_MAX: u32 = 0x4;
pub const RR_BBDC: u32 = 0x10005;
pub const RR_BBDC_SEL: u32 = 0x1;
pub const RR_CHTR: u32 = 0x17;
pub const RR_CHTR_MOD: u32 = 0xC00;
pub const RR_CHTR_TXRX: u32 = 0x3FF;
pub const RR_IQKPLL: u32 = 0xDC;
pub const RR_IQKPLL_MOD: u32 = 0x300;
pub const RR_LOKVB: u32 = 0xA;
pub const RR_LOKVB_COI: u32 = 0xFC000;
pub const RR_LOKVB_COQ: u32 = 0x3F0;
pub const RR_LUTWE: u32 = 0xEF;
pub const RR_LUTWE_LOK: u32 = 0x4;
pub const RR_MOD: u32 = 0x0;
pub const RR_MOD_MASK: u32 = 0xF0000;
pub const RR_MOD_M_RXG: u32 = 0x3FF0;
pub const RR_MOD_NBW: u32 = 0xC000;
pub const RR_MOD_V_RX: u32 = 0x3;
pub const RR_RSV1: u32 = 0x5;
pub const RR_RSV1_RST: u32 = 0x1;
pub const RR_RSV4: u32 = 0x1F;
pub const RR_RSV4_AGH: u32 = 0x30000;
pub const RR_RSV4_PLLCH: u32 = 0x3FF;
pub const RR_RXA2: u32 = 0x8C;
pub const RR_RXA2_IATT: u32 = 0xF0;
pub const RR_RXAE: u32 = 0x89;
pub const RR_RXAE_IQKMOD: u32 = 0xF;
pub const RR_RXBB: u32 = 0x83;
pub const RR_RXBB2: u32 = 0x8F;
pub const RR_RXBB2_CKT: u32 = 0x1000;
pub const RR_RXBB_VOBUF: u32 = 0xF000;
pub const RR_RXG: u32 = 0x84;
pub const RR_RXG_IQKMOD: u32 = 0xF0000;
pub const RR_TXA2: u32 = 0x65;
pub const RR_TXA2_LDO: u32 = 0xF0000;
pub const RR_TXATANK: u32 = 0x64;
pub const RR_TXATANK_LBSW2: u32 = 0x38000;
pub const RR_TXG1: u32 = 0x51;
pub const RR_TXG1_ATT1: u32 = 0x800;
pub const RR_TXG1_ATT2: u32 = 0x80000;
pub const RR_TXG2: u32 = 0x52;
pub const RR_TXG2_ATT0: u32 = 0x800;
pub const RR_TXGA: u32 = 0x55;
pub const RR_TXGA_LOK_EXT: u32 = 0x1F;
pub const RR_TXIG: u32 = 0x11;
pub const RR_TXIG_GR0: u32 = 0x3;
pub const RR_TXIG_GR1: u32 = 0x70;
pub const RR_TXIG_TG: u32 = 0x1F000;
pub const RR_TXMO: u32 = 0x58;
pub const RR_TXMO_COI: u32 = 0xF8000;
pub const RR_TXMO_COQ: u32 = 0x7C00;
pub const RR_TXPOW: u32 = 0x7F;
pub const RR_TXPOW_TXAS: u32 = 0x80;
pub const RTW8852C_IQK_SS: u32 = 0x2;
pub const RTW8852C_IQK_VER: u32 = 0x2A;
pub const RTW8852C_NCTL_VER: u32 = 0xD;
pub const RXK_GROUP_NR: u32 = 0x4;
pub const R_ADCMOD: u32 = 0xC0E8;
pub const R_ADC_FIFO: u32 = 0x20FC;
pub const R_ANAPAR: u32 = 0x32C;
pub const R_ANAPAR_PW15: u32 = 0x30C;
pub const R_CFIR_LUT: u32 = 0x8154;
pub const R_COEF_SEL: u32 = 0x8104;
pub const R_DRCK: u32 = 0xC0C4;
pub const R_IQKCH: u32 = 0x9FE4;
pub const R_IQKINF: u32 = 0x9FE0;
pub const R_IQKINF2: u32 = 0x9FE8;
pub const R_IQK_DIF4: u32 = 0x802C;
pub const R_IQK_RES: u32 = 0x8124;
pub const R_KIP_IQP: u32 = 0x81CC;
pub const R_KIP_SYSCFG: u32 = 0x8088;
pub const R_NCTL_CFG: u32 = 0x8000;
pub const R_NCTL_N1: u32 = 0x8010;
pub const R_NCTL_RPT: u32 = 0x8008;
pub const R_P0_AGC_CTL: u32 = 0x4730;
pub const R_P0_CFCH_BW0: u32 = 0xC0D4;
pub const R_P0_CFCH_BW1: u32 = 0xC0D8;
pub const R_P0_NRBW: u32 = 0x12B8;
pub const R_P0_RXCK: u32 = 0x12A0;
pub const R_P1_AGC_CTL: u32 = 0x4A9C;
pub const R_RXIQC: u32 = 0x813C;
pub const R_TXIQC: u32 = 0x8138;
pub const R_UPD_CLK: u32 = 0x5670;
pub const TXK_GROUP_NR: u32 = 0x3;

pub static IQK_RXK_CFG_DEFS: [Op; 4] = [
    Op { kind: 1, path: 0, addr: 0x30C, mask: 0xFF000000, data: 0xF },
    Op { kind: 1, path: 0, addr: 0x30C, mask: 0xFF000000, data: 0x3 },
    Op { kind: 1, path: 0, addr: 0x32C, mask: 0xFFFF0000, data: 0x1 },
    Op { kind: 1, path: 0, addr: 0x32C, mask: 0xFFFF0000, data: 0x41 },
];

pub static IQK_AFEBB_RESTORE_DEFS_A: [Op; 10] = [
    Op { kind: 1, path: 0, addr: 0x12B8, mask: 0x40000000, data: 0x0 },
    Op { kind: 1, path: 0, addr: 0x20FC, mask: 0x10000, data: 0x1 },
    Op { kind: 1, path: 0, addr: 0x20FC, mask: 0x100000, data: 0x0 },
    Op { kind: 1, path: 0, addr: 0x20FC, mask: 0x1000000, data: 0x1 },
    Op { kind: 1, path: 0, addr: 0x20FC, mask: 0x10000000, data: 0x0 },
    Op { kind: 1, path: 0, addr: 0x5670, mask: 0xFFFFFFFF, data: 0x0 },
    Op { kind: 1, path: 0, addr: 0x12A0, mask: 0xFF000, data: 0x0 },
    Op { kind: 1, path: 0, addr: 0x20FC, mask: 0x10000, data: 0x0 },
    Op { kind: 1, path: 0, addr: 0x20FC, mask: 0x1000000, data: 0x0 },
    Op { kind: 0, path: 0, addr: 0x10005, mask: 0x1, data: 0x1 },
];

pub static IQK_AFEBB_RESTORE_DEFS_B: [Op; 10] = [
    Op { kind: 1, path: 0, addr: 0x32B8, mask: 0x40000000, data: 0x0 },
    Op { kind: 1, path: 0, addr: 0x20FC, mask: 0x20000, data: 0x1 },
    Op { kind: 1, path: 0, addr: 0x20FC, mask: 0x200000, data: 0x0 },
    Op { kind: 1, path: 0, addr: 0x20FC, mask: 0x2000000, data: 0x1 },
    Op { kind: 1, path: 0, addr: 0x20FC, mask: 0x20000000, data: 0x0 },
    Op { kind: 1, path: 0, addr: 0x7670, mask: 0xFFFFFFFF, data: 0x0 },
    Op { kind: 1, path: 0, addr: 0x32A0, mask: 0xFF000, data: 0x0 },
    Op { kind: 1, path: 0, addr: 0x20FC, mask: 0x20000, data: 0x0 },
    Op { kind: 1, path: 0, addr: 0x20FC, mask: 0x2000000, data: 0x0 },
    Op { kind: 0, path: 1, addr: 0x10005, mask: 0x1, data: 0x1 },
];

pub const BACKUP_BB_REGS: [u32; 8] = [0x8120, 0xC0D4, 0xC0D8, 0xC0E8, 0x8220, 0xC1D4, 0xC1D8, 0xC1E8];
pub const BACKUP_RF_REGS: [u32; 7] = [0xDF, 0x5F, 0x8F, 0x97, 0xA3, 0x5, 0x10005];
pub const RXK_G_IDXRXGAIN: [u32; 4] = [0x252, 0x26C, 0x350, 0x360];
pub const RXK_G_IDXATTC2: [u32; 4] = [0x0, 0x7, 0x0, 0x3];
pub const RXK_A_IDXRXGAIN: [u32; 4] = [0x190, 0x198, 0x310, 0x318];
pub const RXK_A_IDXATTC2: [u32; 4] = [0x0, 0x0, 0x0, 0x0];
pub const RXK_A6_IDXRXGAIN: [u32; 4] = [0x190, 0x196, 0x290, 0x316];
pub const RXK_A6_IDXATTC2: [u32; 4] = [0x0, 0x0, 0x0, 0x0];
pub const TXK_G_POWER_RANGE: [u32; 3] = [0x0, 0x0, 0x0];
pub const TXK_G_TRACK_RANGE: [u32; 3] = [0x5, 0x6, 0x6];
pub const TXK_G_GAIN_BB: [u32; 3] = [0xE, 0xA, 0xE];
pub const TXK_G_ITQT: [u32; 3] = [0x12, 0x12, 0x12];
pub const TXK_A_POWER_RANGE: [u32; 3] = [0x0, 0x0, 0x0];
pub const TXK_A_TRACK_RANGE: [u32; 3] = [0x5, 0x6, 0x7];
pub const TXK_A_GAIN_BB: [u32; 3] = [0x12, 0x9, 0xE];
pub const TXK_A_ITQT: [u32; 3] = [0x12, 0x12, 0x12];
pub const TXK_A6_POWER_RANGE: [u32; 3] = [0x0, 0x0, 0x0];
pub const TXK_A6_TRACK_RANGE: [u32; 3] = [0x6, 0x7, 0x7];
pub const TXK_A6_GAIN_BB: [u32; 3] = [0x12, 0x9, 0xE];
pub const TXK_A6_ITQT: [u32; 3] = [0x12, 0x12, 0x12];
/// `_ck1920M`: ctl, en, bw0, bw1, mul, lp
pub const CK1920M: [u32; 6] = [0x8, 0x0, 0x2, 0x4, 0x6, 0x9];
/// `_ck480M`: ctl, en, bw0, bw1, mul, lp
pub const CK480M: [u32; 6] = [0x8, 0x2, 0x3, 0xF, 0x0, 0x9];
/// `_ck960M`: ctl, en, bw0, bw1, mul, lp
pub const CK960M: [u32; 6] = [0x8, 0x2, 0x2, 0x8, 0x0, 0x9];
