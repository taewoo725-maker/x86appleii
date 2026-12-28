// made in Kim.T.W. 수정일 : 2026-12-20
//! (8852C) IQK — 송신·수신 I/Q 불균형 교정 (`rtw8852c_iqk`). **2.4 GHz · 20 MHz · `dbcc_en = 0` · 넓은 대역 방식(`is_nbiqk = false`)만** 옮겼다.
//! 5 GHz·6 GHz·40/80/160 MHz·좁은 대역(`_iqk_nbtxk`·`_iqk_nbrxk`)·`_lok_finetune_check` 의 읽기 판정은 **안 했다** (우리 흐름에서 쓰이지 않거나 결과가 칩에 쓰이지 않는다).
//! 원본 `rtw8852c_rfk.c` 의 호출 순서: `rtw89_chip_stop_sch_tx` → `_wait_rx_mode` → `_iqk_init` → `_iqk`(`_doiqk` 경로 A, 이어서 B: 채널 정보 → BB·RF 백업 →
//! `_iqk_macbb_setting` → `_iqk_preset` → `_iqk_by_path`(`_iqk_txk_setting` → `_iqk_lok` → `_txk_group_sel` → `_iqk_rxk_setting` → `_rxk_group_sel` → `_iqk_info_iqk`) →
//! `_iqk_restore` → `_iqk_afebb_restore` → BB·RF 되돌리기) → `rtw89_chip_resume_sch_tx`.
//! 쓰기 순서는 원본 C 를 해석한 골든(`iqk_golden.rs`, `tools/gen_iqk.py`)과 줄 단위로 대조한다 (시험).
//!
//! 원본: Copyright(c) 2019-2022 Realtek Corporation, SPDX GPL-2.0 OR BSD-3-Clause (BSD-3-Clause 쪽). 순서·값만 새로 써서 옮겼다.
//!
//! **오래 막지 않는다**: 걸음 하나 = BB·RF 쓰기 수십 번 이하, 기다림(원샷 완료 `0xbff8` 낮은 바이트 0x55)은 마감(9 ms, 원본 8.2 ms 올림)을 시계로 보며 걸음을 나눈다.
//! **실패해도 접속을 막지 않는다**: 못 봐도 원본처럼 계속하고 `fail` 비트와 로그로 남긴다. 읽기 실패(`0xFFFFFFFF`)한 BB·RF 백업은 되쓰지 않는다.
//! **중단**하면 원본 복구 경로의 끝값(NCTL·KIP 끝값, 임시로 켠 AFE 끄기, TXIQC·RXIQC 기본값)을 쓰고 읽어 둔 백업을 되쓴 뒤 보내기를 되살린다.

use crate::chan::{resume_sch_tx, stop_sch_tx_all};
use crate::io::Bus;
use crate::iqk_data as d;
use crate::phy::{PhyIo, INV_RF_DATA, RFREG_MASK};
use crate::regs::{RTW89_R32_DEAD, RTW89_R32_EA, R_AX_CTN_DRV_TXEN};

/// 원샷 완료를 기다리는 마감 (ms). 원본 `read_poll_timeout_atomic(.., 1, 8200)` = 8.2 ms 를 올림
pub const SHOT_WAIT_MS: u32 = 9;
/// `_wait_rx_mode` 마감 (ms). 원본 5000 µs
pub const RXMODE_WAIT_MS: u32 = 5;
/// 한 걸음 안의 완료 비트 읽기 수 (1 µs 간격)
const POLLS_PER_STEP: u32 = 16;
/// 일 하나가 쓸 수 있는 최대 시간 (ms)
pub const IQK_JOB_MAX_MS: u32 = 1500;

/// 원샷(NCTL) 완료 비트를 마감 안에 못 봄
pub const F_IQK_NCTL: u32 = 1 << 6;
/// 보내기 멈추기(`stop_sch_tx`)에 실패해 IQK 를 하지 않음
pub const F_IQK_STOP: u32 = 1 << 7;
/// 이 채널은 IQK 가 옮겨 놓은 범위(2.4 GHz 1~14번)가 아니라 하지 않음
pub const F_IQK_SKIP: u32 = 1 << 8;
/// 일 하나가 1.5 초를 넘겨 중단함
pub const F_IQK_JOB: u32 = 1 << 10;
/// RF 읽기가 실패해 그 값은 쓰지 않음
pub const F_IQK_RFREAD: u32 = 1 << 11;
/// BB 읽기가 실패해 그 값은 쓰지 않음
pub const F_IQK_BBREAD: u32 = 1 << 12;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kt {
    /// `ID_G_FLOK_COARSE`
    GFlokCoarse,
    /// `ID_FLOK_VBUFFER`
    FlokVbuffer,
    /// `ID_G_FLOK_FINE`
    GFlokFine,
    /// `ID_TXK`
    Txk,
    /// `ID_RXK`
    Rxk,
    /// `_iqk_restore` 의 NCTL 복원 명령 (`_iqk_check_cal(.., 0x12)`)
    Restore,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ph {
    Stop,
    /// 경로 `n` 이 받기 모드(`RR_MOD` 방식 ≠ 2)가 되기를 기다림
    WaitRx(usize),
    Init,
    PathBegin,
    MacBb,
    Preset,
    TxkSet,
    Lok1,
    Lok2,
    Lok3,
    Lok4,
    /// 송신 교정 묶음 `gp` (0..3)
    TxkG(u32),
    RxkSet,
    RxkHead,
    /// 수신 교정 묶음 `gp` (0..4)
    RxkG(u32),
    RxkTail,
    InfoIqk,
    Restore,
    RestoreTail,
    AfeBb,
    RestBb,
    PathEnd,
    Resume,
    /// 원샷 완료를 기다리는 중 (끝나면 `after`)
    Shot,
    Done,
}

pub struct Iqk {
    pc: Ph,
    after: Ph,
    path: usize,
    ch: u8,
    started_ms: u32,
    wait_ms: u32,
    /// `stop_sch_tx` 가 읽어 둔 값 (멈춘 뒤에만 `Some`)
    tx_en: Option<u32>,
    bb_bak: [Option<u32>; 8],
    rf_bak: [Option<u32>; 7],
    /// `RR_MOD` 의 NBW 칸 (수신 교정 중 바꿨다가 되돌린다)
    bkrf0: Option<u32>,
    /// 지금 도는 원샷
    shot_kind: Kt,
    /// `iqk_info->iqk_times` / `iqk_fail_cnt` (칩 정보 레지스터에 쓰는 값; 일이 끝나도 이어진다)
    pub times: u32,
    pub fail_cnt: u32,
    /// 칩에 임시로 바꿔 둔 것들 (중단 때 되돌릴 것)
    chip_touched: bool,
    iqkpll_on: bool,
    pub fail: u32,
}

/// 경로별 BB 주소 보태기 (`R + (path << sh)`)
fn off(addr: u32, path: usize, sh: u32) -> u32 {
    addr + ((path as u32) << sh)
}

/// `rtw8852c_disable_rxagc`
fn disable_rxagc<B: Bus>(b: &mut B, path: usize, en: u32) {
    if path == 0 {
        b.pw32_mask(d::R_P0_AGC_CTL, d::B_P0_AGC_EN, en);
    } else {
        b.pw32_mask(d::R_P1_AGC_CTL, d::B_P1_AGC_EN, en);
    }
}

/// `rtw8852c_txck_force`
fn txck_force<B: Bus>(b: &mut B, path: usize, force: bool, ck: u32) {
    let a = d::R_P0_RXCK | ((path as u32) << 13);
    b.pw32_mask(a, d::B_P0_TXCK_ON, 0);
    if force {
        b.pw32_mask(a, d::B_P0_TXCK_VAL, ck);
        b.pw32_mask(a, d::B_P0_TXCK_ON, 1);
    }
}

/// `rtw8852c_rxck_force` (`def` = ctl, en, bw0, bw1, mul, lp)
fn rxck_force<B: Bus>(b: &mut B, path: usize, force: bool, ck: u32, def: [u32; 6]) {
    let a = d::R_P0_RXCK | ((path as u32) << 13);
    b.pw32_mask(a, d::B_P0_RXCK_ON, 0);
    if !force {
        return;
    }
    b.pw32_mask(a, d::B_P0_RXCK_VAL, ck);
    b.pw32_mask(a, d::B_P0_RXCK_ON, 1);
    let s = (path as u32) << 8;
    b.pw32_mask(d::R_P0_CFCH_BW0 | s, d::B_P0_CFCH_CTL, def[0]);
    b.pw32_mask(d::R_P0_CFCH_BW0 | s, d::B_P0_CFCH_EN, def[1]);
    b.pw32_mask(d::R_P0_CFCH_BW0 | s, d::B_P0_CFCH_BW0, def[2]);
    b.pw32_mask(d::R_P0_CFCH_BW1 | s, d::B_P0_CFCH_BW1, def[3]);
    b.pw32_mask(d::R_DRCK | s, d::B_DRCK_MUL, def[4]);
    b.pw32_mask(d::R_ADCMOD | s, d::B_ADCMOD_LP, def[5]);
}

/// 표 올리기 (`rtw89_rfk_parser`): 종류 0 = RF 쓰기, 1 = BB 마스크 쓰기 (이 표들에는 그 둘뿐이다)
/// 돌려주는 값: RF 쓰기가 두 번 다 버려진 적이 있으면 `false`
fn table<B: Bus>(b: &mut B, t: &[d::Op]) -> bool {
    let mut ok = true;
    for op in t {
        match op.kind {
            0 => {
                ok &= crate::rfk::rf_write_twice(b, usize::from(op.path), op.addr, op.mask, op.data);
            }
            1 => b.pw32_mask(op.addr, op.mask, op.data),
            2 => b.pw32_mask(op.addr, op.mask, 0xFFFF_FFFF),
            3 => b.pw32_mask(op.addr, op.mask, 0),
            _ => b.delay_us(op.data),
        }
    }
    ok
}

/// BB 한 칸 통째로 읽기. `0xFFFFFFFF` 는 읽기 실패로 본다
fn bb_read<B: Bus>(b: &mut B, addr: u32) -> Option<u32> {
    let v = b.pr32(addr);
    (v != 0xFFFF_FFFF).then_some(v)
}

fn rf_read_full<B: Bus>(b: &mut B, path: usize, addr: u32) -> Option<u32> {
    let v = b.rf_read(path, addr, RFREG_MASK);
    (v != INV_RF_DATA).then_some(v)
}

impl Default for Iqk {
    fn default() -> Self {
        Self::new()
    }
}

impl Iqk {
    pub fn new() -> Self {
        Self {
            pc: Ph::Done,
            after: Ph::Done,
            path: 0,
            ch: 1,
            started_ms: 0,
            wait_ms: 0,
            tx_en: None,
            bb_bak: [None; 8],
            rf_bak: [None; 7],
            bkrf0: None,
            shot_kind: Kt::Txk,
            times: 0,
            fail_cnt: 0,
            chip_touched: false,
            iqkpll_on: false,
            fail: 0,
        }
    }

    /// 새 일을 시작한다 (`times`·`fail_cnt` 는 이어진다). 2.4 GHz 1~14번이 아니면 아무것도 하지 않는다.
    pub fn begin(&mut self, ch: u8, now_ms: u32) {
        let (times, fail_cnt) = (self.times, self.fail_cnt);
        *self = Self::new();
        self.times = times;
        self.fail_cnt = fail_cnt;
        self.ch = ch;
        self.started_ms = now_ms;
        if (1..=14).contains(&ch) {
            self.pc = Ph::Stop;
        } else {
            self.fail |= F_IQK_SKIP;
            self.pc = Ph::Done;
        }
    }

    pub fn done(&self) -> bool {
        self.pc == Ph::Done
    }

    fn goto(&mut self, p: Ph) {
        self.pc = p;
    }

    /// 원샷 시작 (`_iqk_one_shot` 앞 절반): 명령을 쓰고 15 µs 쉰다. 끝나면 `after` 로
    fn shot<B: Bus>(&mut self, b: &mut B, kt: Kt, after: Ph) {
        let p = self.path;
        let rfc = off(d::R_UPD_CLK, p, 13);
        let pbit = 1u32 << (4 + p as u32);
        let cmd = match kt {
            Kt::GFlokCoarse => {
                b.pw32_mask(rfc, 0x2, 1);
                0x108 | pbit
            }
            Kt::FlokVbuffer => {
                b.pw32_mask(rfc, 0x2, 1);
                0x308 | pbit
            }
            Kt::GFlokFine => {
                b.pw32_mask(rfc, 0x2, 1);
                0x208 | pbit
            }
            Kt::Txk => {
                b.pw32_mask(rfc, 0x2, 0);
                0x008 | pbit | (0x8 << 8) // 폭 20 MHz: iqk_bw = 0
            }
            Kt::Rxk => {
                b.pw32_mask(rfc, 0x2, 1);
                0x008 | pbit | (0xc << 8)
            }
            Kt::Restore => 0x0000_1219 + ((p as u32) << 4),
        };
        if kt == Kt::Restore {
            b.pw32_mask(d::R_NCTL_CFG, d::MASKDWORD, cmd);
            b.delay_us(200);
        } else {
            b.pw32_mask(d::R_NCTL_CFG, d::MASKDWORD, cmd + 1);
            b.delay_us(15);
        }
        self.shot_kind = kt;
        self.after = after;
        self.wait_ms = b.ms();
        self.goto(Ph::Shot);
    }

    /// 한 걸음. 끝났으면 `true`
    pub fn step<B: Bus>(&mut self, b: &mut B) -> bool {
        if self.pc == Ph::Done {
            return true;
        }
        if b.ms().wrapping_sub(self.started_ms) > IQK_JOB_MAX_MS {
            self.fail |= F_IQK_JOB;
            self.abort(b);
            return true;
        }
        let p = self.path;
        match self.pc {
            Ph::Done => {}
            Ph::Stop => {
                // 칩이 읽히지 않으면(전부 1·0xDEADBEEF·0xEAEAEAEA) 보내기 제어 레지스터에 쓰지 않는다
                let r = b.r32(R_AX_CTN_DRV_TXEN);
                let stopped = if r == 0xFFFF_FFFF || r == RTW89_R32_DEAD || r == RTW89_R32_EA { None } else { stop_sch_tx_all(b).ok() };
                match stopped {
                    Some(v) => {
                        self.tx_en = Some(v);
                        self.wait_ms = b.ms();
                        self.goto(Ph::WaitRx(0));
                    }
                    None => {
                        self.fail |= F_IQK_STOP;
                        self.goto(Ph::Done);
                    }
                }
            }
            Ph::WaitRx(n) => {
                // `_wait_rx_mode`: 경로 n 의 `RR_MOD` 방식(RR_MOD_MASK) 이 2 가 아니게 될 때까지 최대 5 ms. 못 봐도 계속한다.
                let mut ok = false;
                for _ in 0..POLLS_PER_STEP {
                    let v = b.rf_read(n, d::RR_MOD, d::RR_MOD_MASK);
                    if v != 2 && v != INV_RF_DATA {
                        ok = true;
                        break;
                    }
                    b.delay_us(2);
                }
                if ok || b.ms().wrapping_sub(self.wait_ms) >= RXMODE_WAIT_MS {
                    if n == 0 {
                        self.wait_ms = b.ms();
                        self.goto(Ph::WaitRx(1));
                    } else {
                        self.goto(Ph::Init);
                    }
                }
            }
            Ph::Init => {
                // `_iqk_init`: 처음이든 아니든 `R_IQKINF` 를 지운다 (나머지는 소프트웨어 값만)
                b.pw32_mask(d::R_IQKINF, d::MASKDWORD, 0);
                self.chip_touched = true;
                self.path = 0;
                self.goto(Ph::PathBegin);
            }
            Ph::PathBegin => {
                // `_doiqk` 앞부분: iqk_times++ → `_iqk_get_ch_info` → BB·RF 백업(읽기만)
                self.times = self.times.wrapping_add(1);
                let ps = p as u32;
                b.pw32_mask(d::R_IQKINF, d::B_IQKINF_VER, d::RTW8852C_IQK_VER);
                b.pw32_mask(d::R_IQKCH, d::B_IQKCH_BAND << (ps * 16), 0); // 2.4 GHz
                b.pw32_mask(d::R_IQKCH, d::B_IQKCH_BW << (ps * 16), 0); // 20 MHz
                b.pw32_mask(d::R_IQKCH, d::B_IQKCH_CH << (ps * 16), u32::from(self.ch));
                b.pw32_mask(d::R_IQKINF2, d::B_IQKINF2_NCTLV, d::RTW8852C_NCTL_VER);
                for (i, &a) in d::BACKUP_BB_REGS.iter().enumerate() {
                    self.bb_bak[i] = bb_read(b, a);
                    if self.bb_bak[i].is_none() {
                        self.fail |= F_IQK_BBREAD;
                    }
                }
                for (i, &a) in d::BACKUP_RF_REGS.iter().enumerate() {
                    self.rf_bak[i] = rf_read_full(b, p, a);
                    if self.rf_bak[i].is_none() {
                        self.fail |= F_IQK_RFREAD;
                    }
                }
                self.bkrf0 = None;
                self.iqkpll_on = false;
                self.goto(Ph::MacBb);
            }
            Ph::MacBb => {
                // `_iqk_macbb_setting`
                b.rf_write(p, d::RR_BBDC, d::RR_BBDC_SEL, 0);
                b.pw32_mask(d::R_ADC_FIFO, d::B_ADC_FIFO_A0 << p, 1);
                b.pw32_mask(d::R_ADC_FIFO, d::B_ADC_FIFO_A1 << p, 0);
                b.pw32_mask(d::R_ADC_FIFO, d::B_ADC_FIFO_A2 << p, 1);
                b.pw32_mask(d::R_ADC_FIFO, d::B_ADC_FIFO_A3 << p, 0);
                disable_rxagc(b, p, 0);
                let uc = off(d::R_UPD_CLK, p, 13);
                b.pw32_mask(uc, d::MASKDWORD, 0xf801_fffd);
                b.pw32_mask(uc, d::B_DPD_DIS, 1);
                b.pw32_mask(uc, d::B_DAC_VAL, 1);
                txck_force(b, p, true, d::DAC_960M);
                b.pw32_mask(uc, d::B_DPD_GDIS, 1);
                rxck_force(b, p, true, d::ADC_1920M, d::CK1920M);
                b.pw32_mask(uc, d::B_ACK_VAL, 2);
                b.pw32_mask(off(d::R_P0_NRBW, p, 13), d::B_P0_NRBW_DBG, 1);
                b.pw32_mask(d::R_ANAPAR_PW15, d::B_ANAPAR_PW15, 0x1f);
                b.pw32_mask(d::R_ANAPAR_PW15, d::B_ANAPAR_PW15, 0x13);
                b.pw32_mask(d::R_ANAPAR, d::B_ANAPAR_15, 0x0001);
                b.pw32_mask(d::R_ANAPAR, d::B_ANAPAR_15, 0x0041);
                b.pw32_mask(d::R_ADC_FIFO, d::B_ADC_FIFO_A1 << p, 1);
                b.pw32_mask(d::R_ADC_FIFO, d::B_ADC_FIFO_A3 << p, 1);
                self.goto(Ph::Preset);
            }
            Ph::Preset => {
                // `_iqk_preset` (`table_idx` = 0).
                // 0 고정이 모든 채널에서 맞는 까닭(원본 글자): `table_idx` 는 `rtw8852c_rfk_chan`(`rtw89_rfk_chan_lookup`)이 정한다. 칸이 비었거나(처음)
                // 방금 쓴 채널과 같거나, 지금 쓰는 채널 목록에 없는 칸이면 앞 칸(0)을 고른다. 이 드라이버는 채널을 하나만 쓰고(MCC·다중 채널 없음)
                // 채널이 바뀌면 옛 칸의 채널은 더 이상 쓰는 채널이 아니므로 늘 0 이다. MCC 를 켜면 이 가정이 깨진다(그때는 칸을 계산해야 한다).
                b.pw32_mask(off(d::R_COEF_SEL, p, 8), d::B_COEF_SEL_IQC, 0);
                b.pw32_mask(off(d::R_CFIR_LUT, p, 8), d::B_CFIR_LUT_G3, 0);
                b.rf_write(p, d::RR_RSV1, d::RR_RSV1_RST, 0);
                b.pw32_mask(d::R_NCTL_RPT, d::MASKDWORD, 0x0000_0080);
                b.pw32_mask(d::R_KIP_SYSCFG, d::MASKDWORD, 0x81ff_010a);
                self.goto(Ph::TxkSet);
            }
            Ph::TxkSet => {
                // `_iqk_txk_setting` (2.4 GHz) — `syn1to2` = 1 (`dbcc_en` 꺼짐)
                b.rf_write(p, d::RR_TXG1, d::RR_TXG1_ATT2, 0);
                b.rf_write(p, d::RR_TXG1, d::RR_TXG1_ATT1, 0);
                b.rf_write(p, d::RR_TXG2, d::RR_TXG2_ATT0, 1);
                b.rf_write(p, d::RR_TXA2, d::RR_TXA2_LDO, 0xf);
                b.rf_write(p, d::RR_TXGA, d::RR_TXGA_LOK_EXT, 0);
                b.rf_write(p, d::RR_LUTWE, d::RR_LUTWE_LOK, 1);
                b.rf_write(p, d::RR_MOD, RFREG_MASK, 0x403e0 | 1);
                b.delay_us(10);
                b.rf_write(p, d::RR_TXIG, d::RR_TXIG_GR0, 0);
                b.rf_write(p, d::RR_TXIG, d::RR_TXIG_GR1, 6);
                self.goto(Ph::Lok1);
            }
            Ph::Lok1 => {
                // `_iqk_lok` 1단계: 8.25 MHz 톤, 거친 맞춤
                b.pw32_mask(d::R_IQK_DIF4, d::B_IQK_DIF4_TXT, d::IQK_DF4_TXT_8_25MHZ);
                b.rf_write(p, d::RR_TXIG, d::RR_TXIG_TG, 0x6);
                b.pw32_mask(off(d::R_KIP_IQP, p, 8), d::B_KIP_IQP_IQSW, 0x9);
                self.shot(b, Kt::GFlokCoarse, Ph::Lok2);
            }
            Ph::Lok2 => {
                b.rf_write(p, d::RR_TXIG, d::RR_TXIG_TG, 0x12);
                b.pw32_mask(off(d::R_KIP_IQP, p, 8), d::B_KIP_IQP_IQSW, 0x1b);
                self.shot(b, Kt::FlokVbuffer, Ph::Lok3);
            }
            Ph::Lok3 => {
                b.rf_write(p, d::RR_TXIG, d::RR_TXIG_TG, 0x6);
                b.pw32_mask(off(d::R_KIP_IQP, p, 8), d::B_KIP_IQP_IQSW, 0x9);
                self.shot(b, Kt::GFlokFine, Ph::Lok4);
            }
            Ph::Lok4 => {
                b.rf_write(p, d::RR_TXIG, d::RR_TXIG_TG, 0x12);
                b.pw32_mask(off(d::R_KIP_IQP, p, 8), d::B_KIP_IQP_IQSW, 0x1b);
                // `_lok_finetune_check` 는 읽기만 하고 결과가 칩에 쓰이지 않아 옮기지 않았다
                self.shot(b, Kt::FlokVbuffer, Ph::TxkG(0));
            }
            Ph::TxkG(gp) => {
                // `_txk_group_sel` (2.4 GHz) 묶음 gp
                let g = gp as usize;
                b.rf_write(p, d::RR_TXIG, d::RR_TXIG_GR0, d::TXK_G_POWER_RANGE[g]);
                b.rf_write(p, d::RR_TXIG, d::RR_TXIG_GR1, d::TXK_G_TRACK_RANGE[g]);
                b.rf_write(p, d::RR_TXIG, d::RR_TXIG_TG, d::TXK_G_GAIN_BB[g]);
                b.pw32_mask(off(d::R_KIP_IQP, p, 8), d::MASKDWORD, d::TXK_G_ITQT[g]);
                let lut = off(d::R_CFIR_LUT, p, 8);
                b.pw32_mask(lut, d::B_CFIR_LUT_SEL, 1);
                b.pw32_mask(lut, d::B_CFIR_LUT_SET, 1);
                b.pw32_mask(lut, d::B_CFIR_LUT_G2, 0);
                b.pw32_mask(lut, d::B_CFIR_LUT_GP, gp + 1);
                b.pw32_mask(d::R_IQK_DIF4, d::B_IQK_DIF4_TXT, 0x00b);
                b.pw32_mask(d::R_NCTL_N1, d::B_NCTL_N1_CIP, 0x00);
                let next = if gp + 1 < d::TXK_GROUP_NR { Ph::TxkG(gp + 1) } else { Ph::RxkSet };
                self.shot(b, Kt::Txk, next);
            }
            Ph::RxkSet => {
                // `_iqk_rxk_setting` (20 MHz)
                b.pw32_mask(d::R_ADC_FIFO, d::B_ADC_FIFO_RXK, if p == 0 { 0x0101 } else { 0x0202 });
                let uc = off(d::R_UPD_CLK, p, 13);
                b.pw32_mask(uc, d::B_DPD_GDIS, 1);
                rxck_force(b, p, true, d::ADC_480M, d::CK480M);
                b.pw32_mask(uc, d::B_ACK_VAL, 0);
                b.rf_write(p, d::RR_RXBB2, d::RR_RXBB2_CKT, 1);
                b.pw32_mask(off(d::R_P0_NRBW, p, 13), d::B_P0_NRBW_DBG, 1);
                if !table(b, &d::IQK_RXK_CFG_DEFS) {
                    self.fail |= crate::rfk::F_RFWRITE;
                }
                b.pw32_mask(d::R_ADC_FIFO, d::B_ADC_FIFO_RXK, if p == 0 { 0x1101 } else { 0x2202 });
                self.goto(Ph::RxkHead);
            }
            Ph::RxkHead => {
                // `_rxk_group_sel` 머리
                self.bkrf0 = {
                    let v = b.rf_read(p, d::RR_MOD, d::RR_MOD_NBW);
                    (v != INV_RF_DATA).then_some(v)
                };
                if self.bkrf0.is_none() {
                    self.fail |= F_IQK_RFREAD;
                }
                if p == 1 {
                    b.rf_write(1, d::RR_IQKPLL, d::RR_IQKPLL_MOD, 0x3);
                    self.iqkpll_on = true;
                    let tmp = b.rf_read(1, d::RR_CHTR, d::RR_CHTR_MOD);
                    if tmp != INV_RF_DATA {
                        b.rf_write(1, d::RR_RSV4, d::RR_RSV4_AGH, tmp);
                    } else {
                        self.fail |= F_IQK_RFREAD;
                    }
                    let tmp = b.rf_read(1, d::RR_CHTR, d::RR_CHTR_TXRX);
                    if tmp != INV_RF_DATA {
                        b.rf_write(1, d::RR_RSV4, d::RR_RSV4_PLLCH, tmp);
                    } else {
                        self.fail |= F_IQK_RFREAD;
                    }
                }
                b.rf_write(p, d::RR_MOD, d::RR_MOD_MASK, 0xc);
                b.rf_write(p, d::RR_MOD, d::RR_MOD_NBW, 0x0);
                b.rf_write(p, d::RR_RXG, d::RR_RXG_IQKMOD, 0x9);
                b.delay_us(10);
                self.goto(Ph::RxkG(0));
            }
            Ph::RxkG(gp) => {
                let g = gp as usize;
                b.rf_write(p, d::RR_MOD, d::RR_MOD_M_RXG, d::RXK_G_IDXRXGAIN[g]);
                b.rf_write(p, d::RR_RXBB, d::RR_RXBB_VOBUF, d::RXK_G_IDXATTC2[g]);
                let lut = off(d::R_CFIR_LUT, p, 8);
                b.pw32_mask(lut, d::B_CFIR_LUT_SEL, 1);
                b.pw32_mask(lut, d::B_CFIR_LUT_SET, 0);
                b.pw32_mask(lut, d::B_CFIR_LUT_GP_V1, gp);
                let next = if gp + 1 < d::RXK_GROUP_NR { Ph::RxkG(gp + 1) } else { Ph::RxkTail };
                self.shot(b, Kt::Rxk, next);
            }
            Ph::RxkTail => {
                if p == 1 {
                    if !crate::rfk::rf_write_twice(b, p, d::RR_IQKPLL, d::RR_IQKPLL_MOD, 0x0) {
                        self.fail |= crate::rfk::F_RFWRITE;
                    }
                    self.iqkpll_on = false;
                }
                if let Some(v) = self.bkrf0
                    && !crate::rfk::rf_write_twice(b, p, d::RR_MOD, d::RR_MOD_NBW, v) {
                        self.fail |= crate::rfk::F_RFWRITE;
                    }
                self.goto(Ph::InfoIqk);
            }
            Ph::InfoIqk => {
                // `_iqk_info_iqk`: 실패 표시(원샷은 늘 성공으로 본다 — 원본 `_iqk_check_cal` 이 늘 false)를 칩 정보 칸에 적는다
                let ps = (p as u32) * 4;
                b.pw32_mask(d::R_IQKINF, d::B_IQKINF_FCOR << ps, 0);
                b.pw32_mask(d::R_IQKINF, d::B_IQKINF_FFIN << ps, 0);
                b.pw32_mask(d::R_IQKINF, d::B_IQKINF_FTX << ps, 0);
                b.pw32_mask(d::R_IQKINF, d::B_IQKINF_F_RX << ps, 0);
                b.pw32_mask(d::R_IQKINF2, d::B_IQKINF2_KCNT, self.times);
                // 읽은 실패 칸이 0 이 아니면 실패 횟수를 센다 (읽기 실패는 세지 않는다)
                let raw = b.pr32(d::R_IQKINF);
                if raw != 0xFFFF_FFFF && (raw & (d::B_IQKINF_FAIL << ps)) != 0 {
                    self.fail_cnt = self.fail_cnt.wrapping_add(1);
                }
                b.pw32_mask(d::R_IQKINF2, d::B_IQKINF2_FCNT << ps, self.fail_cnt);
                self.goto(Ph::Restore);
            }
            Ph::Restore => {
                // `_iqk_restore` 앞: 원샷이 늘 성공이라 nb_txcfir·nb_rxcfir = 0x40000000 (보정 없음)
                b.pw32_mask(off(d::R_TXIQC, p, 8), d::MASKDWORD, 0x4000_0000);
                b.pw32_mask(off(d::R_RXIQC, p, 8), d::MASKDWORD, 0x4000_0000);
                self.shot(b, Kt::Restore, Ph::RestoreTail);
            }
            Ph::RestoreTail => {
                b.pw32_mask(d::R_NCTL_N1, d::B_NCTL_N1_CIP, 0x00);
                self.restore_ends(b, p);
                self.goto(Ph::AfeBb);
            }
            Ph::AfeBb => {
                // `_iqk_afebb_restore`
                if !table(b, if p == 0 { &d::IQK_AFEBB_RESTORE_DEFS_A } else { &d::IQK_AFEBB_RESTORE_DEFS_B }) {
                    self.fail |= crate::rfk::F_RFWRITE;
                }
                disable_rxagc(b, p, 1);
                self.goto(Ph::RestBb);
            }
            Ph::RestBb => {
                self.restore_backups(b, p);
                self.goto(Ph::PathEnd);
            }
            Ph::PathEnd => {
                if p == 0 {
                    self.path = 1;
                    self.goto(Ph::PathBegin);
                } else {
                    self.goto(Ph::Resume);
                }
            }
            Ph::Resume => {
                if let Some(v) = self.tx_en.take() {
                    let _ = resume_sch_tx(b, v);
                }
                self.goto(Ph::Done);
            }
            Ph::Shot => {
                // `_iqk_check_cal`: `R_NCTL_N1` 낮은 바이트가 0x55 가 되기를 기다린다. 못 봐도 원본처럼 계속하고 표시만 남긴다.
                let seen = |b: &mut B| {
                    let v = b.pr32(0xbff8);
                    v != 0xFFFF_FFFF && (v & 0xFF) == 0x55
                };
                let mut ok = false;
                for _ in 0..POLLS_PER_STEP {
                    if seen(b) {
                        ok = true;
                        break;
                    }
                    b.delay_us(1);
                }
                let expired = b.ms().wrapping_sub(self.wait_ms) >= SHOT_WAIT_MS;
                if !ok && expired {
                    ok = seen(b);
                    if !ok {
                        self.fail |= F_IQK_NCTL;
                    }
                }
                if ok || expired {
                    b.pw32_mask(d::R_NCTL_N1, d::MASKBYTE0, 0);
                    if self.shot_kind != Kt::Restore {
                        b.pw32_mask(off(d::R_UPD_CLK, p, 13), 0x2, 0);
                    }
                    self.pc = self.after;
                }
            }
        }
        self.pc == Ph::Done
    }

    /// `_iqk_restore` 의 끝 줄 (원샷 복원 뒤): NCTL·KIP 끝값, LOK 끄기, 받기 모드, `RSV1` 리셋 풀기
    fn restore_ends<B: Bus>(&mut self, b: &mut B, p: usize) {
        b.pw32_mask(d::R_NCTL_RPT, d::MASKDWORD, 0x0000_0000);
        b.pw32_mask(d::R_KIP_SYSCFG, d::MASKDWORD, 0x8000_0000);
        let mut ok = crate::rfk::rf_write_twice(b, p, d::RR_LUTWE, d::RR_LUTWE_LOK, 0);
        ok &= crate::rfk::rf_write_twice(b, p, d::RR_MOD, d::RR_MOD_MASK, d::RR_MOD_V_RX);
        ok &= crate::rfk::rf_write_twice(b, p, d::RR_RSV1, d::RR_RSV1_RST, 1);
        if !ok {
            self.fail |= crate::rfk::F_RFWRITE;
        }
    }

    /// `_rfk_restore_bb_reg` · `_rfk_restore_rf_reg`: 읽기에 성공한 것만 되쓴다
    fn restore_backups<B: Bus>(&mut self, b: &mut B, p: usize) {
        for (i, &a) in d::BACKUP_BB_REGS.iter().enumerate() {
            if let Some(v) = self.bb_bak[i] {
                b.pw32_mask(a, d::MASKDWORD, v);
            }
        }
        for (i, &a) in d::BACKUP_RF_REGS.iter().enumerate() {
            if let Some(v) = self.rf_bak[i]
                && !crate::rfk::rf_write_twice(b, p, a, RFREG_MASK, v) {
                    self.fail |= crate::rfk::F_RFWRITE;
                }
        }
    }

    /// 중단: 원본 복구 경로의 끝값을 쓰고 읽어 둔 백업을 되쓴 뒤 보내기를 되살린다. (NCTL 복원 원샷은 쏘지 않는다.)
    pub fn abort<B: Bus>(&mut self, b: &mut B) {
        let p = self.path;
        if self.chip_touched && self.pc != Ph::PathBegin && self.pc != Ph::Init {
            // 이번 경로에서 칩을 바꿨다: 임시 설정을 끝값으로
            if self.iqkpll_on {
                if !crate::rfk::rf_write_twice(b, p, d::RR_IQKPLL, d::RR_IQKPLL_MOD, 0x0) {
                    self.fail |= crate::rfk::F_RFWRITE;
                }
                self.iqkpll_on = false;
            }
            if let Some(v) = self.bkrf0
                && !crate::rfk::rf_write_twice(b, p, d::RR_MOD, d::RR_MOD_NBW, v) {
                    self.fail |= crate::rfk::F_RFWRITE;
                }
            b.pw32_mask(off(d::R_TXIQC, p, 8), d::MASKDWORD, 0x4000_0000);
            b.pw32_mask(off(d::R_RXIQC, p, 8), d::MASKDWORD, 0x4000_0000);
            b.pw32_mask(d::R_NCTL_N1, d::B_NCTL_N1_CIP, 0x00);
            self.restore_ends(b, p);
            if !table(b, if p == 0 { &d::IQK_AFEBB_RESTORE_DEFS_A } else { &d::IQK_AFEBB_RESTORE_DEFS_B }) {
                self.fail |= crate::rfk::F_RFWRITE;
            }
            disable_rxagc(b, p, 1);
            self.restore_backups(b, p);
        }
        if let Some(v) = self.tx_en.take() {
            let _ = resume_sch_tx(b, v);
        }
        self.pc = Ph::Done;
    }
}
