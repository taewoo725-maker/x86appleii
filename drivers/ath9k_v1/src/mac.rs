// made in Kim.T.W. 수정일 : 2026-12-19
//! MAC 설정 꼬리 — Linux v6.6.60 `ath9k/hw.c` 의 `ath9k_hw_reset` 뒷부분(`init_mfp`·`reset_opmode`·`set_clockrate`·`init_queues`·`init_interrupt_masks`·
//! `init_qos`·`init_global_settings`·`set_dma`·RIMT·`loadnf`·`start_nfcal`) · `mac.c`(`resettxqueue`·`set_txq_props`·`setrxfilter`·`stopdmarecv`·`abortpcurecv`) ·
//! `ar9003_mac.c`(`rx_enable`·`reset_txstatus_ring`) · `ar9003_phy.c`(`bb_watchdog_config`) · `calib.c`(`loadnf`·`start_nfcal`) · `ath/hw.c`(`ath_hw_setbssidmask`) ·
//! `recv.c`(`ath_calcrxfilter`·`ath_opmode_init`·`ath_edma_start_recv`) 를 **AR9565 · STA · 20 MHz · 송신 큐는 BE 하나** 로 옮긴 것이다.
//! Copyright (c) 2008-2011 Atheros Communications Inc. 등 — ISC 허가 (Permission to use, copy, modify, and/or distribute this software for any purpose with or without fee is hereby granted, provided that the above copyright notice and this permission notice appear in all copies).
//!
//! 옮기지 않은 것(문서 13 장): 비콘·CAB 큐(STA 는 비콘을 안 보냄), 인터럽트 켜기(`AR_IER` — 이 블록은 훑어보기만 한다), ANI·MIB 계수기, TSF 저장·복원, BT 공존, RFSILENT.
//! 값이 정해진 가정: `rx_intr_mitigation = true`(`hw.c` 403 줄) · `tx_intr_mitigation = false` · `misc_mode = AR_PCU_MIC_NEW_LOC_ENA | AR_PCU_ALWAYS_PERFORM_KEYSEARCH` (`hw.c` `fill_cap_info` 2566~2570 — 감사 12/19 에 `0` 으로 잘못 가정한 것을 고침) · `slottime = 9` · `coverage_class = 0` · `dynack` 꺼짐 · `sta_id1_defaults = CRPT_MIC_ENABLE | MCAST_KSRCH`.

use crate::bus::Bus;
use crate::regdefs::*;

fn rmw(bus: &mut impl Bus, reg: u32, set: u32, clr: u32) {
    let v = bus.rd(reg);
    bus.wr(reg, (v & !clr) | set);
}

/// `REG_RMW_FIELD`
fn rmw_field(bus: &mut impl Bus, reg: u32, mask: u32, val: u32) {
    rmw(bus, reg, (val << mask.trailing_zeros()) & mask, mask);
}

/// `SM(val, mask)`
fn sm(val: u32, mask: u32) -> u32 {
    (val << mask.trailing_zeros()) & mask
}

fn set_bit(bus: &mut impl Bus, reg: u32, b: u32) {
    let v = bus.rd(reg);
    bus.wr(reg, v | b);
}

fn clr_bit(bus: &mut impl Bus, reg: u32, b: u32) {
    let v = bus.rd(reg);
    bus.wr(reg, v & !b);
}

/// 리셋 앞에서 읽어 두었다가 뒤에서 되쓰는 값 (`ath9k_hw_reset` 지역 변수)
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Saved {
    pub def_antenna: u32,
    pub sta_id1: u32,
    pub led: u32,
}

/// `ath9k_hw_reset` 앞머리: `saveDefAntenna`(0 이면 1) · `macStaId1` · `saveLedState`
pub fn save_before_reset(bus: &mut impl Bus) -> Saved {
    let mut a = bus.rd(AR_DEF_ANTENNA);
    if a == 0 {
        a = 1;
    }
    let sta = bus.rd(AR_STA_ID1) & AR_STA_ID1_BASE_RATE_11B;
    let led = bus.rd(AR_CFG_LED) & (AR_CFG_LED_ASSOC_CTL | AR_CFG_LED_MODE_SEL | AR_CFG_LED_BLINK_THRESH_SEL | AR_CFG_LED_BLINK_SLOW);
    Saved { def_antenna: a, sta_id1: sta, led }
}

/// `ath9k_hw_init_mfp` (AR9280 2.0 이후): CCMP AAD 만들 때 관리 프레임의 재시도·절전·더있음 비트를 0 으로
pub fn init_mfp(bus: &mut impl Bus) {
    rmw_field(bus, AR_AES_MUTE_MASK1, AR_AES_MUTE_MASK1_FC_MGMT, 0xc7ff);
}

/// `ath9k_hw_set_clockrate` (`ah->curchan` 있음, HT20): 2.4 GHz = 44, 5 GHz = 빠른 시계 칩이라 44
pub fn clockrate(_is_2g: bool) -> u32 {
    ATH9K_CLOCK_RATE_2GHZ_OFDM
}

/// `ath_hw_setbssidmask` — 내 MAC 과 BSSID 마스크(전부 1)
fn set_bssid_mask(bus: &mut impl Bus, mac: &[u8; 6]) {
    bus.wr(AR_STA_ID0, u32::from_le_bytes([mac[0], mac[1], mac[2], mac[3]]));
    let id1 = (bus.rd(AR_STA_ID1) & !AR_STA_ID1_SADH_MASK) | u32::from(u16::from_le_bytes([mac[4], mac[5]]));
    bus.wr(AR_STA_ID1, id1);
    bus.wr(AR_BSSMSKL, 0xffff_ffff);
    bus.wr(AR_BSSMSKU, 0xffff);
}

/// `ath9k_hw_set_operating_mode(NL80211_IFTYPE_STATION)`: `AR_CFG` 의 AP/ADHOC 표시를 지우고 `STA_ID1` 에 KSRCH_MODE (AP·ADHOC 비트는 뺌)
pub fn set_operating_mode_sta(bus: &mut impl Bus) {
    clr_bit(bus, AR_CFG, AR_CFG_AP_ADHOC_INDICATION);
    rmw(bus, AR_STA_ID1, AR_STA_ID1_KSRCH_MODE, AR_STA_ID1_STA_AP | AR_STA_ID1_ADHOC);
}

/// `ath9k_hw_reset_opmode` (+ `ath9k_hw_write_associd` 는 BSSID 0·AID 0 — 접속 전)
pub fn reset_opmode(bus: &mut impl Bus, mac: &[u8; 6], saved: Saved) {
    let defaults = AR_STA_ID1_CRPT_MIC_ENABLE | AR_STA_ID1_MCAST_KSRCH;
    rmw(bus, AR_STA_ID1, saved.sta_id1 | AR_STA_ID1_RTS_USE_DEF | defaults, AR_STA_ID1_SADH_MASK);
    set_bssid_mask(bus, mac);
    bus.wr(AR_DEF_ANTENNA, saved.def_antenna);
    write_associd(bus, &[0; 6], 0);
    bus.wr(AR_ISR, 0xffff_ffff);
    bus.wr(AR_RSSI_THR, INIT_RSSI_THR);
    set_operating_mode_sta(bus);
}

/// `ath9k_hw_write_associd`
pub fn write_associd(bus: &mut impl Bus, bssid: &[u8; 6], aid: u16) {
    bus.wr(AR_BSS_ID0, u32::from_le_bytes([bssid[0], bssid[1], bssid[2], bssid[3]]));
    bus.wr(AR_BSS_ID1, u32::from(u16::from_le_bytes([bssid[4], bssid[5]])) | ((u32::from(aid) & 0x3fff) << AR_BSS_ID1_AID_S));
}

/// 송신 큐 번호 (AC_BE = 0 — `subtype_txq_to_hwq`)
pub const QBE: u32 = 0;
/// `ATH9K_NUM_TX_QUEUES`
pub const NUM_TXQ: u32 = 10;

/// `ath9k_hw_init_queues` — DCU 마스크 10 개를 쓰고, 켜진 큐(BE 하나)만 `ath9k_hw_resettxqueue`.
/// 켜지 않은 큐는 `tqi_type == INACTIVE` 라 `resettxqueue` 가 바로 돌아온다.
/// 큐 값: `ath_txq_setup` 의 `USEDEFAULT` → `set_txq_props` 가 aifs=2(`INIT_AIFS`) · cwmax=1023 · shretry/lgretry=10, `resettxqueue` 가 cwmin=15 로 접음.
pub fn init_queues(bus: &mut impl Bus, imrs2: &mut u32) {
    for i in 0..AR_NUM_DCU {
        bus.wr(AR_DQCUMASK_P0 + 4 * i, 1 << i);
    }
    let q = QBE;
    let cw_min = {
        let mut c = 1u32;
        while c < INIT_CWMIN {
            c = (c << 1) | 1;
        }
        c
    };
    let (cw_max, aifs, shretry) = (INIT_CWMAX, INIT_AIFS, INIT_SH_RETRY);
    bus.wr(AR_DLCL_IFS_P0 + 4 * q, sm(cw_min, AR_D_LCL_IFS_CWMIN) | sm(cw_max, AR_D_LCL_IFS_CWMAX) | sm(aifs, AR_D_LCL_IFS_AIFS));
    bus.wr(
        AR_DRETRY_LIMIT_P0 + 4 * q,
        sm(INIT_SSH_RETRY, AR_D_RETRY_LIMIT_STA_SH) | sm(INIT_SLG_RETRY, AR_D_RETRY_LIMIT_STA_LG) | sm(shretry, AR_D_RETRY_LIMIT_FR_SH),
    );
    bus.wr(AR_QMISC_P0 + 4 * q, AR_Q_MISC_DCU_EARLY_TERM_REQ);
    bus.wr(AR_DMISC_P0 + 4 * q, AR_D_MISC_CW_BKOFF_EN | AR_D_MISC_FRAG_WAIT_EN | 0x2);
    // tqi_cbrPeriod · readyTime · burstTime 모두 0 → `AR_DCHNTIME` 에 0
    bus.wr(AR_DCHNTIME_P0 + 4 * q, 0);
    bus.wr(AR_Q_DESC_CRCCHK, AR_Q_DESC_CRCCHK_EN);
    // `ath9k_hw_clear_queue_interrupts` 뒤 TXINT_ENABLE → ok·err 마스크에 이 큐
    let (ok, err, desc, eol, urn) = (1u32 << q, 1u32 << q, 0u32, 0u32, 0u32);
    bus.wr(AR_IMR_S0, sm(ok, AR_IMR_S0_QCU_TXOK) | sm(desc, AR_IMR_S0_QCU_TXDESC));
    bus.wr(AR_IMR_S1, sm(err, AR_IMR_S1_QCU_TXERR) | sm(eol, AR_IMR_S1_QCU_TXEOL));
    *imrs2 = (*imrs2 & !AR_IMR_S2_QCU_TXURN) | (urn & AR_IMR_S2_QCU_TXURN);
    bus.wr(AR_IMR_S2, *imrs2);
}

/// `ath9k_hw_init_interrupt_masks` (STA, AR9300 2.0 이후, `rx_intr_mitigation`): 마스크만 쓰고 `AR_IER` 는 켜지 않는다(훑기 전용).
pub fn init_interrupt_masks(bus: &mut impl Bus, imrs2: &mut u32) {
    let imr = AR_IMR_TXERR | AR_IMR_TXURN | AR_IMR_RXERR | AR_IMR_RXORN | AR_IMR_BCNMISC | AR_IMR_RXOK_HP | AR_IMR_RXINTM | AR_IMR_RXMINTR | AR_IMR_TXOK;
    bus.wr(AR_IMR, imr);
    *imrs2 |= AR_IMR_S2_GTT;
    bus.wr(AR_IMR_S2, *imrs2);
    bus.wr(AR_INTR_SYNC_CAUSE, 0xffff_ffff);
    bus.wr(AR_INTR_SYNC_ENABLE, AR_INTR_SYNC_DEFAULT);
    bus.wr(AR_INTR_SYNC_MASK, 0);
    bus.wr(AR_INTR_PRIO_ASYNC_ENABLE, 0);
    bus.wr(AR_INTR_PRIO_ASYNC_MASK, 0);
    bus.wr(AR_INTR_PRIO_SYNC_ENABLE, 0);
    bus.wr(AR_INTR_PRIO_SYNC_MASK, 0);
}

/// `ath9k_hw_init_qos`
pub fn init_qos(bus: &mut impl Bus) {
    bus.wr(AR_MIC_QOS_CONTROL, 0x100aa);
    bus.wr(AR_MIC_QOS_SELECT, 0x3210);
    bus.wr(AR_QOS_NO_ACK, sm(2, AR_QOS_NO_ACK_TWO_BIT) | sm(5, AR_QOS_NO_ACK_BIT_OFF) | sm(0, AR_QOS_NO_ACK_BYTE_OFF));
    bus.wr(AR_TXOP_X, AR_TXOP_X_VAL);
    bus.wr(AR_TXOP_0_3, 0xffff_ffff);
    bus.wr(AR_TXOP_4_7, 0xffff_ffff);
    bus.wr(AR_TXOP_8_11, 0xffff_ffff);
    bus.wr(AR_TXOP_12_15, 0xffff_ffff);
}

fn min_u32(a: u32, b: u32) -> u32 {
    if a < b {
        a
    } else {
        b
    }
}

/// `ah->misc_mode` — `ath9k_hw_fill_cap_info` 가 켜는 두 비트 (AR9300 2.0 이후)
pub const MISC_MODE: u32 = AR_PCU_MIC_NEW_LOC_ENA | AR_PCU_ALWAYS_PERFORM_KEYSEARCH;

/// `ath9k_hw_init_global_settings` (HT20 보통 속도, `dynack` 꺼짐). 값은 `ini` 가 쓴 `AR_USEC`·`AR_D_GBL_IFS_EIFS` 를 읽어 쓴다.
pub fn init_global_settings(bus: &mut impl Bus, is_2g: bool, clockrate: u32) {
    // `ah->misc_mode != 0` 이면 `AR_PCU_MISC` 에 켠다 (`hw.c` 1063). AR9565: MIC_NEW_LOC_ENA(결합 MIC 칸) + ALWAYS_PERFORM_KEYSEARCH(`fill_cap_info` 에서 켬)
    set_bit(bus, AR_PCU_MISC, MISC_MODE);
    let (slot_base, sifstime) = (9u32, if is_2g { 10u32 } else { 16 });
    let eifs = bus.rd(AR_D_GBL_IFS_EIFS) / clockrate;
    let reg = bus.rd(AR_USEC);
    let rx_lat = ms(reg, AR_USEC_RX_LAT);
    let tx_lat = ms(reg, AR_USEC_TX_LAT);
    let slottime = slot_base;
    let mut acktimeout = slottime + sifstime;
    let mut ctstimeout = acktimeout;
    if is_2g {
        acktimeout += 64 - sifstime - slot_base;
        ctstimeout += 48 - sifstime - slot_base;
    }
    let to_clks = |us: u32| us * clockrate;
    bus.wr(AR_D_GBL_IFS_SIFS, min_u32(to_clks(sifstime - 2), 0xffff));
    bus.wr(AR_D_GBL_IFS_SLOT, min_u32(to_clks(slottime), 0xffff));
    let m_ack = AR_TIME_OUT_ACK >> AR_TIME_OUT_ACK.trailing_zeros();
    let m_cts = AR_TIME_OUT_CTS >> AR_TIME_OUT_CTS.trailing_zeros();
    rmw_field(bus, AR_TIME_OUT, AR_TIME_OUT_ACK, min_u32(to_clks(acktimeout), m_ack));
    rmw_field(bus, AR_TIME_OUT, AR_TIME_OUT_CTS, min_u32(to_clks(ctstimeout), m_cts));
    bus.wr(AR_D_GBL_IFS_EIFS, to_clks(eifs));
    rmw(
        bus,
        AR_USEC,
        (clockrate - 1) | sm(rx_lat, AR_USEC_RX_LAT) | sm(tx_lat, AR_USEC_TX_LAT),
        AR_USEC_TX_LAT | AR_USEC_RX_LAT | AR_USEC_USEC,
    );
}

fn ms(v: u32, mask: u32) -> u32 {
    (v & mask) >> mask.trailing_zeros()
}

/// `ath9k_hw_set_dma` (AR9300 2.0 이후) + `ath9k_hw_reset_txstatus_ring` (`ts_paddr_*` 는 DMA 영역의 송신 상태 줄)
pub fn set_dma(bus: &mut impl Bus) {
    rmw(bus, AR_TXCFG, AR_TXCFG_DMASZ_128B, AR_TXCFG_DMASZ_MASK);
    rmw(bus, AR_RXCFG, AR_RXCFG_DMASZ_128B, AR_RXCFG_DMASZ_MASK);
    bus.wr(AR_RXFIFO_CFG, 0x200);
    rmw_field(bus, AR_RXBP_THRESH, AR_RXBP_THRESH_HP, 1);
    rmw_field(bus, AR_RXBP_THRESH, AR_RXBP_THRESH_LP, 1);
    bus.wr(AR_DATABUF_SIZE, crate::dma::RX_DATABUF as u32 & AR_DATABUF_SIZE_MASK);
    bus.wr(AR_PCU_TXBUF_CTRL, AR_PCU_TXBUF_CTRL_USABLE_SIZE);
    // `ath9k_hw_reset_txstatus_ring`: 줄을 0 으로 지우고 시작·끝 주소를 칩에 알림
    let zero = [0u8; crate::dma::TS_N * crate::dma::TS_ENTRY];
    bus.dma_wr(crate::dma::TS_OFF, &zero);
    let start = bus.dma_addr(crate::dma::TS_OFF);
    bus.wr(AR_Q_STATUS_RING_START, start);
    bus.wr(AR_Q_STATUS_RING_END, start + (crate::dma::TS_N * crate::dma::TS_ENTRY) as u32);
}

/// `ath9k_hw_reset` 중간: `STA_ID1.PRESERVE_SEQNUM` → `set_dma` → `AR_OBS = 8` → RIMT
pub fn reset_mid(bus: &mut impl Bus) {
    set_bit(bus, AR_STA_ID1, AR_STA_ID1_PRESERVE_SEQNUM);
    set_dma(bus);
    bus.wr(AR_OBS, 8);
    rmw_field(bus, AR_RIMT, AR_RIMT_LAST, 500);
    rmw_field(bus, AR_RIMT, AR_RIMT_FIRST, 2000);
}

/// 잃음 없이 `ah->nf_2g/5g` 의 한계 — `ar9003_hw_set_nf_limits` (AR9565 는 AR9462 가지)
pub const NF_NOMINAL_2G: i32 = AR_PHY_CCA_NOM_VAL_9462_2GHZ;

/// `ath9k_hw_loadnf` 앞쪽: 칩에 소음 바닥 값을 쓰고 적재를 시킨다. 돌려주는 값은 시작 전 `AGC_CONTROL` (뒤에서 되살림에 필요).
/// 사슬 0 한 개: 값은 `cal[0]` 이 0 이라 `> -60` 이므로 `default_nf = nominal`.
pub fn loadnf_begin(bus: &mut impl Bus) -> u32 {
    let bb = bus.rd(AR_PHY_AGC_CONTROL);
    let nf = NF_NOMINAL_2G;
    rmw(bus, AR_PHY_CCA_0, ((nf as u32) << 1) & 0x1ff, 0x1ff);
    if bb & AR_PHY_AGC_CONTROL_NF != 0 {
        clr_bit(bus, AR_PHY_AGC_CONTROL, AR_PHY_AGC_CONTROL_NF);
    }
    clr_bit(bus, AR_PHY_AGC_CONTROL, AR_PHY_AGC_CONTROL_ENABLE_NF);
    clr_bit(bus, AR_PHY_AGC_CONTROL, AR_PHY_AGC_CONTROL_NO_UPDATE_NF);
    set_bit(bus, AR_PHY_AGC_CONTROL, AR_PHY_AGC_CONTROL_NF);
    bb
}

/// 적재 기다림 한계 (`j < 22200`, 한 번 10 µs → 최대 222 ms; 이 블록은 한 걸음에 5000 번(50 ms)씩 끊는다)
pub const NF_LOAD_TRIES: u32 = 22200;
pub const NF_TRIES_PER_STEP: u32 = 5000;

/// 한 걸음 분량 기다림. 돌려줌: `Some(true)` 끝남 · `Some(false)` 시간 초과 · `None` 계속 (`done` 은 지금까지 쓴 횟수)
pub fn loadnf_wait(bus: &mut impl Bus, done: &mut u32) -> Option<bool> {
    let mut n = 0;
    while n < NF_TRIES_PER_STEP && *done < NF_LOAD_TRIES {
        if bus.rd(AR_PHY_AGC_CONTROL) & AR_PHY_AGC_CONTROL_NF == 0 {
            return Some(true);
        }
        bus.delay_us(10);
        n += 1;
        *done += 1;
    }
    if *done >= NF_LOAD_TRIES {
        Some(false)
    } else {
        None
    }
}

/// `ath9k_hw_loadnf` 뒤쪽: 되살리고(적재 중이었다면) `-50` 으로 복원. 시간 초과면 복원 없이 `false` (리눅스는 `-ETIMEDOUT` 로 돌아옴)
pub fn loadnf_end(bus: &mut impl Bus, bb: u32, ok: bool) -> bool {
    if bb & AR_PHY_AGC_CONTROL_NF != 0 {
        if bb & AR_PHY_AGC_CONTROL_ENABLE_NF != 0 {
            set_bit(bus, AR_PHY_AGC_CONTROL, AR_PHY_AGC_CONTROL_ENABLE_NF);
        }
        if bb & AR_PHY_AGC_CONTROL_NO_UPDATE_NF != 0 {
            set_bit(bus, AR_PHY_AGC_CONTROL, AR_PHY_AGC_CONTROL_NO_UPDATE_NF);
        }
        set_bit(bus, AR_PHY_AGC_CONTROL, AR_PHY_AGC_CONTROL_NF);
    }
    if !ok {
        return false;
    }
    rmw(bus, AR_PHY_CCA_0, (((-50i32) as u32) << 1) & 0x1ff, 0x1ff);
    true
}

/// `ath9k_hw_start_nfcal(ah, update = true)`
pub fn start_nfcal(bus: &mut impl Bus) {
    set_bit(bus, AR_PHY_AGC_CONTROL, AR_PHY_AGC_CONTROL_ENABLE_NF);
    clr_bit(bus, AR_PHY_AGC_CONTROL, AR_PHY_AGC_CONTROL_NO_UPDATE_NF);
    set_bit(bus, AR_PHY_AGC_CONTROL, AR_PHY_AGC_CONTROL_NF);
}

/// `ar9003_hw_bb_watchdog_config` (`bb_watchdog_timeout_ms = 25`, HT20)
pub fn bb_watchdog_config(bus: &mut impl Bus) {
    let tmo = 25u32;
    let v = bus.rd(AR_PHY_WATCHDOG_CTL_2) & AR_PHY_WATCHDOG_CNTL2_MASK;
    bus.wr(AR_PHY_WATCHDOG_CTL_2, (v | AR_PHY_WATCHDOG_IRQ_ENABLE) & !AR_PHY_WATCHDOG_RST_ENABLE);
    let idle_count = (100 * tmo) / 74;
    bus.wr(AR_PHY_WATCHDOG_CTL_1, AR_PHY_WATCHDOG_NON_IDLE_ENABLE | AR_PHY_WATCHDOG_IDLE_MASK | (AR_PHY_WATCHDOG_NON_IDLE_MASK & (idle_count << 2)));
}

/// `ath9k_hw_reset` 맨 끝 (`init_cal` 뒤): `restore_chainmask`(AR9003 은 비어 있음) · `AR_CFG_LED` 되쓰기
pub fn after_cal(bus: &mut impl Bus, saved: Saved) {
    bus.wr(AR_CFG_LED, saved.led | AR_CFG_SCLK_32KHZ);
}

/// `ath_calcrxfilter` (STA, 주변 하나, 20 MHz 비-HT 아님은 가정 안 함: 20 MHz HT 라 `COMP_BAR` 포함) — 훑는 중이라 `MYBEACON` 이 아닌 `BEACON` 을 켜는 판도 같이
pub fn rx_filter(scanning: bool) -> u32 {
    let mut f = ATH9K_RX_FILTER_UCAST | ATH9K_RX_FILTER_BCAST | ATH9K_RX_FILTER_MCAST;
    if scanning {
        f |= ATH9K_RX_FILTER_BEACON | ATH9K_RX_FILTER_PROBEREQ;
    } else {
        f |= ATH9K_RX_FILTER_MYBEACON;
    }
    f |= ATH9K_RX_FILTER_COMP_BAR | ATH9K_RX_FILTER_CONTROL_WRAPPER;
    f
}

/// `ath9k_hw_setrxfilter` (PHYERR·PHYRADAR 는 안 켬 → `AR_PHY_ERR` 0, `ZLFDMA` 지움)
pub fn set_rx_filter(bus: &mut impl Bus, bits: u32) {
    bus.wr(AR_RX_FILTER, bits);
    let phybits = if bits & ATH9K_RX_FILTER_PHYRADAR != 0 { AR_PHY_ERR_RADAR } else { 0 }
        | if bits & ATH9K_RX_FILTER_PHYERR != 0 { AR_PHY_ERR_OFDM_TIMING | AR_PHY_ERR_CCK_TIMING } else { 0 };
    bus.wr(AR_PHY_ERR, phybits);
    if phybits != 0 {
        set_bit(bus, AR_RXCFG, AR_RXCFG_ZLFDMA);
    } else {
        clr_bit(bus, AR_RXCFG, AR_RXCFG_ZLFDMA);
    }
}

/// `ath_edma_start_recv`: `rxena`(`AR_CR = 0`) → HP·LP 에 칸 올리기 → `ath_opmode_init` → `startpcureceive`
pub fn start_recv(bus: &mut impl Bus, ring: &mut crate::dma::RxRing, mac: &[u8; 6], scanning: bool) {
    bus.wr(AR_CR, 0);
    ring.fill(bus);
    // `ath_opmode_init`: 필터 → 마스크 → 동작 모드 → 멀티캐스트 필터(전부 1)
    set_rx_filter(bus, rx_filter(scanning));
    set_bssid_mask(bus, mac);
    set_operating_mode_sta(bus);
    bus.wr(AR_MCAST_FIL0, 0xffff_ffff);
    bus.wr(AR_MCAST_FIL1, 0xffff_ffff);
    // `ath9k_hw_startpcureceive` (ANI·MIB 계수기는 안 옮김)
    clr_bit(bus, AR_DIAG_SW, AR_DIAG_RX_DIS | AR_DIAG_RX_ABORT);
}

/// `ath_stoprecv` 앞쪽: `abortpcurecv` · 필터 0 · `stopdmarecv`. DMA 가 안 멈추면 `false` (리눅스처럼 기록하고 리셋으로 넘어감).
/// 기다림은 `AH_RX_STOP_DMA_TIMEOUT / AH_TIME_QUANTUM` = 1000 번 × 10 µs = 10 ms.
pub fn stop_recv(bus: &mut impl Bus, ring: &mut crate::dma::RxRing) -> bool {
    set_bit(bus, AR_DIAG_SW, AR_DIAG_RX_DIS | AR_DIAG_RX_ABORT);
    set_rx_filter(bus, 0);
    bus.wr(AR_MACMISC, (AR_MACMISC_DMA_OBS_LINE_8 << AR_MACMISC_DMA_OBS_S) | (AR_MACMISC_MISC_OBS_BUS_1 << AR_MACMISC_MISC_OBS_BUS_MSB_S));
    bus.wr(AR_CR, AR_CR_RXD);
    let mut ok = false;
    for _ in 0..1000 {
        if bus.rd(AR_CR) & AR_CR_RXE == 0 {
            ok = true;
            break;
        }
        bus.delay_us(AH_TIME_QUANTUM);
    }
    *ring = crate::dma::RxRing::new();
    ok
}
