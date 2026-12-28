// made in Kim.T.W. 수정일 : 2026-12-20
//! 8852C 의 작은 값 표 (펌웨어 올리기 모양, `QTA_DLFW`). 리눅스 `mac.c` 의 `rtw89_mac_size`(`wde_size18`·`ple_size18`·`wde_qt17`·`wde_qt18`·`ple_qt44`·`ple_qt45`·`hfc_preccfg_pcie`) 와
//! `rtw8852c.c` 의 `rtw8852c_dle_mem_pcie`·`rtw8852c_hfc_param_ini_pcie`·`fifo_size`. 값은 시험이 원본 글자를 따로 읽어 다시 대조한다 (`tests::dle_tables_match_c_source`).
//! Copyright(c) 2019-2022 Realtek Corporation, SPDX GPL-2.0 OR BSD-3-Clause (BSD-3-Clause 쪽).

/// DLE 크기 한 칸: 쪽 크기(바이트), 이어진 쪽 수, 안 이어진 쪽 수
#[derive(Clone, Copy)]
pub struct DleSize {
    pub pge: u32,
    pub lnk: u32,
    pub unlnk: u32,
}

/// WDE 의 `wde_size18` (64 바이트 쪽, 이어짐 0, 안 이어짐 2048) — 8852C DLFW
pub const WDE_SIZE18: DleSize = DleSize { pge: 64, lnk: 0, unlnk: 2048 };
/// PLE 의 `ple_size18` (128 바이트 쪽, 이어짐 2544, 안 이어짐 16) — 8852C DLFW
pub const PLE_SIZE18: DleSize = DleSize { pge: 128, lnk: 2544, unlnk: 16 };
/// 8852C 의 `fifo_size` (DLE 가 쓰는 전체 크기, 합이 이와 같아야 한다)
pub const FIFO_SIZE: u32 = 458_752;

/// WDE 몫 (hif, wcpu, pkt_in, cpu_io)
#[derive(Clone, Copy)]
pub struct WdeQuota {
    pub hif: u16,
    pub wcpu: u16,
    pub pkt_in: u16,
    pub cpu_io: u16,
}
/// `wde_qt17` (8852C DLFW: 모두 0, min·max 같음)
pub const WDE_QT17: WdeQuota = WdeQuota { hif: 0, wcpu: 0, pkt_in: 0, cpu_io: 0 };
/// `wde_qt18` (8852C PCIe SCC 모양) 의 wcpu — 펌웨어 올리기 때 WDE 1번 몫의 min 으로 빌려 쓴다 (`ext_wde_min_qt_wcpu`, `rtwdev->mac.qta_mode` = SCC)
pub const WDE_QT18_WCPU: u16 = 60;

/// PLE 몫: cma0_tx, cma1_tx, c2h, h2c, wcpu, mpdu_proc, cma0_dma, cma1_dma, bb_rpt, wd_rel, cpu_io, tx_rpt (8852C 는 12 칸)
pub type PleQuota = [u16; 12];
/// `ple_qt44` (8852C DLFW 의 min)
pub const PLE_QT44: PleQuota = [0, 0, 16, 256, 0, 0, 0, 0, 0, 0, 0, 0];
/// `ple_qt45` (8852C DLFW 의 max)
pub const PLE_QT45: PleQuota = [0, 0, 32, 256, 0, 0, 0, 0, 0, 0, 0, 0];

/// HFC: H2C 채널 앞비용(`hfc_preccfg_pcie.h2c_prec`)과 가득 조건(`h2c_full_cond`) — `{2, 40, 0, 0, 1, 0, 0, 0}` 의 둘째·여섯째
pub const HFC_H2C_PREC: u32 = 40;
pub const HFC_H2C_FULL_COND: u32 = 0;
