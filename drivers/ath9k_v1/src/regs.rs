// made in Kim.T.W. 수정일 : 2026-12-19
//! 레지스터 주소·비트 — Linux v6.6.60 `ath9k/reg.h` · `ath9k/phy.h` · `ath/reg.h` · `ath9k/ar9003_eeprom.h` · `ath9k/eeprom.h` 에서 AR9003 집안(AR9340·AR9550 갈래 제외)에 맞는 값만.
//! Copyright (c) 2008-2011 Atheros Communications Inc. — ISC 허가 (Permission to use, copy, modify, and/or distribute this software for any purpose with or without fee is hereby granted, provided that the above copyright notice and this permission notice appear in all copies).

pub const AR_CR: u32 = 0x0008;
pub const AR_CFG: u32 = 0x0014;
pub const AR_CFG_HALT_REQ: u32 = 0x0000_0800;
pub const AR_CFG_HALT_ACK: u32 = 0x0000_1000;
pub const AR_Q_TXE: u32 = 0x0840;
/// AR9003 쪽 수신 켜기 비트 (`AR_CR_RXE`)
pub const AR_CR_RXE: u32 = 0x0000_000c;

pub const AR_RC: u32 = 0x4000;
pub const AR_RC_HOSTIF: u32 = 0x0000_0100;
/// 우회용 레지스터 (`AR_WA`)
pub const AR_WA: u32 = 0x4004;
pub const AR_WA_D3_L1_DISABLE: u32 = 1 << 14;
pub const AR_WA_ASPM_TIMER_BASED_DISABLE: u32 = 1 << 17;
pub const AR_WA_BIT22: u32 = 1 << 22;
pub const AR_INTR_SYNC_CAUSE: u32 = 0x4028;
pub const AR_INTR_SYNC_ENABLE: u32 = 0x402c;
pub const AR_INTR_SYNC_RADM_CPL_TIMEOUT: u32 = 0x0000_1000;
pub const AR_INTR_SYNC_LOCAL_TIMEOUT: u32 = 0x0000_2000;
/// 칩 판 (`AR_SREV`)
pub const AR_SREV: u32 = 0x4020;
pub const AR_SREV_ID: u32 = 0x0000_00FF;
pub const AR_SREV_VERSION: u32 = 0x0000_00F0;
pub const AR_SREV_VERSION_S: u32 = 4;
pub const AR_SREV_REVISION: u32 = 0x0000_0007;
pub const AR_SREV_VERSION2: u32 = 0xFFFC_0000;
pub const AR_SREV_TYPE2_S: u32 = 12;
pub const AR_SREV_REVISION2: u32 = 0x0000_0F00;
pub const AR_SREV_REVISION2_S: u32 = 8;

pub const AR_SREV_VERSION_9300: u32 = 0x1c0;
pub const AR_SREV_VERSION_9485: u32 = 0x240;
pub const AR_SREV_VERSION_9462: u32 = 0x280;
pub const AR_SREV_VERSION_9565: u32 = 0x2C0;
pub const AR_SREV_VERSION_9580: u32 = 0x1C0;
pub const AR_SREV_REVISION_9565_10: u32 = 0;
pub const AR_SREV_REVISION_9565_101: u32 = 1;
pub const AR_SREV_REVISION_9565_11: u32 = 2;

pub const AR_EEPROM_STATUS_DATA: u32 = 0x4084;
pub const AR_EEPROM_STATUS_DATA_VAL: u32 = 0x0000_ffff;
pub const AR_EEPROM_STATUS_DATA_BUSY: u32 = 0x0001_0000;
pub const AR_EEPROM_STATUS_DATA_PROT_ACCESS: u32 = 0x0004_0000;
/// 칩 안 EEPROM 창 (`AR5416_EEPROM_OFFSET`) · 단어 간격 (`1 << AR5416_EEPROM_S`)
pub const AR5416_EEPROM_OFFSET: u32 = 0x2000;
pub const AR5416_EEPROM_S: u32 = 2;

pub const AR_RTC_RC: u32 = 0x7000;
pub const AR_RTC_RC_M: u32 = 0x0000_0003;
pub const AR_RTC_RC_MAC_WARM: u32 = 0x0000_0001;
pub const AR_RTC_RC_MAC_COLD: u32 = 0x0000_0002;
pub const AR_RTC_RESET: u32 = 0x7040;
pub const AR_RTC_RESET_EN: u32 = 0x0000_0001;
pub const AR_RTC_STATUS: u32 = 0x7044;
pub const AR_RTC_STATUS_M: u32 = 0x0000_000f;
pub const AR_RTC_STATUS_SHUTDOWN: u32 = 0x0000_0001;
pub const AR_RTC_STATUS_ON: u32 = 0x0000_0002;
pub const AR_RTC_FORCE_WAKE: u32 = 0x704c;
pub const AR_RTC_FORCE_WAKE_EN: u32 = 0x0000_0001;
pub const AR_RTC_FORCE_WAKE_ON_INT: u32 = 0x0000_0002;

/// 기저대역 칩 번호 (`AR_PHY_CHIP_ID`, `AR_PHY_BASE` 0x9800 + (6 << 2))
pub const AR_PHY_CHIP_ID: u32 = 0x9818;
/// 주소 시험에 쓰는 레지스터 (`AR_STA_ID0`) · 곁에 있는 `AR_STA_ID1` 의 절전 비트
pub const AR_STA_ID0: u32 = 0x8000;
pub const AR_STA_ID1: u32 = 0x8004;
pub const AR_STA_ID1_PWR_SAV: u32 = 0x0004_0000;

/// OTP (AR9340·AR9550 만 다른 주소 — 여기서는 뺌)
pub const AR9300_OTP_BASE: u32 = 0x14000;
pub const AR9300_OTP_STATUS: u32 = 0x15f18;
pub const AR9300_OTP_STATUS_TYPE: u32 = 0x7;
pub const AR9300_OTP_STATUS_VALID: u32 = 0x4;
pub const AR9300_OTP_READ_DATA: u32 = 0x15f1c;

/// 기다림 한계(µs)·한 번 간격(µs)·깨어나기 한계(µs) — `hw.h`
pub const AH_WAIT_TIMEOUT: u32 = 100_000;
pub const AH_TIME_QUANTUM: u32 = 10;
pub const POWER_UP_TIME: u32 = 10_000;
