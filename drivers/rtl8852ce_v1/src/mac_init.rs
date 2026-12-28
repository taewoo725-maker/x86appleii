// made in Kim.T.W. 수정일 : 2026-12-20
//! (8852C) 펌웨어가 살아난 뒤의 MAC 처음 설정 (3단계 앞부분). 리눅스 `rtw89_mac_init` 의 뒷부분 — `sys_init_ax`(DMAC·CMAC 기능 켜기, 8852C 는 `H_AXIDMA_EN` 포함, `chip_func_en` 없음) →
//! `trx_init_ax`(`dmac_init_ax`: DLE(SCC)·**미리 읽기(preload)**·HFC·STA 스케줄러·MPDU 처리·보안 엔진, `cmac_init_ax`: 스케줄러·주소 CAM·받기 필터·CCA·NAV·SR·TMAC·TRXPTCL·RMAC·CMAC 공통·PTCL, `set_host_rpr_ax`, 8852C 만 `RSP_STATIC_RTS_CHK_SERV_BW_EN` 끄기).
//! 8852B 판(`rtl8852be_v1/src/mac_init.rs`)을 바탕으로 8852C 갈래(`chip_id == RTL8852C`)만 고쳐 다시 썼다. 8852C 가 8852B 와 다른 곳:
//! DLE 값(`wde_size19`·`ple_size19`·`wde_qt18`·`ple_qt46/47`, 12칸), HFC 는 V1 레지스터·채널 13칸(그룹 0/1), preload(`PRELD_*`), 보안 엔진 `UC_MGNT_DEC`·`SEC_DEBUG1.TX_TIMEOUT_SEL`·`TX_PARTIAL_MODE` 를 끄지 않음,
//! 스케줄러 `SIFS_MACTXEN_T1_V1`·`PREBKF_TIME` 은 `TX_PARTIAL_MODE` 가 0 일 때만, `_patch_dis_resp_chk` 는 기본 갈래(끄는 것이 아니라 **켬**), SIFS 52C, RRSR(`PTCL_RRSR1.RSC`), CMAC 공통·PTCL·CMAC DMA 는 885xb 전용 줄이 없다.
//! 원본: 리눅스 rtw89 `mac.c`·`reg.h`·`rtw8852c.c`, Copyright(c) 2019-2022 Realtek Corporation, SPDX GPL-2.0 OR BSD-3-Clause (BSD-3-Clause 쪽). 순서·값만 새로 써서 옮겼고 리눅스 원문 줄은 들어 있지 않다.
//!
//! **이 모듈은 아직 장치 흐름(`dev.rs`)에 연결되어 있지 않다** — 연결하려면 BB/RF 표·채널·접속까지 같이 있어야 하고(§9-6), 지금 장치는 1단계 끝에서 코드 100 으로 내장 드라이버로 돌아간다.
//! **한 걸음씩**: [`MacInit::step`] 이 부를 때마다 한 칸(레지스터 몇 개 또는 한 번의 확인)만 하고 돌아온다. 기다림(`read_poll_timeout`)은 마감 시각으로 바꿨다.
//! 빠뜨린 것(실기 확인 전): `enable_imr`·`err_imr_ctrl`(오류 인터럽트 마스크 — 인터럽트를 안 씀), `rtw89_mac_feat_init`(8852C 는 `bacam_ver = V0_EXT` 라 해당 없음으로 읽음), `rtw89_btc_ntfy_*`(블루투스 공존 H2C), `hfc_upd_*_info` 읽기 확인(`hfc_pub_info_chk`).

use crate::io::{Bus, RegIo};
use crate::regs::*;

/// 이 모듈의 걸음 번호
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MacStep {
    SysInit,
    Dle,
    Preload,
    Hfc,
    StaSchStart,
    StaSchWait,
    MpduProc,
    SecEng,
    CmacSch,
    AddrCamStart,
    AddrCamWait,
    RxFltr,
    CcaCtrl,
    NavCtrl,
    SpatialReuse,
    Tmac,
    TrxPtcl,
    RmacStart,
    RmacBacamWait,
    RmacRest,
    CmacCom,
    Ptcl,
    HostRpr,
    Done,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MacInitErr {
    /// DMAC·CMAC 가 꺼져 있다 (`rtw89_mac_check_mac_en`)
    MacOff,
    /// DLE 준비 기다림 시간 초과 (0 = WDE, 1 = PLE)
    DleRdy(u8),
    /// HFC 설정 값이 앞뒤가 안 맞음 (`hfc_pub_cfg_chk`·`hfc_ch_cfg_chk`)
    HfcCfg,
    /// STA 스케줄러 준비 시간 초과
    StaSch,
    /// 주소 CAM 지우기 시간 초과
    AddrCam,
}

/// 걸음 결과
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flow {
    /// 이 걸음을 마치고 다음으로 (또는 마침 — `done()`)
    Next,
    /// 같은 걸음을 곧 다시
    Again,
}

/// DLE 쪽 값 (`rtw8852c_dle_mem_pcie[RTW89_QTA_SCC]`, 8852C PCIe SCC 모드)
pub mod dle {
    /// WDE: `wde_size19` (64 바이트 쪽, 이어짐 3328, 안 이어짐 0) / PLE: `ple_size19` (128 바이트 쪽, 1904, 16)
    pub const WDE_PGE: u32 = 64;
    pub const WDE_LNK: u32 = 3328;
    pub const WDE_UNLNK: u32 = 0;
    pub const PLE_PGE: u32 = 128;
    pub const PLE_LNK: u32 = 1904;
    pub const PLE_UNLNK: u32 = 16;
    /// `chip->fifo_size` 와 `chip->dle_scc_rsvd_size` (8852C 는 0)
    pub const FIFO_SIZE: u32 = 458_752;
    pub const SCC_RSVD: u32 = 0;
    /// `wde_qt18` = {hif 3228, wcpu 60, pkt_in 0, cpu_io 40} (min = max)
    pub const WDE_QT18: [u16; 4] = [3228, 60, 0, 40];
    /// `ple_qt46` (min) / `ple_qt47` (max): cma0_tx, cma1_tx, c2h, h2c, wcpu, mpdu_proc, cma0_dma, cma1_dma, bb_rpt, wd_rel, cpu_io, tx_rpt
    pub const PLE_QT46: [u16; 12] = [525, 0, 16, 20, 13, 13, 178, 0, 32, 62, 8, 16];
    pub const PLE_QT47: [u16; 12] = [525, 0, 32, 20, 1034, 13, 1199, 0, 1053, 62, 160, 1037];
    pub const fn used_size() -> u32 {
        WDE_PGE * (WDE_LNK + WDE_UNLNK) + PLE_PGE * (PLE_LNK + PLE_UNLNK)
    }
}

/// preload 값 (`reg.h`: `PRELD_B0_ENT_NUM` 10, `PRELD_AMSDU_SIZE` 52, `PRELD_NEXT_WND` 1). 8852C 는 PCIe(`is_qta_poh`)라 한다.
pub mod preload {
    pub const B0_ENT_NUM: u32 = 10;
    pub const AMSDU_SIZE: u32 = 52;
    pub const NEXT_WND: u32 = 1;
}

/// HFC 값 (`rtw8852c_hfc_param_ini_pcie[SCC]` = `rtw8852c_hfc_chcfg_pcie` + `rtw8852c_hfc_pubcfg_pcie` + `hfc_preccfg_pcie`, 모드 POH)
pub mod hfc {
    /// 채널별 (min, max, grp): ACH0~3(그룹 0), ACH4~7(그룹 1), B0MGQ·B0HIQ(그룹 0), B1MGQ·B1HIQ(그룹 1). FWCMD 는 H2C 라 따로 (`{40, 0, 0}`)
    pub const CH_CFG: [(u16, u16, u8); 12] = [
        (13, 1614, 0),
        (13, 1614, 0),
        (13, 1614, 0),
        (13, 1614, 0),
        (13, 1614, 1),
        (13, 1614, 1),
        (13, 1614, 1),
        (13, 1614, 1),
        (13, 1614, 0),
        (13, 1614, 0),
        (13, 1614, 1),
        (13, 1614, 1),
    ];
    pub const PUB_G0: u16 = 1614;
    pub const PUB_G1: u16 = 1614;
    pub const PUB_MAX: u16 = 3228;
    pub const WP_THRD: u16 = 0;
    /// `hfc_preccfg_pcie` = {2, 40, 0, 0, 1, 0, 0, 0}: ch011_prec, h2c_prec, wp_ch07_prec, wp_ch811_prec, ch011_full_cond, h2c_full_cond, wp_ch07_full_cond, wp_ch811_full_cond
    pub const PREC: [u32; 8] = [2, 40, 0, 0, 1, 0, 0, 0];
    /// `RTW89_HCIFC_POH` (리눅스 enum: POH = 0)
    pub const MODE_POH: u32 = 0;
    /// `chip->dma_ch_mask` (8852C: 0 — 13개 링을 모두 쓴다)
    pub const DMA_CH_MASK: u32 = 0;
}

/// 리눅스 `rtw89_mac_check_mac_en`
fn check_en<B: Bus>(b: &mut B, cmac: bool) -> Result<(), MacInitErr> {
    let (reg, want) = if cmac { (R_AX_CMAC_FUNC_EN, B_AX_CMAC_EN) } else { (R_AX_DMAC_FUNC_EN, B_AX_MAC_FUNC_EN | B_AX_DMAC_FUNC_EN) };
    let r = b.r32(reg);
    if r == RTW89_R32_EA || r == RTW89_R32_DEAD || r & want != want {
        return Err(MacInitErr::MacOff);
    }
    Ok(())
}

fn quota<B: Bus>(b: &mut B, reg: u32, min: u16, max: u16, min_m: u32, max_m: u32) {
    let v = ((u32::from(min) << min_m.trailing_zeros()) & min_m) | ((u32::from(max) << max_m.trailing_zeros()) & max_m);
    b.w32(reg, v);
}

/// `dmac_func_en_ax`(8852C: `H_AXIDMA_EN` 포함) + `cmac_func_en_ax(0)`. `chip_func_en_ax` 는 8852A·885xb 만이라 8852C 는 하지 않는다.
pub fn sys_init<B: Bus>(b: &mut B) {
    let v = B_AX_MAC_FUNC_EN | B_AX_DMAC_FUNC_EN | B_AX_MAC_SEC_EN | B_AX_DISPATCHER_EN | B_AX_DLE_CPUIO_EN | B_AX_PKT_IN_EN | B_AX_DMAC_TBL_EN | B_AX_PKT_BUF_EN | B_AX_STA_SCH_EN | B_AX_TXPKT_CTRL_EN | B_AX_WD_RLS_EN | B_AX_MPDU_PROC_EN | B_AX_DMAC_CRPRT | B_AX_H_AXIDMA_EN;
    b.w32(R_AX_DMAC_FUNC_EN, v);
    let v = B_AX_MAC_SEC_CLK_EN | B_AX_DISPATCHER_CLK_EN | B_AX_DLE_CPUIO_CLK_EN | B_AX_PKT_IN_CLK_EN | B_AX_STA_SCH_CLK_EN | B_AX_TXPKT_CTRL_CLK_EN | B_AX_WD_RLS_CLK_EN | B_AX_BBRPT_CLK_EN;
    b.w32(R_AX_DMAC_CLK_EN, v);
    let ck = B_AX_CMAC_CKEN | B_AX_PHYINTF_CKEN | B_AX_CMAC_DMA_CKEN | B_AX_PTCLTOP_CKEN | B_AX_SCHEDULER_CKEN | B_AX_TMAC_CKEN | B_AX_RMAC_CKEN;
    let en = B_AX_CMAC_EN | B_AX_CMAC_TXEN | B_AX_CMAC_RXEN | B_AX_PHYINTF_EN | B_AX_CMAC_DMA_EN | B_AX_PTCLTOP_EN | B_AX_SCHEDULER_EN | B_AX_TMAC_EN | B_AX_RMAC_EN | B_AX_CMAC_CRPRT;
    b.set32(R_AX_CK_EN, ck);
    b.set32(R_AX_CMAC_FUNC_EN, en);
}

/// `rtw89_mac_dle_init(RTW89_QTA_SCC)` 의 레지스터 부분 (DLFW 모양에서 SCC 모양으로 다시 설정)
pub fn dle_init_scc<B: Bus>(b: &mut B) -> Result<(), MacInitErr> {
    check_en(b, false)?;
    // dle_used_size == fifo_size - scc_rsvd (리눅스가 안 맞으면 -EINVAL)
    if dle::used_size() != dle::FIFO_SIZE - dle::SCC_RSVD {
        return Err(MacInitErr::DleRdy(2));
    }
    b.clr32(R_AX_DMAC_FUNC_EN, B_AX_DLE_WDE_EN | B_AX_DLE_PLE_EN);
    b.set32(R_AX_DMAC_CLK_EN, B_AX_DLE_WDE_CLK_EN | B_AX_DLE_PLE_CLK_EN);
    // dle_mix_cfg_ax
    let mut v = b.r32(R_AX_WDE_PKTBUF_CFG);
    v = (v & !B_AX_WDE_PAGE_SEL_MASK) | ((S_AX_WDE_PAGE_SEL_64 << B_AX_WDE_PAGE_SEL_MASK.trailing_zeros()) & B_AX_WDE_PAGE_SEL_MASK);
    v &= !B_AX_WDE_START_BOUND_MASK;
    v = (v & !B_AX_WDE_FREE_PAGE_NUM_MASK) | ((dle::WDE_LNK << B_AX_WDE_FREE_PAGE_NUM_MASK.trailing_zeros()) & B_AX_WDE_FREE_PAGE_NUM_MASK);
    b.w32(R_AX_WDE_PKTBUF_CFG, v);
    let bound = (dle::WDE_LNK + dle::WDE_UNLNK) * dle::WDE_PGE / DLE_BOUND_UNIT;
    let mut v = b.r32(R_AX_PLE_PKTBUF_CFG);
    v = (v & !B_AX_PLE_PAGE_SEL_MASK) | ((S_AX_PLE_PAGE_SEL_128 << B_AX_PLE_PAGE_SEL_MASK.trailing_zeros()) & B_AX_PLE_PAGE_SEL_MASK);
    v = (v & !B_AX_PLE_START_BOUND_MASK) | ((bound << B_AX_PLE_START_BOUND_MASK.trailing_zeros()) & B_AX_PLE_START_BOUND_MASK);
    v = (v & !B_AX_PLE_FREE_PAGE_NUM_MASK) | ((dle::PLE_LNK << B_AX_PLE_FREE_PAGE_NUM_MASK.trailing_zeros()) & B_AX_PLE_FREE_PAGE_NUM_MASK);
    b.w32(R_AX_PLE_PKTBUF_CFG, v);
    // wde_quota_cfg_ax (min == max, 1번은 min wcpu 도 같은 값)
    let q = dle::WDE_QT18;
    let (mn, mx) = (B_AX_WDE_MIN_SIZE_MASK, B_AX_WDE_MAX_SIZE_MASK);
    quota(b, R_AX_WDE_QTA0_CFG, q[0], q[0], mn, mx);
    quota(b, R_AX_WDE_QTA1_CFG, q[1], q[1], mn, mx);
    quota(b, R_AX_WDE_QTA3_CFG, q[2], q[2], mn, mx);
    quota(b, R_AX_WDE_QTA4_CFG, q[3], q[3], mn, mx);
    // ple_quota_cfg_ax (min = ple_qt18, max = ple_qt58)
    let (mn, mx) = (B_AX_PLE_MIN_SIZE_MASK, B_AX_PLE_MAX_SIZE_MASK);
    let regs = [R_AX_PLE_QTA0_CFG, R_AX_PLE_QTA1_CFG, R_AX_PLE_QTA2_CFG, R_AX_PLE_QTA3_CFG, R_AX_PLE_QTA4_CFG, R_AX_PLE_QTA5_CFG, R_AX_PLE_QTA6_CFG, R_AX_PLE_QTA7_CFG, R_AX_PLE_QTA8_CFG, R_AX_PLE_QTA9_CFG, R_AX_PLE_QTA10_CFG, R_AX_PLE_QTA11_CFG];
    for (i, r) in regs.iter().enumerate() {
        quota(b, *r, dle::PLE_QT46[i], dle::PLE_QT47[i], mn, mx);
    }
    b.set32(R_AX_DMAC_FUNC_EN, B_AX_DLE_WDE_EN | B_AX_DLE_PLE_EN);
    b.poll32(R_AX_WDE_INI_STATUS, 1, 2000, |v| v & WDE_MGN_INI_RDY == WDE_MGN_INI_RDY).map_err(|_| MacInitErr::DleRdy(0))?;
    b.poll32(R_AX_PLE_INI_STATUS, 1, 2000, |v| v & PLE_MGN_INI_RDY == PLE_MGN_INI_RDY).map_err(|_| MacInitErr::DleRdy(1))?;
    Ok(())
}

fn encode(v: u32, mask: u32) -> u32 {
    (v << mask.trailing_zeros()) & mask
}

/// `preload_init_set_ax` (mac 0): PCIe 에서만, 8852C 는 한다 (8852A·885xb 는 안 함). `mode` 와 무관.
pub fn preload_init<B: Bus>(b: &mut B) {
    let max_preld = preload::B0_ENT_NUM * preload::AMSDU_SIZE;
    b.mask32(R_AX_TXPKTCTL_B0_PRELD_CFG0, B_AX_B0_PRELD_USEMAXSZ_MASK, max_preld);
    b.set32(R_AX_TXPKTCTL_B0_PRELD_CFG0, B_AX_B0_PRELD_FEN);
    b.mask32(R_AX_TXPKTCTL_B0_PRELD_CFG1, B_AX_B0_PRELD_NXT_TXENDWIN_MASK, preload::NEXT_WND);
    b.mask32(R_AX_TXPKTCTL_B0_PRELD_CFG1, B_AX_B0_PRELD_NXT_RSVMINSZ_MASK, preload::AMSDU_SIZE);
}

/// `rtw89_mac_hfc_init(reset = true, en = true, h2c_en = true)` (8852C PCIe SCC, 레지스터는 `rtw8852c_page_regs` 의 V1)
pub fn hfc_init_full<B: Bus>(b: &mut B) -> Result<(), MacInitErr> {
    check_en(b, false)?;
    // hfc_pub_cfg_chk: grp0 + grp1 == pub_max
    if u32::from(hfc::PUB_G0) + u32::from(hfc::PUB_G1) != u32::from(hfc::PUB_MAX) {
        return Err(MacInitErr::HfcCfg);
    }
    // hfc_func_en(false, false)
    let v = b.r32(R_AX_HCI_FC_CTRL_V1) & !(B_AX_HCI_FC_EN | B_AX_HCI_FC_CH12_EN);
    b.w32(R_AX_HCI_FC_CTRL_V1, v);
    // hfc_ch_ctrl: ACH0.. B1HI (마스크 안 된 채널만)
    for (ch, c) in hfc::CH_CFG.iter().enumerate() {
        #[allow(clippy::bad_bit_mask)] // 8852C 는 마스크가 0 이지만 원본 모양(`dma_ch_mask`)을 그대로 둔다
        if hfc::DMA_CH_MASK & (1 << ch) != 0 {
            continue;
        }
        // hfc_ch_cfg_chk: (min != 0 && min < ch011_prec) || max > pub_max 면 오류
        if (c.0 != 0 && u32::from(c.0) < hfc::PREC[0]) || c.1 > hfc::PUB_MAX {
            return Err(MacInitErr::HfcCfg);
        }
        let v = encode(u32::from(c.0), B_AX_MIN_PG_MASK) | encode(u32::from(c.1), B_AX_MAX_PG_MASK) | if c.2 != 0 { B_AX_GRP } else { 0 };
        b.w32(R_AX_ACH0_PAGE_CTRL_V1 + ch as u32 * 4, v);
    }
    // hfc_pub_ctrl
    b.w32(R_AX_PUB_PAGE_CTRL1_V1, encode(u32::from(hfc::PUB_G0), B_AX_PUBPG_G0_MASK) | encode(u32::from(hfc::PUB_G1), B_AX_PUBPG_G1_MASK));
    b.w32(R_AX_WP_PAGE_CTRL2_V1, encode(u32::from(hfc::WP_THRD), B_AX_WP_THRD_MASK));
    // hfc_mix_cfg_ax
    let p = hfc::PREC;
    b.w32(R_AX_CH_PAGE_CTRL_V1, encode(p[0], B_AX_PREC_PAGE_CH011_MASK) | encode(p[1], B_AX_PREC_PAGE_CH12_MASK));
    b.w32(R_AX_PUB_PAGE_CTRL2_V1, encode(u32::from(hfc::PUB_MAX), B_AX_PUBPG_ALL_MASK));
    b.w32(R_AX_WP_PAGE_CTRL1_V1, encode(p[2], B_AX_PREC_PAGE_WP_CH07_MASK) | encode(p[3], B_AX_PREC_PAGE_WP_CH811_MASK));
    let mut v = b.r32(R_AX_HCI_FC_CTRL_V1);
    v = (v & !B_AX_HCI_FC_MODE_MASK) | encode(hfc::MODE_POH, B_AX_HCI_FC_MODE_MASK);
    v = (v & !B_AX_HCI_FC_WD_FULL_COND_MASK) | encode(p[4], B_AX_HCI_FC_WD_FULL_COND_MASK);
    v = (v & !B_AX_HCI_FC_CH12_FULL_COND_MASK) | encode(p[5], B_AX_HCI_FC_CH12_FULL_COND_MASK);
    v = (v & !B_AX_HCI_FC_WP_CH07_FULL_COND_MASK) | encode(p[6], B_AX_HCI_FC_WP_CH07_FULL_COND_MASK);
    v = (v & !B_AX_HCI_FC_WP_CH811_FULL_COND_MASK) | encode(p[7], B_AX_HCI_FC_WP_CH811_FULL_COND_MASK);
    b.w32(R_AX_HCI_FC_CTRL_V1, v);
    // hfc_func_en(true, true)
    b.set32(R_AX_HCI_FC_CTRL_V1, B_AX_HCI_FC_EN | B_AX_HCI_FC_CH12_EN);
    b.delay_us(10);
    Ok(())
}

/// 한 걸음 상태
pub struct MacInit {
    pub step: MacStep,
    deadline: u32,
}

impl Default for MacInit {
    fn default() -> Self {
        Self::new()
    }
}

impl MacInit {
    pub fn new() -> Self {
        Self { step: MacStep::SysInit, deadline: 0 }
    }

    pub fn done(&self) -> bool {
        self.step == MacStep::Done
    }

    fn next(&mut self, s: MacStep) -> Flow {
        self.step = s;
        Flow::Next
    }

    /// 한 걸음. 기다리는 칸은 마감(2 ms)까지 `Again`.
    pub fn step<B: Bus>(&mut self, b: &mut B) -> Result<Flow, MacInitErr> {
        use MacStep::*;
        let now = b.ms();
        Ok(match self.step {
            SysInit => {
                sys_init(b);
                self.next(Dle)
            }
            Dle => {
                dle_init_scc(b)?;
                self.next(Preload)
            }
            Preload => {
                preload_init(b);
                self.next(Hfc)
            }
            Hfc => {
                hfc_init_full(b)?;
                self.next(StaSchStart)
            }
            StaSchStart => {
                check_en(b, false)?;
                b.set8(R_AX_SS_CTRL, B_AX_SS_EN as u8);
                self.deadline = now.wrapping_add(3);
                self.next(StaSchWait)
            }
            StaSchWait => {
                if b.r32(R_AX_SS_CTRL) & B_AX_SS_INIT_DONE_1 != 0 {
                    b.set32(R_AX_SS_CTRL, B_AX_SS_WARM_INIT_FLG);
                    b.clr32(R_AX_SS_CTRL, B_AX_SS_NONEMPTY_SS2FINFO_EN);
                    // _patch_ss2f_path: 8852A·885xb 는 건너뛰고 8852C 는 한다
                    b.mask32(R_AX_SS2FINFO_PATH, B_AX_SS_DEST_QUEUE_MASK, SS2F_PATH_WLCPU);
                    self.next(MpduProc)
                } else if (now.wrapping_sub(self.deadline) as i32) > 0 {
                    return Err(MacInitErr::StaSch);
                } else {
                    Flow::Again
                }
            }
            MpduProc => {
                check_en(b, false)?;
                b.w32(R_AX_ACTION_FWD0, TRXCFG_MPDU_PROC_ACT_FRWD);
                b.w32(R_AX_TF_FWD, TRXCFG_MPDU_PROC_TF_FRWD);
                b.set32(R_AX_MPDU_PROC, B_AX_APPEND_FCS | B_AX_A_ICV_ERR);
                b.w32(R_AX_CUT_AMSDU_CTRL, TRXCFG_MPDU_PROC_CUT_CTRL);
                self.next(SecEng)
            }
            SecEng => {
                check_en(b, false)?;
                let mut v = b.r32(R_AX_SEC_ENG_CTRL);
                v |= B_AX_CLK_EN_CGCMP | B_AX_CLK_EN_WAPI | B_AX_CLK_EN_WEP_TKIP;
                v |= B_AX_SEC_TX_ENC | B_AX_SEC_RX_DEC;
                v |= B_AX_MC_DEC | B_AX_BC_DEC;
                v |= B_AX_UC_MGNT_DEC; // 8852C 만
                // `TX_PARTIAL_MODE` 를 끄는 것은 8852A·8852B·8851B 와 8852C 의 USB 뿐 — 8852C PCIe 는 끄지 않는다
                b.w32(R_AX_SEC_ENG_CTRL, v);
                let v = b.r32(R_AX_SEC_MPDU_PROC) | B_AX_APPEND_ICV | B_AX_APPEND_MIC;
                b.w32(R_AX_SEC_MPDU_PROC, v);
                b.mask32(R_AX_SEC_DEBUG1, B_AX_TX_TIMEOUT_SEL_MASK, AX_TX_TO_VAL);
                self.next(CmacSch)
            }
            CmacSch => {
                check_en(b, true)?;
                b.mask32(R_AX_PREBKF_CFG_1, B_AX_SIFS_MACTXEN_T1_MASK, SIFS_MACTXEN_T1_V1);
                // `PORT_RST_TSF_ADV` 는 885xb 만 — 8852C 는 쓰지 않는다
                b.clr32(R_AX_CCA_CFG_0, B_AX_BTCCA_EN);
                // 8852C: `TX_PARTIAL_MODE` 비트가 0 일 때만 `PREBKF_TIME` 을 쓴다
                if b.get32(R_AX_SEC_ENG_CTRL, B_AX_TX_PARTIAL_MODE) == 0 {
                    b.mask32(R_AX_PREBKF_CFG_0, B_AX_PREBKF_TIME_MASK, SCH_PREBKF_24US);
                }
                self.next(AddrCamStart)
            }
            AddrCamStart => {
                check_en(b, true)?;
                let mut v = b.r32(R_AX_ADDR_CAM_CTRL);
                v |= encode(0x7f, B_AX_ADDR_CAM_RANGE_MASK) | B_AX_ADDR_CAM_CLR | B_AX_ADDR_CAM_EN;
                b.w32(R_AX_ADDR_CAM_CTRL, v);
                self.deadline = now.wrapping_add(3);
                self.next(AddrCamWait)
            }
            AddrCamWait => {
                if u32::from(b.r16(R_AX_ADDR_CAM_CTRL)) & B_AX_ADDR_CAM_CLR == 0 {
                    self.next(RxFltr)
                } else if (now.wrapping_sub(self.deadline) as i32) > 0 {
                    return Err(MacInitErr::AddrCam);
                } else {
                    Flow::Again
                }
            }
            RxFltr => {
                check_en(b, true)?;
                // MGNT·CTRL·DATA 모두 호스트로
                b.w32(R_AX_MGNT_FLTR, RX_FLTR_FRAME_TO_HOST);
                b.w32(R_AX_CTRL_FLTR, RX_FLTR_FRAME_TO_HOST);
                b.w32(R_AX_DATA_FLTR, RX_FLTR_FRAME_TO_HOST);
                // hal.rx_fltr 처음값 (core.c: 오류 프레임을 걸러내고 모든 주소 허용은 아님) — `RxFilter::DEFAULT`
                b.w32(R_AX_RX_FLTR_OPT, RX_FLTR_DEFAULT);
                let plcp = B_AX_CCK_CRC_CHK | B_AX_CCK_SIG_CHK | B_AX_LSIG_PARITY_CHK_EN | B_AX_SIGA_CRC_CHK | B_AX_VHT_SU_SIGB_CRC_CHK | B_AX_VHT_MU_SIGB_CRC_CHK | B_AX_HE_SIGB_CRC_CHK;
                b.w16(R_AX_PLCP_HDR_FLTR, plcp as u16);
                self.next(CcaCtrl)
            }
            CcaCtrl => {
                check_en(b, true)?;
                let mut v = b.r32(R_AX_CCA_CONTROL);
                v |= B_AX_TB_CHK_BASIC_NAV | B_AX_TB_CHK_BTCCA | B_AX_TB_CHK_EDCCA | B_AX_TB_CHK_CCA_P20 | B_AX_SIFS_CHK_BTCCA | B_AX_SIFS_CHK_CCA_P20 | B_AX_CTN_CHK_INTRA_NAV | B_AX_CTN_CHK_BASIC_NAV | B_AX_CTN_CHK_BTCCA | B_AX_CTN_CHK_EDCCA | B_AX_CTN_CHK_CCA_S80 | B_AX_CTN_CHK_CCA_S40 | B_AX_CTN_CHK_CCA_S20 | B_AX_CTN_CHK_CCA_P20;
                v &= !(B_AX_TB_CHK_TX_NAV | B_AX_TB_CHK_CCA_S80 | B_AX_TB_CHK_CCA_S40 | B_AX_TB_CHK_CCA_S20 | B_AX_SIFS_CHK_CCA_S80 | B_AX_SIFS_CHK_CCA_S40 | B_AX_SIFS_CHK_CCA_S20 | B_AX_CTN_CHK_TXNAV | B_AX_SIFS_CHK_EDCCA);
                b.w32(R_AX_CCA_CONTROL, v);
                // _patch_dis_resp_chk: 8852A·8852B 만 확인을 끄고, 8852C 는 기본 갈래 = NAV·CCA 확인을 **켠다**(OR)
                let nav = B_AX_RSP_CHK_TXNAV | B_AX_RSP_CHK_INTRA_NAV | B_AX_RSP_CHK_BASIC_NAV;
                let cca = B_AX_RSP_CHK_SEC_CCA_80 | B_AX_RSP_CHK_SEC_CCA_40 | B_AX_RSP_CHK_SEC_CCA_20 | B_AX_RSP_CHK_BTCCA | B_AX_RSP_CHK_EDCCA | B_AX_RSP_CHK_CCA;
                b.set32(R_AX_RSP_CHK_SIG, nav);
                b.set32(R_AX_TRXPTCL_RESP_0, cca);
                self.next(NavCtrl)
            }
            NavCtrl => {
                b.set32(R_AX_WMAC_NAV_CTL, B_AX_WMAC_PLCP_UP_NAV_EN | B_AX_WMAC_TF_UP_NAV_EN | B_AX_WMAC_NAV_UPPER_EN);
                b.mask32(R_AX_WMAC_NAV_CTL, B_AX_WMAC_NAV_UPPER_MASK, NAV_25MS);
                self.next(SpatialReuse)
            }
            SpatialReuse => {
                check_en(b, true)?;
                b.clr8(R_AX_RX_SR_CTRL, B_AX_SR_EN as u8);
                b.set8(R_AX_BSSID_SRC_CTRL, B_AX_PLCP_SRC_EN as u8);
                self.next(Tmac)
            }
            Tmac => {
                check_en(b, true)?;
                b.clr32(R_AX_MAC_LOOPBACK, B_AX_MACLBK_EN);
                b.mask32(R_AX_TCR0, B_AX_TCR_UDF_THSD_MASK, TCR_UDF_THSD);
                b.mask32(R_AX_TXD_FIFO_CTRL, B_AX_TXDFIFO_HIGH_MCS_THRE_MASK, TXDFIFO_HIGH_MCS_THRE);
                b.mask32(R_AX_TXD_FIFO_CTRL, B_AX_TXDFIFO_LOW_MCS_THRE_MASK, TXDFIFO_LOW_MCS_THRE);
                self.next(TrxPtcl)
            }
            TrxPtcl => {
                check_en(b, true)?;
                let mut v = b.r32(R_AX_TRXPTCL_RESP_0);
                v = (v & !B_AX_WMAC_SPEC_SIFS_CCK_MASK) | encode(WMAC_SPEC_SIFS_CCK, B_AX_WMAC_SPEC_SIFS_CCK_MASK);
                v = (v & !B_AX_WMAC_SPEC_SIFS_OFDM_MASK) | encode(WMAC_SPEC_SIFS_OFDM_52C, B_AX_WMAC_SPEC_SIFS_OFDM_MASK);
                b.w32(R_AX_TRXPTCL_RESP_0, v);
                b.set32(R_AX_RXTRIG_TEST_USER_2, B_AX_RXTRIG_FCSCHK_EN);
                // rtw8852c_rrsr_cfgs: ref_rate = (TRXPTCL_RRSR_CTL_0, WMAC_RESP_REF_RATE_SEL, 0), rsc = (PTCL_RRSR1, RSC_MASK, 2)
                b.mask32(R_AX_TRXPTCL_RRSR_CTL_0, B_AX_WMAC_RESP_REF_RATE_SEL, 0);
                b.mask32(R_AX_PTCL_RRSR1, B_AX_RSC_MASK, 2);
                self.next(RmacStart)
            }
            RmacStart => {
                check_en(b, true)?;
                // rst_bacam
                b.mask32(R_AX_RESPBA_CAM_CTRL, B_AX_BACAM_RST_MASK, S_AX_BACAM_RST_ALL);
                self.deadline = now.wrapping_add(3);
                self.next(RmacBacamWait)
            }
            RmacBacamWait => {
                // 리눅스는 못 지워도 경고만 하고 이어 간다
                if b.get32(R_AX_RESPBA_CAM_CTRL, B_AX_BACAM_RST_MASK) == 0 || (now.wrapping_sub(self.deadline) as i32) > 0 {
                    self.next(RmacRest)
                } else {
                    Flow::Again
                }
            }
            RmacRest => {
                b.set8(R_AX_RESPBA_CAM_CTRL, B_AX_SSN_SEL as u8);
                let mut v = b.r16(R_AX_DLK_PROTECT_CTL);
                v = (v & !(B_AX_RX_DLK_DATA_TIME_MASK as u16)) | (encode(15, B_AX_RX_DLK_DATA_TIME_MASK) as u16);
                v = (v & !(B_AX_RX_DLK_CCA_TIME_MASK as u16)) | (encode(32, B_AX_RX_DLK_CCA_TIME_MASK) as u16);
                b.w16(R_AX_DLK_PROTECT_CTL, v);
                let v = (b.r8(R_AX_RCR) & !(B_AX_CH_EN_MASK as u8)) | ((1u32 << B_AX_CH_EN_MASK.trailing_zeros()) as u8 & B_AX_CH_EN_MASK as u8);
                b.w8(R_AX_RCR, v);
                // rx_max_len = min(min(c0_rx_qta, 127) * ple_pg_size, 11454 + 512) / 512 — c0_rx_qta 는 PLE 몫 cma0_dma 의 min
                let rx_qta = u32::from(dle::PLE_QT46[6]).min(127);
                let rx_max_len = (rx_qta * dle::PLE_PGE).min(11454 + 512) / 512;
                b.mask32(R_AX_RX_FLTR_OPT, B_AX_RX_MPDU_MAX_LEN_MASK, rx_max_len);
                b.clr8(R_AX_PLCP_HDR_FLTR, B_AX_VHT_SU_SIGB_CRC_CHK as u8);
                self.next(CmacCom)
            }
            CmacCom => {
                check_en(b, true)?;
                let mut v = b.r32(R_AX_TX_SUB_CARRIER_VALUE);
                v &= !(B_AX_TXSC_20M_MASK | B_AX_TXSC_40M_MASK | B_AX_TXSC_80M_MASK);
                b.w32(R_AX_TX_SUB_CARRIER_VALUE, v);
                // `PTCL_RRSR1.RRSR_RATE_EN` 는 8852A·885xb 만 — 8852C 는 쓰지 않는다
                self.next(Ptcl)
            }
            Ptcl => {
                check_en(b, true)?;
                // PCIe 일 때
                let mut v = b.r32(R_AX_SIFS_SETTING);
                v = (v & !B_AX_HW_CTS2SELF_PKT_LEN_TH_MASK) | encode(S_AX_CTS2S_TH_1K, B_AX_HW_CTS2SELF_PKT_LEN_TH_MASK);
                v = (v & !B_AX_HW_CTS2SELF_PKT_LEN_TH_TWW_MASK) | encode(S_AX_CTS2S_TH_SEC_256B, B_AX_HW_CTS2SELF_PKT_LEN_TH_TWW_MASK);
                v |= B_AX_HW_CTS2SELF_EN;
                b.w32(R_AX_SIFS_SETTING, v);
                let mut v = b.r32(R_AX_PTCL_FSM_MON);
                v = (v & !B_AX_PTCL_TX_ARB_TO_THR_MASK) | encode(S_AX_PTCL_TO_2MS, B_AX_PTCL_TX_ARB_TO_THR_MASK);
                v &= !B_AX_PTCL_TX_ARB_TO_MODE;
                b.w32(R_AX_PTCL_FSM_MON, v);
                b.set8(R_AX_PTCL_COMMON_SETTING_0, (B_AX_CMAC_TX_MODE_0 | B_AX_CMAC_TX_MODE_1) as u8);
                b.clr8(R_AX_PTCL_COMMON_SETTING_0, (B_AX_PTCL_TRIGGER_SS_EN_0 | B_AX_PTCL_TRIGGER_SS_EN_1 | B_AX_PTCL_TRIGGER_SS_EN_UL) as u8);
                let v = (b.r8(R_AX_PTCLRPT_FULL_HDL) & !(B_AX_SPE_RPT_PATH_MASK as u8)) | ((FWD_TO_WLCPU << B_AX_SPE_RPT_PATH_MASK.trailing_zeros()) as u8 & B_AX_SPE_RPT_PATH_MASK as u8);
                b.w8(R_AX_PTCLRPT_FULL_HDL, v);
                // `AGG_LEN_VHT_0`·`cmac_dma_init_ax`(RXDMA_CTRL_0) 는 8852A·885xb 만 — 8852C 는 쓰지 않는다
                self.next(HostRpr)
            }
            HostRpr => {
                // PCIe: POH 모드
                b.mask32(R_AX_WDRLS_CFG, B_AX_WDRLS_MODE_MASK, RTW89_RPR_MODE_POH);
                b.set32(R_AX_RLSRPT0_CFG0, B_AX_RLSRPT0_FLTR_MAP_MASK);
                b.mask32(R_AX_RLSRPT0_CFG1, B_AX_RLSRPT0_AGGNUM_MASK, 30);
                b.mask32(R_AX_RLSRPT0_CFG1, B_AX_RLSRPT0_TO_MASK, 255);
                // `trx_init_ax` 끝: 8852C 만
                b.clr32(R_AX_RSP_CHK_SIG, B_AX_RSP_STATIC_RTS_CHK_SERV_BW_EN);
                self.next(Done)
            }
            Done => Flow::Next,
        })
    }
}

/// `rtwdev->hal.rx_fltr` 처음값 (`rtw89_core_init` 의 `hal->rx_fltr = DEFAULT_AX_RX_FLTR`; core.c 의 `DEFAULT_AX_RX_FLTR`)
pub const RX_FLTR_DEFAULT: u32 = DEFAULT_AX_RX_FLTR;
