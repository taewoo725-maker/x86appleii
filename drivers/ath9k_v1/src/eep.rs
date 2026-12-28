// made in Kim.T.W. 수정일 : 2026-12-19
//! 설정 값 그림(`struct ar9300_eeprom`, 1088 바이트) 읽기 도우미 — Linux v6.6.60 `ath9k/ar9003_eeprom.h` 의 구조체 배치(묶음·작은 바이트 먼저)를 따른다.
//! Copyright (c) 2008-2011 Atheros Communications Inc. — ISC 허가 (Permission to use, copy, modify, and/or distribute this software for any purpose with or without fee is hereby granted, provided that the above copyright notice and this permission notice appear in all copies).
//! 자리(offset)는 `rust/tools/ath9k_eep_gen.py` 의 구조체 설명으로 계산한 값이며, 시험이 기본 표 `x113` 의 C 원문 값(`txrxgain = 0x21` 등)과 대조한다.

use crate::eep_tmpl::EEP_SIZE;

pub const OFF_MAC: usize = 2;
pub const OFF_REG_DMN: usize = 28;
pub const OFF_TXRX_MASK: usize = 32;
pub const OFF_OP_FLAGS: usize = 33;
pub const OFF_EEP_MISC: usize = 34;
pub const OFF_DEVICE_TYPE: usize = 38;
pub const OFF_FEATURE_ENABLE: usize = 42;
pub const OFF_MISC_CONFIG: usize = 43;
pub const OFF_TXRXGAIN: usize = 48;

/// 설정 그림
#[derive(Clone)]
pub struct Eep(pub [u8; EEP_SIZE]);

impl Eep {
    pub fn mac(&self) -> [u8; 6] {
        let mut m = [0; 6];
        m.copy_from_slice(&self.0[OFF_MAC..OFF_MAC + 6]);
        m
    }
    /// `ar9003_hw_get_tx_gain_idx` — `txrxgain` 의 7:4
    pub fn tx_gain_idx(&self) -> u8 {
        (self.0[OFF_TXRXGAIN] >> 4) & 0xf
    }
    /// `ar9003_hw_get_rx_gain_idx` — `txrxgain` 의 3:0
    pub fn rx_gain_idx(&self) -> u8 {
        self.0[OFF_TXRXGAIN] & 0xf
    }
    pub fn tx_mask(&self) -> u8 {
        self.0[OFF_TXRX_MASK] >> 4
    }
    pub fn rx_mask(&self) -> u8 {
        self.0[OFF_TXRX_MASK] & 0xf
    }
    pub fn op_flags(&self) -> u8 {
        self.0[OFF_OP_FLAGS]
    }
    /// 규제 번호 0 (`EEP_REG_0` = `regDmn[0]` 작은 바이트 먼저)
    pub fn reg_dmn0(&self) -> u16 {
        u16::from_le_bytes([self.0[OFF_REG_DMN], self.0[OFF_REG_DMN + 1]])
    }
    /// `featureEnable` 의 2 번 비트 — 빠른 시계 (`ATH9K_HW_CAP_FASTCLOCK` 의 근거는 `ath9k_hw_fill_cap_info` 에서 따로 봐야 함)
    pub fn feature_fast_clock(&self) -> bool {
        self.0[OFF_FEATURE_ENABLE] & 0x04 != 0
    }
}

/// `is_valid_ether_addr` — 0 이 아니고 멀티캐스트 비트가 꺼진 주소
pub fn valid_ether_addr(m: &[u8; 6]) -> bool {
    m[0] & 1 == 0 && m.iter().any(|b| *b != 0)
}
