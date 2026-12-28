// made in Kim.T.W. 수정일 : 2026-12-19
//! 기저대역·합성기 설정 — Linux v6.6.60 `ath9k/ar9003_phy.c` (`set_channel`·`set_channel_regs`·`init_bb`·`set_chain_masks`·`override_ini`·`set_delta_slope`·`set_rfmode`·`spur_mitigate_ofdm`·
//! `spur_ofdm*`)와 `hw.c` (`ath9k_hw_init_pll` 의 AR9565 가지·`get_delta_slope_vals`·`synth_delay`)를 **AR9565 · 20 MHz(HT20) 채널만** 옮긴 것이다.
//! (HT40 가지는 리눅스에 있지만 이 드라이버는 20 MHz 만 쓰므로 뺐다. 1x1 이라 사슬 1 개.) 레지스터 값은 `regdefs.rs`(헤더에서 기계로 뽑음).
//! Copyright (c) 2008-2011 Atheros Communications Inc. — ISC 허가 (Permission to use, copy, modify, and/or distribute this software for any purpose with or without fee is hereby granted, provided that the above copyright notice and this permission notice appear in all copies).

use crate::bus::Bus;
use crate::eep::Eep;
use crate::regdefs::*;

pub(crate) const OFF_MODAL_2G: usize = 53;
pub(crate) const OFF_MODAL_5G: usize = 418;
pub(crate) const M_SPUR_CHANS: usize = 22;

fn rmw(bus: &mut impl Bus, reg: u32, set: u32, clr: u32) {
    let v = bus.rd(reg);
    bus.wr(reg, (v & !clr) | set);
}

fn rmw_field(bus: &mut impl Bus, reg: u32, mask: u32, val: u32) {
    let s = mask.trailing_zeros();
    rmw(bus, reg, (val << s) & mask, mask);
}

fn read_field(bus: &mut impl Bus, reg: u32, mask: u32) -> u32 {
    (bus.rd(reg) & mask) >> mask.trailing_zeros()
}

/// `ath9k_hw_init_pll` (AR9565 가지) + `ar9003_hw_compute_pll_control` (반·사분 속도 아님). 기다림: 1 ms + 100 µs
pub fn init_pll(bus: &mut impl Bus) {
    let pll = (0x5 << AR_RTC_9300_PLL_REFDIV.trailing_zeros()) | (0x2c << AR_RTC_9300_PLL_DIV.trailing_zeros());
    rmw_field(bus, AR_CH0_BB_DPLL2, AR_CH0_BB_DPLL2_PLL_PWD, 1);
    rmw_field(bus, AR_CH0_BB_DPLL2, AR_CH0_DPLL2_KD, 0x40);
    rmw_field(bus, AR_CH0_BB_DPLL2, AR_CH0_DPLL2_KI, 0x4);
    rmw_field(bus, AR_CH0_BB_DPLL1, AR_CH0_BB_DPLL1_REFDIV, 0x5);
    rmw_field(bus, AR_CH0_BB_DPLL1, AR_CH0_BB_DPLL1_NINI, 0x58);
    rmw_field(bus, AR_CH0_BB_DPLL1, AR_CH0_BB_DPLL1_NFRAC, 0x0);
    rmw_field(bus, AR_CH0_BB_DPLL2, AR_CH0_BB_DPLL2_OUTDIV, 0x1);
    rmw_field(bus, AR_CH0_BB_DPLL2, AR_CH0_BB_DPLL2_LOCAL_PLL, 0x1);
    rmw_field(bus, AR_CH0_BB_DPLL2, AR_CH0_BB_DPLL2_EN_NEGTRIG, 0x1);
    rmw_field(bus, AR_CH0_BB_DPLL3, AR_CH0_BB_DPLL3_PHASE_SHIFT, 0x6);
    rmw_field(bus, AR_CH0_BB_DPLL2, AR_CH0_BB_DPLL2_PLL_PWD, 0x0);
    bus.delay_us(1000);
    bus.wr(AR_RTC_PLL_CONTROL, pll | 0x40000);
    bus.delay_us(100); // RTC_PLL_SETTLE_DELAY (AR9340 만 1000)
    bus.wr(AR_RTC_SLEEP_CLK, AR_RTC_FORCE_DERIVED_CLK);
}

/// `ar9003_hw_set_channel` — 합성기 (`freq` MHz, 20 MHz 채널의 중심 = 합성 중심)
pub fn set_channel(bus: &mut impl Bus, freq: u32) {
    let (channel_sel, b_mode) = if freq < 4800 {
        let div = 120; // 25 MHz 시계가 아님
        let sel = (freq * 4) / div;
        let frac = (((freq * 4) % div) * 0x20000) / div;
        ((sel << 17) | frac, 1u32)
    } else {
        // CHANSEL_5G(freq) = freq * 0x8000 / 15, 배가기가 켜져 있어 2 로 나눈다
        (((freq * 0x8000) / 15) >> 1, 0)
    };
    let frac_mode = 1u32;
    let mode_ref_sel = 0u32;
    bus.wr(AR_PHY_SYNTH_CONTROL, b_mode << 29);
    rmw_field(bus, AR_PHY_65NM_CH0_SYNTH4, AR_PHY_SYNTH4_LONG_SHIFT_SELECT, 1);
    let r = (channel_sel << 2) | (frac_mode << 30) | (mode_ref_sel << 28);
    bus.wr(AR_PHY_65NM_CH0_SYNTH7, r);
    bus.wr(AR_PHY_65NM_CH0_SYNTH7, r | (1 << 31));
}

/// `ar9003_hw_set_channel_regs` (HT20) — `set11nmac2040` 포함(20 MHz → 0)
pub fn set_channel_regs(bus: &mut impl Bus) {
    let dac = bus.rd(AR_PHY_GEN_CTRL) & AR_PHY_GC_ENABLE_DAC_FIFO;
    let mut phymode = AR_PHY_GC_HT_EN | AR_PHY_GC_SHORT_GI_40 | dac | AR_PHY_GC_SINGLE_HT_LTF1;
    phymode |= bus.rd(AR_PHY_GEN_CTRL);
    phymode &= !AR_PHY_GC_GF_DETECT_EN;
    bus.wr(AR_PHY_GEN_CTRL, phymode);
    bus.wr(AR_2040_MODE, 0);
    bus.wr(AR_GTXTO, 25 << AR_GTXTO_TIMEOUT_LIMIT_S);
    bus.wr(AR_CST, 0xF << AR_CST_TIMEOUT_LIMIT_S);
}

/// `ar9003_hw_set_chain_masks` (칩 사슬 1 개: `caps.*_chainmask == 5` 아님, APM·tx==7 아님)
pub fn set_chain_masks(bus: &mut impl Bus, rx: u8, tx: u8) {
    bus.wr(AR_PHY_RX_CHAINMASK, rx as u32);
    bus.wr(AR_PHY_CAL_CHAINMASK, rx as u32);
    bus.wr(AR_SELFGEN_MASK, tx as u32);
}

/// `ar9003_hw_init_bb` — 기저대역 켜기 + 합성기가 안정되길 기다림 (`ath9k_hw_synth_delay`: 지연/10 + 100 µs, 한 번)
pub fn init_bb(bus: &mut impl Bus) {
    let synth_delay = bus.rd(AR_PHY_RX_DELAY) & AR_PHY_RX_DELAY_DELAY;
    bus.wr(AR_PHY_ACTIVE, AR_PHY_ACTIVE_EN);
    bus.delay_us(synth_delay / 10 + 100);
}

/// `ar9003_hw_mark_phy_inactive`
pub fn mark_phy_inactive(bus: &mut impl Bus) {
    bus.wr(AR_PHY_ACTIVE, AR_PHY_ACTIVE_DIS);
}

/// `ath9k_hw_get_delta_slope_vals` → (가수, 지수). `COEF_SCALE_S` = 24
fn delta_slope_vals(coef_scaled: u32) -> (u32, u32) {
    const COEF_SCALE_S: u32 = 24;
    let mut exp = 31u32;
    while exp > 0 {
        if (coef_scaled >> exp) & 1 != 0 {
            break;
        }
        exp -= 1;
    }
    let coef_exp = (14i32 - (exp as i32 - COEF_SCALE_S as i32)) as u32;
    let man = coef_scaled.wrapping_add(1 << (COEF_SCALE_S - coef_exp - 1));
    (man >> (COEF_SCALE_S - coef_exp), coef_exp.wrapping_sub(16))
}

/// `ar9003_hw_set_delta_slope` (20 MHz: 시계 `0x64000000`)
pub fn set_delta_slope(bus: &mut impl Bus, freq: u32) {
    let coef = 0x6400_0000u32 / freq;
    let (man, exp) = delta_slope_vals(coef);
    rmw_field(bus, AR_PHY_TIMING3, AR_PHY_TIMING3_DSC_MAN, man);
    rmw_field(bus, AR_PHY_TIMING3, AR_PHY_TIMING3_DSC_EXP, exp);
    let (man, exp) = delta_slope_vals((9 * coef) / 10);
    rmw_field(bus, AR_PHY_SGI_DELTA, AR_PHY_SGI_DSC_MAN, man);
    rmw_field(bus, AR_PHY_SGI_DELTA, AR_PHY_SGI_DSC_EXP, exp);
}

/// `ar9003_hw_set_rfmode` — `fast_clock` = 5 GHz 빠른 시계 (AR9003 은 늘 참)
pub fn set_rfmode(bus: &mut impl Bus, is_2g: bool) {
    let mut rf = if is_2g { AR_PHY_MODE_DYNAMIC } else { AR_PHY_MODE_OFDM };
    if !is_2g {
        rf |= AR_PHY_MODE_DYNAMIC | AR_PHY_MODE_DYN_CCK_DISABLE;
    }
    bus.wr(AR_PHY_MODE, rf);
}

/// 켜진 교정 (`ah->enabled_cals`)
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EnabledCals {
    pub tx_iq: bool,
    pub tx_cl: bool,
}

/// `ar9003_hw_override_ini` (AR9565 가지; 25 MHz 시계 가지는 AR934x 등만이라 뺌)
pub fn override_ini(bus: &mut impl Bus) -> EnabledCals {
    rmw(bus, AR_DIAG_SW, AR_DIAG_RX_DIS | AR_DIAG_RX_ABORT, 0);
    let mut val = bus.rd(AR_PCU_MISC_MODE2) & !AR_ADHOC_MCAST_KEYID_ENABLE;
    val |= AR_AGG_WEP_ENABLE_FIX | AR_AGG_WEP_ENABLE | AR_PCU_MISC_MODE2_CFP_IGNORE;
    bus.wr(AR_PCU_MISC_MODE2, val);
    bus.wr(AR_GLB_SWREG_DISCONT_MODE, AR_GLB_SWREG_DISCONT_EN_BT_WLAN);
    let tx_iq = read_field(bus, AR_PHY_TX_IQCAL_CONTROL_0, AR_PHY_TX_IQCAL_CONTROL_0_ENABLE_TXIQ_CAL) != 0;
    let tx_cl = bus.rd(AR_PHY_CL_CAL_CTL) & AR_PHY_CL_CAL_ENABLE != 0;
    EnabledCals { tx_iq, tx_cl }
}

/// `ath9k_hw_fbin2freq`
fn fbin2freq(fbin: u8, is_2g: bool) -> i32 {
    if fbin == 0xff {
        return fbin as i32;
    }
    if is_2g {
        2300 + fbin as i32
    } else {
        4800 + 5 * fbin as i32
    }
}

/// `ar9003_hw_spur_ofdm_clear`
fn spur_ofdm_clear(bus: &mut impl Bus) {
    rmw_field(bus, AR_PHY_TIMING4, AR_PHY_TIMING4_ENABLE_SPUR_FILTER, 0);
    rmw_field(bus, AR_PHY_TIMING11, AR_PHY_TIMING11_SPUR_FREQ_SD, 0);
    rmw_field(bus, AR_PHY_TIMING11, AR_PHY_TIMING11_SPUR_DELTA_PHASE, 0);
    rmw_field(bus, AR_PHY_SFCORR_EXT, AR_PHY_SFCORR_EXT_SPUR_SUBCHANNEL_SD, 0);
    rmw_field(bus, AR_PHY_TIMING11, AR_PHY_TIMING11_USE_SPUR_FILTER_IN_AGC, 0);
    rmw_field(bus, AR_PHY_TIMING11, AR_PHY_TIMING11_USE_SPUR_FILTER_IN_SELFCOR, 0);
    rmw_field(bus, AR_PHY_TIMING4, AR_PHY_TIMING4_ENABLE_SPUR_RSSI, 0);
    rmw_field(bus, AR_PHY_SPUR_REG, AR_PHY_SPUR_REG_EN_VIT_SPUR_RSSI, 0);
    rmw_field(bus, AR_PHY_SPUR_REG, AR_PHY_SPUR_REG_ENABLE_NF_RSSI_SPUR_MIT, 0);
    rmw_field(bus, AR_PHY_SPUR_REG, AR_PHY_SPUR_REG_ENABLE_MASK_PPM, 0);
    rmw_field(bus, AR_PHY_TIMING4, AR_PHY_TIMING4_ENABLE_PILOT_MASK, 0);
    rmw_field(bus, AR_PHY_TIMING4, AR_PHY_TIMING4_ENABLE_CHAN_MASK, 0);
    rmw_field(bus, AR_PHY_PILOT_SPUR_MASK, AR_PHY_PILOT_SPUR_MASK_CF_PILOT_MASK_IDX_A, 0);
    rmw_field(bus, AR_PHY_SPUR_MASK_A, AR_PHY_SPUR_MASK_A_CF_PUNC_MASK_IDX_A, 0);
    rmw_field(bus, AR_PHY_CHAN_SPUR_MASK, AR_PHY_CHAN_SPUR_MASK_CF_CHAN_MASK_IDX_A, 0);
    rmw_field(bus, AR_PHY_PILOT_SPUR_MASK, AR_PHY_PILOT_SPUR_MASK_CF_PILOT_MASK_A, 0);
    rmw_field(bus, AR_PHY_CHAN_SPUR_MASK, AR_PHY_CHAN_SPUR_MASK_CF_CHAN_MASK_A, 0);
    rmw_field(bus, AR_PHY_SPUR_MASK_A, AR_PHY_SPUR_MASK_A_CF_PUNC_MASK_A, 0);
    rmw_field(bus, AR_PHY_SPUR_REG, AR_PHY_SPUR_REG_MASK_RATE_CNTL, 0);
}

fn mask_index(freq_offset: i32) -> u32 {
    let mut m = (freq_offset << 4) / 5;
    if m < 0 {
        m -= 1;
    }
    (m & 0x7f) as u32
}

/// `ar9003_hw_spur_ofdm_work` + `ar9003_hw_spur_ofdm` (20 MHz)
fn spur_ofdm_work(bus: &mut impl Bus, freq_offset: i32, range: i32, synth_freq: i32) {
    let spur_freq_sd = (((freq_offset << 9) / 11) & 0x3ff) as u32;
    let spur_delta_phase = (((freq_offset << 18) / 5) & 0xfffff) as u32;
    rmw_field(bus, AR_PHY_TIMING4, AR_PHY_TIMING4_ENABLE_SPUR_FILTER, 1);
    rmw_field(bus, AR_PHY_TIMING11, AR_PHY_TIMING11_SPUR_FREQ_SD, spur_freq_sd);
    rmw_field(bus, AR_PHY_TIMING11, AR_PHY_TIMING11_SPUR_DELTA_PHASE, spur_delta_phase);
    rmw_field(bus, AR_PHY_SFCORR_EXT, AR_PHY_SFCORR_EXT_SPUR_SUBCHANNEL_SD, 0);
    rmw_field(bus, AR_PHY_TIMING11, AR_PHY_TIMING11_USE_SPUR_FILTER_IN_AGC, 1);
    if !(range == 10 && synth_freq == 2437) {
        rmw_field(bus, AR_PHY_TIMING11, AR_PHY_TIMING11_USE_SPUR_FILTER_IN_SELFCOR, 1);
    }
    rmw_field(bus, AR_PHY_TIMING4, AR_PHY_TIMING4_ENABLE_SPUR_RSSI, 1);
    rmw_field(bus, AR_PHY_SPUR_REG, AR_PHY_SPUR_REG_SPUR_RSSI_THRESH, 34);
    rmw_field(bus, AR_PHY_SPUR_REG, AR_PHY_SPUR_REG_EN_VIT_SPUR_RSSI, 1);
    if read_field(bus, AR_PHY_MODE, AR_PHY_MODE_DYNAMIC) == 1 {
        rmw_field(bus, AR_PHY_SPUR_REG, AR_PHY_SPUR_REG_ENABLE_NF_RSSI_SPUR_MIT, 1);
    }
    let mi = mask_index(freq_offset);
    rmw_field(bus, AR_PHY_SPUR_REG, AR_PHY_SPUR_REG_ENABLE_MASK_PPM, 1);
    rmw_field(bus, AR_PHY_TIMING4, AR_PHY_TIMING4_ENABLE_PILOT_MASK, 1);
    rmw_field(bus, AR_PHY_TIMING4, AR_PHY_TIMING4_ENABLE_CHAN_MASK, 1);
    rmw_field(bus, AR_PHY_PILOT_SPUR_MASK, AR_PHY_PILOT_SPUR_MASK_CF_PILOT_MASK_IDX_A, mi);
    rmw_field(bus, AR_PHY_SPUR_MASK_A, AR_PHY_SPUR_MASK_A_CF_PUNC_MASK_IDX_A, mi);
    rmw_field(bus, AR_PHY_CHAN_SPUR_MASK, AR_PHY_CHAN_SPUR_MASK_CF_CHAN_MASK_IDX_A, mi);
    rmw_field(bus, AR_PHY_PILOT_SPUR_MASK, AR_PHY_PILOT_SPUR_MASK_CF_PILOT_MASK_A, 0xc);
    rmw_field(bus, AR_PHY_CHAN_SPUR_MASK, AR_PHY_CHAN_SPUR_MASK_CF_CHAN_MASK_A, 0xc);
    rmw_field(bus, AR_PHY_SPUR_MASK_A, AR_PHY_SPUR_MASK_A_CF_PUNC_MASK_A, 0xa0);
    rmw_field(bus, AR_PHY_SPUR_REG, AR_PHY_SPUR_REG_MASK_RATE_CNTL, 0xff);
}

/// `ar9003_hw_spur_ofdm_9565`
fn spur_ofdm_9565(bus: &mut impl Bus, freq_offset: i32) {
    let mi = mask_index(freq_offset);
    rmw_field(bus, AR_PHY_PILOT_SPUR_MASK, AR_PHY_PILOT_SPUR_MASK_CF_PILOT_MASK_IDX_B, mi);
    rmw_field(bus, AR_PHY_SPUR_MASK_B, AR_PHY_SPUR_MASK_A_CF_PUNC_MASK_IDX_A, mi);
    rmw_field(bus, AR_PHY_CHAN_SPUR_MASK, AR_PHY_CHAN_SPUR_MASK_CF_CHAN_MASK_IDX_B, mi);
    rmw_field(bus, AR_PHY_PILOT_SPUR_MASK, AR_PHY_PILOT_SPUR_MASK_CF_PILOT_MASK_B, 0xe);
    rmw_field(bus, AR_PHY_CHAN_SPUR_MASK, AR_PHY_CHAN_SPUR_MASK_CF_CHAN_MASK_B, 0xe);
    rmw_field(bus, AR_PHY_SPUR_MASK_B, AR_PHY_SPUR_MASK_A_CF_PUNC_MASK_A, 0xa0);
}

/// `ar9003_hw_spur_mitigate` (AR9565: CCK 는 안 함, OFDM 만 — 20 MHz)
pub fn spur_mitigate(bus: &mut impl Bus, e: &Eep, freq: i32, is_2g: bool) {
    let base = if is_2g { OFF_MODAL_2G } else { OFF_MODAL_5G } + M_SPUR_CHANS;
    let spurs = &e.0[base..base + 5];
    if spurs[0] == 0 {
        return;
    }
    let range = 10;
    let synth_freq = freq;
    spur_ofdm_clear(bus);
    let mut i = 0;
    while i < 5 && spurs[i] != 0 {
        let off = fbin2freq(spurs[i], is_2g) - synth_freq;
        if off.abs() < range {
            spur_ofdm_work(bus, off, range, synth_freq);
            if i < 4 {
                let off2 = fbin2freq(spurs[i + 1], is_2g) - synth_freq;
                if off2.abs() < range {
                    spur_ofdm_9565(bus, off2);
                }
            }
            break;
        }
        i += 1;
    }
}
