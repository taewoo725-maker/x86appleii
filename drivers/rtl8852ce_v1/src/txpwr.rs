// made in Kim.T.W. 수정일 : 2026-12-20
//! (8852C) 송신 세기 제어 (2.4 GHz 1~13 채널·20 MHz 만). 리눅스 `rtw8852c_set_txpwr` 의 순서를 따른다:
//! `rtw89_phy_set_txpwr_byrate` → `_offset` → `rtw8852c_set_tx_shape`(DFIR 표 + TSSI 밴드엣지 + DAC 보정 켜기) → `_limit` → `_limit_ru`
//! → `rtw8852c_set_txpwr_diff`(기준값, 안테나 이득 차이 0) → `rtw8852c_set_txpwr_sar_diff`(경로별 최대값). 그리고 위상 초기화 때 한 번 `rtw8852c_init_txpwr_unit`.
//! 원본: 리눅스 rtw89 `phy.c`·`rtw8852c.c`·`rtw8852c_table.c`, Copyright(c) 2019-2022 Realtek Corporation, SPDX GPL-2.0 OR BSD-3-Clause (BSD-3-Clause 쪽).
//! 표와 칸 위치는 `tools/gen_txpwr.py` 가 원본에서 뽑은 `txpwr_data.rs` 에 있다. 순서·식만 새로 써서 옮겼다.
//!
//! **이 블록의 안전 원칙 (규제 위반보다 약한 신호가 낫다):**
//! 1. 원본 표 값(한국 도메인 KCC, 표에 없으면 세계 공통 WW)을 쓰되, **모든 by-rate·limit·limit_ru 값 위에 상한(`TxPlan::cap_mac`)을 씌운다.**
//!    8852C 의 원본 by-rate 는 2.4 GHz 에서 20 dBm 이라 상한이 없으면 안 된다. 상한은 보통 10 dBm, efuse 를 믿을 수 없으면 6 dBm,
//!    어떤 경우에도 12 dBm(`CAP_HARD_MAC`)을 넘지 못한다. 원본의 "한도 없음" 표지(127)는 줄인 뒤 상한이 막는다. 오프셋 칸은 하한(−8)·상한(0)으로 막는다.
//! 2. 경로별 최대값(`TXPWRB_MAX`)은 SAR 설정이 없을 때 원본이 쓰는 값(최대)이 아니라 **같은 상한**을 쓴다 (원본과 다른 점 — 한 겹 더 막는다).
//! 3. 이 블록은 TSSI(송신 세기 되먹임)·DPD 를 켜지 않는다(밴드엣지 표만 원본대로 FLAT 으로 쓴다). 그래서 레지스터 값이 실제 전파 세기(dBm)와 얼마나 같은지는 **전력계로만** 알 수 있다.
//! 4. 쓴 뒤 되읽어 확인한다. 다르면 **다음 걸음에** 한 번 더 쓰고 확인하고, 그래도 다르면 실패(`ChanErr::TxPwr`) — 원본의 높은 값이 남아 있을 수 있으므로 내장 드라이버로 되돌아간다.
//! 5. 채널을 바꾸는 중에만 쓴다: 호출하는 `chan.rs` 가 `stop_sch_tx` 로 보내기를 멈춘 구간(Enter ~ Leave) 안에서 부른다 (원본 `__rtw89_set_channel` 도 같은 순서).
//!
//! **안 하는 것**: TSSI·DPK, efuse 의 TSSI 보정값(읽어 두기만 함), 5·6 GHz·40 MHz 이상, 안테나 이득·SAR·TPE(0 또는 "설정 없음"으로 가정), 14번 채널,
//! UL-TB 오프셋을 0 이외로 바꾸는 일, 펌웨어 요소로 오는 표(이 블록은 컴파일된 기본 표만 쓴다).

use crate::efuse::EfuseInfo;
use crate::io::{Bus, RegIo};
use crate::phy::PhyIo;
use crate::regs::*;
use crate::txpwr_data::*;

/// 상한 (dBm). 보통 판은 10, 못 믿을 때는 6.
pub const CAP_NORMAL_DBM: i32 = 10;
pub const CAP_SAFE_DBM: i32 = 6;
/// 어떤 계획도 넘을 수 없는 하드 천장: 12 dBm (MAC 단위 = 1/2 dB)
pub const CAP_HARD_MAC: i8 = 24;
/// 시험 전용: 상한 없음 (원본 그대로의 값을 얻을 때)
pub const CAP_NONE: i8 = i8::MAX;

/// MAC 단위(1/2 dB)로 바꾼 dBm
const fn dbm_to_mac(dbm: i32) -> i8 {
    let v = dbm * MAC_UNITS_PER_DB;
    if v > CAP_HARD_MAC as i32 {
        CAP_HARD_MAC
    } else if v < 0 {
        0
    } else {
        v as i8
    }
}

/// 상한 수준
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Level {
    /// efuse 의 TSSI 칸이 채워져 있다 (공장에서 쓴 것 같다)
    Normal,
    /// 못 믿는다 (칸이 비었거나 읽지 못함) — 더 낮게
    Safe,
}

/// efuse 에서 읽은 송신 세기 관련 칸 (원본 `struct rtw8852c_efuse` 칸). **읽어 두기만** 하고 이 블록은 TSSI 를 켜지 않아 값을 쓰지 않는다. 믿을 수 있는지만 본다.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TxEfuse {
    /// 논리 지도를 만드는 데 성공했는가
    pub parsed: bool,
    pub therm: [u8; 2],
    pub bb_swing_2g: u8,
    /// 경로 A·B 의 TSSI 보정 (CCK 칸·MCS 2.4G 칸)
    pub tssi_cck: [[u8; EF_TSSI_CCK_N]; 2],
    pub tssi_mcs2g: [[u8; EF_TSSI_MCS2G_N]; 2],
}

impl TxEfuse {
    /// 논리 지도에서 칸을 뽑는다 (지도가 짧아도 패닉 없이 0xFF = 빈칸으로)
    pub fn parse(log: &[u8]) -> Self {
        let at = |i: usize| log.get(i).copied().unwrap_or(0xFF);
        let mut t = TxEfuse { parsed: true, ..TxEfuse::default() };
        for p in 0..2 {
            t.therm[p] = at(EF_THERM[p]);
            for (i, v) in t.tssi_cck[p].iter_mut().enumerate() {
                *v = at(EF_TSSI_CCK[p] + i);
            }
            for (i, v) in t.tssi_mcs2g[p].iter_mut().enumerate() {
                *v = at(EF_TSSI_MCS2G[p] + i);
            }
        }
        t.bb_swing_2g = at(EF_TX_BB_SWING_2G);
        t
    }

    /// **이 블록이 정한 기준 (원본에는 없음)**: 두 경로의 TSSI 칸에 빈칸(0xFF)이 하나도 없고, 전부 0 도 아니면 "공장에서 써 넣은 것 같다".
    /// 값의 범위가 맞는지는 알 수 없으므로 올바르다는 증거는 아니다 — 못 믿는 쪽만 가려낸다.
    pub fn plausible(&self) -> bool {
        if !self.parsed {
            return false;
        }
        let mut any_nonzero = false;
        for p in 0..2 {
            for &v in self.tssi_cck[p].iter().chain(self.tssi_mcs2g[p].iter()) {
                if v == 0xFF {
                    return false;
                }
                any_nonzero |= v != 0;
            }
        }
        any_nonzero
    }
}

/// 송신 세기 계획: 상한 하나. 기본(`SAFE`)이 가장 낮다.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct TxPlan {
    pub level: Level,
    /// MAC 단위(1/2 dB) 상한. 쓰는 쪽이 늘 `0..=CAP_HARD_MAC` 으로 다시 막는다.
    pub cap_mac: i8,
}

impl TxPlan {
    pub const SAFE: TxPlan = TxPlan { level: Level::Safe, cap_mac: dbm_to_mac(CAP_SAFE_DBM) };
    pub const NORMAL: TxPlan = TxPlan { level: Level::Normal, cap_mac: dbm_to_mac(CAP_NORMAL_DBM) };

    /// efuse 를 읽은 결과로 계획을 고른다. 확신이 없으면 `SAFE`.
    pub fn from_efuse(info: &EfuseInfo) -> Self {
        if info.valid && info.parsed && info.tx.plausible() {
            Self::NORMAL
        } else {
            Self::SAFE
        }
    }

    /// 시험용: 상한을 직접 (하드 천장은 넘지 못함)
    pub fn with_cap(level: Level, cap_mac: i8) -> Self {
        TxPlan { level, cap_mac: cap_mac.clamp(0, CAP_HARD_MAC) }
    }

    /// 실제로 쓰는 상한 (필드를 직접 만든 경우에도 천장을 넘지 못하게)
    pub fn cap(&self) -> i8 {
        self.cap_mac.clamp(0, CAP_HARD_MAC)
    }
}

// ---------------------------------------------------------------- 값 만들기 (순수 함수 — 레지스터를 만지지 않는다)
/// 원본 RF 단위(1/4 dB) → MAC 단위(1/2 dB), 상한 적용 (음수는 그대로 — 더 약하게)
pub(crate) fn fin(rf: i8, cap: i8) -> u8 {
    ((rf >> RF_TO_MAC_SHIFT).min(cap)) as u8
}

pub(crate) fn fin_lmt(rf: i8, cap: i8) -> u8 {
    ((rf >> RF_TO_MAC_SHIFT).min(SAR_MAC_MAX).min(cap)) as u8
}

fn le32(b: &[u8]) -> u32 {
    b.iter().enumerate().fold(0u32, |a, (i, &v)| a | u32::from(v) << (8 * i))
}

/// by-rate 11칸 (`R_AX_PWR_BY_RATE` 부터): 경로 0 = CCK 4·OFDM 8·MCS 12·HEDCM 4, 경로 1 = MCS 12·HEDCM 4 (원본 `rtw89_phy_set_txpwr_byrate_ax` 의 순서)
pub fn byrate_words(cap: i8) -> [u32; 11] {
    byrate_words_at(cap.clamp(0, CAP_HARD_MAC))
}

/// 상한을 그대로 쓰는 안쪽 계산 (시험이 `CAP_NONE` 으로 원본 그대로의 값을 얻는다). 실제 쓰기는 늘 위의 막힌 판만 쓴다.
pub(crate) fn byrate_words_at(cap: i8) -> [u32; 11] {
    let mut v = [0u8; 44];
    let mut n = 0;
    let mut put = |s: &[i8]| {
        for &x in s {
            v[n] = fin(x, cap);
            n += 1;
        }
    };
    put(&BYR_CCK);
    put(&BYR_OFDM);
    put(&BYR_MCS[0]);
    put(&BYR_HEDCM[0]);
    put(&BYR_MCS[1]);
    put(&BYR_HEDCM[1]);
    let mut out = [0u32; 11];
    for (i, w) in out.iter_mut().enumerate() {
        *w = le32(&v[i * 4..i * 4 + 4]);
    }
    out
}

/// `R_AX_PWR_RATE_OFST_CTRL` 의 아래 20비트 (다섯 개의 4비트)
pub fn offset_word() -> u32 {
    offset_word_of(&BYR_OFFSET)
}

/// `offset_word` 의 계산 (시험이 경계 값을 직접 넣어 본다). 4비트 부호 칸이라 표현 범위 −8..=0 으로 막는다 (−9 이하가 돌아서 양수가 되거나 양수가 전력을 올리지 않게).
pub fn offset_word_of(v: &[i8; 5]) -> u32 {
    let mut w = 0u32;
    for (i, &x) in v.iter().enumerate() {
        let m = (x >> RF_TO_MAC_SHIFT).clamp(-8, 0);
        w |= ((m as u32) & 0xF) << (4 * i);
    }
    w
}

fn lmt_row(bw: usize, ntx: usize, rs: usize, bf: usize, kcc: usize) -> &'static [i8; 13] {
    &LMT_2G[(((bw * 2 + ntx) * 3 + rs) * 2 + bf) * 2 + kcc]
}

/// 도메인 값(KCC)이 0 이면 세계 공통(WW) 값 — 원본 `rtw89_phy_read_txpwr_limit`
fn lmt_pick(bw: usize, ntx: usize, rs: usize, bf: usize, c: usize) -> i8 {
    let k = lmt_row(bw, ntx, rs, bf, 1)[c];
    if k != 0 {
        k
    } else {
        lmt_row(bw, ntx, rs, bf, 0)[c]
    }
}

/// limit 20칸 (`R_AX_PWR_LMT` 부터, 경로당 40바이트). 채널은 1~13, 밖이면 `None`
pub fn limit_words(ch: u8, cap: i8) -> Option<[u32; 20]> {
    limit_words_at(ch, cap.clamp(0, CAP_HARD_MAC))
}

pub(crate) fn limit_words_at(ch: u8, cap: i8) -> Option<[u32; 20]> {
    let c = usize::from(ch.checked_sub(1)?);
    if c >= 13 {
        return None;
    }
    let mut out = [0u32; 20];
    for ntx in 0..2 {
        let mut page = [0u8; LMT_PAGE];
        for bf in 0..2 {
            page[OFF_CCK_20M + bf] = fin_lmt(lmt_pick(0, ntx, 0, bf, c), cap);
            page[OFF_CCK_40M + bf] = fin_lmt(lmt_pick(1, ntx, 0, bf, c), cap);
            page[OFF_OFDM + bf] = fin_lmt(lmt_pick(0, ntx, 1, bf, c), cap);
            page[OFF_MCS_20M0 + bf] = fin_lmt(lmt_pick(0, ntx, 2, bf, c), cap);
        }
        for j in 0..LMT_PAGE / 4 {
            out[ntx * (LMT_PAGE / 4) + j] = le32(&page[j * 4..j * 4 + 4]);
        }
    }
    Some(out)
}

fn ru_pick(ru: usize, ntx: usize, c: usize) -> i8 {
    let k = LMT_RU_2G[(ru * 2 + ntx) * 2 + 1][c];
    if k != 0 {
        k
    } else {
        LMT_RU_2G[(ru * 2 + ntx) * 2][c]
    }
}

/// limit_ru 12칸 (`R_AX_PWR_RU_LMT` 부터, 경로당 24바이트)
pub fn limit_ru_words(ch: u8, cap: i8) -> Option<[u32; 12]> {
    limit_ru_words_at(ch, cap.clamp(0, CAP_HARD_MAC))
}

pub(crate) fn limit_ru_words_at(ch: u8, cap: i8) -> Option<[u32; 12]> {
    let c = usize::from(ch.checked_sub(1)?);
    if c >= 13 {
        return None;
    }
    let mut out = [0u32; 12];
    for ntx in 0..2 {
        let mut page = [0u8; LMT_RU_PAGE];
        page[OFF_RU26] = fin_lmt(ru_pick(0, ntx, c), cap);
        page[OFF_RU52] = fin_lmt(ru_pick(1, ntx, c), cap);
        page[OFF_RU106] = fin_lmt(ru_pick(2, ntx, c), cap);
        for j in 0..LMT_RU_PAGE / 4 {
            out[ntx * (LMT_RU_PAGE / 4) + j] = le32(&page[j * 4..j * 4 + 4]);
        }
    }
    Some(out)
}

/// `rtw8852c_bb_set_tx_shape_dfir` 가 쓸 8칸: 한국 CCK tx shape 이 0 이면 flat, 아니면 sharp (14번 채널만 sharp_14 인데 이 블록은 1~13 만 한다)
pub fn dfir_params(ch: u8) -> Option<[u32; 8]> {
    if !(1..=13).contains(&ch) {
        return None;
    }
    Some(if TXSHAPE_CCK_KCC == 0 { DFIR_FLAT } else { DFIR_SHARP })
}

/// 경로별 최대값 (`TXPWRB_MAX`, RF 단위 = 1/4 dB 의 9비트). 원본은 SAR 설정이 없으면 `SAR_RF_DEFAULT`(최대)를 쓴다 — 이 블록은 상한도 같이 걸어 더 낮은 쪽을 쓴다.
pub fn txpwrb_max(cap: i8) -> u32 {
    let cap_rf = (i32::from(cap.clamp(0, CAP_HARD_MAC))) << RF_TO_MAC_SHIFT;
    (cap_rf as u32).min(SAR_RF_DEFAULT) & TXPWRB_MASK
}

// ---------------------------------------------------------------- 쓰기 (걸음 하나에 하나씩)
/// 위상 초기화 `rtw8852c_init_txpwr_unit` 앞쪽: 세 레지스터 + UL-TB 오프셋(0) + TSSI 제어 칸 지우기 (쓰기 약 33번)
pub fn init_unit_a<B: Bus>(b: &mut B) {
    for (a, v) in IU_WRITES {
        b.w32(a, v);
    }
    // rtw8852c_set_txpwr_ul_tb_offset(0): 1TX 는 0, 2TX 는 −12 (칸마다 8비트)
    for i in 0..4 {
        b.mask32(IU_UL_TB_1T, 0xFF << (8 * i), IU_UL_VAL_1T);
        b.mask32(IU_UL_TB_2T, 0xFF << (8 * i), IU_UL_VAL_2T);
    }
    let mut a = IU_TSSI_HEAD;
    while a <= IU_TSSI_TAIL {
        b.w32(a, 0);
        a += 4;
    }
}

/// `rtw89_phy_tssi_ctrl_set_bandedge_cfg(FLAT)` + 초기 표 값. (쓰기 약 26번)
pub fn tssi_flat<B: Bus>(b: &mut B) {
    for (i, &(a, m)) in BANDEDGE_REGS_FLAT.iter().enumerate() {
        b.mask32(a, m, BANDEDGE_FLAT_DATA[i]);
    }
    b.mask32(BANDEDGE_CFG_ADDR, B_AX_BANDEDGE_CFG_IDX_MASK, 0);
    // fast mode: 값은 SBW20 칸 (FLAT 표에서 0)
    for &(a, m) in FASTMODE_REGS_FLAT.iter() {
        b.mask32(a, m, BANDEDGE_FLAT_DATA[0]);
    }
}

/// 위상 초기화 뒤쪽: TSSI 제어 초기값 6개 + 밴드엣지 FLAT
pub fn init_unit_b<B: Bus>(b: &mut B) {
    for (a, v) in IU_TSSI_INI {
        b.w32(a, v);
    }
    tssi_flat(b);
}

fn rate_regs<B: Bus>(b: &mut B, cap: i8) -> [u32; 11] {
    let byr = byrate_words(cap);
    for (i, &w) in byr.iter().enumerate() {
        b.w32(R_AX_PWR_BY_RATE + 4 * i as u32, w);
    }
    b.mask32(R_AX_PWR_RATE_OFST_CTRL, 0xF_FFFF, offset_word());
    byr
}

fn rate_verify<B: Bus>(b: &mut B, byr: &[u32; 11]) -> u16 {
    let mut bad = 0u16;
    for (i, &w) in byr.iter().enumerate() {
        bad += u16::from(b.r32(R_AX_PWR_BY_RATE + 4 * i as u32) != w);
    }
    bad + u16::from(b.get32(R_AX_PWR_RATE_OFST_CTRL, 0xF_FFFF) != offset_word())
}

/// 1. by-rate 11 + 오프셋. 돌려주는 값 = 되읽어 달랐던 칸 수
pub fn write_rates<B: Bus>(b: &mut B, cap: i8) -> u16 {
    let byr = rate_regs(b, cap.clamp(0, CAP_HARD_MAC));
    rate_verify(b, &byr)
}

/// 2. tx shape: DFIR 8칸 + 밴드엣지 FLAT + DAC 보정 켜기 (채널이 1~13 밖이면 아무것도 쓰지 않고 `None`)
pub fn write_shape<B: Bus>(b: &mut B, ch: u8) -> Option<u16> {
    let p = dfir_params(ch)?;
    for (i, &v) in p.iter().enumerate() {
        b.pw32_mask(DFIR_ADDR[i], DFIR_MASK, v);
    }
    tssi_flat(b);
    for a in DAC_COMP_ADDR {
        b.pw32_set(a, 1 << 31);
    }
    let mut bad = 0u16;
    for (i, &v) in p.iter().enumerate() {
        bad += u16::from(b.pr32_mask(DFIR_ADDR[i], DFIR_MASK) != v);
    }
    for (i, &(a, m)) in BANDEDGE_REGS_FLAT.iter().enumerate() {
        bad += u16::from(b.get32(a, m) != BANDEDGE_FLAT_DATA[i]);
    }
    for a in DAC_COMP_ADDR {
        bad += u16::from(b.pr32_mask(a, 1 << 31) != 1);
    }
    Some(bad)
}

/// 3. limit 20 + limit_ru 12 (채널이 1~13 밖이면 아무것도 쓰지 않고 `None`)
pub fn write_limits<B: Bus>(b: &mut B, ch: u8, cap: i8) -> Option<u16> {
    let cap = cap.clamp(0, CAP_HARD_MAC);
    let lmt = limit_words(ch, cap)?;
    let ru = limit_ru_words(ch, cap)?;
    for (i, &w) in lmt.iter().enumerate() {
        b.w32(R_AX_PWR_LMT + 4 * i as u32, w);
    }
    for (i, &w) in ru.iter().enumerate() {
        b.w32(R_AX_PWR_RU_LMT + 4 * i as u32, w);
    }
    let mut bad = 0u16;
    for (i, &w) in lmt.iter().enumerate() {
        bad += u16::from(b.r32(R_AX_PWR_LMT + 4 * i as u32) != w);
    }
    for (i, &w) in ru.iter().enumerate() {
        bad += u16::from(b.r32(R_AX_PWR_RU_LMT + 4 * i as u32) != w);
    }
    Some(bad)
}

/// 4. 기준값(`rtw8852c_set_txpwr_ref(0)`): MAC 의 PWR_REF 를 0, BB 의 OFDM(0x4)·CCK(0x8) 칸을 두 경로에 + 경로별 최대값(`TXPWRB_MAX`, 원본보다 낮은 상한)
pub fn write_ref<B: Bus>(b: &mut B, cap: i8) -> u16 {
    let max = txpwrb_max(cap);
    b.mask32(R_AX_PWR_RATE_CTRL, B_AX_PWR_REF, 0);
    for ofs in [REF_OFST_OFDM, REF_OFST_CCK] {
        for a in REF_ADDR {
            b.pw32_mask(a + ofs, REF_MASK, REF_VALUE);
        }
    }
    for a in TXPWRB_ADDR {
        b.pw32_mask(a, TXPWRB_MASK, max);
    }
    let mut bad = u16::from(b.get32(R_AX_PWR_RATE_CTRL, B_AX_PWR_REF) != 0);
    for ofs in [REF_OFST_OFDM, REF_OFST_CCK] {
        for a in REF_ADDR {
            bad += u16::from(b.pr32_mask(a + ofs, REF_MASK) != REF_VALUE);
        }
    }
    for a in TXPWRB_ADDR {
        bad += u16::from(b.pr32_mask(a, TXPWRB_MASK) != max);
    }
    bad
}

/// 한 번에 전부 (되쓰기 걸음용): 네 조각을 이어서 쓰고 달랐던 칸 수를 더해 돌려준다. 채널이 1~13 밖이면 `None`.
pub fn write_all<B: Bus>(b: &mut B, ch: u8, plan: &TxPlan) -> Option<u16> {
    let cap = plan.cap();
    if !(1..=13).contains(&ch) {
        return None;
    }
    let a = write_rates(b, cap);
    let s = write_shape(b, ch)?;
    let l = write_limits(b, ch, cap)?;
    let r = write_ref(b, cap);
    Some(a + s + l + r)
}
