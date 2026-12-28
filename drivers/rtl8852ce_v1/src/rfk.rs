// made in Kim.T.W. 수정일 : 2026-12-20
//! (8852C) 전파 교정(RFK) — **지금은 RCK(저항 교정)와 DACK(DRCK·ADDCK·DAC/ADC DC 교정)·RX DCK(`_rx_dck`·`_set_rx_dck`·`_rx_dck_toggle`·`_rx_dck_rek_check`·`_rx_dck_recover`)·IQK(`iqk.rs`, 2.4 GHz 20 MHz 만)**. 리눅스 `rtw8852c_rfk_init` 은 `rtw8852c_rck` → `rtw8852c_dack` → `rtw8852c_rx_dck` 순이고,
//! 채널을 맞출 때마다 `rtw8852c_rx_dck` → `rtw8852c_iqk` → (TSSI·DPK) 를 한다. 이 모듈은 그중 `_rck`(`rtw8852c_rfk.c`)만 옮겼다.
//! IQK 는 `iqk.rs` 에 있다 (채널을 맞춘 뒤의 일에서 RX DCK 다음에 부른다) — 못 한 것을 한 것처럼 쓰지 않으려고 이 모듈에는 그 자리 표시도 만들지 않았다.
//!
//! `_rck` 는 8852B 의 `_rck` 와 글자까지 같은 흐름이고 다른 점은 완료 비트 기다리는 마감뿐이다(8852C 20 µs, 8852B 30 µs, 둘 다 2 µs 간격).
//! 원본: Copyright(c) 2019-2022 Realtek Corporation, SPDX GPL-2.0 OR BSD-3-Clause (BSD-3-Clause 쪽). 순서·값만 새로 써서 옮겼다.
//!
//! **오래 막지 않는다**: 걸음 하나 = RF 읽기·쓰기 몇 번 + 최대 약 22 µs. 일 하나는 1.5 초를 넘기지 못하고(넘으면 되돌리고 끝냄).
//! **실패해도 접속을 막지 않는다**(리눅스도 완료를 못 봐도 계속 진행) — 실패는 `fail_mask` 와 로그로 남긴다.
//! **안전**: RF 읽기가 실패(`0xFFFFFFFF`)한 경로는 아무것도 쓰지 않고 건너뛴다. 읽기 실패한 값은 칩에 되쓰지 않는다.
//! 중단(시간 초과)하면 시작할 때 읽어 둔 `RR_RSV1`·`RR_MOD`·`RR_RCKC` 를 되쓴다(원본은 MOD 를 안 되돌리지만 중단일 때는 완전 되돌리기가 더 안전하다).

use crate::io::Bus;
use crate::phy::{PhyIo, INV_RF_DATA, RFREG_MASK};
use crate::regs::{RR_MOD, RR_MOD_MASK, RR_MOD_V_RX, RR_RCKC, RR_RCKC_CA, RR_RCKS, RR_RSV1, RR_RSV1_RST};
use crate::rfk_data::*;

/// 일 하나가 쓸 수 있는 최대 시간 (ms)
pub const JOB_MAX_MS: u32 = 1500;
/// `read_poll_timeout_atomic(.., 2, 20, ..)`: 2 µs 간격, 총 20 µs → 읽기 11번
const POLL_TRIES: u32 = 11;
const POLL_STEP_US: u32 = 2;

pub const F_RCK: u32 = 1 << 0;
pub const F_RFREAD: u32 = 1 << 11;
/// DRCK·ADDCK·DACK 완료 비트를 마감(10 ms) 안에 못 봄
pub const F_DACK: u32 = 1 << 4;
/// DACK 이 읽은 BB 값이 전부 1(읽기 실패)이라 되쓰지 않고 건너뜀
pub const F_BBREAD: u32 = 1 << 12;
pub const F_JOB: u32 = 1 << 10;
/// RX DCK 의 `DCK1_DONE` 을 마감(2 ms) 안에 못 봄
pub const F_RXDCK: u32 = 1 << 5;
/// 되돌리기·끝맺음 RF 쓰기가 SWSI 바쁨으로 두 번 다 버려짐
pub const F_RFWRITE: u32 = 1 << 13;
/// 장치 흐름이 다른 이유로 실패해 도는 교정을 중간에 되돌렸다
pub const F_DEVFAIL: u32 = 1 << 14;

/// 되돌리기용 RF 쓰기: SWSI 가 바빠 버려지면(`false`) 잠깐 쉬고 한 번 더 쓴다. 그래도 안 되면 `false`.
pub(crate) fn rf_write_twice<B: Bus>(b: &mut B, path: usize, addr: u32, mask: u32, v: u32) -> bool {
    if b.rf_write(path, addr, mask, v) {
        return true;
    }
    b.delay_us(30);
    b.rf_write(path, addr, mask, v)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pc {
    Idle,
    /// 경로 `path` 시작: 백업 → 준비 → 트리거
    Start,
    /// 경로 `path` 완료 확인 → 값 쓰기 → 되돌리기
    Finish,
    /// RCK 가 끝나고 DACK 이 도는 중
    Dack,
    /// RX DCK 가 도는 중
    RxDck,
    /// IQK 가 도는 중 (채널을 맞춘 뒤의 일에서만)
    Iqk,
    Done,
}

/// 켤 때 한 번 하는 교정 (지금은 RCK 만)
pub struct Rfk {
    pc: Pc,
    path: usize,
    started_ms: u32,
    /// 시작 때 읽어 둔 값 (`RR_RSV1`·`RR_MOD`·`RR_RCKC`) — 읽기가 실패했으면 `None`
    save: [Option<u32>; 3],
    pub fail_mask: u32,
    dack: Dack,
    /// 어디까지 하고 끝낼까: 0 = RCK, 1 = DACK, 2 = RX DCK (이 일의 끝)
    upto: u8,
    rx: RxDck,
    /// 채널을 맞춘 뒤의 일이라면 RX DCK 다음에 IQK 도 한다 (채널 번호)
    iqk_ch: Option<u8>,
    pub iqk: crate::iqk::Iqk,
}

impl Default for Rfk {
    fn default() -> Self {
        Self::new()
    }
}

impl Rfk {
    pub fn new() -> Self {
        Self { pc: Pc::Idle, path: 0, started_ms: 0, save: [None; 3], fail_mask: 0, dack: Dack::new(), upto: 2, rx: RxDck::new(1), iqk_ch: None, iqk: crate::iqk::Iqk::new() }
    }

    /// 아직 시작하지 않았다
    pub fn pc_idle(&self) -> bool {
        self.pc == Pc::Idle
    }

    pub fn done(&self) -> bool {
        self.pc == Pc::Done
    }

    /// 시험용: IQK 가 도는 중인가
    #[cfg(test)]
    pub(crate) fn in_iqk(&self) -> bool {
        self.pc == Pc::Iqk
    }

    /// 켤 때 한 번 하는 교정을 시작한다
    pub fn begin_init(&mut self, now_ms: u32) {
        *self = Self::new();
        self.started_ms = now_ms;
        self.pc = Pc::Start;
    }

    /// 시험용: RCK 만 한다
    pub fn begin_rck_only(&mut self, now_ms: u32) {
        self.begin_init(now_ms);
        self.upto = 0;
    }

    /// 시험용: RCK·DACK 만 한다
    pub fn begin_dack_only(&mut self, now_ms: u32) {
        self.begin_init(now_ms);
        self.upto = 1;
    }

    /// 채널을 맞춘 뒤의 일 (`rtw8852c_rfk_channel`: RX DCK, 이어서 IQK — IQK 는 아직 없다)
    pub fn begin_chan(&mut self, now_ms: u32) {
        *self = Self::new();
        self.started_ms = now_ms;
        self.pc = Pc::RxDck;
    }

    /// 채널을 맞춘 뒤의 일 전체 (`rtw8852c_rfk_channel`): RX DCK → IQK. `times`·`fail_cnt` 는 이전 일에서 이어받는다.
    pub fn begin_chan_iqk(&mut self, now_ms: u32, ch: u8, times: u32, fail_cnt: u32) {
        self.begin_chan(now_ms);
        self.iqk_ch = Some(ch);
        self.iqk.times = times;
        self.iqk.fail_cnt = fail_cnt;
    }

    /// 시험용: RX DCK 를 재시도 한도 `limit` 로 (원본 기본은 1, 점검용 호출은 20)
    pub fn begin_rxdck_limit(&mut self, now_ms: u32, limit: u8) {
        self.begin_chan(now_ms);
        self.rx = RxDck::new(limit);
    }

    fn rd<B: Bus>(b: &mut B, path: usize, addr: u32) -> Option<u32> {
        let v = b.rf_read(path, addr, RFREG_MASK);
        (v != INV_RF_DATA).then_some(v)
    }

    /// 교정이 도는 중이면 하던 일을 되돌리고 끝낸다 (장치 흐름이 어떤 이유로든 실패할 때 한 번 부른다). 돌지 않으면 아무것도 안 하고 `false`.
    /// 되돌린 뒤 `pc` 가 끝남이 되므로 두 번 불러도 두 번째는 아무것도 쓰지 않는다.
    pub fn abort_running<B: Bus>(&mut self, b: &mut B) -> bool {
        if self.pc == Pc::Idle || self.pc == Pc::Done {
            return false;
        }
        self.abort(b, F_DEVFAIL);
        true
    }

    /// 중단: 읽어 둔 값을 되쓴다 (읽기에 실패했던 것은 쓰지 않는다)
    fn abort<B: Bus>(&mut self, b: &mut B, flag: u32) {
        self.fail_mask |= flag;
        if self.pc == Pc::Dack {
            self.dack.abort(b);
            self.fail_mask |= self.dack.fail;
        }
        if self.pc == Pc::RxDck {
            self.rx.abort(b);
            self.fail_mask |= self.rx.fail;
        }
        if self.pc == Pc::Iqk {
            self.iqk.abort(b);
            self.fail_mask |= self.iqk.fail;
        }
        self.restore(b);
        self.pc = Pc::Done;
    }

    fn restore<B: Bus>(&mut self, b: &mut B) {
        let p = self.path;
        for (i, addr) in [RR_RSV1, RR_MOD, RR_RCKC].into_iter().enumerate() {
            if let Some(v) = self.save[i]
                && !rf_write_twice(b, p, addr, RFREG_MASK, v) {
                    self.fail_mask |= F_RFWRITE;
                }
        }
        self.save = [None; 3];
    }

    /// 한 걸음. 끝났으면 `true`
    pub fn step<B: Bus>(&mut self, b: &mut B) -> bool {
        match self.pc {
            Pc::Idle | Pc::Done => return true,
            _ => {}
        }
        if b.ms().wrapping_sub(self.started_ms) > JOB_MAX_MS {
            self.abort(b, F_JOB);
            return true;
        }
        if self.pc == Pc::Dack {
            let fin = self.dack.step(b);
            self.fail_mask |= self.dack.fail;
            self.dack.fail = 0;
            if fin {
                if self.upto >= 2 {
                    self.pc = Pc::RxDck;
                    self.rx = RxDck::new(1);
                    return false;
                }
                self.pc = Pc::Done;
            }
            return fin;
        }
        if self.pc == Pc::RxDck {
            let fin = self.rx.step(b);
            self.fail_mask |= self.rx.fail;
            self.rx.fail = 0;
            if fin {
                if let Some(ch) = self.iqk_ch {
                    // 원본 `rtw8852c_rfk_channel` 순서: RX DCK → IQK
                    self.iqk.begin(ch, b.ms());
                    self.pc = Pc::Iqk;
                    return false;
                }
                self.pc = Pc::Done;
            }
            return fin;
        }
        if self.pc == Pc::Iqk {
            let fin = self.iqk.step(b);
            self.fail_mask |= self.iqk.fail;
            if fin {
                self.pc = Pc::Done;
            }
            return fin;
        }
        let p = self.path;
        match self.pc {
            Pc::Start => {
                self.save = [Self::rd(b, p, RR_RSV1), Self::rd(b, p, RR_MOD), Self::rd(b, p, RR_RCKC)];
                if self.save[0].is_none() {
                    // 읽기가 실패했다: 이 경로는 아무것도 쓰지 않고 건너뛴다 (되쓸 값이 없다)
                    self.fail_mask |= F_RFREAD;
                    self.save = [None; 3];
                    return self.next_path();
                }
                b.rf_write(p, RR_RSV1, RR_RSV1_RST, 0);
                b.rf_write(p, RR_MOD, RR_MOD_MASK, RR_MOD_V_RX);
                // RCK trigger
                b.rf_write(p, RR_RCKC, RFREG_MASK, 0x00240);
                self.pc = Pc::Finish;
                false
            }
            Pc::Finish => {
                let mut seen = false;
                for i in 0..POLL_TRIES {
                    let v = b.rf_read(p, RR_RCKS, 1 << 3);
                    if v != 0 && v != INV_RF_DATA {
                        seen = true;
                        break;
                    }
                    if i + 1 < POLL_TRIES {
                        b.delay_us(POLL_STEP_US);
                    }
                }
                if !seen {
                    self.fail_mask |= F_RCK;
                }
                // 원본은 못 봐도 계속한다: 읽은 값을 그대로 쓴다. 읽기가 실패(0xFFFFFFFF)했으면 쓰지 않는다.
                let ca = b.rf_read(p, RR_RCKC, RR_RCKC_CA);
                if ca == INV_RF_DATA {
                    // 이 경로는 값을 쓰지 않고 읽어 둔 것으로 되돌린 뒤 다음 경로로
                    self.fail_mask |= F_RFREAD;
                    self.restore(b);
                    return self.next_path();
                }
                b.rf_write(p, RR_RCKC, RFREG_MASK, ca);
                if let Some(v) = self.save[0]
                    && !rf_write_twice(b, p, RR_RSV1, RFREG_MASK, v) {
                        self.fail_mask |= F_RFWRITE;
                    }
                self.save = [None; 3];
                self.next_path()
            }
            _ => true,
        }
    }

    fn next_path(&mut self) -> bool {
        if self.path == 0 {
            self.path = 1;
            self.pc = Pc::Start;
            false
        } else if self.upto == 0 {
            self.pc = Pc::Done;
            true
        } else {
            self.pc = Pc::Dack;
            self.dack = Dack::new();
            false
        }
    }
}

// ================================================================ DACK
const DACK_WAIT_MS: u32 = 10;
const MSBK_NR: u32 = 16;
/// 한 걸음 안의 완료 비트 읽기 수 (1 µs 간격이라 약 20 µs)
const DACK_POLLS_PER_STEP: u32 = 20;
const DAC_160M: u32 = 3;

/// BB 한 칸 읽기. 줄 전체가 0xFFFFFFFF 면 읽기 실패로 보고 `None`
fn bbr<B: Bus>(b: &mut B, addr: u32, mask: u32) -> Option<u32> {
    let raw = b.pr32(addr);
    (raw != 0xFFFF_FFFF).then(|| (raw & mask) >> mask.trailing_zeros())
}

fn table<B: Bus>(b: &mut B, t: &[Row]) {
    for &(a, m, d) in t {
        if a == DELAY {
            b.delay_us(d);
        } else {
            b.pw32_mask(a, m, d);
        }
    }
}

/// `rtw8852c_txck_force` (경로 `path`, DAC 클록 `ck`)
fn txck_force<B: Bus>(b: &mut B, path: u32, force: bool, ck: u32) {
    let a = R_P0_RXCK | (path << 13);
    b.pw32_mask(a, B_P0_TXCK_ON, 0);
    if force {
        b.pw32_mask(a, B_P0_TXCK_VAL, ck);
        b.pw32_mask(a, B_P0_TXCK_ON, 1);
    }
}

fn dack_done<B: Bus>(b: &mut B, s0: bool) -> bool {
    let regs: [(u32, u32); 4] = if s0 {
        [(R_DACK_S0P0, B_DACK_S0P0_OK), (R_DACK_S0P1, B_DACK_S0P1_OK), (R_DACK_S0P2, B_DACK_S0P2_OK), (R_DACK_S0P3, B_DACK_S0P3_OK)]
    } else {
        [(R_DACK_S1P0, B_DACK_S1P0_OK), (R_DACK_S1P1, B_DACK_S1P1_OK), (R_DACK_S1P2, B_DACK_S1P2_OK), (R_DACK_S1P3, B_DACK_S1P3_OK)]
    };
    for (a, m) in regs {
        match bbr(b, a, m) {
            Some(v) if v != 0 => {}
            _ => return false,
        }
    }
    true
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Dp {
    Init,
    DrckStart,
    DrckWait,
    DrckFin,
    RfPrep,
    Addck0Start,
    Addck0Wait,
    Addck1Start,
    Addck1Wait,
    AddckBackup,
    S0Start,
    S0Wait,
    S0Backup,
    S0Reload,
    S1Start,
    S1Wait,
    S1Backup,
    S1Reload,
    Finish,
    Done,
}

/// DACK 한 판 (`_dac_cal`). 한 걸음 = 쓰기·읽기 약 130 번 이하, 완료 비트 기다림은 걸음을 나눠 시계로 (마감 10 ms)
pub struct Dack {
    pc: Dp,
    rf_mod: [u32; 2],
    wait_ms: u32,
    addck: [[Option<u32>; 2]; 2],
    msbk: [[[u32; 16]; 2]; 2],
    /// 경로마다: BB 읽기가 모두 성공했는가 (아니면 그 경로 되쓰기 건너뜀)
    bb_ok: [bool; 2],
    biask: [[u32; 2]; 2],
    dadck: [[u32; 2]; 2],
    /// 이번 걸음에서 더해진 실패 표시 (`Rfk` 가 가져가 비운다)
    pub fail: u32,
    /// RF 쪽 백업을 읽었는가 (아니면 RF 에는 쓰지 않는다)
    rf_saved: bool,
    /// 지금까지 만진 것 (중단 때 끝값으로 되돌릴 것)
    touched_bb: bool,
}

impl Dack {
    pub fn new() -> Self {
        Self { pc: Dp::Init, rf_mod: [0; 2], wait_ms: 0, addck: [[None; 2]; 2], msbk: [[[0; 16]; 2]; 2], bb_ok: [true; 2], biask: [[0; 2]; 2], dadck: [[0; 2]; 2], fail: 0, rf_saved: false, touched_bb: false }
    }

    fn goto(&mut self, p: Dp) -> bool {
        self.pc = p;
        p == Dp::Done
    }

    /// 완료 비트 기다림: 한 걸음에 몇 번 읽고, 못 봤으면 마감까지 다음 걸음에서 다시. 마감이 지나면 한 번 더 확인하고 놓았다고 표시 (`true` = 다음으로)
    fn waited<B: Bus>(&mut self, b: &mut B, mut check: impl FnMut(&mut B) -> bool) -> bool {
        for _ in 0..DACK_POLLS_PER_STEP {
            if check(b) {
                return true;
            }
            b.delay_us(1);
        }
        if b.ms().wrapping_sub(self.wait_ms) >= DACK_WAIT_MS {
            if !check(b) {
                self.fail |= F_DACK;
            }
            return true;
        }
        false
    }

    /// 중단: 원본이 끝낼 때의 값으로 (임시로 켠 것들을 끄고, MOD 를 읽어 둔 값으로, RSV1 RST 를 1 로). 처음 읽기에 실패했다면 RF 에는 쓰지 않는다.
    pub fn abort<B: Bus>(&mut self, b: &mut B) {
        if self.touched_bb {
            b.pw32_mask(R_ADDCK0, B_ADDCK0_RST, 0);
            b.pw32_mask(R_ADDCK1, B_ADDCK1_RST, 0);
            b.pw32_mask(R_DCOF1, B_DCOF1_S, 0);
            b.pw32_mask(R_DACK1_K, B_DACK1_EN, 0);
            txck_force(b, 0, false, 0);
            txck_force(b, 1, false, 0);
            b.pw32_mask(R_P0_NRBW, B_P0_NRBW_DBG, 0);
            b.pw32_mask(R_P1_DBGMOD, B_P1_DBGMOD_ON, 0);
        }
        self.finish_rf(b);
        self.pc = Dp::Done;
    }

    fn finish_rf<B: Bus>(&mut self, b: &mut B) {
        if self.rf_saved {
            for (p, v) in self.rf_mod.into_iter().enumerate() {
                if !rf_write_twice(b, p, RR_MOD, RFREG_MASK, v) {
                    self.fail |= F_RFWRITE;
                }
            }
            for p in 0..2 {
                if !rf_write_twice(b, p, RR_RSV1, RR_RSV1_RST, 1) {
                    self.fail |= F_RFWRITE;
                }
            }
            self.rf_saved = false;
        }
    }

    /// 한 걸음. 끝났으면 `true`
    pub fn step<B: Bus>(&mut self, b: &mut B) -> bool {
        match self.pc {
            Dp::Done => true,
            Dp::Init => {
                // `rf0_0`·`rf1_0` = 두 경로의 RR_MOD. 읽기에 실패하면 아무것도 하지 않는다
                let a = b.rf_read(0, RR_MOD, RFREG_MASK);
                let c = b.rf_read(1, RR_MOD, RFREG_MASK);
                if a == INV_RF_DATA || c == INV_RF_DATA {
                    self.fail |= F_RFREAD;
                    return self.goto(Dp::Done);
                }
                self.rf_mod = [a, c];
                self.rf_saved = true;
                self.goto(Dp::DrckStart)
            }
            Dp::DrckStart => {
                self.touched_bb = true;
                b.pw32_mask(R_DRCK, B_DRCK_EN, 1);
                self.wait_ms = b.ms();
                self.goto(Dp::DrckWait)
            }
            Dp::DrckWait => {
                if self.waited(b, |b| b.pr32_mask(0xc0c8, 1 << 3) != 0 && b.pr32(0xc0c8) != 0xFFFF_FFFF) {
                    self.goto(Dp::DrckFin);
                }
                false
            }
            Dp::DrckFin => {
                table(b, &DRCK_DEFS);
                match bbr(b, R_DRCK_RES, B_DRCK_RES) {
                    Some(v) => {
                        b.pw32_mask(R_DRCK, B_DRCK_IDLE, 0);
                        b.pw32_mask(R_DRCK, B_DRCK_VAL, v);
                    }
                    None => self.fail |= F_BBREAD,
                }
                self.goto(Dp::RfPrep)
            }
            Dp::RfPrep => {
                for p in 0..2 {
                    b.rf_write(p, RR_RSV1, RR_RSV1_RST, 0);
                }
                for p in 0..2 {
                    b.rf_write(p, RR_MOD, RFREG_MASK, 0x337e1);
                }
                self.goto(Dp::Addck0Start)
            }
            Dp::Addck0Start => {
                b.pw32_mask(R_ADDCK0, B_ADDCK0_RST, 1);
                b.pw32_mask(R_ADDCK0, B_ADDCK0_EN, 1);
                b.pw32_mask(R_ADDCK0, B_ADDCK0_EN, 0);
                b.delay_us(1);
                b.pw32_mask(R_ADDCK0, B_ADDCK0, 1);
                self.wait_ms = b.ms();
                self.goto(Dp::Addck0Wait)
            }
            Dp::Addck0Wait => {
                if self.waited(b, |b| b.pr32_mask(0xc0fc, 1) != 0 && b.pr32(0xc0fc) != 0xFFFF_FFFF) {
                    b.pw32_mask(R_ADDCK0, B_ADDCK0_RST, 0);
                    self.goto(Dp::Addck1Start);
                }
                false
            }
            Dp::Addck1Start => {
                b.pw32_mask(R_ADDCK1, B_ADDCK1_RST, 1);
                b.pw32_mask(R_ADDCK1, B_ADDCK1_EN, 1);
                b.pw32_mask(R_ADDCK1, B_ADDCK1_EN, 0);
                b.delay_us(1);
                b.pw32_mask(R_ADDCK1, B_ADDCK1, 1);
                self.wait_ms = b.ms();
                self.goto(Dp::Addck1Wait)
            }
            Dp::Addck1Wait => {
                if self.waited(b, |b| b.pr32_mask(0xc1fc, 1) != 0 && b.pr32(0xc1fc) != 0xFFFF_FFFF) {
                    b.pw32_mask(R_ADDCK1, B_ADDCK1_RST, 0);
                    self.goto(Dp::AddckBackup);
                }
                false
            }
            Dp::AddckBackup => {
                // `_addck_backup`: 끄고 읽는다
                b.pw32_mask(R_ADDCK0, B_ADDCK0, 0);
                self.addck[0] = [bbr(b, R_ADDCKR0, B_ADDCKR0_A0), bbr(b, R_ADDCKR0, B_ADDCKR0_A1)];
                b.pw32_mask(R_ADDCK1, B_ADDCK1, 0);
                self.addck[1] = [bbr(b, R_ADDCKR1, B_ADDCKR1_A0), bbr(b, R_ADDCKR1, B_ADDCKR1_A1)];
                // `_addck_reload`: 읽기에 성공한 경로만 되쓴다
                if let [Some(a0), Some(a1)] = self.addck[0] {
                    b.pw32_mask(R_ADDCK0_RL, B_ADDCK0_RL1, a0);
                    b.pw32_mask(R_ADDCK0_RL, B_ADDCK0_RL0, a1);
                    b.pw32_mask(R_ADDCK0_RL, B_ADDCK0_RLS, 0x3);
                } else {
                    self.fail |= F_BBREAD;
                }
                if let [Some(a0), Some(a1)] = self.addck[1] {
                    b.pw32_mask(R_ADDCK1_RL, B_ADDCK1_RL1, a0);
                    b.pw32_mask(R_ADDCK1_RL, B_ADDCK1_RL0, a1);
                    b.pw32_mask(R_ADDCK1_RL, B_ADDCK1_RLS, 0x3);
                } else {
                    self.fail |= F_BBREAD;
                }
                for p in 0..2 {
                    b.rf_write(p, RR_MODOPT, RFREG_MASK, 0);
                }
                self.goto(Dp::S0Start)
            }
            Dp::S0Start => {
                txck_force(b, 0, true, DAC_160M);
                table(b, &DACK_DEFS_S0);
                table(b, &DACK_RESET_DEFS_A);
                b.pw32_mask(R_DCOF1, B_DCOF1_S, 1);
                self.wait_ms = b.ms();
                self.goto(Dp::S0Wait)
            }
            Dp::S0Wait => {
                if self.waited(b, |b| dack_done(b, true)) {
                    b.pw32_mask(R_DCOF1, B_DCOF1_S, 0);
                    txck_force(b, 0, false, 0);
                    self.goto(Dp::S0Backup);
                }
                false
            }
            Dp::S0Backup => {
                self.backup(b, 0);
                self.goto(Dp::S0Reload)
            }
            Dp::S0Reload => {
                self.reload(b, 0);
                b.pw32_mask(R_P0_NRBW, B_P0_NRBW_DBG, 0);
                self.goto(Dp::S1Start)
            }
            Dp::S1Start => {
                txck_force(b, 1, true, DAC_160M);
                table(b, &DACK_DEFS_S1);
                table(b, &DACK_RESET_DEFS_B);
                b.pw32_mask(R_DACK1_K, B_DACK1_EN, 1);
                self.wait_ms = b.ms();
                self.goto(Dp::S1Wait)
            }
            Dp::S1Wait => {
                if self.waited(b, |b| dack_done(b, false)) {
                    b.pw32_mask(R_DACK1_K, B_DACK1_EN, 0);
                    txck_force(b, 1, false, 0);
                    self.goto(Dp::S1Backup);
                }
                false
            }
            Dp::S1Backup => {
                self.backup(b, 1);
                self.goto(Dp::S1Reload)
            }
            Dp::S1Reload => {
                self.reload(b, 1);
                b.pw32_mask(R_P1_DBGMOD, B_P1_DBGMOD_ON, 0);
                self.goto(Dp::Finish)
            }
            Dp::Finish => {
                self.finish_rf(b);
                self.goto(Dp::Done)
            }
        }
    }

    /// `_dack_backup_s0/s1`: 16 칸씩 두 줄 + bias·dadck. 읽기가 하나라도 실패하면 그 경로는 되쓰지 않는다
    fn backup<B: Bus>(&mut self, b: &mut B, s: usize) {
        let mut ok = true;
        let rd = |b: &mut B, a: u32, m: u32, ok: &mut bool| match bbr(b, a, m) {
            Some(v) => v,
            None => {
                *ok = false;
                0
            }
        };
        if s == 0 {
            b.pw32_mask(R_P0_NRBW, B_P0_NRBW_DBG, 1);
            for i in 0..MSBK_NR {
                b.pw32_mask(R_DCOF0, B_DCOF0_V, i);
                self.msbk[0][0][i as usize] = rd(b, R_DACK_S0P2, B_DACK_S0M0, &mut ok);
                b.pw32_mask(R_DCOF8, B_DCOF8_V, i);
                self.msbk[0][1][i as usize] = rd(b, R_DACK_S0P3, B_DACK_S0M1, &mut ok);
            }
            self.biask[0] = [rd(b, R_DACK_BIAS00, B_DACK_BIAS00, &mut ok), rd(b, R_DACK_BIAS01, B_DACK_BIAS01, &mut ok)];
            self.dadck[0] = [rd(b, R_DACK_DADCK00, B_DACK_DADCK00, &mut ok), rd(b, R_DACK_DADCK01, B_DACK_DADCK01, &mut ok)];
        } else {
            b.pw32_mask(R_P1_DBGMOD, B_P1_DBGMOD_ON, 1);
            for i in 0..MSBK_NR {
                b.pw32_mask(R_DACK10, B_DACK10, i);
                self.msbk[1][0][i as usize] = rd(b, R_DACK10S, B_DACK10S, &mut ok);
                b.pw32_mask(R_DACK11, B_DACK11, i);
                self.msbk[1][1][i as usize] = rd(b, R_DACK11S, B_DACK11S, &mut ok);
            }
            self.biask[1] = [rd(b, R_DACK_BIAS10, B_DACK_BIAS10, &mut ok), rd(b, R_DACK_BIAS11, B_DACK_BIAS11, &mut ok)];
            self.dadck[1] = [rd(b, R_DACK_DADCK10, B_DACK_DADCK10, &mut ok), rd(b, R_DACK_DADCK11, B_DACK_DADCK11, &mut ok)];
        }
        self.bb_ok[s] = ok;
        if !ok {
            self.fail |= F_BBREAD;
        }
    }

    /// `_dack_reload` (경로 `path`, 인덱스 0·1)
    fn reload<B: Bus>(&mut self, b: &mut B, path: usize) {
        if !self.bb_ok[path] {
            return;
        }
        for index in 0..2usize {
            let offset = (if index == 0 { 0 } else { 0x14 }) + (if path == 0 { 0 } else { 0x28 });
            table(b, &DACK_RELOAD_DEFS);
            // msbk_d 15..12, 11..8, 7..4, 3..0 를 네 칸씩 (바이트 `i * 8`)
            for (k, base) in [(12usize, 0xc200u32), (8, 0xc204), (4, 0xc208), (0, 0xc20c)] {
                let mut v = 0u32;
                for i in 0..4usize {
                    v |= self.msbk[path][index][i + k] << (i * 8);
                }
                b.pw32(base + offset, v);
            }
            let v = (self.biask[path][index] << 22) | (self.dadck[path][index] << 14);
            b.pw32(0xc210 + offset, v);
            b.pw32_set(0xc210 + offset, 1);
        }
    }
}

impl Default for Dack {
    fn default() -> Self {
        Self::new()
    }
}

// ================================================================ RX DCK
/// `_dck_addr_bs` / `_dck_addr` (`rtw8852c_rfk.c` 73~74 줄)
const DCK_ADDR_BS: [u32; 2] = [0x0, 0x10];
const DCK_ADDR: [u32; 2] = [0xc, 0x1c];
/// 원본 `read_poll_timeout_atomic(.., 2, 2000, ..)` (2 ms). 시계가 ms 단위라 올림해서 3 ms.
const RXDCK_WAIT_MS: u32 = 3;
/// 한 걸음 안의 완료 비트 읽기 수 (2 µs 간격)
const RXDCK_POLLS_PER_STEP: u32 = 10;
/// 원본 문턱 `th`
const RXDCK_TH: i32 = 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Rp {
    Begin,
    SetClr,
    Wait1,
    Chk,
    Wait2,
    After,
    Rek,
    Rec,
    EndPath,
    Done,
}

/// RX DCK 한 판 (`_rx_dck`, 경로 A 다음 B — `dbcc_en = false` 라서 `kpath` 는 둘 다)
pub struct RxDck {
    pc: Rp,
    path: usize,
    rsv1: Option<u32>,
    mod_: Option<u32>,
    /// 경로를 시작해서 되돌릴 것이 있는가
    active: bool,
    wait_ms: u32,
    rek_cnt: u8,
    limit: u8,
    gi: usize,
    /// `DCK_LV` 를 1 로 올려 둔 상태
    lv_on: bool,
    /// `RXBB2_IDAC` 를 `res` 로 바꿔 둔 상태
    idac_on: bool,
    pub fail: u32,
}

fn rfr<B: Bus>(b: &mut B, p: usize, addr: u32, mask: u32) -> Option<u32> {
    let v = b.rf_read(p, addr, mask);
    (v != INV_RF_DATA).then_some(v)
}

impl RxDck {
    pub fn new(limit: u8) -> Self {
        Self { pc: Rp::Begin, path: 0, rsv1: None, mod_: None, active: false, wait_ms: 0, rek_cnt: 0, limit: limit.max(1), gi: 0, lv_on: false, idac_on: false, fail: 0 }
    }

    fn toggle_start<B: Bus>(&mut self, b: &mut B) {
        let p = self.path;
        b.rf_write(p, RR_DCK, RR_DCK_LV, 0);
        b.rf_write(p, RR_DCK, RR_DCK_LV, 1);
        self.lv_on = true;
        self.wait_ms = b.ms();
    }

    /// `DCK1_DONE` 가 서기를 기다림 (한 걸음에 몇 번, 마감 뒤엔 한 번 더 보고 못 봤다고 표시). `true` = 다음으로
    fn toggle_wait<B: Bus>(&mut self, b: &mut B) -> bool {
        let p = self.path;
        let seen = |b: &mut B| matches!(rfr(b, p, RR_DCK1, RR_DCK1_DONE), Some(v) if v != 0);
        let mut ok = false;
        for _ in 0..RXDCK_POLLS_PER_STEP {
            if seen(b) {
                ok = true;
                break;
            }
            b.delay_us(2);
        }
        // 마감이 지났으면 한 번 더 보고, 그래도 못 봤으면 못 봤다고 표시하고 계속
        let expired = b.ms().wrapping_sub(self.wait_ms) >= RXDCK_WAIT_MS;
        if !ok && expired {
            ok = seen(b);
            if !ok {
                self.fail |= F_RXDCK;
            }
        }
        let done = ok || expired;
        if done {
            b.rf_write(p, RR_DCK, RR_DCK_LV, 0);
            self.lv_on = false;
        }
        done
    }

    fn next_path(&mut self) {
        self.active = false;
        self.rsv1 = None;
        self.mod_ = None;
        if self.path == 0 {
            self.path = 1;
            self.pc = Rp::Begin;
        } else {
            self.pc = Rp::Done;
        }
    }

    /// 중단: 임시로 올린 것을 끝값으로 내리고, 읽어 둔 `MOD`·`RSV1` 로 되돌린다 (읽기에 실패했던 것은 쓰지 않는다)
    pub fn abort<B: Bus>(&mut self, b: &mut B) {
        if self.active {
            let p = self.path;
            let mut ok = true;
            if self.lv_on {
                ok &= rf_write_twice(b, p, RR_DCK, RR_DCK_LV, 0);
            }
            if self.idac_on {
                ok &= rf_write_twice(b, p, RR_RXBB2, RR_RXBB2_IDAC, 1);
            }
            if let Some(v) = self.mod_ {
                ok &= rf_write_twice(b, p, RR_MOD, RFREG_MASK, v);
            }
            if let Some(v) = self.rsv1 {
                ok &= rf_write_twice(b, p, RR_RSV1, RFREG_MASK, v);
            }
            if !ok {
                self.fail |= F_RFWRITE;
            }
        }
        self.active = false;
        self.lv_on = false;
        self.idac_on = false;
        self.pc = Rp::Done;
    }

    /// `_rx_dck_value_rewrite`
    fn rewrite<B: Bus>(&mut self, b: &mut B, addr: u32, vi: u32, vq: u32) {
        let p = self.path;
        let ofst = ((vq >> 1) << RR_LUTWD0_MB.trailing_zeros()) | ((vi >> 1) << RR_LUTWD0_LB.trailing_zeros());
        b.rf_write(p, RR_LUTPLL, RR_CAL_RW, 1);
        b.rf_write(p, RR_RFC, RR_WCAL, 1);
        b.rf_write(p, RR_DCK, RR_DCK_FINE, 1);
        b.rf_write(p, RR_LUTWA, 0xFF, addr);
        b.rf_write(p, RR_LUTWD0, RFREG_MASK, ofst);
        b.rf_write(p, RR_LUTWD0, RFREG_MASK, ofst);
        b.rf_write(p, RR_DCK, RR_DCK_FINE, 0);
        b.rf_write(p, RR_RFC, RR_WCAL, 0);
        b.rf_write(p, RR_LUTPLL, RR_CAL_RW, 0);
    }

    /// `_rx_dck_fix_if_need` (읽기 실패 값이 있으면 아무것도 쓰지 않는다)
    fn fix_if_need<B: Bus>(&mut self, b: &mut B, addr: u32, bs: Option<(u32, u32)>, cur: Option<(u32, u32)>) {
        let (Some((bi, bq)), Some((i, q))) = (bs, cur) else {
            self.fail |= F_RFREAD;
            return;
        };
        let (di, dq) = ((bi as i32 - i as i32).abs(), (bq as i32 - q as i32).abs());
        if di < RXDCK_TH && dq <= RXDCK_TH {
            return;
        }
        let vi = if di > RXDCK_TH { bi } else { i };
        let vq = if dq > RXDCK_TH { bq } else { q };
        self.rewrite(b, addr, vi, vq);
    }

    /// 주소를 정하고 I·Q 를 읽는다 (`RR_MOD_DCK` 쓰기 → `RR_DCK_TIA`·`RR_DCK1_TIA` 읽기)
    fn iq<B: Bus>(&mut self, b: &mut B, addr: u32) -> Option<(u32, u32)> {
        let p = self.path;
        b.rf_write(p, RR_MOD, RR_MOD_DCK, addr);
        let i = rfr(b, p, RR_DCK, RR_DCK_TIA);
        let q = rfr(b, p, RR_DCK1, RR_DCK1_TIA);
        match (i, q) {
            (Some(i), Some(q)) => Some((i, q)),
            _ => {
                self.fail |= F_RFREAD;
                None
            }
        }
    }

    /// 한 걸음. 끝났으면 `true`
    pub fn step<B: Bus>(&mut self, b: &mut B) -> bool {
        let p = self.path;
        match self.pc {
            Rp::Done => true,
            Rp::Begin => {
                let rsv1 = rfr(b, p, RR_RSV1, RFREG_MASK);
                let m = rfr(b, p, RR_MOD, RFREG_MASK);
                let Some(rsv1) = rsv1 else {
                    // 읽기가 실패했다: 이 경로는 아무것도 쓰지 않고 건너뛴다
                    self.fail |= F_RFREAD;
                    self.next_path();
                    return self.pc == Rp::Done;
                };
                self.rsv1 = Some(rsv1);
                self.mod_ = m;
                self.active = true;
                b.rf_write(p, RR_RSV1, RR_RSV1_RST, 0);
                b.rf_write(p, RR_MOD, RR_MOD_MASK, RR_MOD_V_RX);
                b.rf_write(p, RR_MOD, RR_MOD_LO_SEL, 0); // dbcc_en = false
                self.rek_cnt = 0;
                self.pc = Rp::SetClr;
                false
            }
            Rp::SetClr => {
                b.rf_write(p, RR_DCK1, RR_DCK1_CLR, 0);
                self.toggle_start(b);
                self.pc = Rp::Wait1;
                false
            }
            Rp::Wait1 => {
                if self.toggle_wait(b) {
                    self.pc = Rp::Chk;
                }
                false
            }
            Rp::Chk => {
                self.pc = Rp::After;
                match rfr(b, p, RR_DCKC, RR_DCKC_CHK) {
                    None => self.fail |= F_RFREAD,
                    Some(0) => {}
                    Some(_) => match rfr(b, p, RR_DCK, RR_DCK_DONE) {
                        None => self.fail |= F_RFREAD,
                        Some(res) if res > 1 => {
                            b.rf_write(p, RR_RXBB2, RR_RXBB2_IDAC, res);
                            self.idac_on = true;
                            self.toggle_start(b);
                            self.pc = Rp::Wait2;
                        }
                        Some(_) => {}
                    },
                }
                false
            }
            Rp::Wait2 => {
                if self.toggle_wait(b) {
                    b.rf_write(p, RR_RXBB2, RR_RXBB2_IDAC, 1);
                    self.idac_on = false;
                    self.pc = Rp::After;
                }
                false
            }
            Rp::After => {
                self.gi = 0;
                // 마지막 시도는 늘 실패로 보고 복구한다 (원본의 `rek_cnt == retry_limit - 1`)
                self.pc = if self.rek_cnt == self.limit - 1 { Rp::Rec } else { Rp::Rek };
                false
            }
            Rp::Rek => {
                let i = self.gi;
                let th = RXDCK_TH;
                let far = |a: Option<(u32, u32)>, c: Option<(u32, u32)>| match (a, c) {
                    (Some((ai, aq)), Some((ci, cq))) => (ai as i32 - ci as i32).abs() > th || (aq as i32 - cq as i32).abs() > th,
                    _ => false, // 읽기 실패 값으로는 다시 재지 않는다
                };
                let eb = self.iq(b, DCK_ADDR_BS[i]);
                let e = self.iq(b, DCK_ADDR[i]);
                let mut fail = far(eb, e);
                if !fail {
                    let ob = self.iq(b, DCK_ADDR_BS[i] + 1);
                    let o = self.iq(b, DCK_ADDR[i] + 1);
                    fail = far(ob, o);
                }
                if fail {
                    self.rek_cnt += 1;
                    self.pc = Rp::SetClr;
                } else {
                    self.gi += 1;
                    if self.gi >= 2 {
                        self.pc = Rp::EndPath;
                    }
                }
                false
            }
            Rp::Rec => {
                let i = self.gi;
                let eb = self.iq(b, DCK_ADDR_BS[i]);
                let ob = self.iq(b, DCK_ADDR_BS[i] + 1);
                let e = self.iq(b, DCK_ADDR[i]);
                self.fix_if_need(b, DCK_ADDR[i], eb, e);
                let o = self.iq(b, DCK_ADDR[i] + 1);
                self.fix_if_need(b, DCK_ADDR[i] + 1, ob, o);
                self.gi += 1;
                if self.gi >= 2 {
                    self.pc = Rp::EndPath;
                }
                false
            }
            Rp::EndPath => {
                if let Some(v) = self.rsv1 {
                    b.rf_write(p, RR_RSV1, RFREG_MASK, v);
                }
                self.next_path();
                self.pc == Rp::Done
            }
        }
    }
}
