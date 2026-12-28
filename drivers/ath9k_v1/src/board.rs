// made in Kim.T.W. 수정일 : 2026-12-19
//! 보드 값 쓰기 (`set_board_values`) — Linux v6.6.60 `ath9k/ar9003_eeprom.c` 의 `ath9k_hw_ar9300_set_board_values` 와 그 아래 함수들
//! (`xpa_timing_control`·`xpa_bias_level`·`ant_ctrl_apply`·`drive_strength`·`xlna_bias_strength`·`atten_apply`·`quick_drop`·`internal_regulator`·`apply_tuning_caps`·
//! `minccapwr_thresh`·`txend_to_xpa_off`·`thermometer`·`thermo_cal`)을 **AR9565 가지만** 옮긴 것이다. 다른 칩에서만 일하는 가지는 리눅스도 AR9565 에서는 건너뛴다 — 건너뛰는 이유를 줄마다 적었다.
//! 레지스터 값: `ar9003_phy.h`·`reg_mci.h`. Copyright (c) 2008-2011 Atheros Communications Inc. — ISC 허가 (Permission to use, copy, modify, and/or distribute this software for any purpose with or without fee is hereby granted, provided that the above copyright notice and this permission notice appear in all copies).
//!
//! 가정: `bt_ant_diversity` 는 기본 거짓 (PCI 부분 번호 표의 `BT_ANT_DIV` 보드는 뒤 단계에서 켠다). 사슬 마스크는 `fill_cap_info` 대로 AR9565 = 칩 1 사슬.

use crate::bus::Bus;
use crate::eep::Eep;
use crate::regdefs::*;

/// 설정 그림 안 자리 (`rust/tools/ath9k_eep_gen.py` 구조체 설명으로 계산)
pub(crate) const OFF_TUNING_CAPS: usize = 40;
pub(crate) const OFF_FEATURE: usize = 42;
pub(crate) const OFF_MISC_CONFIG: usize = 43;
pub(crate) const OFF_SWREG: usize = 49;
pub(crate) const OFF_MODAL_2G: usize = 53;
pub(crate) const OFF_MODAL_5G: usize = 418;
pub(crate) const OFF_EXT1_MISC_ENABLE: usize = 127;
pub(crate) const OFF_EXT2_XATTEN: usize = 491; // DBLow[3] MarginLow[3] DBHigh[3] MarginHigh[3]
/// 모달 머리 안 자리
pub(crate) const M_ANT_COMMON: usize = 0;
pub(crate) const M_ANT_COMMON2: usize = 4;
pub(crate) const M_ANT_CHAIN: usize = 8;
pub(crate) const M_XATTEN_DB: usize = 14;
pub(crate) const M_XATTEN_MARGIN: usize = 17;
pub(crate) const M_NOISE_THRESH: usize = 27;
pub(crate) const M_XPA_BIAS: usize = 42;
pub(crate) const M_TX_END_XPA_OFF: usize = 49;
pub(crate) const M_SWITCHCOM_SPDT: usize = 61;

/// 리눅스 `AR9300_EEP_ANTDIV_CONTROL_DEFAULT_VALUE` (AR9565 는 설정 값을 안 읽고 이 값)
const ANTDIV_DEFAULT: u32 = 0xc9;

const ANT_DIV_COMB_LNA2: u32 = 1;
const ANT_DIV_COMB_LNA1: u32 = 2;

/// 채널 (모양 정보만)
#[derive(Clone, Copy, Debug)]
pub struct Chan {
    pub freq: u16,
    pub is_2g: bool,
}

/// 보드 설정에 쓰는 바깥 값
#[derive(Clone, Copy, Debug)]
pub struct BoardCfg {
    /// `ah->txchainmask` · `caps.tx_chainmask` (AR9565 = 1)
    pub tx_chainmask: u8,
    /// `common->bt_ant_diversity`
    pub bt_ant_diversity: bool,
}

impl BoardCfg {
    /// `fill_cap_info` 에서: 설정 값 마스크를 칩 사슬(AR9565 = 1) 로 줄이고, 0 이면 칩 값
    pub fn from_eep(e: &Eep) -> Self {
        let m = e.tx_mask() & 1;
        Self { tx_chainmask: if m != 0 { m } else { 1 }, bt_ant_diversity: false }
    }
}

fn rmw(bus: &mut impl Bus, reg: u32, set: u32, clr: u32) {
    let v = bus.rd(reg);
    bus.wr(reg, (v & !clr) | set);
}

/// `REG_RMW_FIELD` — 값을 칸의 가장 낮은 비트에 맞춰 넣는다
fn rmw_field(bus: &mut impl Bus, reg: u32, mask: u32, val: u32) {
    let s = mask.trailing_zeros();
    rmw(bus, reg, (val << s) & mask, mask);
}

fn le32(e: &Eep, off: usize) -> u32 {
    u32::from_le_bytes([e.0[off], e.0[off + 1], e.0[off + 2], e.0[off + 3]])
}

fn le16(e: &Eep, off: usize) -> u16 {
    u16::from_le_bytes([e.0[off], e.0[off + 1]])
}

fn modal(is_2g: bool) -> usize {
    if is_2g {
        OFF_MODAL_2G
    } else {
        OFF_MODAL_5G
    }
}

/// `interpolate`
fn interpolate(x: i32, xa: i32, xb: i32, ya: i32, yb: i32) -> i32 {
    let bf = 2 * (yb - ya) * (x - xa) / (xb - xa);
    let factor = bf / 2;
    let plus = bf % 2;
    ya + factor + plus
}

/// `ar9003_hw_power_interpolate`
fn power_interpolate(x: i32, px: &[i32], py: &[i32]) -> i32 {
    let (mut lx, mut ly, mut lhave) = (0, 0, false);
    let (mut hx, mut hy, mut hhave) = (0, 0, false);
    for (ip, &pxi) in px.iter().enumerate() {
        let dx = x - pxi;
        if dx <= 0 && (!hhave || dx > (x - hx)) {
            hx = pxi;
            hy = py[ip];
            hhave = true;
        }
        if dx >= 0 && (!lhave || dx < (x - lx)) {
            lx = pxi;
            ly = py[ip];
            lhave = true;
        }
    }
    if lhave {
        if hhave {
            if hx == lx {
                ly
            } else {
                interpolate(x, lx, hx, ly, hy)
            }
        } else {
            ly
        }
    } else if hhave {
        hy
    } else {
        -(1 << 30)
    }
}

/// `ar9003_hw_atten_chain_get` / `_margin` (사슬 0) — `base_off` = 5G 아래·가운데·위 표의 자리 시작, `modal_off` 는 모달 안 자리
fn atten_get(e: &Eep, chan: Chan, modal_field: usize, low: usize, high: usize) -> u16 {
    if chan.is_2g {
        return e.0[OFF_MODAL_2G + modal_field] as u16;
    }
    if e.0[low] != 0 {
        let t = [e.0[low] as i32, e.0[OFF_MODAL_5G + modal_field] as i32, e.0[high] as i32];
        let f = [5180, 5500, 5785];
        return power_interpolate(chan.freq as i32, &f, &t) as u16;
    }
    e.0[OFF_MODAL_5G + modal_field] as u16
}

/// `ath9k_hw_ar9300_set_board_values` (AR9565)
pub fn set_board_values(bus: &mut impl Bus, e: &Eep, chan: Chan, cfg: BoardCfg) {
    let is2g = chan.is_2g;
    let m = modal(is2g);
    let feature = e.0[OFF_FEATURE];
    let misc = e.0[OFF_MISC_CONFIG];

    // xpa_timing_control_apply: 9300·9340·9580·9531·9561 만 → AR9565 는 건너뜀

    // xpa_bias_level_apply (9462·9550·9565: CH0_TOP 만)
    rmw_field(bus, AR_CH0_TOP, AR_CH0_TOP_XPABIASLVL, e.0[m + M_XPA_BIAS] as u32);

    // ant_ctrl_apply
    rmw_field(bus, AR_PHY_SWITCH_COM, AR_SWITCH_TABLE_COM_AR9462_ALL, le32(e, m + M_ANT_COMMON));
    rmw_field(bus, AR_PHY_GLB_CONTROL, AR_SWITCH_TABLE_COM_SPDT_ALL, le16(e, m + M_SWITCHCOM_SPDT) as u32);
    rmw(bus, AR_PHY_GLB_CONTROL, AR_BTCOEX_CTRL_SPDT_ENABLE, 0);
    rmw_field(bus, AR_PHY_SWITCH_COM_2, AR_SWITCH_TABLE_COM2_ALL, le32(e, m + M_ANT_COMMON2));
    // 사슬마다 (AR9565 는 1 사슬: rx·tx 마스크 모두 사슬 0 만)
    rmw_field(bus, AR_PHY_SWITCH_CHAIN_0, AR_SWITCH_TABLE_ALL, le16(e, m + M_ANT_CHAIN) as u32);
    // 안테나 다양성 (`EEP_ANT_DIV_CTL1` = AR9565 는 고정 값 0xc9)
    let value = ANTDIV_DEFAULT;
    let mut regval = bus.rd(AR_PHY_MC_GAIN_CTRL);
    regval &= !AR_ANT_DIV_CTRL_ALL;
    regval |= (value & 0x3f) << AR_ANT_DIV_CTRL_ALL_S;
    regval &= !AR_PHY_ANT_DIV_LNADIV;
    regval |= ((value >> 6) & 1) << AR_PHY_ANT_DIV_LNADIV_S;
    if cfg.bt_ant_diversity {
        regval |= 1 << AR_PHY_ANT_SW_RX_PROT_S;
        rmw(bus, AR_PHY_RESTART, AR_PHY_RESTART_ENABLE_DIV_M2FLAG, 0);
        rmw(bus, AR_BTCOEX_WL_LNADIV, AR_BTCOEX_WL_LNADIV_FORCE_ON, 0);
    } else {
        regval &= !(1 << AR_PHY_ANT_DIV_LNADIV_S);
        regval &= !(1 << AR_PHY_ANT_SW_RX_PROT_S);
        rmw(bus, AR_PHY_MC_GAIN_CTRL, 0, 1 << AR_PHY_ANT_SW_RX_PROT_S);
        rmw(bus, AR_BTCOEX_WL_LNADIV, 0, AR_BTCOEX_WL_LNADIV_FORCE_ON);
    }
    bus.wr(AR_PHY_MC_GAIN_CTRL, regval);
    let mut rv = bus.rd(AR_PHY_CCK_DETECT);
    rv &= !AR_FAST_DIV_ENABLE;
    rv |= ((value >> 7) & 1) << AR_FAST_DIV_ENABLE_S;
    if cfg.bt_ant_diversity {
        rv |= AR_FAST_DIV_ENABLE;
    }
    bus.wr(AR_PHY_CCK_DETECT, rv);
    // 능력 ANT_DIV_COMB (`ant_div_ctl1 >> 6 == 3` → 0xc9 은 참)
    if value >> 6 == 3 {
        let mut r = bus.rd(AR_PHY_MC_GAIN_CTRL);
        r &= !(AR_PHY_ANT_DIV_MAIN_LNACONF | AR_PHY_ANT_DIV_ALT_LNACONF | AR_PHY_ANT_DIV_ALT_GAINTB | AR_PHY_ANT_DIV_MAIN_GAINTB);
        r |= ANT_DIV_COMB_LNA1 << AR_PHY_ANT_DIV_MAIN_LNACONF_S;
        r |= ANT_DIV_COMB_LNA2 << AR_PHY_ANT_DIV_ALT_LNACONF_S;
        bus.wr(AR_PHY_MC_GAIN_CTRL, r);
    }

    // drive_strength_apply
    if misc & 1 != 0 {
        let mut r = bus.rd(AR_PHY_65NM_CH0_BIAS1);
        r &= !0x00ff_ffc0;
        for sh in [21, 18, 15, 12, 9, 6] {
            r |= 0x5 << sh;
        }
        bus.wr(AR_PHY_65NM_CH0_BIAS1, r);
        let mut r = bus.rd(AR_PHY_65NM_CH0_BIAS2);
        r &= !0xffff_ffe0;
        for sh in [29, 26, 23, 20, 17, 14, 11, 8, 5] {
            r |= 0x5 << sh;
        }
        bus.wr(AR_PHY_65NM_CH0_BIAS2, r);
        let mut r = bus.rd(AR_PHY_65NM_CH0_BIAS4);
        r &= !0xff80_0000;
        for sh in [29, 26, 23] {
            r |= 0x5 << sh;
        }
        bus.wr(AR_PHY_65NM_CH0_BIAS4, r);
    }

    // xlna_bias_strength_apply: AR9300 만 → 건너뜀

    // atten_apply (사슬 0). `config.alt_mingainidx` 거짓, `xatten_margin_cfg` 는 9485 만
    if cfg.tx_chainmask & 1 != 0 {
        let db = atten_get(e, chan, M_XATTEN_DB, OFF_EXT2_XATTEN, OFF_EXT2_XATTEN + 6);
        rmw_field(bus, AR_PHY_EXT_ATTEN_CTL_0, AR_PHY_EXT_ATTEN_CTL_XATTEN1_DB, db as u32);
        let mg = atten_get(e, chan, M_XATTEN_MARGIN, OFF_EXT2_XATTEN + 3, OFF_EXT2_XATTEN + 9);
        rmw_field(bus, AR_PHY_EXT_ATTEN_CTL_0, AR_PHY_EXT_ATTEN_CTL_XATTEN1_MARGIN, mg as u32);
    }

    // quick_drop_apply: 9300·9580·9340 만 → 건너뜀

    // internal_regulator_apply (9462·9565·9561: swreg 를 PMU1 에)
    if feature & 0x10 != 0 {
        bus.wr(AR_PHY_PMU1, le32(e, OFF_SWREG));
    } else {
        rmw_field(bus, AR_PHY_PMU1, AR_PHY_PMU1_PWD, 1);
    }

    // apply_tuning_caps
    if feature & 0x40 != 0 {
        let p = (e.0[OFF_TUNING_CAPS] & 0x7f) as u32;
        rmw_field(bus, AR_CH0_XTAL, AR_CH0_XTAL_CAPINDAC, p);
        rmw_field(bus, AR_CH0_XTAL, AR_CH0_XTAL_CAPOUTDAC, p);
    }

    // apply_minccapwr_thresh (칩 사슬 0 만)
    let en = e.0[OFF_EXT1_MISC_ENABLE];
    if ((is2g && en & 4 != 0) || (!is2g && en & 8 != 0)) && cfg.tx_chainmask & 1 != 0 {
        rmw_field(bus, AR_PHY_CCA_CTRL_0, AR_PHY_EXT_CCA0_THRESH62_1, e.0[m + M_NOISE_THRESH] as i8 as u32);
    }

    // txend_to_xpa_off_apply
    let v = e.0[m + M_TX_END_XPA_OFF] as u32;
    rmw_field(bus, AR_PHY_XPA_TIMING_CTL, AR_PHY_XPA_TIMING_CTL_TX_END_XPAB_OFF, v);
    rmw_field(bus, AR_PHY_XPA_TIMING_CTL, AR_PHY_XPA_TIMING_CTL_TX_END_XPAA_OFF, v);

    // thermometer_apply (칩 사슬 1 개 → CH0 만)
    let thermometer = ((misc >> 1) & 3) as i32 - 1;
    rmw_field(bus, AR_PHY_65NM_CH0_RXTX4, AR_PHY_65NM_CH0_RXTX4_THERM_ON_OVR, (thermometer >= 0) as u32);
    rmw_field(bus, AR_PHY_65NM_CH0_RXTX4, AR_PHY_65NM_CH0_RXTX4_THERM_ON, (thermometer == 0) as u32);

    // thermo_cal_apply: AR9462 2.0 이상만 → 건너뜀
}
