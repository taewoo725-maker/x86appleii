// made in Kim.T.W. 수정일 : 2026-12-19
//! 초기값 표 쓰기 — Linux v6.6.60 `ath9k/ar9003_phy.c` 의 `ar9003_hw_process_ini`·`ar9003_hw_prog_ini` 와 `ar9003_hw.c` 의 `ar9003_hw_init_mode_regs`(AR9565 1.0·1.1 가지)·
//! `ar9003_tx_gain_table_mode0~3`·`ar9003_rx_gain_table_mode0~1` 을 옮긴 것. 표 이름·열은 리눅스와 같다.
//! Copyright (c) 2008-2011 Atheros Communications Inc. — ISC 허가 (Permission to use, copy, modify, and/or distribute this software for any purpose with or without fee is hereby granted, provided that the above copyright notice and this permission notice appear in all copies).
//!
//! 여기까지만 옮겼다: **표 쓰기**. 리눅스 `process_ini` 가 표 뒤에 하는 `override_ini`·`set_channel_regs`·`set_chain_masks`·`apply_txpower` 는 설정 값 해석(EEPROM 전체 구조)이 먼저 있어야 해서 아직 없다.
//! 한 번 호출에 레지스터 쓰기 약 800 번(읽기 없음, 기다림 없음) — 빠르다.

use crate::bus::Bus;
use crate::initvals as t;

/// 표를 고르는 열 번호 (`modesIndex`): 5G HT20 = 1, 5G HT40 = 2, 2G HT40 = 3, 2G HT20 = 4
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    A20 = 1,
    A40 = 2,
    G40 = 3,
    G20 = 4,
}

impl Mode {
    pub fn is_5g(self) -> bool {
        matches!(self, Mode::A20 | Mode::A40)
    }
}

/// 설정 값에서 오는 이득 표 번호 (`txrxgain` 의 7:4 · 3:0). AR9565 는 송신 0~3, 수신 0~1 만 리눅스에 표가 있다
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Gains {
    pub tx: u8,
    pub rx: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IniError {
    /// 이 이득 번호는 AR9565 에 표가 없다(리눅스는 다른 칩 표로 빠진다 — 옮기지 않음)
    NoGainTable,
}

/// `DO_DELAY(x)` (`hw.h`): 쓰기 64 번마다 1 µs (PCI 가 아닌 USB 만 뺌)
fn do_delay(bus: &mut impl Bus, cnt: &mut u32) {
    *cnt += 1;
    if (*cnt).is_multiple_of(64) {
        bus.delay_us(1);
    }
}

/// `ar9003_hw_prog_ini` — 열 번호가 표 열 수 이상이면 1 로 (모드 없는 표). 쓰기 세는 값은 호출마다 0 에서 시작 (리눅스 지역 변수)
fn prog<const N: usize>(bus: &mut impl Bus, arr: &[[u32; N]], column: usize) {
    let col = if column >= N { 1 } else { column };
    let mut cnt = 0u32;
    for row in arr {
        bus.wr(row[0], row[col]);
        do_delay(bus, &mut cnt);
    }
}

/// `REG_WRITE_ARRAY` = `ath9k_hw_write_array` — 열 번호 그대로 (대체 없음), 쓰기 세는 값은 `process_ini` 전체가 공유
fn write_array<const N: usize>(bus: &mut impl Bus, arr: &[[u32; N]], column: usize, cnt: &mut u32) {
    for row in arr {
        bus.wr(row[0], row[column]);
        do_delay(bus, cnt);
    }
}

/// 표 쓰기 전체 (`ar9003_hw_process_ini` 의 표 부분). `rev_11` = 칩 고침이 1.1 이상(`AR_SREV_9565_11_OR_LATER`).
/// `fast_clock` = 능력 `ATH9K_HW_CAP_FASTCLOCK`, `ch2484` = 채널 2484 (일본)
pub fn program(bus: &mut impl Bus, rev_11: bool, mode: Mode, gains: Gains, fast_clock: bool, ch2484: bool) -> Result<(), IniError> {
    if gains.tx > 3 || gains.rx > 1 {
        return Err(IniError::NoGainTable);
    }
    let m = mode as usize;
    // 앞(PRE) → 중간(CORE) → 뒤(POST) 마다 SOC · MAC · BB · RADIO 차례. 9565 는 SOC 에 CORE 가 없고 PRE·POST 만 있다
    // PRE
    prog(bus, t::AR9565_1P0_SOC_PREAMBLE, m);
    // CORE
    prog(bus, t::AR9565_1P0_MAC_CORE, m);
    prog(bus, t::AR9565_1P0_BASEBAND_CORE, m);
    prog(bus, t::AR9565_1P0_RADIO_CORE, m);
    // POST
    prog(bus, t::AR9565_1P0_SOC_POSTAMBLE, m);
    prog(bus, t::AR9331_1P1_MAC_POSTAMBLE, m);
    prog(bus, t::AR9565_1P0_BASEBAND_POSTAMBLE, m);
    if rev_11 {
        prog(bus, t::AR9565_1P1_RADIO_POSTAMBLE, m);
    } else {
        prog(bus, t::AR9565_1P0_RADIO_POSTAMBLE, m);
    }
    // 수신 이득 (열 1) — `REG_WRITE_ARRAY`
    let mut wcnt = 0u32;
    match gains.rx {
        0 => write_array(bus, t::AR9565_1P0_COMMON_RX_GAIN_TABLE, 1, &mut wcnt),
        _ => write_array(bus, t::AR9565_1P0_COMMON_WO_XLNA_RX_GAIN_TABLE, 1, &mut wcnt),
    }
    // 송신 이득 (열 modesIndex). 0·2 = low_ob_db, 1 = high_ob_db, 3 = high_power
    match gains.tx {
        0 | 2 => write_array(bus, t::AR9565_1P0_MODES_LOW_OB_DB_TX_GAIN_TABLE, m, &mut wcnt),
        1 => write_array(bus, t::AR9565_1P0_MODES_HIGH_OB_DB_TX_GAIN_TABLE, m, &mut wcnt),
        _ => write_array(bus, t::AR9565_1P0_MODES_HIGH_POWER_TX_GAIN_TABLE, m, &mut wcnt),
    }
    if mode.is_5g() && fast_clock {
        write_array(bus, t::AR9565_1P0_MODES_FAST_CLOCK, m, &mut wcnt);
    }
    // iniAdditional: AR9565 는 안 채움
    if ch2484 {
        prog(bus, t::AR9300_2P2_BASEBAND_CORE_TXFIR_COEFF_JAPAN_2484, 1);
    }
    Ok(())
}
