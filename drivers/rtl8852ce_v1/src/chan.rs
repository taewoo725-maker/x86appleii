// made in Kim.T.W. 수정일 : 2026-12-20
//! (8852C) 채널 맞추기 — **2.4 GHz 1~13 채널·20 MHz 만**, 경로 A·B 둘 다(`rf_path_num = 2`, 1×1 아님), DBCC 없음, 위상 0.
//! 리눅스 `__rtw89_set_channel` 의 순서를 따른다: `rtw8852c_set_channel_help(enter)`(전송 멈춤·PPDU 상태 끄기·DFS 끄기·ADC 끄기·BB 리셋 끄기)
//! → `rtw8852c_set_channel` = `set_channel_mac` + `set_channel_bb`(`ctrl_sco_cck`·`ctrl_ch`·`ctrl_bw`·CCK 켜기·`spur_elimination`·`ctrl_btg_bt_rx`·`5m_mask`·TXPW_RSTB·`ctrl_tx_path_tmac`·`bb_reset_all`)
//! + `set_channel_rf`(`rtw8852c_rfk.c` 의 `_ctrl_ch`·`_ctrl_bw`·`_rxbb_bw`) → `set_txpwr`(`txpwr.rs`, 상한 씌움) → `set_channel_help(leave)`.
//!
//! 원본: 리눅스 rtw89 `rtw8852c.c`·`rtw8852c_rfk.c`·`mac.c`·`phy.c`, Copyright(c) 2019-2022 Realtek Corporation, SPDX GPL-2.0 OR BSD-3-Clause (BSD-3-Clause 쪽). 순서·값만 새로 써서 옮겼다.
//!
//! **이 모듈은 장치 흐름(`dev.rs`)에 연결되어 있다**: 채널 1 은 efuse 에서 만든 송신 세기 계획(`txpwr`, 12 dBm 하드 상한)을 씌워 맞추고, 그 뒤 RX DCK·IQK(`rfk`·`iqk`)가 이어진다. 수동 스캔(`scan`)도 같은 계획으로 채널을 맞춘다. 보내는 길은 아직 없다.
//! **한 걸음씩**: [`ChanJob::step`] 이 부를 때마다 레지스터 약 70 번 이내(걸음마다 위 시험이 센다)만 하고 돌아온다. `fsleep(40)`·`fsleep(100)` 같은 짧은 기다림은 `delay_us` 로 그대로(걸음당 합 수백 µs).
//! 하지 않은 것(보고서에 적음): efuse 이득 보정(`rtw8852c_set_gain_offset` — 원본도 `efuse_gain.offset_valid` 가 아니면 건너뛰므로 값을 읽지 않는 지금은 건너뜀),
//! TSSI 켜기·끄기(`tssi_cont_en_phyidx`; TSSI 를 안 하므로 만지지 않는다), TSSI·DPK 교정(RCK·DACK·RX DCK·IQK 는 `rfk`·`iqk` 에 있다), 5/6 GHz·40/80/160 MHz, 14번 채널, BTC 공존 알림.
//! 8852C 칩 수정판이 CAV 일 때만 있는 경로 B 의 RF 줄(`_ctrl_bw` 안)은 `cav` 인자로 옮겼다.

use crate::io::{Bus, RegIo};
use crate::phy::{PhyIo, BbGain, INV_RF_DATA, RFREG_MASK};
use crate::regs::*;
use crate::txpwr::TxPlan;

/// 지원하는 채널 번호 (2.4 GHz, 한국 허용 범위)
pub const CH_MIN: u8 = 1;
pub const CH_MAX: u8 = 13;

/// `rtw8852c_sco_barker_threshold` / `rtw8852c_sco_cck_threshold` (채널 1~14)
pub const SCO_BARKER: [u32; 14] = [0x1fe4f, 0x1ff5e, 0x2006c, 0x2017b, 0x2028a, 0x20399, 0x204a8, 0x205b6, 0x206c5, 0x207d4, 0x208e3, 0x209f2, 0x20b00, 0x20d8a];
pub const SCO_CCK: [u32; 14] = [0x2bdac, 0x2bf21, 0x2c095, 0x2c209, 0x2c37e, 0x2c4f2, 0x2c666, 0x2c7db, 0x2c94f, 0x2cac3, 0x2cc38, 0x2cdac, 0x2cf21, 0x2d29e];

/// `bb_gain_lna[LNA_GAIN_NUM]`: (2.4G 경로별 주소, 마스크). 5G 주소(`gain_a`)는 2.4G 만 하므로 쓰지 않는다
pub const GAIN_LNA_G: [([u32; 2], u32); 7] = [
    ([0x4678, 0x475C], 0x00ff_0000),
    ([0x4678, 0x475C], 0xff00_0000),
    ([0x467C, 0x4760], 0x0000_00ff),
    ([0x467C, 0x4760], 0x0000_ff00),
    ([0x467C, 0x4760], 0x00ff_0000),
    ([0x467C, 0x4760], 0xff00_0000),
    ([0x4680, 0x4764], 0x0000_00ff),
];
/// `bb_gain_tia[TIA_GAIN_NUM]` (2.4G)
pub const GAIN_TIA_G: [([u32; 2], u32); 2] = [([0x4680, 0x4764], 0x00ff_0000), ([0x4680, 0x4764], 0xff00_0000)];
/// `bb_gain_bypass_lna[LNA_GAIN_NUM]` (2.4G: `gain_g`, `gain_mask_g`)
pub const GAIN_BYPASS_G: [([u32; 2], u32); 7] = [
    ([0x4BB8, 0x4C7C], 0xff00_0000),
    ([0x4BBC, 0x4C80], 0x0000_00ff),
    ([0x4BBC, 0x4C80], 0x0000_ff00),
    ([0x4BBC, 0x4C80], 0x00ff_0000),
    ([0x4BBC, 0x4C80], 0xff00_0000),
    ([0x4BC0, 0x4C84], 0x0000_00ff),
    ([0x4BC0, 0x4C84], 0x0000_ff00),
];

/// `rtw8852c_nbi_reg_def` (경로 A, B): notch1 {idx, frac, en}, notch2 {en}. 마스크는 모두 같다
pub const NBI_NOTCH1: [u32; 2] = [0x4C14, 0x4CD8];
pub const NBI_NOTCH2: [u32; 2] = [0x4C20, 0x4CE4];
pub const NBI_IDX_MASK: u32 = 0xFF;
pub const NBI_FRAC_MASK: u32 = 0xC00;
pub const NBI_EN_MASK: u32 = 0x1000;

/// 2.4 GHz 중심 주파수 (MHz). 14번은 쓰지 않는다
pub const fn freq_2g(ch: u8) -> u32 {
    2407 + 5 * ch as u32
}

/// `rtw8852c_spur_freq` (2.4 GHz 20 MHz 부분)
pub const fn spur_freq(ch: u8) -> u32 {
    match ch {
        5..=8 => 2440,
        13 => 2480,
        _ => 0,
    }
}

/// `s32_div_u32_round_down`: (몫, 나머지) — 나머지는 늘 0 이상
pub fn div_round_down(dividend: i32, divisor: u32) -> (i32, i32) {
    let d = divisor as i32;
    let mut q = dividend / d;
    let mut r = dividend % d;
    if r < 0 {
        q -= 1;
        r += d;
    }
    (q, r)
}

/// `s32_div_u32_round_closest`
pub fn div_round_closest(dividend: i32, divisor: u32) -> i32 {
    div_round_down(dividend + (divisor / 2) as i32, divisor).0
}

/// `rtw8852c_set_csi_tone_idx` 가 쓰는 값: `None` 이면 CSI 끄기, `Some(tone)` 이면 켜기
pub fn csi_tone(ch: u8) -> Option<u32> {
    let spur = spur_freq(ch);
    if spur == 0 {
        return None;
    }
    let diff = (spur as i32 - freq_2g(ch) as i32) * 1_000_000;
    let csi_idx = div_round_closest(diff, 78_125);
    Some(div_round_down(csi_idx, 2048).1 as u32)
}

/// `rtw8852c_set_nbi_tone_idx` (20 MHz) 가 쓰는 값: `None` 이면 notch1 끄기만, `Some((idx, frac))` 이면 notch1 설정
pub fn nbi_tones(ch: u8) -> Option<(u32, u32)> {
    let spur = spur_freq(ch);
    if spur == 0 {
        return None;
    }
    let diff = (spur as i32 - freq_2g(ch) as i32) * 1_000_000;
    let (nbi_idx, nbi_frac_idx) = div_round_down(diff, 312_500);
    let tone = div_round_down(nbi_idx + 32, 64).1 as u32;
    let frac = div_round_closest(nbi_frac_idx, 78_125) as u32;
    Some((tone, frac))
}

/// `chan->freq` 로 `DIV_ROUND_CLOSEST(1 << 18, central_freq)` (u8 에 담는다)
pub fn sco_fc0_inv(freq: u32) -> u32 {
    (((1u32 << 18) + freq / 2) / freq) & 0xFF
}

/// `rtw89_encode_chan_idx` (2.4 GHz): `FIELD_PREP(OFFSET_MASK, central_ch)` — 4비트로 잘린다
pub const fn chan_idx_2g(ch: u8) -> u32 {
    ((RTW89_CH_BASE_IDX_2G << 4) & RTW89_CH_BASE_IDX_MASK) | (ch as u32 & RTW89_CH_OFFSET_MASK)
}

/// CCK 필터 계수 (`R_PCOEFF*_V1`, 14번 채널과 나머지): (주소, 마스크, 일반 값, 14번 값)
pub const PCOEFF: [(u32, u32, u32, u32); 8] = [
    (R_PCOEFF0_V1, B_PCOEFF01_MSK_V1, 0x3d23ff, 0x3b13ff),
    (R_PCOEFF2_V1, B_PCOEFF23_MSK_V1, 0x29b354, 0x1c42de),
    (R_PCOEFF4_V1, B_PCOEFF45_MSK_V1, 0xfc1c8, 0xfdb0ad),
    (R_PCOEFF6_V1, B_PCOEFF67_MSK_V1, 0xfdb053, 0xf60f6e),
    (R_PCOEFF8_V1, B_PCOEFF89_MSK_V1, 0xf86f9a, 0xfd8f92),
    (R_PCOEFFA_V1, B_PCOEFFAB_MSK_V1, 0xfaef92, 0x2d011),
    (R_PCOEFFC_V1, B_PCOEFFCD_MSK_V1, 0xfe5fcc, 0x1c02c),
    (R_PCOEFFE_V1, B_PCOEFFEF_MSK_V1, 0xffdff5, 0xfff00a),
];

/// `rtw8852c_ctrl_tx_path_tmac` 의 `path_com[0..12]` (경로 AB): (주소, 값). 3·4·5·6·9·10·11 은 `*_DFVAL` 그대로
pub const PATH_COM_AB: [(u32, u32); 12] = [
    (R_AX_PATH_COM0, AX_PATH_COM0_PATHAB),
    (R_AX_PATH_COM1, AX_PATH_COM1_PATHAB),
    (R_AX_PATH_COM2, AX_PATH_COM2_PATHAB),
    (R_AX_PATH_COM3, AX_PATH_COM3_DFVAL),
    (R_AX_PATH_COM4, AX_PATH_COM4_DFVAL),
    (R_AX_PATH_COM5, AX_PATH_COM5_DFVAL),
    (R_AX_PATH_COM6, AX_PATH_COM6_DFVAL),
    (R_AX_PATH_COM7, AX_PATH_COM7_PATHAB),
    (R_AX_PATH_COM8, AX_PATH_COM8_PATHAB),
    (R_AX_PATH_COM9, AX_PATH_COM9_DFVAL),
    (R_AX_PATH_COM10, AX_PATH_COM10_DFVAL),
    (R_AX_PATH_COM11, AX_PATH_COM11_DFVAL),
];

/// 한 걸음 안에서 지우는 `R_AX_MACID_ANT_TABLE` 칸 수 (전체 128칸을 둘로 나눈다)
pub const MACID_ANT_PER_STEP: u32 = 64;

/// 채널 맞추기 실패
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChanErr {
    /// 채널 번호가 1~13 밖
    BadChannel,
    /// CMAC 가 꺼져 있다 (`rtw89_mac_check_mac_en`)
    MacOff,
    /// RF 레지스터 읽기가 실패(`0xFFFFFFFF`)해 되쓰기를 하지 않았다
    RfRead,
    /// 송신 세기 쓰기가 두 번 쓰고도 되읽어 맞지 않았다 (원본의 높은 값이 남아 있을 수 있어 멈춘다)
    TxPwr,
}

/// 걸음 하나의 결과
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flow {
    /// 다음 걸음으로
    Next,
    /// 일이 끝났다
    Done,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChanStep {
    /// `set_channel_help(enter)`
    Enter,
    /// `rtw8852c_set_channel_mac`
    Mac,
    /// `ctrl_sco_cck` + `ctrl_ch` 경로 A
    ChPathA,
    /// `ctrl_ch` 경로 B + 2P4G 대역
    ChPathB,
    /// `ctrl_ch`: FC0·SCO·CCK 계수·채널 번호
    ChFc,
    /// `ctrl_bw` (20 MHz)
    Bw,
    /// CCK 켜기 + `spur_elimination`
    CckSpur,
    /// `ctrl_btg_bt_rx` + `5m_mask`
    BtgMask,
    /// CDD EVM·TXPW_RSTB·MUIC
    Tail,
    /// `ctrl_tx_path_tmac`: `MACID_ANT_TABLE` 앞 절반
    AntA,
    /// 뒤 절반
    AntB,
    /// `path_com` 12칸
    PathCom,
    /// `bb_reset_all`
    BbReset,
    /// RF 경로 A (`_ctrl_ch`·`_ctrl_bw`·`_rxbb_bw`)
    RfA,
    /// RF 경로 B
    RfB,
    /// 송신 세기 ① by-rate·오프셋 (`rtw89_phy_set_txpwr_byrate`·`_offset`)
    TxRate,
    /// 송신 세기 ② tx shape (DFIR·밴드엣지·DAC 보정)
    TxShape,
    /// 송신 세기 ③ limit·limit_ru
    TxLimit,
    /// 송신 세기 ④ 기준값·경로별 최대값
    TxRef,
    /// 되읽어 달랐으면 한 번 더 쓰고 확인 (그래도 다르면 실패)
    TxFix,
    /// `set_channel_help(leave)`
    Leave,
    Done,
}

/// 일 하나 (한 채널 맞추기). `new` 로 만들고 `step` 을 끝날 때까지 부른다
pub struct ChanJob {
    pub step: ChanStep,
    ch: u8,
    /// 칩 수정판이 CAV 인가 (`rtwdev->hal.cv == CHIP_CAV`)
    cav: bool,
    /// `stop_sch_tx` 가 읽어 둔 값 (끝에 `resume_sch_tx` 로 되돌린다)
    tx_en: u32,
    rf_fail: bool,
    /// 송신 세기 상한 계획 (`txpwr::TxPlan`)
    plan: TxPlan,
    /// 송신 세기 되읽기에서 달랐던 칸 수의 합
    tx_bad: u16,
}

fn check_cmac<B: Bus>(b: &mut B) -> Result<(), ChanErr> {
    let r = b.r32(R_AX_CMAC_FUNC_EN);
    if r == RTW89_R32_EA || r == RTW89_R32_DEAD || r & B_AX_CMAC_EN != B_AX_CMAC_EN {
        return Err(ChanErr::MacOff);
    }
    Ok(())
}

impl ChanJob {
    /// 가장 약한 계획(`TxPlan::SAFE`)으로 만든다
    pub fn new(ch: u8, cav: bool) -> Result<Self, ChanErr> {
        Self::with_plan(ch, cav, TxPlan::SAFE)
    }

    pub fn with_plan(ch: u8, cav: bool, plan: TxPlan) -> Result<Self, ChanErr> {
        if !(CH_MIN..=CH_MAX).contains(&ch) {
            return Err(ChanErr::BadChannel);
        }
        Ok(Self { step: ChanStep::Enter, ch, cav, tx_en: 0, rf_fail: false, plan, tx_bad: 0 })
    }

    pub fn done(&self) -> bool {
        self.step == ChanStep::Done
    }

    fn next(&mut self, s: ChanStep) -> Result<Flow, ChanErr> {
        self.step = s;
        Ok(if s == ChanStep::Done { Flow::Done } else { Flow::Next })
    }

    /// 한 걸음. `gain` 은 BB 이득 표에서 모은 값(`phy::BbGain`)
    pub fn step<B: Bus>(&mut self, b: &mut B, gain: &BbGain) -> Result<Flow, ChanErr> {
        use ChanStep::*;
        let ch = self.ch;
        match self.step {
            Enter => {
                self.tx_en = stop_sch_tx_all(b)?;
                cfg_ppdu_status(b, false)?;
                b.pw32_mask(R_UPD_P0, B_UPD_P0_EN, 0); // dfs_en(false)
                b.pw32_mask(R_ADC_FIFO, B_ADC_FIFO_RST, 0xf); // adc_en(false)
                b.delay_us(40);
                bb_reset_en(b, false);
                self.next(Mac)
            }
            Mac => {
                set_channel_mac(b);
                self.next(ChPathA)
            }
            ChPathA => {
                b.pw32_mask(R_BK_FC0_INV_V1, B_BK_FC0_INV_MSK_V1, SCO_BARKER[usize::from(ch - 1)]);
                b.pw32_mask(R_CCK_FC0_INV_V1, B_CCK_FC0_INV_MSK_V1, SCO_CCK[usize::from(ch - 1)]);
                set_gain_error_2g(b, gain, 0);
                b.pw32_mask(R_PATH0_BAND_SEL_V1, B_PATH0_BAND_SEL_MSK_V1, 1);
                self.next(ChPathB)
            }
            ChPathB => {
                set_gain_error_2g(b, gain, 1);
                b.pw32_mask(R_PATH1_BAND_SEL_V1, B_PATH1_BAND_SEL_MSK_V1, 1);
                b.pw32_clr(R_2P4G_BAND, B_2P4G_BAND_SEL);
                self.next(ChFc)
            }
            ChFc => {
                let freq = freq_2g(ch);
                b.pw32_mask(R_FC0_V1, B_FC0_MSK_V1, freq);
                b.pw32_mask(R_FC0_BW, B_FC0_BW_INV, sco_fc0_inv(freq));
                for (a, m, normal, _ch14) in PCOEFF {
                    b.pw32_mask(a, m, normal);
                }
                b.pw32_mask(R_MAC_PIN_SEL, B_CH_IDX_SEG0, chan_idx_2g(ch));
                self.next(Bw)
            }
            Bw => {
                ctrl_bw_20(b);
                self.next(CckSpur)
            }
            CckSpur => {
                b.pw32_mask(R_UPD_CLK_ADC, B_ENABLE_CCK, 1);
                b.pw32_mask(R_RXCCA_V1, B_RXCCA_DIS_V1, 0);
                b.pw32_mask(R_PD_ARBITER_OFF, B_PD_ARBITER_OFF, 0);
                spur_elimination(b, ch);
                self.next(BtgMask)
            }
            BtgMask => {
                ctrl_btg_bt_rx(b, true);
                // 5m_mask: 20 MHz 는 끄는 쪽
                b.pw32_mask(R_PATH0_5MDET, B_PATH0_5MDET_EN, 0);
                b.pw32_mask(R_PATH1_5MDET, B_PATH1_5MDET_EN, 0);
                b.pw32_mask(R_ASSIGN_SBD_OPT, B_ASSIGN_SBD_OPT_EN, 0);
                self.next(Tail)
            }
            Tail => {
                // 6 GHz·160 MHz 가 아니므로 CDD EVM 확인을 켠다
                b.pw32_mask(R_CDD_EVM_CHK_EN, B_CDD_EVM_CHK_EN, 1);
                // dbcc 가 아니므로 경로 0·1 모두 (먼저 1, 다음 3)
                let m0 = B_P0_TXPW_RSTB_TSSI | B_P0_TXPW_RSTB_MANON;
                b.pw32_mask(R_P0_TXPW_RSTB, m0, 0x1);
                b.pw32_mask(R_P0_TXPW_RSTB, m0, 0x3);
                let m1 = B_P1_TXPW_RSTB_TSSI | B_P1_TXPW_RSTB_MANON;
                b.pw32_mask(R_P1_TXPW_RSTB, m1, 0x1);
                b.pw32_mask(R_P1_TXPW_RSTB, m1, 0x3);
                b.pw32_clr(R_MUIC, B_MUIC_EN);
                // ctrl_tx_path_tmac 앞부분: MAC_SEL (위상 0·1 둘 다, dbcc 가 아니라 같은 주소)
                b.pw32_mask(R_MAC_SEL, B_MAC_SEL_MOD, 0);
                b.pw32_mask(R_MAC_SEL, B_MAC_SEL_MOD, 0);
                self.next(AntA)
            }
            AntA => {
                for i in 0..MACID_ANT_PER_STEP {
                    b.w32(R_AX_MACID_ANT_TABLE + i * 4, 0);
                }
                self.next(AntB)
            }
            AntB => {
                for i in MACID_ANT_PER_STEP..=(R_AX_MACID_ANT_TABLE_LAST - R_AX_MACID_ANT_TABLE) / 4 {
                    b.w32(R_AX_MACID_ANT_TABLE + i * 4, 0);
                }
                self.next(PathCom)
            }
            PathCom => {
                for (a, v) in PATH_COM_AB {
                    b.w32(a, v);
                }
                self.next(BbReset)
            }
            BbReset => {
                bb_reset_all(b);
                self.next(RfA)
            }
            RfA => {
                rf_channel(b, 0, ch, self.cav, &mut self.rf_fail);
                self.next(RfB)
            }
            RfB => {
                if self.rf_fail {
                    self.step = ChanStep::Done;
                    return Err(ChanErr::RfRead);
                }
                rf_channel(b, 1, ch, self.cav, &mut self.rf_fail);
                if self.rf_fail {
                    // 읽기가 실패한 채로 이어 가면 칩에 틀린 값이 남는다 — 되돌리기는 위(호출한 쪽)가 내장 드라이버로 한다
                    self.step = ChanStep::Done;
                    return Err(ChanErr::RfRead);
                }
                self.next(TxRate)
            }
            // 리눅스 `__rtw89_set_channel`: set_channel → set_txpwr → set_channel_help(leave). 보내기는 `Enter` 의 stop_sch_tx 로 멈춰 있는 동안.
            TxRate => {
                self.tx_bad += crate::txpwr::write_rates(b, self.plan.cap());
                self.next(TxShape)
            }
            TxShape => {
                match crate::txpwr::write_shape(b, ch) {
                    Some(n) => self.tx_bad += n,
                    None => return self.tx_fail(),
                }
                self.next(TxLimit)
            }
            TxLimit => {
                match crate::txpwr::write_limits(b, ch, self.plan.cap()) {
                    Some(n) => self.tx_bad += n,
                    None => return self.tx_fail(),
                }
                self.next(TxRef)
            }
            TxRef => {
                self.tx_bad += crate::txpwr::write_ref(b, self.plan.cap());
                self.next(TxFix)
            }
            TxFix => {
                let first = self.tx_bad;
                let mut again = 0;
                if first != 0 {
                    // 다음 걸음에서 한 번만 더 (되읽기 불일치는 이 걸음 안에서 되풀이하지 않는다)
                    match crate::txpwr::write_all(b, ch, &self.plan) {
                        Some(n) => again = n,
                        None => return self.tx_fail(),
                    }
                }
                crate::dnote!(*b, "RTW89.txpwr ch={} level={:?} cap_half_db={} bad={} again={}", ch, self.plan.level, self.plan.cap(), first, again);
                if again != 0 {
                    self.step = ChanStep::Done;
                    return Err(ChanErr::TxPwr);
                }
                self.next(Leave)
            }
            Leave => {
                cfg_ppdu_status(b, true)?;
                b.pw32_mask(R_ADC_FIFO, B_ADC_FIFO_RST, 0x0); // adc_en(true)
                b.pw32_mask(R_UPD_P0, B_UPD_P0_EN, 1); // dfs_en(true)
                bb_reset_en(b, true);
                resume_sch_tx(b, self.tx_en)?;
                self.next(Done)
            }
            Done => Ok(Flow::Done),
        }
    }
}

impl ChanJob {
    fn tx_fail(&mut self) -> Result<Flow, ChanErr> {
        self.step = ChanStep::Done;
        Err(ChanErr::TxPwr)
    }
}

/// `rtw89_mac_stop_sch_tx_v1(ALL)`: 읽어 둔 값을 돌려준다
pub(crate) fn stop_sch_tx_all<B: Bus>(b: &mut B) -> Result<u32, ChanErr> {
    let old = b.r32(R_AX_CTN_DRV_TXEN);
    check_cmac(b)?;
    let v = b.r32(R_AX_CTN_DRV_TXEN) & !B_AX_CTN_TXEN_ALL_MASK_V1;
    b.w32(R_AX_CTN_DRV_TXEN, v);
    Ok(old)
}

/// `rtw89_mac_resume_sch_tx_v1`
pub(crate) fn resume_sch_tx<B: Bus>(b: &mut B, tx_en: u32) -> Result<(), ChanErr> {
    check_cmac(b)?;
    let v = (b.r32(R_AX_CTN_DRV_TXEN) & !B_AX_CTN_TXEN_ALL_MASK_V1) | (tx_en & B_AX_CTN_TXEN_ALL_MASK_V1);
    b.w32(R_AX_CTN_DRV_TXEN, v);
    Ok(())
}

/// `rtw89_mac_cfg_ppdu_status_ax`
fn cfg_ppdu_status<B: Bus>(b: &mut B, enable: bool) -> Result<(), ChanErr> {
    check_cmac(b)?;
    if !enable {
        b.clr32(R_AX_PPDU_STAT, B_AX_PPDU_STAT_RPT_EN);
        return Ok(());
    }
    b.w32(R_AX_PPDU_STAT, B_AX_PPDU_STAT_RPT_EN | B_AX_APP_MAC_INFO_RPT | B_AX_APP_PLCP_HDR_RPT | B_AX_PPDU_STAT_RPT_CRC32);
    b.mask32(R_AX_HW_RPT_FWD, B_AX_FWD_PPDU_STAT_MASK, RTW89_PRPT_DEST_HOST);
    Ok(())
}

/// `rtw8852c_set_channel_mac` (20 MHz, 2.4 GHz)
pub fn set_channel_mac<B: Bus>(b: &mut B) {
    b.mask32_8(R_AX_WMAC_RFMOD, B_AX_WMAC_RFMOD_MASK, AX_WMAC_RFMOD_20M);
    b.w32(R_AX_TX_SUB_CARRIER_VALUE, 0);
    b.clr8(R_AX_TXRATE_CHK, (B_AX_BAND_MODE | B_AX_CHECK_CCK_EN | B_AX_RTS_LIMIT_IN_OFDM6) as u8);
    b.set8(R_AX_TXRATE_CHK, B_AX_BAND_MODE as u8);
}

/// 8비트 레지스터 마스크 쓰기 (`rtw89_write8_mask`)
trait Mask8: Bus {
    fn mask32_8(&mut self, a: u32, mask: u32, v: u32) {
        let o = u32::from(self.r8(a));
        self.w8(a, ((o & !mask) | (v.wrapping_shl(mask.trailing_zeros()) & mask)) as u8);
    }
}
impl<T: Bus + ?Sized> Mask8 for T {}

/// `rtw8852c_bb_reset_en(2G, en)`
pub fn bb_reset_en<B: Bus>(b: &mut B, en: bool) {
    if en {
        b.pw32_mask(R_S0_HW_SI_DIS, B_S0_HW_SI_DIS_W_R_TRIG, 0x0);
        b.pw32_mask(R_S1_HW_SI_DIS, B_S1_HW_SI_DIS_W_R_TRIG, 0x0);
        b.pw32_mask(R_RSTB_ASYNC, B_RSTB_ASYNC_ALL, 1);
        b.pw32_mask(R_RXCCA_V1, B_RXCCA_DIS_V1, 0x0);
        b.pw32_mask(R_PD_CTRL, B_PD_HIT_DIS, 0x0);
    } else {
        b.pw32_mask(R_RXCCA_V1, B_RXCCA_DIS_V1, 0x1);
        b.pw32_mask(R_PD_CTRL, B_PD_HIT_DIS, 0x1);
        b.pw32_mask(R_S0_HW_SI_DIS, B_S0_HW_SI_DIS_W_R_TRIG, 0x7);
        b.pw32_mask(R_S1_HW_SI_DIS, B_S1_HW_SI_DIS_W_R_TRIG, 0x7);
        b.delay_us(1);
        b.pw32_mask(R_RSTB_ASYNC, B_RSTB_ASYNC_ALL, 0);
    }
}

/// `rtw8852c_bb_reset_all` (위상 0)
pub fn bb_reset_all<B: Bus>(b: &mut B) {
    b.pw32_mask(R_S0_HW_SI_DIS, B_S0_HW_SI_DIS_W_R_TRIG, 0x7);
    b.pw32_mask(R_S1_HW_SI_DIS, B_S1_HW_SI_DIS_W_R_TRIG, 0x7);
    b.delay_us(1);
    b.pw32_mask(R_RSTB_ASYNC, B_RSTB_ASYNC_ALL, 1);
    b.pw32_mask(R_RSTB_ASYNC, B_RSTB_ASYNC_ALL, 0);
    b.pw32_mask(R_S0_HW_SI_DIS, B_S0_HW_SI_DIS_W_R_TRIG, 0x0);
    b.pw32_mask(R_S1_HW_SI_DIS, B_S1_HW_SI_DIS_W_R_TRIG, 0x0);
    b.pw32_mask(R_RSTB_ASYNC, B_RSTB_ASYNC_ALL, 1);
}

/// `rtw8852c_set_gain_error` (2.4 GHz): LNA 7칸의 이득·우회 이득, TIA 2칸. 5G 쪽의 op1dB 는 하지 않는다
pub fn set_gain_error_2g<B: Bus>(b: &mut B, g: &BbGain, path: usize) {
    for i in 0..7 {
        b.pw32_mask(GAIN_LNA_G[i].0[path], GAIN_LNA_G[i].1, g.lna_gain[0][path][i] as i32 as u32);
        b.pw32_mask(GAIN_BYPASS_G[i].0[path], GAIN_BYPASS_G[i].1, g.lna_gain_bypass[0][path][i] as i32 as u32);
    }
    for i in 0..2 {
        b.pw32_mask(GAIN_TIA_G[i].0[path], GAIN_TIA_G[i].1, g.tia_gain[0][path][i] as i32 as u32);
    }
}

/// `rtw8852c_ctrl_bw` (20 MHz, `pri_ch` 는 쓰지 않음) + `rtw8852c_bw_setting`(경로 A·B) + `rtw8852c_edcca_per20_bitmap_sifs`
pub fn ctrl_bw_20<B: Bus>(b: &mut B) {
    b.pw32_mask(R_FC0_BW, B_FC0_BW_SET, 0x0);
    b.pw32_mask(R_CHBW_MOD, B_CHBW_MOD_SBW, 0x0);
    b.pw32_mask(R_CHBW_MOD, B_CHBW_MOD_PRICH, 0x0);
    b.pw32_mask(R_PATH0_SAMPL_DLY_T_V1, B_PATH0_SAMPL_DLY_T_MSK_V1, 0x3);
    b.pw32_mask(R_PATH1_SAMPL_DLY_T_V1, B_PATH1_SAMPL_DLY_T_MSK_V1, 0x3);
    b.pw32_mask(R_PATH0_BW_SEL_V1, B_PATH0_BW_SEL_MSK_V1, 0xf);
    b.pw32_mask(R_PATH1_BW_SEL_V1, B_PATH1_BW_SEL_MSK_V1, 0xf);
    // bw != 40 MHz
    b.pw32_mask(R_RX_BW40_2XFFT_EN_V1, B_RX_BW40_2XFFT_EN_MSK_V1, 0x0);
    b.pw32_mask(R_T2F_GI_COMB, B_T2F_GI_COMB_EN, 0);
    // bw_setting: ADC 선택 (경로 A, B)
    for (adc, wbadc) in [(0xC0ECu32, 0xC0E4u32), (0xC1EC, 0xC1E4)] {
        b.pw32_mask(adc, 0x6000, 0x0);
        b.pw32_mask(wbadc, 0x30, 0x2);
    }
    // edcca_per20_bitmap_sifs (20 MHz)
    b.pw32_mask(R_SNDCCA_A1, B_SNDCCA_A1_EN, 0xff);
    b.pw32_mask(R_SNDCCA_A2, B_SNDCCA_A2_VAL, 0);
}

/// `rtw8852c_spur_elimination` (20 MHz, 위상 0, `pri_ch_idx` = 0)
pub fn spur_elimination<B: Bus>(b: &mut B, ch: u8) {
    match csi_tone(ch) {
        None => b.pw32_mask(R_SEG0CSI_EN, B_SEG0CSI_EN, 0),
        Some(t) => {
            b.pw32_mask(R_SEG0CSI, B_SEG0CSI_IDX, t);
            b.pw32_mask(R_SEG0CSI_EN, B_SEG0CSI_EN, 1);
        }
    }
    for path in 0..2 {
        set_nbi_tone(b, ch, path);
    }
    b.pw32_mask(R_PD_BOOST_EN, B_PD_BOOST_EN, 1);
}

/// `rtw8852c_set_nbi_tone_idx` (20 MHz). 원본은 spur 가 없을 때 notch1_en 을 두 번 끈다 (그대로 두 번)
fn set_nbi_tone<B: Bus>(b: &mut B, ch: u8, path: usize) {
    let (n1, n2) = (NBI_NOTCH1[path], NBI_NOTCH2[path]);
    match nbi_tones(ch) {
        None => {
            b.pw32_mask(n1, NBI_EN_MASK, 0);
            b.pw32_mask(n1, NBI_EN_MASK, 0);
        }
        Some((tone, frac)) => {
            b.pw32_mask(n1, NBI_IDX_MASK, tone);
            b.pw32_mask(n1, NBI_FRAC_MASK, frac);
            b.pw32_mask(n1, NBI_EN_MASK, 0);
            b.pw32_mask(n1, NBI_EN_MASK, 1);
            b.pw32_mask(n2, NBI_EN_MASK, 0);
        }
    }
}

/// `rtw8852c_ctrl_btg_bt_rx(en)` (위상 0)
pub fn ctrl_btg_bt_rx<B: Bus>(b: &mut B, en: bool) {
    if en {
        b.pw32_mask(R_PATH0_BT_SHARE_V1, B_PATH0_BT_SHARE_V1, 0x1);
        b.pw32_mask(R_PATH0_BTG_PATH_V1, B_PATH0_BTG_PATH_V1, 0x0);
        b.pw32_mask(R_PATH1_G_LNA6_OP1DB_V1, B_PATH1_G_LNA6_OP1DB_V1, 0x20);
        b.pw32_mask(R_PATH1_G_TIA0_LNA6_OP1DB_V1, B_PATH1_G_TIA0_LNA6_OP1DB_V1, 0x30);
        b.pw32_mask(R_PATH1_BT_SHARE_V1, B_PATH1_BT_SHARE_V1, 0x1);
        b.pw32_mask(R_PATH1_BTG_PATH_V1, B_PATH1_BTG_PATH_V1, 0x1);
        b.pw32_mask(R_PMAC_GNT, B_PMAC_GNT_P1, 0x0);
        b.pw32_mask(R_CHBW_MOD, B_BT_SHARE, 0x1);
        b.pw32_mask(R_FC0_BW, B_ANT_RX_BT_SEG0, 0x2);
        b.pw32_mask(R_BT_DYN_DC_EST_EN, B_BT_DYN_DC_EST_EN_MSK, 0x1);
        b.pw32_mask(R_GNT_BT_WGT_EN, B_GNT_BT_WGT_EN, 0x1);
    } else {
        b.pw32_mask(R_PATH0_BT_SHARE_V1, B_PATH0_BT_SHARE_V1, 0x0);
        b.pw32_mask(R_PATH0_BTG_PATH_V1, B_PATH0_BTG_PATH_V1, 0x0);
        b.pw32_mask(R_PATH1_G_LNA6_OP1DB_V1, B_PATH1_G_LNA6_OP1DB_V1, 0x1a);
        b.pw32_mask(R_PATH1_G_TIA0_LNA6_OP1DB_V1, B_PATH1_G_TIA0_LNA6_OP1DB_V1, 0x2a);
        b.pw32_mask(R_PATH1_BT_SHARE_V1, B_PATH1_BT_SHARE_V1, 0x0);
        b.pw32_mask(R_PATH1_BTG_PATH_V1, B_PATH1_BTG_PATH_V1, 0x0);
        b.pw32_mask(R_PMAC_GNT, B_PMAC_GNT_P1, 0xf);
        b.pw32_mask(R_PMAC_GNT, B_PMAC_GNT_P2, 0x4);
        b.pw32_mask(R_CHBW_MOD, B_BT_SHARE, 0x0);
        b.pw32_mask(R_FC0_BW, B_ANT_RX_BT_SEG0, 0x0);
        b.pw32_mask(R_BT_DYN_DC_EST_EN, B_BT_DYN_DC_EST_EN_MSK, 0x0);
        b.pw32_mask(R_GNT_BT_WGT_EN, B_GNT_BT_WGT_EN, 0x0);
    }
}

/// RF 레지스터를 읽어 일부 비트를 바꿔 쓴다. 읽기가 실패(`0xFFFFFFFF`)면 쓰지 않고 `fail` 을 세운다 (원본에는 없는 보호)
fn rf_rmw_cfgch<B: Bus>(b: &mut B, path: usize, addr: u32, clear: u32, set: u32, fail: &mut bool) {
    let v = b.rf_read(path, addr, RFREG_MASK);
    if v == INV_RF_DATA {
        *fail = true;
        return;
    }
    b.rf_write(path, addr, RFREG_MASK, (v & !clear) | set);
}

fn field(v: u32, mask: u32) -> u32 {
    (v << mask.trailing_zeros()) & mask
}

/// `rtw8852c_set_channel_rf` 의 경로 하나: `_ctrl_ch`(DAV·비 DAV) → `_ctrl_bw`(BB 두 칸 + RF 18번, DAV·비 DAV, CAV 경로 B 특례) → `_rxbb_bw`
pub fn rf_channel<B: Bus>(b: &mut B, path: usize, ch: u8, cav: bool, fail: &mut bool) {
    // _ctrl_ch / _ch_setting: 2.4 GHz
    let clear_ch = RR_CFGCH_BAND1 | RR_CFGCH_BAND0 | RR_CFGCH_CH;
    let set_ch = field(u32::from(ch), RR_CFGCH_CH) | field(CFGCH_BAND1_2G, RR_CFGCH_BAND1) | field(CFGCH_BAND0_2G, RR_CFGCH_BAND0);
    for addr in [RR_CFGCH, RR_CFGCH_V1] {
        rf_rmw_cfgch(b, path, addr, clear_ch, set_ch, fail);
        b.delay_us(100);
    }
    if *fail {
        return; // 읽기가 실패한 채로는 되쓰기·이어쓰기를 하지 않는다 (원본에는 없는 보호)
    }
    // _ctrl_bw / _bw_setting: 20 MHz (BB 는 경로마다 `R_P0_CFCH_BW0 | (path << 8)`)
    for addr in [RR_CFGCH, RR_CFGCH_V1] {
        rf_rmw_cfgch(b, path, addr, RR_CFGCH_BW, field(CFGCH_BW_20M, RR_CFGCH_BW), fail);
        b.pw32_mask(R_P0_CFCH_BW0 | ((path as u32) << 8), B_P0_CFCH_BW0, 0x3);
        b.pw32_mask(R_P0_CFCH_BW1 | ((path as u32) << 8), B_P0_CFCH_BW1, 0xf);
    }
    if *fail {
        return;
    }
    if path == 1 && cav {
        b.rf_write(1, RR_RSV1, RR_RSV1_RST, 0x0);
        let tmp = b.rf_read(0, RR_CFGCH, RFREG_MASK);
        b.rf_write(1, RR_APK, RR_APK_MOD, 0x3);
        if tmp == INV_RF_DATA {
            *fail = true;
        } else {
            b.rf_write(1, RR_CFGCH, RFREG_MASK, tmp);
        }
        b.delay_us(100);
        b.rf_write(1, RR_RSV1, RR_RSV1_RST, 0x1);
    }
    // _rxbb_bw: _set_rxbb_bw + _set_tia_bw (20 MHz)
    b.rf_write(path, RR_LUTWE2, RR_LUTWE2_RTXBW, 0x1);
    b.rf_write(path, RR_LUTWA, RR_LUTWA_M2, 0xa);
    b.rf_write(path, RR_LUTWD0, RR_LUTWD0_LB, 0x1b);
    b.rf_write(path, RR_LUTWE2, RR_LUTWE2_RTXBW, 0x0);
    b.rf_write(path, RR_RXBB2, RR_RXBB2_EBW, 0x2);
}

/// `rtw8852c_mac_enable_bb_rf`: BB 켜기 + AFE 디지털 + LDO 전압 + xtal SI 값들.
/// `XTAL0`(0x0)·`XTAL3`(0x3) 은 `mac.h` 의 enum 값이다.
pub fn enable_bb_rf<B: Bus>(b: &mut B) -> Result<(), crate::pwr::PwrErr> {
    b.set8(R_AX_SYS_FUNC_EN, (B_AX_FEN_BBRSTB | B_AX_FEN_BB_GLB_RSTN) as u8);
    b.set32(R_AX_WLRF_CTRL, B_AX_AFC_AFEDIG);
    b.clr32(R_AX_WLRF_CTRL, B_AX_AFC_AFEDIG);
    b.set32(R_AX_WLRF_CTRL, B_AX_AFC_AFEDIG);
    b.mask32(R_AX_AFE_OFF_CTRL1, B_AX_S0_LDO_VSEL_F_MASK, 0x1);
    b.mask32(R_AX_AFE_OFF_CTRL1, B_AX_S1_LDO_VSEL_F_MASK, 0x1);
    crate::pwr::xtal_write(b, 0x0, 0x7, 0xFF)?;
    crate::pwr::xtal_write(b, XTAL_SI_ANAPAR_WL as u8, 0x6c, 0xFF)?;
    crate::pwr::xtal_write(b, XTAL_SI_WL_RFC_S0 as u8, 0xc7, 0xFF)?;
    crate::pwr::xtal_write(b, XTAL_SI_WL_RFC_S1 as u8, 0xc7, 0xFF)?;
    crate::pwr::xtal_write(b, 0x3, 0xd, 0xFF)
}

/// `rtw8852c_mac_disable_bb_rf`
pub fn disable_bb_rf<B: Bus>(b: &mut B) {
    b.clr32(R_AX_WLRF_CTRL, B_AX_AFC_AFEDIG);
    b.clr8(R_AX_SYS_FUNC_EN, (B_AX_FEN_BBRSTB | B_AX_FEN_BB_GLB_RSTN) as u8);
}
