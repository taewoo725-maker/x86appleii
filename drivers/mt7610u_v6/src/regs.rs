// made in Kim.T.W. 수정일 : 2026-12-19
//! MT76x0U 레지스터 주소·비트와 제조사 요청 번호 (리눅스 `mt76x02_regs.h`·`mt76.h`, ISC — 원본 드라이버 `rtmp_mac.h`·`ral_nmac*.h` 와 같은 값)

// ---------------------------------------------------------------- 제조사 요청 (bRequest)
pub const VEND_DEV_MODE: u8 = 0x01;
pub const VEND_WRITE: u8 = 0x02;
pub const VEND_MULTI_WRITE: u8 = 0x06;
pub const VEND_MULTI_READ: u8 = 0x07;
pub const VEND_READ_EEPROM: u8 = 0x09;
pub const VEND_WRITE_FCE: u8 = 0x42;
pub const VEND_WRITE_CFG: u8 = 0x46;
pub const VEND_READ_CFG: u8 = 0x47;

/// bmRequestType: 제조사·장치·OUT / IN
pub const RT_OUT: u8 = 0x40;
pub const RT_IN: u8 = 0xC0;

/// 주소 위 두 비트로 고르는 공간 (리눅스 `MT_VEND_TYPE_*`)
pub const TYPE_EEPROM: u32 = 1 << 31;
pub const TYPE_CFG: u32 = 1 << 30;
pub const TYPE_MASK: u32 = TYPE_EEPROM | TYPE_CFG;

/// `DEV_MODE` 의 값: 펌웨어 리셋 · 인터럽트 벡터(IVB) 올리고 시작
pub const DEV_MODE_FW_RESET: u16 = 0x01;
pub const DEV_MODE_LOAD_IVB: u16 = 0x12;

// ---------------------------------------------------------------- 레지스터
pub const ASIC_VERSION: u32 = 0x0000;
pub const CMB_CTRL: u32 = 0x0020;
pub const CMB_CTRL_XTAL_RDY: u32 = 1 << 22;
pub const CMB_CTRL_PLL_LD: u32 = 1 << 23;

pub const EFUSE_CTRL: u32 = 0x0024;
pub const EFUSE_CTRL_AOUT: u32 = 0x3F;
pub const EFUSE_CTRL_MODE: u32 = 0x3 << 6;
pub const EFUSE_CTRL_AIN: u32 = 0x3FF << 16;
pub const EFUSE_CTRL_KICK: u32 = 1 << 30;
pub const EFUSE_CTRL_SEL: u32 = 1 << 31;
pub const EFUSE_DATA_BASE: u32 = 0x0028;

pub const WLAN_FUN_CTRL: u32 = 0x0080;
pub const WLAN_EN: u32 = 1 << 0;
pub const WLAN_CLK_EN: u32 = 1 << 1;
pub const WLAN_RESET_RF: u32 = 1 << 2;
pub const WLAN_RESET: u32 = 1 << 3;
pub const WLAN_FRC_WL_ANT_SEL: u32 = 1 << 5;
pub const WLAN_GPIO_OUT_EN: u32 = 0xFF << 24;

pub const WPDMA_GLO_CFG: u32 = 0x0208;
pub const WPDMA_TX_BUSY: u32 = 1 << 1;
pub const WPDMA_RX_BUSY: u32 = 1 << 3;

pub const FCE_DMA_ADDR: u16 = 0x0230;
pub const FCE_DMA_LEN: u16 = 0x0234;

pub const USB_DMA_CFG: u32 = 0x0238;
pub const USB_DMA_RX_AGG_TOUT_MASK: u32 = 0xFF;
pub const USB_DMA_UDMA_TX_WL_DROP: u32 = 1 << 16;
pub const USB_DMA_RX_DROP_OR_PAD: u32 = 1 << 18;
pub const USB_DMA_RX_BULK_AGG_EN: u32 = 1 << 21;
pub const USB_DMA_RX_BULK_EN: u32 = 1 << 22;
pub const USB_DMA_TX_BULK_EN: u32 = 1 << 23;

pub const COM_REG0: u32 = 0x0730;
pub const FCE_PSE_CTRL: u32 = 0x0800;
pub const TX_CPU_FROM_FCE_BASE_PTR: u32 = 0x09A0;
pub const TX_CPU_FROM_FCE_MAX_COUNT: u32 = 0x09A4;
pub const TX_CPU_FROM_FCE_CPU_DESC_IDX: u32 = 0x09A8;
pub const FCE_PDMA_GLOBAL_CONF: u32 = 0x09C4;
pub const FCE_SKIP_FS: u32 = 0x0A6C;

pub const MAC_CSR0: u32 = 0x1000;
pub const MAC_SYS_CTRL: u32 = 0x1004;
pub const MAC_SYS_RESET_CSR: u32 = 1 << 0;
pub const MAC_SYS_RESET_BBP: u32 = 1 << 1;

// ---------------------------------------------------------------- 칩 안 MCU 통신 (TXINFO 한 낱말)
/// 보낼 곳: CPU 보내기 포트
pub const CPU_TX_PORT: u32 = 2;
pub const MSG_PORT_SHIFT: u32 = 27;
pub const MSG_SEQ_SHIFT: u32 = 16;
pub const MSG_CMD_SHIFT: u32 = 20;
pub const MSG_TYPE_CMD: u32 = 1 << 30;
/// 응답 낱말의 순번(16..19)·사건 종류(20..23). 0 = 명령 끝 (원본 `CMD_DONE`)
pub const RESP_EVT_CMD_DONE: u32 = 0;

/// MCU 명령 번호·기능 번호
pub const CMD_FUN_SET_OP: u32 = 1;
pub const FUNC_Q_SELECT: u32 = 1;

/// 칩 번호(위 16 비트)가 MT76x0 인가
pub fn is_mt76x0(rev: u32) -> bool {
    matches!(rev >> 16, 0x7610 | 0x7630 | 0x7650)
}

// ---- 2단계 (MAC·BBP·RF 처음 설정) — 주소는 MediaTek 원본 헤더(rtmp_mac.h·ral_nmac.h·fce.h·mac_usb.h·rlt_phy.h)와 같음 ----
pub const CMD_RANDOM_READ: u32 = 10;
pub const CMD_RANDOM_WRITE: u32 = 12;
/// MCU 가 보는 MAC 공간 시작 (원본 `WlanMemmapOffset`)
pub const WLAN_MEMMAP_OFFSET: u32 = 0x0041_0000;
/// RF 주소 낱말의 RF 고름 비트
pub const RF_SELECT: u32 = 1 << 31;
pub const WMM_CTRL: u32 = 0x0230;
pub const USB_CYC_CFG: u32 = 0x02A4;
pub const PBF_SYS_CTRL: u32 = 0x0400;
pub const FCE_L2_STUFF: u32 = 0x080C;
pub const FCE_L2_WR_MPDU_LEN_EN: u32 = 1 << 4;
pub const MAX_LEN_CFG: u32 = 0x1018;
pub const BCN_TIME_CFG: u32 = 0x1114;
/// TSF 셈·TSF 맞춤 방식·TBTT·비콘 만들기 (원본 BCN_TIME_CFG_STRUC 비트 16..20)
pub const BCN_TIME_SYNC_BITS: u32 = 0x1F << 16;
pub const MAC_STATUS_CFG: u32 = 0x1200;
pub const TX_SW_CFG1: u32 = 0x1334;
pub const TXOP_CTRL_CFG: u32 = 0x1340;
pub const EXT_CCA_CFG: u32 = 0x141C;
pub const RX_STA_CNT0: u32 = 0x1700;
pub const MAC_WCID_BASE: u32 = 0x1800;
pub const H2M_MAILBOX_CSR: u32 = 0x7010;
pub const H2M_INT_SRC: u32 = 0x7024;
pub const H2M_BBP_AGENT: u32 = 0x7028;
pub const MAC_WCID_ATTRIBUTE_BASE: u32 = 0xA800;
pub const SHARED_KEY_MODE_BASE: u32 = 0xB000;
/// eFuse 안 자리 (원본 rtmp_chip.h): TR 스위치 방식 낱말·주파수 보정
pub const EE_TRSW: usize = 0x24;
pub const EE_FREQ_OFFSET: usize = 0x3A;

// ---- 3단계 (채널·보정·MAC 켜기·받기 거름) — 주소는 MediaTek 원본 헤더(rtmp_mac.h·ral_nmac.h·mcu_and.h)와 같음 ----
/// MCU 보정 명령 (원본 `CMD_CALIBRATION_OP`) — 자료 = 보정 번호·값 (32 비트 둘)
pub const CMD_CALIBRATION_OP: u32 = 31;
pub const CAL_R: u32 = 1;
pub const CAL_RXDCOC: u32 = 2;
pub const CAL_LC: u32 = 3;
pub const CAL_LOFT: u32 = 4;
pub const CAL_TXIQ: u32 = 5;
pub const CAL_RXIQ: u32 = 8;
pub const CAL_RX_GROUP_DELAY: u32 = 10;
pub const CAL_TX_GROUP_DELAY: u32 = 11;
pub const MAC_ADDR_DW0: u32 = 0x1008;
pub const MAC_ADDR_DW1: u32 = 0x100C;
pub const MAC_BSSID_DW0: u32 = 0x1010;
pub const MAC_BSSID_DW1: u32 = 0x1014;
pub const XIFS_TIME_CFG: u32 = 0x1100;
pub const TX_BAND_CFG: u32 = 0x132C;
pub const RX_FILTR_CFG: u32 = 0x1400;
pub const TX_ALC_CFG_0: u32 = 0x13B0;
pub const TX_ALC_CFG_1: u32 = 0x13B4;
pub const TX0_RF_GAIN_CORR: u32 = 0x13A0;
pub const TX0_RF_GAIN_ATTEN: u32 = 0x13A8;
pub const TX_ALC_VGA3: u32 = 0x13C8;
pub const RF_MISC: u32 = 0x0518;
pub const BBP_CORE_R1: u32 = 0x2004;
pub const BBP_REG_2124: u32 = 0x2124;
pub const MAC_SYS_ENABLE_TX: u32 = 1 << 2;
pub const MAC_SYS_ENABLE_RX: u32 = 1 << 3;
