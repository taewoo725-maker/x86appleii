// made in Kim.T.W. 수정일 : 2026-12-19
//! 초기 교정 — Linux v6.6.60 `ath9k/ar9003_calib.c` 의 `ar9003_hw_init_cal_pcoem` (AR9565 는 `AR_SREV_9003_PCOEM`) 과 부품
//! (`ar9003_hw_manual_peak_cal`·`ar9003_hw_do_pcoem_manual_peak_cal`·`ar9003_hw_tx_iq_cal_post_proc`·`ar9003_hw_calc_iq_corr`·`ar9003_hw_solve_iq_cal`·
//! `ar9003_hw_find_mag_approx`·`ar9003_hw_detect_outlier`·`ar9003_hw_tx_iq_cal_outlier_detection`·`ar9003_hw_cl_cal_post_proc`).
//! Copyright (c) 2008-2011 Atheros Communications Inc. — ISC 허가 (Permission to use, copy, modify, and/or distribute this software for any purpose with or without fee is hereby granted, provided that the above copyright notice and this permission notice appear in all copies).
//!
//! 3 단으로 쪼갰다 (한 걸음 ≤ 60 ms): `start`(AGC 교정 시작 쓰기까지) → 호출쪽이 `AGC_CONTROL.CAL` 이 0 이 되길 50 ms 씩 끊어 기다림 → `finish`(최고점 교정·IQ 후처리).
//! 가정(리눅스 소스로 확인한 설정): RTT 없음(`AR_SREV_9462_20_OR_LATER` 거짓), MCI 꺼짐(`btcoex_enable=0`), 전력증폭기 보정 꺼짐, 20 MHz(반·사분 속도 아님),
//! 사슬 1 개(`chainmask`=1), 새 채널이라 `caldata` 의 완료 표시는 모두 꺼진 상태, 빠른 채널 전환(`AH_FASTCC`) 아님. 사슬 1·2 갈래는 뺐다.

use crate::bus::Bus;
use crate::regdefs::*;

const MAX_MEASUREMENT: usize = MAX_IQCAL_MEASUREMENT as usize;
const MAX_MAG_DELTA: i32 = 11;
const MAX_PHS_DELTA: i32 = 10;
const DELPT: i32 = 32;
pub const MAX_CL_TAB_ENTRY: usize = 16;

/// 켜진 교정 (`ah->enabled_cals`): `TX_IQ_CAL` · `TX_CL_CAL` · `TX_IQ_ON_AGC_CAL` (AR9485 이후, 9340 아님 → 켜짐)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Enabled {
    pub tx_iq: bool,
    pub tx_cl: bool,
    pub tx_iq_on_agc: bool,
}

/// 채널별 교정 자료 (`struct ath9k_hw_cal_data` 중 쓰는 것)
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CalData {
    pub txiq_done: bool,
    pub txcl_done: bool,
    pub sw_pkdet_done: bool,
    pub tx_corr_coeff: [[u32; 3]; MAX_MEASUREMENT],
    pub num_measures: [u8; 3],
    pub tx_clcal: [[u32; MAX_CL_TAB_ENTRY]; 3],
}

impl Default for CalData {
    fn default() -> Self {
        Self { txiq_done: false, txcl_done: false, sw_pkdet_done: false, tx_corr_coeff: [[0; 3]; MAX_MEASUREMENT], num_measures: [0; 3], tx_clcal: [[0; MAX_CL_TAB_ENTRY]; 3] }
    }
}

/// `start` 가 정한 것 — `finish` 에 넘긴다
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Plan {
    pub run_agc_cal: bool,
    pub txiqcal_done: bool,
    pub rx_delay: Option<u32>,
}

fn rmw_field(bus: &mut impl Bus, reg: u32, mask: u32, val: u32) {
    let cur = bus.rd(reg);
    bus.wr(reg, (cur & !mask) | ((val << mask.trailing_zeros()) & mask));
}

fn read_field(bus: &mut impl Bus, reg: u32, mask: u32) -> u32 {
    (bus.rd(reg) & mask) >> mask.trailing_zeros()
}

/// `ar9003_hw_init_cal_pcoem` 앞부분 — AGC 교정 시작 비트를 쓰기까지. (`AH_FASTCC` 아님이라 AGC 교정은 늘 돈다)
pub fn start(bus: &mut impl Bus, cals: Enabled, cd: &mut CalData) -> Plan {
    crate::phy::set_chain_masks(bus, 1, 1); // 칩 사슬 마스크 (교정 때만)
    let mut run_agc_cal = false;
    if cals.tx_cl {
        if cd.txcl_done {
            let v = bus.rd(AR_PHY_CL_CAL_CTL);
            bus.wr(AR_PHY_CL_CAL_CTL, v & !AR_PHY_CL_CAL_ENABLE);
        } else {
            let v = bus.rd(AR_PHY_CL_CAL_CTL);
            bus.wr(AR_PHY_CL_CAL_CTL, v | AR_PHY_CL_CAL_ENABLE);
            run_agc_cal = true;
        }
    }
    let mut txiqcal_done = false;
    if cals.tx_iq {
        rmw_field(bus, AR_PHY_TX_IQCAL_CONTROL_1, AR_PHY_TX_IQCAL_CONTROL_1_IQCORR_I_Q_COFF_DELPT, DELPT as u32);
        if cals.tx_iq_on_agc {
            let v = bus.rd(AR_PHY_TX_IQCAL_CONTROL_0);
            if !cd.txiq_done {
                bus.wr(AR_PHY_TX_IQCAL_CONTROL_0, v | AR_PHY_TX_IQCAL_CONTROL_0_ENABLE_TXIQ_CAL);
            } else {
                bus.wr(AR_PHY_TX_IQCAL_CONTROL_0, v & !AR_PHY_TX_IQCAL_CONTROL_0_ENABLE_TXIQ_CAL);
            }
            txiqcal_done = true;
            run_agc_cal = true;
        }
    }
    let mut rx_delay = None;
    if bus.rd(AR_PHY_CL_CAL_CTL) & AR_PHY_CL_CAL_ENABLE != 0 {
        rx_delay = Some(bus.rd(AR_PHY_RX_DELAY));
        bus.wr(AR_PHY_ACTIVE, AR_PHY_ACTIVE_DIS);
        bus.delay_us(5);
        bus.wr(AR_PHY_RX_DELAY, AR_PHY_RX_DELAY_DELAY);
        bus.wr(AR_PHY_ACTIVE, AR_PHY_ACTIVE_EN);
    }
    // `run_agc_cal || !(ah->ah_flags & AH_FASTCC)` — 빠른 채널 전환이 아니므로 늘 참
    let v = bus.rd(AR_PHY_AGC_CONTROL);
    bus.wr(AR_PHY_AGC_CONTROL, v | AR_PHY_AGC_CONTROL_CAL);
    Plan { run_agc_cal, txiqcal_done, rx_delay }
}

/// `ar9003_hw_manual_peak_cal` (사슬 `chain`, PCOEM 갈래, 최고점 문턱 0). 기다림: 100 µs × 6
pub fn manual_peak_cal(bus: &mut impl Bus, chain: u32, is_2g: bool) {
    let gs = AR_PHY_65NM_RXRF_GAINSTAGES_P0 + chain * (AR_PHY_65NM_RXRF_GAINSTAGES_P1 - AR_PHY_65NM_RXRF_GAINSTAGES_P0);
    let rxtx2 = AR_PHY_65NM_RXTX2_P0 + chain * (AR_PHY_65NM_RXTX2_P1 - AR_PHY_65NM_RXTX2_P0);
    let agc = AR_PHY_65NM_RXRF_AGC_P0 + chain * (AR_PHY_65NM_RXRF_AGC_P1 - AR_PHY_65NM_RXRF_AGC_P0);
    rmw_field(bus, gs, AR_PHY_65NM_RXRF_GAINSTAGES_RX_OVERRIDE, 1);
    rmw_field(bus, gs, AR_PHY_65NM_RXRF_GAINSTAGES_LNAON_CALDC, 0);
    if is_2g {
        rmw_field(bus, gs, AR_PHY_65NM_RXRF_GAINSTAGES_LNA2G_GAIN_OVR, 0);
    } else {
        rmw_field(bus, gs, AR_PHY_65NM_RXRF_GAINSTAGES_LNA5G_GAIN_OVR, 0);
    }
    rmw_field(bus, rxtx2, AR_PHY_65NM_RXTX2_RXON_OVR, 1);
    rmw_field(bus, rxtx2, AR_PHY_65NM_RXTX2_RXON, 0);
    rmw_field(bus, agc, AR_PHY_65NM_RXRF_AGC_AGC_OVERRIDE, 1);
    rmw_field(bus, agc, AR_PHY_65NM_RXRF_AGC_AGC_ON_OVR, 1);
    rmw_field(bus, agc, AR_PHY_65NM_RXRF_AGC_AGC_CAL_OVR, 1);
    let (dbdac, caldac) = if is_2g { (AR_PHY_65NM_RXRF_AGC_AGC2G_DBDAC_OVR, AR_PHY_65NM_RXRF_AGC_AGC2G_CALDAC_OVR) } else { (AR_PHY_65NM_RXRF_AGC_AGC5G_DBDAC_OVR, AR_PHY_65NM_RXRF_AGC_AGC5G_CALDAC_OVR) };
    rmw_field(bus, agc, dbdac, 0);
    let mut total = 0u32;
    for i in (1..=6u32).rev() {
        let test = total + (1 << (i - 1));
        rmw_field(bus, agc, caldac, test);
        bus.delay_us(100);
        let agc_out = read_field(bus, agc, AR_PHY_65NM_RXRF_AGC_AGC_OUT);
        let off = if agc_out != 0 { 0 } else { 1 };
        total += off << (i - 1);
    }
    rmw_field(bus, agc, caldac, total);
    rmw_field(bus, gs, AR_PHY_65NM_RXRF_GAINSTAGES_RX_OVERRIDE, 0);
    rmw_field(bus, rxtx2, AR_PHY_65NM_RXTX2_RXON_OVR, 0);
    rmw_field(bus, agc, AR_PHY_65NM_RXRF_AGC_AGC_CAL_OVR, 0);
}

/// `ar9003_hw_find_mag_approx`
fn find_mag_approx(in_re: i32, in_im: i32) -> i32 {
    let (abs_i, abs_q) = (in_re.abs(), in_im.abs());
    let (max_abs, min_abs) = if abs_i > abs_q { (abs_i, abs_q) } else { (abs_q, abs_i) };
    max_abs - (max_abs / 32) + (min_abs / 8) + (min_abs / 4)
}

/// `ar9003_hw_solve_iq_cal` (`solved_eq`: mag_tx, phs_tx, mag_rx, phs_rx). 곱셈은 C 처럼 넘치면 돌아간다
#[allow(clippy::too_many_arguments)]
fn solve_iq_cal(sin1: i32, cos1: i32, sin2: i32, cos2: i32, mag_a0_d0: i32, phs_a0_d0: i32, mag_a1_d0: i32, phs_a1_d0: i32) -> Option<[i32; 4]> {
    let f1 = cos1.wrapping_sub(cos2);
    let f3 = sin1.wrapping_sub(sin2);
    let f2 = ((f1 >> 3).wrapping_mul(f1 >> 3).wrapping_add((f3 >> 3).wrapping_mul(f3 >> 3))) >> 9;
    if f2 == 0 {
        return None;
    }
    let mag_tx = f1.wrapping_mul(mag_a0_d0.wrapping_sub(mag_a1_d0)).wrapping_add(f3.wrapping_mul(phs_a0_d0.wrapping_sub(phs_a1_d0)));
    let phs_tx = f3.wrapping_mul((-mag_a0_d0).wrapping_add(mag_a1_d0)).wrapping_add(f1.wrapping_mul(phs_a0_d0.wrapping_sub(phs_a1_d0)));
    let mag_tx = mag_tx / f2;
    let phs_tx = phs_tx / f2;
    const RESULT_SHIFT: i32 = 1 << 15;
    let mag_rx = mag_a0_d0.wrapping_sub(cos1.wrapping_mul(mag_tx).wrapping_add(sin1.wrapping_mul(phs_tx)) / RESULT_SHIFT);
    let phs_rx = phs_a0_d0.wrapping_add(sin1.wrapping_mul(mag_tx).wrapping_sub(cos1.wrapping_mul(phs_tx)) / RESULT_SHIFT);
    Some([mag_tx, phs_tx, mag_rx, phs_rx])
}

fn sx(v: i32) -> i32 {
    if v > 0x800 {
        -((0xfff - v) + 1)
    } else {
        v
    }
}

/// `ar9003_hw_calc_iq_corr` → `iqc_coeff[2]`
pub fn calc_iq_corr(iq: &[i32; 6]) -> Option<[i32; 2]> {
    let mut i2_m_q2_a0_d0 = iq[0] & 0xfff;
    let mut i2_p_q2_a0_d0 = (iq[0] >> 12) & 0xfff;
    let mut iq_corr_a0_d0 = ((iq[0] >> 24) & 0xff) + ((iq[1] & 0xf) << 8);
    i2_m_q2_a0_d0 = sx(i2_m_q2_a0_d0);
    i2_p_q2_a0_d0 = sx(i2_p_q2_a0_d0);
    iq_corr_a0_d0 = sx(iq_corr_a0_d0);
    let mut i2_m_q2_a0_d1 = (iq[1] >> 4) & 0xfff;
    let i2_p_q2_a0_d1 = iq[2] & 0xfff;
    let mut iq_corr_a0_d1 = (iq[2] >> 12) & 0xfff;
    i2_m_q2_a0_d1 = sx(i2_m_q2_a0_d1);
    iq_corr_a0_d1 = sx(iq_corr_a0_d1);
    let mut i2_m_q2_a1_d0 = ((iq[2] >> 24) & 0xff) + ((iq[3] & 0xf) << 8);
    let mut i2_p_q2_a1_d0 = (iq[3] >> 4) & 0xfff;
    let mut iq_corr_a1_d0 = iq[4] & 0xfff;
    i2_m_q2_a1_d0 = sx(i2_m_q2_a1_d0);
    i2_p_q2_a1_d0 = sx(i2_p_q2_a1_d0);
    iq_corr_a1_d0 = sx(iq_corr_a1_d0);
    let mut i2_m_q2_a1_d1 = (iq[4] >> 12) & 0xfff;
    let mut i2_p_q2_a1_d1 = ((iq[4] >> 24) & 0xff) + ((iq[5] & 0xf) << 8);
    let mut iq_corr_a1_d1 = (iq[5] >> 4) & 0xfff;
    i2_m_q2_a1_d1 = sx(i2_m_q2_a1_d1);
    i2_p_q2_a1_d1 = sx(i2_p_q2_a1_d1);
    iq_corr_a1_d1 = sx(iq_corr_a1_d1);
    if i2_p_q2_a0_d0 == 0 || i2_p_q2_a0_d1 == 0 || i2_p_q2_a1_d0 == 0 || i2_p_q2_a1_d1 == 0 {
        return None;
    }
    if !(1024..=2047).contains(&i2_p_q2_a0_d0)
        || i2_p_q2_a1_d0 < 0
        || i2_p_q2_a1_d1 < 0
        || i2_p_q2_a0_d0 <= i2_m_q2_a0_d0
        || i2_p_q2_a0_d0 <= iq_corr_a0_d0
        || i2_p_q2_a0_d1 <= i2_m_q2_a0_d1
        || i2_p_q2_a0_d1 <= iq_corr_a0_d1
        || i2_p_q2_a1_d0 <= i2_m_q2_a1_d0
        || i2_p_q2_a1_d0 <= iq_corr_a1_d0
        || i2_p_q2_a1_d1 <= i2_m_q2_a1_d1
        || i2_p_q2_a1_d1 <= iq_corr_a1_d1
    {
        return None;
    }
    const RES_SCALE: i32 = 1 << 15;
    const DELPT_SHIFT: i32 = 1 << 8;
    let mag_a0_d0 = (i2_m_q2_a0_d0 * RES_SCALE) / i2_p_q2_a0_d0;
    let phs_a0_d0 = (iq_corr_a0_d0 * RES_SCALE) / i2_p_q2_a0_d0;
    let mag_a0_d1 = (i2_m_q2_a0_d1 * RES_SCALE) / i2_p_q2_a0_d1;
    let phs_a0_d1 = (iq_corr_a0_d1 * RES_SCALE) / i2_p_q2_a0_d1;
    let mag_a1_d0 = (i2_m_q2_a1_d0 * RES_SCALE) / i2_p_q2_a1_d0;
    let phs_a1_d0 = (iq_corr_a1_d0 * RES_SCALE) / i2_p_q2_a1_d0;
    let mag_a1_d1 = (i2_m_q2_a1_d1 * RES_SCALE) / i2_p_q2_a1_d1;
    let phs_a1_d1 = (iq_corr_a1_d1 * RES_SCALE) / i2_p_q2_a1_d1;
    let mut sin_2phi_1 = ((mag_a0_d0 - mag_a0_d1) * DELPT_SHIFT) / DELPT;
    let mut cos_2phi_1 = ((phs_a0_d1 - phs_a0_d0) * DELPT_SHIFT) / DELPT;
    let mut sin_2phi_2 = ((mag_a1_d0 - mag_a1_d1) * DELPT_SHIFT) / DELPT;
    let mut cos_2phi_2 = ((phs_a1_d1 - phs_a1_d0) * DELPT_SHIFT) / DELPT;
    let mag1 = find_mag_approx(cos_2phi_1, sin_2phi_1);
    let mag2 = find_mag_approx(cos_2phi_2, sin_2phi_2);
    if mag1 == 0 || mag2 == 0 {
        return None;
    }
    sin_2phi_1 = sin_2phi_1.wrapping_mul(RES_SCALE) / mag1;
    cos_2phi_1 = cos_2phi_1.wrapping_mul(RES_SCALE) / mag1;
    sin_2phi_2 = sin_2phi_2.wrapping_mul(RES_SCALE) / mag2;
    cos_2phi_2 = cos_2phi_2.wrapping_mul(RES_SCALE) / mag2;
    let s = solve_iq_cal(sin_2phi_1, cos_2phi_1, sin_2phi_2, cos_2phi_2, mag_a0_d0, phs_a0_d0, mag_a1_d0, phs_a1_d0)?;
    let (mag_tx, phs_tx, mag_rx, phs_rx) = (s[0], s[1], s[2], s[3]);
    if RES_SCALE == mag_tx {
        return None;
    }
    let mag_corr_tx = mag_tx.wrapping_mul(RES_SCALE) / (RES_SCALE - mag_tx);
    let phs_corr_tx = -phs_tx;
    let q_q = (mag_corr_tx.wrapping_mul(128) / RES_SCALE).clamp(-63, 63);
    let q_i = (phs_corr_tx.wrapping_mul(256) / RES_SCALE).clamp(-63, 63);
    let c0 = (q_q * 128) + (0x7f & q_i);
    if -mag_rx == RES_SCALE {
        return None;
    }
    let mag_corr_rx = (-mag_rx).wrapping_mul(RES_SCALE) / (RES_SCALE + mag_rx);
    let phs_corr_rx = -phs_rx;
    let q_q = (mag_corr_rx.wrapping_mul(128) / RES_SCALE).clamp(-63, 63);
    let q_i = (phs_corr_rx.wrapping_mul(256) / RES_SCALE).clamp(-63, 63);
    let c1 = (q_q * 128) + (0x7f & q_i);
    Some([c0, c1])
}

/// `ar9003_hw_detect_outlier` (`mp[i]` = `mp_coeff[i][0]`)
pub fn detect_outlier(mp: &mut [i32], n: usize, max_delta: i32) {
    let (mut mp_max, mut max_idx) = (-64, 0usize);
    let (mut mp_min, mut min_idx) = (63, 0usize);
    let (mut mp_avg, mut mp_count) = (0i32, 0i32);
    for (i, &v) in mp.iter().enumerate().take(n) {
        if v > mp_max {
            mp_max = v;
            max_idx = i;
        } else if v < mp_min {
            mp_min = v;
            min_idx = i;
        }
    }
    for &v in mp.iter().take(n) {
        if v.abs() < mp_max.abs() || v.abs() < mp_min.abs() {
            mp_avg += v;
            mp_count += 1;
        }
    }
    if mp_count != 0 {
        mp_avg /= mp_count;
    } else {
        mp_avg = mp[n - 1];
    }
    if (mp_max - mp_min).abs() > max_delta {
        let outlier = if (mp_max - mp_avg).abs() > (mp_min - mp_avg).abs() { max_idx } else { min_idx };
        mp[outlier] = mp_avg;
    }
}

/// `ar9003_hw_tx_iq_cal_post_proc` (사슬 0, `iqcal_idx` 0) + `ar9003_hw_tx_iq_cal_outlier_detection`. 계산이 실패하면 리눅스처럼 조용히 돌아온다 (`false`)
pub fn tx_iq_cal_post_proc(bus: &mut impl Bus, is_reusable: bool, cd: &mut CalData) -> bool {
    let mut nmeasurement = read_field(bus, AR_PHY_TX_IQCAL_STATUS_B0, AR_PHY_CALIBRATED_GAINS_0) as usize;
    if nmeasurement > MAX_MEASUREMENT {
        nmeasurement = MAX_MEASUREMENT;
    }
    let mut mag = [0i32; MAX_MEASUREMENT];
    let mut phs = [0i32; MAX_MEASUREMENT];
    for im in 0..nmeasurement {
        if bus.rd(AR_PHY_TX_IQCAL_STATUS_B0) & AR_PHY_TX_IQCAL_STATUS_FAILED != 0 {
            return false;
        }
        let mut iq_res = [0i32; 6];
        for j in 0..3usize {
            let idx = 2 * j;
            let offset = 4 * (3 * im + j) as u32;
            rmw_field(bus, AR_PHY_CHAN_INFO_MEMORY, AR_PHY_CHAN_INFO_TAB_S2_READ, 0);
            iq_res[idx] = bus.rd(AR_PHY_CHAN_INFO_TAB_0 + offset) as i32;
            rmw_field(bus, AR_PHY_CHAN_INFO_MEMORY, AR_PHY_CHAN_INFO_TAB_S2_READ, 1);
            iq_res[idx + 1] = (0xffff & bus.rd(AR_PHY_CHAN_INFO_TAB_0 + offset)) as i32;
        }
        let Some(c) = calc_iq_corr(&iq_res) else {
            return false;
        };
        phs[im] = c[0] & 0x7f;
        mag[im] = (c[0] >> 7) & 0x7f;
        if mag[im] > 63 {
            mag[im] -= 128;
        }
        if phs[im] > 63 {
            phs[im] -= 128;
        }
    }
    // 이상치 검출 (nmeasurement > 1 일 때만)
    if nmeasurement > 1 {
        detect_outlier(&mut mag, nmeasurement, MAX_MAG_DELTA);
        detect_outlier(&mut phs, nmeasurement, MAX_PHS_DELTA);
    }
    for im in 0..nmeasurement {
        let iqc = ((phs[im] & 0x7f) | ((mag[im] & 0x7f) << 7)) as u32;
        // `tx_corr_coeff[im][0]` = `AR_PHY_TX_IQCAL_CORR_COEFF_B0(ah, im / 2)`
        let reg = AR_PHY_TX_IQCAL_CORR_COEFF_B0_P0 + (im as u32 / 2) * (AR_PHY_TX_IQCAL_CORR_COEFF_B0_P1 - AR_PHY_TX_IQCAL_CORR_COEFF_B0_P0);
        let mask = if im % 2 == 0 { AR_PHY_TX_IQCAL_CORR_COEFF_00_COEFF_TABLE } else { AR_PHY_TX_IQCAL_CORR_COEFF_01_COEFF_TABLE };
        rmw_field(bus, reg, mask, iqc);
        cd.tx_corr_coeff[im][0] = iqc;
    }
    cd.num_measures[0] = nmeasurement as u8;
    rmw_field(bus, AR_PHY_TX_IQCAL_CONTROL_3, AR_PHY_TX_IQCAL_CONTROL_3_IQCORR_EN, 1);
    rmw_field(bus, AR_PHY_RX_IQCAL_CORR_B0, AR_PHY_RX_IQCAL_CORR_B0_LOOPBACK_IQCORR_EN, 1);
    cd.txiq_done = is_reusable;
    true
}

/// `ar9003_hw_cl_cal_post_proc` (사슬 0)
fn cl_cal_post_proc(bus: &mut impl Bus, cals: Enabled, is_reusable: bool, cd: &mut CalData) {
    if !cals.tx_cl {
        return;
    }
    let done = bus.rd(AR_PHY_AGC_CONTROL) & AR_PHY_AGC_CONTROL_CLC_SUCCESS != 0;
    if cd.txcl_done {
        for (j, v) in cd.tx_clcal[0].iter().enumerate() {
            bus.wr(AR_PHY_CL_TAB_0 + 4 * j as u32, *v);
        }
    } else if is_reusable && done {
        for (j, v) in cd.tx_clcal[0].iter_mut().enumerate() {
            *v = bus.rd(AR_PHY_CL_TAB_0 + 4 * j as u32);
        }
        cd.txcl_done = true;
    }
}

/// `ar9003_hw_init_cal_pcoem` 뒷부분. `agc_ok` = `AGC_CONTROL.CAL` 이 시간 안에 0 이 됐는가. 거짓이면 리눅스처럼 최고점 교정까지 하고 나서 실패를 돌려준다.
pub fn finish(bus: &mut impl Bus, cals: Enabled, plan: Plan, agc_ok: bool, is_2g: bool, cd: &mut CalData) -> bool {
    manual_peak_cal(bus, 0, is_2g);
    cd.sw_pkdet_done = true;
    if let Some(d) = plan.rx_delay {
        bus.wr(AR_PHY_RX_DELAY, d);
        bus.delay_us(5);
    }
    if !agc_ok {
        return false;
    }
    let is_reusable = true;
    if plan.txiqcal_done {
        tx_iq_cal_post_proc(bus, is_reusable, cd);
    } else if cd.txiq_done {
        // `ar9003_hw_tx_iq_cal_reload` — 이 갈래는 새 채널(교정 이력 없음)에서는 안 탄다
    }
    cl_cal_post_proc(bus, cals, is_reusable, cd);
    crate::phy::set_chain_masks(bus, 1, 1); // 실행 사슬 마스크로 되돌림
    true
}
