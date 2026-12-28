// made in Kim.T.W. 수정일 : 2026-12-19
//! 송신 전력 — Linux v6.6.60 `ath9k/ar9003_eeprom.c` 의 `ath9k_hw_ar9300_set_txpower` 와 그 부품
//! (`ar9003_hw_get_target_power_eeprom`·`ar9003_hw_eeprom_get_*_tgt_pwr`·`ar9003_hw_power_interpolate`·`interpolate`·
//! `ar9003_hw_set_power_per_rate_table`·`ar9003_hw_get_max_edge_power`·`ar9003_hw_tx_power_regwrite`·`ar9003_hw_selfgen_tpc_txpower`·
//! `ar9003_hw_calibration_apply`·`ar9003_hw_cal_pier_get`·`ar9003_hw_power_control_override`), `hw.c` `ath9k_hw_apply_txpower`,
//! `eeprom.c` `ath9k_hw_get_scaled_power` 를 **AR9565 · 20 MHz · 사슬 1 개** 로 옮긴 것이다.
//! Copyright (c) 2008-2011 Atheros Communications Inc. — ISC 허가 (Permission to use, copy, modify, and/or distribute this software for any purpose with or without fee is hereby granted, provided that the above copyright notice and this permission notice appear in all copies).
//!
//! 리눅스와 다른 점(꼭 알 것):
//! - **규제 입력은 고정값이다.** 리눅스는 나라(`ath9k_regd_get_ctl`)와 mac80211 채널 한계에서 얻지만 여기는 없다.
//!   그래서 가장 엄격한 쪽으로 정했다: `CFG_CTL = SD_NO_CTL` (EEPROM 의 모든 CTL 묶음 중 같은 방식 항목의 **최솟값**을 쓴다),
//!   `TX_POWER_LIMIT_HALF_DBM = 40` (20 dBm). 마스터님이 나라를 정해 주시면 바꾼다.
//! - PAPRD(전력 증폭기 보정)는 **꺼진 것**으로 한다 (`ar9003_is_paprd_enabled` 거짓; 리눅스 모듈 설정으로도 끌 수 있는 상태). 그래서 PAPRD 갈래는 뺐다.
//! - TPC(`ah->tpc_enabled`)는 꺼짐 → `AR_PHY_PWRTX_MAX` 에 0.
//! - 사슬 1 개: `ah->txchainmask` 의 사슬 수가 1 이라 `get_scaled_power` 의 사슬 보정 0, 교정점은 사슬 0 만 쓴다 (사슬 1·2 의 레지스터 쓰기는 `tx_chainmask` 비트가 없어 리눅스도 안 함).
//! - HT40 갈래·AR9550 갈래는 뺐다 (20 MHz, AR9565).

use crate::bus::Bus;
use crate::eep::Eep;
use crate::eep_layout as l;
use crate::regdefs::*;

/// 규제 입력 1: CTL 묶음 (`cfgCtl`). `SD_NO_CTL` = 같은 방식 항목 전체의 최솟값 (가장 엄격). 마스터님 결정 대기.
pub const CFG_CTL: u16 = SD_NO_CTL as u16;
/// 규제 입력 2: 전력 한계 (0.5 dBm 단위). 40 = 20 dBm (ETSI 2.4 GHz 한계 수준; FCC 보다 엄격). 마스터님 결정 대기.
pub const TX_POWER_LIMIT_HALF_DBM: u8 = 40;
/// `MAX_COMBINED_POWER` (`hw.h`)
const MAX_COMBINED_POWER: u32 = 254;
const NUM_RATES: usize = ar9300RateSize as usize;

/// 결과 요약 (기록·시험용)
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TxInfo {
    /// `regulatory->max_power_level` (사슬 1 개라 보정 없음)
    pub max_power_level: u8,
    /// 교정된 잡음 바닥 `(cal, pwr)` — 사슬 0 (`ah->nf_2g.cal[0]` 등)
    pub nf_cal: i32,
    pub nf_pwr: i32,
}

fn fbin2freq(fbin: u8, is_2g: bool) -> u16 {
    if fbin == 0xff {
        return fbin as u16;
    }
    if is_2g {
        2300 + fbin as u16
    } else {
        4800 + 5 * fbin as u16
    }
}

/// `interpolate` (`ar9003_eeprom.c`)
fn interpolate(x: i32, xa: i32, xb: i32, ya: i32, yb: i32) -> i32 {
    let bf = 2 * (yb - ya) * (x - xa) / (xb - xa);
    let factor = bf / 2;
    let plus = bf % 2;
    ya + factor + plus
}

/// `ar9003_hw_power_interpolate`
pub fn power_interpolate(x: i32, px: &[i32], py: &[i32]) -> i32 {
    let (mut lx, mut ly, mut lhave) = (0, 0, false);
    let (mut hx, mut hy, mut hhave) = (0, 0, false);
    for ip in 0..px.len() {
        let dx = x - px[ip];
        if dx <= 0 && (!hhave || dx > (x - hx)) {
            hx = px[ip];
            hy = py[ip];
            hhave = true;
        }
        if dx >= 0 && (!lhave || dx < (x - lx)) {
            lx = px[ip];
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

/// 표(칸 크기 `stride`, 칸 수 `n`) 의 `rate` 번째 값을 모아 `power_interpolate`
#[allow(clippy::too_many_arguments)]
fn tgt_pwr(e: &Eep, bins: usize, table: usize, stride: usize, n: usize, rate: usize, freq: u16, is_2g: bool) -> u8 {
    let mut fa = [0i32; 8];
    let mut pa = [0i32; 8];
    for i in 0..n {
        fa[i] = fbin2freq(e.0[bins + i], is_2g) as i32;
        pa[i] = e.0[table + i * stride + rate] as i32;
    }
    power_interpolate(freq as i32, &fa[..n], &pa[..n]) as u8
}

/// `ar9003_hw_get_target_power_eeprom` (20 MHz)
pub fn target_power_eeprom(e: &Eep, freq: u16, is_2g: bool) -> [u8; NUM_RATES] {
    let mut t = [0u8; NUM_RATES];
    if is_2g {
        for r in 0..4 {
            t[ALL_TARGET_LEGACY_1L_5L as usize + r] = tgt_pwr(e, l::L_calTarget_freqbin_Cck, l::L_calTargetPowerCck, 4, 2, r, freq, true);
        }
    }
    let (lb, lt, ln) = if is_2g { (l::L_calTarget_freqbin_2G, l::L_calTargetPower2G, 3) } else { (l::L_calTarget_freqbin_5G, l::L_calTargetPower5G, 8) };
    for r in 0..4 {
        t[ALL_TARGET_LEGACY_6_24 as usize + r] = tgt_pwr(e, lb, lt, 4, ln, r, freq, is_2g);
    }
    let (hb, ht, hn) = if is_2g { (l::L_calTarget_freqbin_2GHT20, l::L_calTargetPower2GHT20, 3) } else { (l::L_calTarget_freqbin_5GHT20, l::L_calTargetPower5GHT20, 8) };
    for r in 0..14 {
        t[ALL_TARGET_HT20_0_8_16 as usize + r] = tgt_pwr(e, hb, ht, 14, hn, r, freq, is_2g);
    }
    t
}

/// `ar9003_hw_get_max_edge_power`
fn max_edge_power(e: &Eep, freq: u16, idx: usize, is_2g: bool) -> u16 {
    let (fb, pd, num_edges) = if is_2g {
        (l::L_ctl_freqbin_2G + idx * AR9300_NUM_BAND_EDGES_2G as usize, l::L_ctlPowerData_2G + idx * AR9300_NUM_BAND_EDGES_2G as usize, AR9300_NUM_BAND_EDGES_2G as usize)
    } else {
        (l::L_ctl_freqbin_5G + idx * AR9300_NUM_BAND_EDGES_5G as usize, l::L_ctlPowerData_5G + idx * AR9300_NUM_BAND_EDGES_5G as usize, AR9300_NUM_BAND_EDGES_5G as usize)
    };
    let tpower = |edge: usize| (e.0[pd + edge] & 0x3f) as u16;
    let flags = |edge: usize| (e.0[pd + edge] >> 6) & 3;
    let mut twice_max = MAX_RATE_POWER as u16;
    let mut edge = 0;
    while edge < num_edges && e.0[fb + edge] != 0xff {
        if freq == fbin2freq(e.0[fb + edge], is_2g) {
            twice_max = tpower(edge);
            break;
        } else if edge > 0 && freq < fbin2freq(e.0[fb + edge], is_2g) {
            // `ar9003_hw_get_indirect_edge_power`
            twice_max = if fbin2freq(e.0[fb + edge - 1], is_2g) < freq && flags(edge - 1) != 0 { tpower(edge - 1) } else { MAX_RATE_POWER as u16 };
            break;
        }
        edge += 1;
    }
    if is_2g && twice_max == 0 {
        twice_max = 60;
    }
    twice_max
}

/// `ath9k_hw_get_scaled_power` (사슬 1 개: 사슬 보정 0)
fn scaled_power(power_limit: u16, antenna_reduction: u8) -> u16 {
    let reduction = antenna_reduction as u16;
    let p = power_limit.saturating_sub(reduction);
    p.min(MAX_RATE_POWER as u16)
}

/// `ar9003_hw_set_power_per_rate_table` (20 MHz)
pub fn per_rate_table(e: &Eep, t: &mut [u8; NUM_RATES], freq: u16, is_2g: bool, cfg_ctl: u16, antenna_reduction: u8, power_limit: u16) {
    let scaled = scaled_power(power_limit, antenna_reduction);
    let modes: &[u16] = if is_2g { &[CTL_11B as u16, CTL_11G as u16, CTL_2GHT20 as u16] } else { &[CTL_11A as u16, CTL_5GHT20 as u16] };
    let (idx_base, ctl_num) = if is_2g { (l::L_ctlIndex_2G, AR9300_NUM_CTLS_2G as usize) } else { (l::L_ctlIndex_5G, AR9300_NUM_CTLS_5G as usize) };
    for &mode in modes {
        let mut twice_max = MAX_RATE_POWER as u16;
        let mut i = 0;
        while i < ctl_num && e.0[idx_base + i] != 0 {
            let ci = e.0[idx_base + i] as u16;
            let want = (cfg_ctl & !(CTL_MODE_M as u16)) | (mode & CTL_MODE_M as u16);
            if want == ci || want == ((ci & CTL_MODE_M as u16) | SD_NO_CTL as u16) {
                let twice_min = max_edge_power(e, freq, i, is_2g);
                if (cfg_ctl & !(CTL_MODE_M as u16)) == SD_NO_CTL as u16 {
                    twice_max = twice_max.min(twice_min);
                } else {
                    twice_max = twice_min;
                    break;
                }
            }
            i += 1;
        }
        let min_ctl = twice_max.min(scaled) as u8;
        let (lo, hi) = match mode as u32 {
            CTL_11B => (ALL_TARGET_LEGACY_1L_5L, ALL_TARGET_LEGACY_11S),
            CTL_11A | CTL_11G => (ALL_TARGET_LEGACY_6_24, ALL_TARGET_LEGACY_54),
            CTL_5GHT20 | CTL_2GHT20 => (ALL_TARGET_HT20_0_8_16, ALL_TARGET_HT20_23),
            _ => continue,
        };
        for k in lo..=hi {
            t[k as usize] = t[k as usize].min(min_ctl);
        }
    }
}

/// `ar9003_hw_tx_power_regwrite`
pub fn regwrite(bus: &mut impl Bus, p: &[u8; NUM_RATES]) {
    let sm = |r: u32, s: u32| (p[r as usize] as u32 & 0x3f) << s;
    let rate = |n: u32| AR_PHY_POWER_TX_RATE_P0 + 4 * n;
    bus.wr(AR_PHY_TX_FORCED_GAIN, 0);
    bus.wr(rate(0), sm(ALL_TARGET_LEGACY_6_24, 24) | sm(ALL_TARGET_LEGACY_6_24, 16) | sm(ALL_TARGET_LEGACY_6_24, 8) | sm(ALL_TARGET_LEGACY_6_24, 0));
    bus.wr(rate(1), sm(ALL_TARGET_LEGACY_54, 24) | sm(ALL_TARGET_LEGACY_48, 16) | sm(ALL_TARGET_LEGACY_36, 8) | sm(ALL_TARGET_LEGACY_6_24, 0));
    bus.wr(rate(2), sm(ALL_TARGET_LEGACY_1L_5L, 24) | sm(ALL_TARGET_LEGACY_1L_5L, 16) | sm(ALL_TARGET_LEGACY_1L_5L, 0));
    bus.wr(rate(3), sm(ALL_TARGET_LEGACY_11S, 24) | sm(ALL_TARGET_LEGACY_11L, 16) | sm(ALL_TARGET_LEGACY_5S, 8) | sm(ALL_TARGET_LEGACY_1L_5L, 0));
    bus.wr(rate(8), sm(ALL_TARGET_LEGACY_6_24, 24) | sm(ALL_TARGET_LEGACY_1L_5L, 16) | sm(ALL_TARGET_LEGACY_6_24, 8) | sm(ALL_TARGET_LEGACY_1L_5L, 0));
    bus.wr(rate(4), sm(ALL_TARGET_HT20_5, 24) | sm(ALL_TARGET_HT20_4, 16) | sm(ALL_TARGET_HT20_1_3_9_11_17_19, 8) | sm(ALL_TARGET_HT20_0_8_16, 0));
    bus.wr(rate(5), sm(ALL_TARGET_HT20_13, 24) | sm(ALL_TARGET_HT20_12, 16) | sm(ALL_TARGET_HT20_7, 8) | sm(ALL_TARGET_HT20_6, 0));
    bus.wr(rate(9), sm(ALL_TARGET_HT20_21, 24) | sm(ALL_TARGET_HT20_20, 16) | sm(ALL_TARGET_HT20_15, 8) | sm(ALL_TARGET_HT20_14, 0));
    bus.wr(rate(10), sm(ALL_TARGET_HT40_23, 24) | sm(ALL_TARGET_HT40_22, 16) | sm(ALL_TARGET_HT20_23, 8) | sm(ALL_TARGET_HT20_22, 0));
    bus.wr(rate(6), sm(ALL_TARGET_HT40_5, 24) | sm(ALL_TARGET_HT40_4, 16) | sm(ALL_TARGET_HT40_1_3_9_11_17_19, 8) | sm(ALL_TARGET_HT40_0_8_16, 0));
    bus.wr(rate(7), sm(ALL_TARGET_HT40_13, 24) | sm(ALL_TARGET_HT40_12, 16) | sm(ALL_TARGET_HT40_7, 8) | sm(ALL_TARGET_HT40_6, 0));
    bus.wr(rate(11), sm(ALL_TARGET_HT40_21, 24) | sm(ALL_TARGET_HT40_20, 16) | sm(ALL_TARGET_HT40_15, 8) | sm(ALL_TARGET_HT40_14, 0));
}

/// `ar9003_hw_selfgen_tpc_txpower`
fn selfgen_tpc(bus: &mut impl Bus, p: &[u8; NUM_RATES], is_2g: bool) {
    let sm = |v: u32, mask: u32| (v << mask.trailing_zeros()) & mask;
    let v = p[if is_2g { ALL_TARGET_LEGACY_1L_5L } else { ALL_TARGET_LEGACY_6_24 } as usize] as u32;
    bus.wr(AR_TPC, sm(v, AR_TPC_ACK) | sm(v, AR_TPC_CTS) | sm(0x3f, AR_TPC_CHIRP) | sm(0x3f, AR_TPC_RPT));
}

/// `NOISE_PWR_DBM_2_INT` (`N2DBM`)
fn n2dbm(p: i8) -> i32 {
    ((p as i32 + 3) >> 2) - 90
}

struct Pier {
    freq: i32,
    correction: i32,
    temperature: i32,
    nf_cal: i32,
    nf_pwr: i32,
}

/// `ar9003_hw_cal_pier_get` (사슬 `chain`)
fn cal_pier_get(e: &Eep, is_2g: bool, ipier: usize, chain: usize) -> Pier {
    let (fp, data, npier) = if is_2g {
        (l::L_calFreqPier2G, l::L_calPierData2G, AR9300_NUM_2G_CAL_PIERS as usize)
    } else {
        (l::L_calFreqPier5G, l::L_calPierData5G, AR9300_NUM_5G_CAL_PIERS as usize)
    };
    let d = data + (chain * npier + ipier) * 6;
    let rx_temp = e.0[d + 5];
    Pier {
        freq: fbin2freq(e.0[fp + ipier], is_2g) as i32,
        correction: e.0[d] as i8 as i32,
        temperature: e.0[d + 2] as i32,
        nf_cal: if rx_temp != 0 { n2dbm(e.0[d + 3] as i8) } else { 0 },
        nf_pwr: if rx_temp != 0 { n2dbm(e.0[d + 4] as i8) } else { 0 },
    }
}

/// `ar9003_hw_calibration_apply` (사슬 0) — 쓰는 레지스터는 `power_control_override` 몫
pub fn calibration_apply(bus: &mut impl Bus, e: &Eep, frequency: i32) -> (i32, i32) {
    let is_2g = frequency < 4000;
    let npier = if is_2g { AR9300_NUM_2G_CAL_PIERS } else { AR9300_NUM_5G_CAL_PIERS } as usize;
    let (mut lf, mut hf) = (0i32, 100000i32);
    let mut lo = Pier { freq: 0, correction: 0, temperature: 0, nf_cal: 0, nf_pwr: 0 };
    let mut hi = Pier { freq: 0, correction: 0, temperature: 0, nf_cal: 0, nf_pwr: 0 };
    for ipier in 0..npier {
        let p = cal_pier_get(e, is_2g, ipier, 0);
        let fdiff = frequency - p.freq;
        if fdiff <= 0 && (hf <= 0 || hf >= 100000 || fdiff > (frequency - hf)) {
            hf = p.freq;
            hi = Pier { ..p };
        }
        if fdiff >= 0 && (lf <= 0 || fdiff < (frequency - lf)) {
            lf = p.freq;
            lo = Pier { ..p };
        }
    }
    let (correction, temperature, nf_cal, nf_pwr);
    let ip = |a: i32, b: i32| interpolate(frequency, lf, hf, a, b);
    if hf == lf {
        (correction, temperature, nf_cal, nf_pwr) = (lo.correction, lo.temperature, lo.nf_cal, lo.nf_pwr);
    } else if frequency - lf < 1000 {
        if hf - frequency < 1000 {
            correction = ip(lo.correction, hi.correction);
            temperature = ip(lo.temperature, hi.temperature);
            nf_cal = ip(lo.nf_cal, hi.nf_cal);
            nf_pwr = ip(lo.nf_pwr, hi.nf_pwr);
        } else {
            (correction, temperature, nf_cal, nf_pwr) = (lo.correction, lo.temperature, lo.nf_cal, lo.nf_pwr);
        }
    } else if hf - frequency < 1000 {
        (correction, temperature, nf_cal, nf_pwr) = (hi.correction, hi.temperature, hi.nf_cal, hi.nf_pwr);
    } else {
        (correction, temperature, nf_cal, nf_pwr) = (0, 0, 0, 0);
    }
    power_control_override(bus, e, frequency, correction, temperature);
    (nf_cal, nf_pwr)
}

/// `ar9003_hw_power_control_override` (AR9565, 사슬 0; AR9550·9531·9561·9462 갈래 뺌)
fn power_control_override(bus: &mut impl Bus, e: &Eep, frequency: i32, correction: i32, temperature: i32) {
    // REG_RMW(set, clr): 읽고 clr 를 지운 뒤 set 을 OR (set 은 마스크 안 씌움 — 음수 보정값이면 위 비트가 번진다, 리눅스 그대로)
    let v = bus.rd(AR_PHY_TPC_11_B0);
    bus.wr(AR_PHY_TPC_11_B0, (v & !AR_PHY_TPC_OLPC_GAIN_DELTA) | ((correction as u32) << AR_PHY_TPC_OLPC_GAIN_DELTA_S));
    let v = bus.rd(AR_PHY_TPC_6_B0);
    bus.wr(AR_PHY_TPC_6_B0, (v & !AR_PHY_TPC_6_ERROR_EST_MODE) | (3 << AR_PHY_TPC_6_ERROR_EST_MODE_S));
    let temp_slope: i32 = if frequency < 4000 {
        e.0[l::L_modalHeader2G_tempSlope] as i8 as i32
    } else if e.0[l::L_baseEepHeader_miscConfiguration] & 0x20 != 0 {
        let mut f = [0i32; 8];
        let mut t = [0i32; 8];
        for i in 0..8 {
            t[i] = e.0[l::L_base_ext1_tempslopextension + i] as i8 as i32;
            f[i] = fbin2freq(e.0[l::L_calFreqPier5G + i], false) as i32;
        }
        power_interpolate(frequency, &f, &t)
    } else if e.0[l::L_base_ext2_tempSlopeLow] != 0 {
        let t = [e.0[l::L_base_ext2_tempSlopeLow] as i8 as i32, e.0[l::L_modalHeader5G_tempSlope] as i8 as i32, e.0[l::L_base_ext2_tempSlopeHigh] as i8 as i32];
        power_interpolate(frequency, &[5180, 5500, 5785], &t)
    } else {
        e.0[l::L_modalHeader5G_tempSlope] as i8 as i32
    };
    rmw_field(bus, AR_PHY_TPC_19, AR_PHY_TPC_19_ALPHA_THERM, temp_slope as u32);
    rmw_field(bus, AR_PHY_TPC_18, AR_PHY_TPC_18_THERM_CAL_VALUE, temperature as u32);
}

/// `REG_RMW_FIELD`
fn rmw_field(bus: &mut impl Bus, reg: u32, mask: u32, val: u32) {
    let cur = bus.rd(reg);
    bus.wr(reg, (cur & !mask) | ((val << mask.trailing_zeros()) & mask));
}

/// `ath9k_hw_ar9300_set_txpower` (20 MHz, PAPRD·TPC 꺼짐)
pub fn set_txpower(bus: &mut impl Bus, e: &Eep, freq: u16, is_2g: bool, cfg_ctl: u16, antenna_reduction: u8, power_limit: u8) -> TxInfo {
    let mut t = target_power_eeprom(e, freq, is_2g);
    per_rate_table(e, &mut t, freq, is_2g, cfg_ctl, antenna_reduction, power_limit as u16);
    let max_power_level = t.iter().copied().max().unwrap_or(0);
    regwrite(bus, &t);
    let (nf_cal, nf_pwr) = calibration_apply(bus, e, freq as i32);
    selfgen_tpc(bus, &t, is_2g);
    bus.wr(AR_PHY_PWRTX_MAX, 0);
    TxInfo { max_power_level, nf_cal, nf_pwr }
}

/// `ath9k_hw_apply_txpower` — 규제 입력은 이 파일 위쪽의 고정값 (`CFG_CTL`, `TX_POWER_LIMIT_HALF_DBM`)
pub fn apply_txpower(bus: &mut impl Bus, e: &Eep, freq: u16, is_2g: bool) -> TxInfo {
    let gain = e.0[if is_2g { l::L_modalHeader2G_antennaGain } else { l::L_modalHeader5G_antennaGain }];
    let chan_pwr = (TX_POWER_LIMIT_HALF_DBM as u32).min(MAX_COMBINED_POWER);
    set_txpower(bus, e, freq, is_2g, CFG_CTL, gain, chan_pwr as u8)
}
