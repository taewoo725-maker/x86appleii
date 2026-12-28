// made in Kim.T.W. 수정일 : 2026-12-20
//! (8852C) 보내기 서술자(WD) 만들기. 원본: 리눅스 rtw89 `core.c` 의 `rtw89_core_fill_txdesc_v1`(몸통 `body_v1` 32 바이트 + 정보 24 바이트)와
//! `pci.c` 의 `rtw89_pci_txwd_submit`(쓰기 정보 8 바이트 + 주소 정보)·`rtw89_pci_fill_txaddr_info_v1`(8852C 는 주소 정보 6 바이트짜리를 최대 10 개).
//! 칸 크기는 `layout.rs`(헤더에서 멤버를 센 값), 비트 위치는 `regs.rs`(`txrx.h`·`pci.h` 에서 뽑은 이름)에서만 가져온다.
//!
//! **장치 흐름에는 연결하지 않았다** (보낼 프레임이 아직 없다). 8852C 는 `hw_sec_hdr = true` 라 **하드웨어 키로 암호화할 때는**
//! 보안 헤더(IV)를 칩이 붙이므로 `wp_offset = 1`·`sec_seq` 를 채우고 프레임에는 IV 칸을 두지 않는다. 키를 칩에 넣는 길(H2C 보안 CAM)은 구판 펌웨어에서 확인 못 했다 — RTW89.md §9-7.
//! 이 모듈은 `sec_en = false`(칩이 암호화에 손대지 않음)를 기본으로 두고, 켜는 경로는 시험으로만 모양을 확인한다.

use crate::layout::*;
use crate::regs::*;

/// 한 번 쓰는 WD 의 최대 크기 (몸통 + 정보 + 쓰기 정보 + 주소 정보 10 개)
pub const WD_MAX: usize = TXWD_BODY_V1_BYTES + TXWD_INFO_BYTES + PCI_TX_WP_INFO_BYTES + TXADDR_INFO_NR_V1 * PCI_TX_ADDR_INFO_32_V1_BYTES;
/// 주소 정보 하나가 담는 최대 길이 (`TXADDR_INFO_LENTHG_V1_MAX` = `ALIGN_DOWN(BIT(11) - 1, 4)`)
pub const ADDR_LEN_MAX: usize = (((1usize << 11) - 1) / 4) * 4;

/// `struct rtw89_tx_desc_info` 중 이 칩 WD 에 들어가는 값
#[derive(Clone, Copy, Debug, Default)]
pub struct TxDesc {
    pub wp_offset: u8,
    pub en_wd_info: bool,
    pub ch_dma: u8,
    pub hdr_llc_len: u8,
    pub wd_page: bool,
    pub fw_dl: bool,
    pub sec_keyid: u8,
    pub sec_type: u8,
    pub tid_indicate: bool,
    pub qsel: u8,
    pub pkt_size: u16,
    pub mac_id: u8,
    pub seq: u16,
    pub agg_en: bool,
    pub bk: bool,
    pub sec_en: bool,
    pub sec_seq: [u8; 6],
    pub use_rate: bool,
    pub data_bw: u8,
    pub gi_ltf: u8,
    pub data_rate: u16,
    pub stbc: bool,
    pub ldpc: bool,
    pub dis_data_fb: bool,
    pub port: u8,
    pub er_cap: bool,
    pub ampdu_num: u8,
    pub a_ctrl_bsr: bool,
    pub data_retry_lowest_rate: u16,
    pub tx_cnt_lmt_en: bool,
    pub tx_cnt_lmt: u8,
    pub ampdu_density: u8,
    pub sec_cam_idx: u8,
    pub report: bool,
    pub is_bmc: bool,
    pub sn: u16,
}

/// 만들기 실패
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TxwdErr {
    /// 프레임이 비었거나 14비트(`TXPKT_SIZE`)를 넘는다, 또는 주소 정보 10 개로 못 담는다
    BadLength,
}

/// `FIELD_PREP`: 값을 칸에 맞춰 넣는다 (넘치는 비트는 버린다 — 넘침은 호출한 쪽이 먼저 막는다)
fn enc(v: u32, mask: u32) -> u32 {
    (v << mask.trailing_zeros()) & mask
}

fn put(out: &mut [u8], dword: usize, v: u32) {
    out[dword * 4..dword * 4 + 4].copy_from_slice(&v.to_le_bytes());
}

/// `rtw89_core_fill_txdesc_v1` 의 몸통 (`struct rtw89_txwd_body_v1`, 8 dword). dword 4·5 는 `sec_en` 일 때만, dword 6 은 늘 0.
pub fn build_body_v1(d: &TxDesc, addr_info_nr: u8) -> [u8; TXWD_BODY_V1_BYTES] {
    let mut o = [0u8; TXWD_BODY_V1_BYTES];
    put(
        &mut o,
        0,
        enc(u32::from(d.wp_offset), RTW89_TXWD_BODY0_WP_OFFSET_V1)
            | enc(d.en_wd_info.into(), RTW89_TXWD_BODY0_WD_INFO_EN)
            | enc(u32::from(d.ch_dma), RTW89_TXWD_BODY0_CHANNEL_DMA)
            | enc(u32::from(d.hdr_llc_len), RTW89_TXWD_BODY0_HDR_LLC_LEN)
            | enc(d.wd_page.into(), RTW89_TXWD_BODY0_WD_PAGE)
            | enc(d.fw_dl.into(), RTW89_TXWD_BODY0_FW_DL),
    );
    put(&mut o, 1, enc(u32::from(addr_info_nr), RTW89_TXWD_BODY1_ADDR_INFO_NUM) | enc(u32::from(d.sec_keyid), RTW89_TXWD_BODY1_SEC_KEYID) | enc(u32::from(d.sec_type), RTW89_TXWD_BODY1_SEC_TYPE));
    put(
        &mut o,
        2,
        enc(d.tid_indicate.into(), RTW89_TXWD_BODY2_TID_INDICATE) | enc(u32::from(d.qsel), RTW89_TXWD_BODY2_QSEL) | enc(u32::from(d.pkt_size), RTW89_TXWD_BODY2_TXPKT_SIZE) | enc(u32::from(d.mac_id), RTW89_TXWD_BODY2_MACID),
    );
    put(&mut o, 3, enc(u32::from(d.seq), RTW89_TXWD_BODY3_SW_SEQ) | enc(d.agg_en.into(), RTW89_TXWD_BODY3_AGG_EN) | enc(d.bk.into(), RTW89_TXWD_BODY3_BK));
    if d.sec_en {
        put(&mut o, 4, enc(u32::from(d.sec_seq[0]), RTW89_TXWD_BODY4_SEC_IV_L0) | enc(u32::from(d.sec_seq[1]), RTW89_TXWD_BODY4_SEC_IV_L1));
        put(
            &mut o,
            5,
            enc(u32::from(d.sec_seq[2]), RTW89_TXWD_BODY5_SEC_IV_H2) | enc(u32::from(d.sec_seq[3]), RTW89_TXWD_BODY5_SEC_IV_H3) | enc(u32::from(d.sec_seq[4]), RTW89_TXWD_BODY5_SEC_IV_H4) | enc(u32::from(d.sec_seq[5]), RTW89_TXWD_BODY5_SEC_IV_H5),
        );
    }
    put(
        &mut o,
        7,
        enc(d.use_rate.into(), RTW89_TXWD_BODY7_USE_RATE_V1) | enc(u32::from(d.data_bw), RTW89_TXWD_BODY7_DATA_BW) | enc(u32::from(d.gi_ltf), RTW89_TXWD_BODY7_GI_LTF) | enc(u32::from(d.data_rate), RTW89_TXWD_BODY7_DATA_RATE),
    );
    o
}

/// 정보 (`struct rtw89_txwd_info`, 6 dword 중 0~4 를 채움; `info0_v1`·`info2_v1` 가지)
pub fn build_info_v1(d: &TxDesc) -> [u8; TXWD_INFO_BYTES] {
    let mut o = [0u8; TXWD_INFO_BYTES];
    put(
        &mut o,
        0,
        enc(d.stbc.into(), RTW89_TXWD_INFO0_DATA_STBC)
            | enc(d.ldpc.into(), RTW89_TXWD_INFO0_DATA_LDPC)
            | enc(d.dis_data_fb.into(), RTW89_TXWD_INFO0_DISDATAFB)
            | enc(u32::from(d.port), RTW89_TXWD_INFO0_MULTIPORT_ID)
            | enc(d.er_cap.into(), RTW89_TXWD_INFO0_DATA_ER),
    );
    put(
        &mut o,
        1,
        enc(u32::from(d.ampdu_num), RTW89_TXWD_INFO1_MAX_AGGNUM)
            | enc(d.a_ctrl_bsr.into(), RTW89_TXWD_INFO1_A_CTRL_BSR)
            | enc(u32::from(d.data_retry_lowest_rate), RTW89_TXWD_INFO1_DATA_RTY_LOWEST_RATE)
            | enc(d.tx_cnt_lmt_en.into(), RTW89_TXWD_INFO1_DATA_TXCNT_LMT_SEL)
            | enc(u32::from(d.tx_cnt_lmt), RTW89_TXWD_INFO1_DATA_TXCNT_LMT),
    );
    put(&mut o, 2, enc(u32::from(d.ampdu_density), RTW89_TXWD_INFO2_AMPDU_DENSITY) | enc(d.sec_en.into(), RTW89_TXWD_INFO2_FORCE_KEY_EN) | enc(u32::from(d.sec_cam_idx), RTW89_TXWD_INFO2_SEC_CAM_IDX));
    put(&mut o, 3, enc(d.report.into(), RTW89_TXWD_INFO3_SPE_RPT));
    put(&mut o, 4, enc((!d.is_bmc).into(), RTW89_TXWD_INFO4_RTS_EN) | enc(1, RTW89_TXWD_INFO4_HW_RTS_EN) | enc(u32::from(d.sn), RTW89_TXWD_INFO4_SW_DEFINE));
    o
}

/// `rtw89_pci_fill_txaddr_info_v1`: 프레임 `total_len` 바이트를 주소 정보 여러 개로 쪼갠다 (각 6 바이트). (개수, 바이트 수)
pub fn fill_addr_info_v1(out: &mut [u8], total_len: usize, dma: u64) -> Result<(u8, usize), TxwdErr> {
    if total_len == 0 || total_len > TXADDR_INFO_NR_V1 * ADDR_LEN_MAX || out.len() < TXADDR_INFO_NR_V1 * PCI_TX_ADDR_INFO_32_V1_BYTES {
        return Err(TxwdErr::BadLength);
    }
    let mut remain = total_len;
    let mut dma = dma;
    let mut n = 0usize;
    while n < TXADDR_INFO_NR_V1 && remain > 0 {
        let len = remain.min(ADDR_LEN_MAX);
        remain -= len;
        let lo = n * PCI_TX_ADDR_INFO_32_V1_BYTES;
        let opt = enc(len as u32, B_PCIADDR_LEN_V1_MASK) | enc(((dma >> 32) & 0xF) as u32, B_PCIADDR_HIGH_SEL_V1_MASK) | enc((remain == 0).into(), B_PCIADDR_LS_V1_MASK);
        out[lo..lo + 2].copy_from_slice(&(opt as u16).to_le_bytes());
        out[lo + 2..lo + 4].copy_from_slice(&(dma as u32 as u16).to_le_bytes());
        out[lo + 4..lo + 6].copy_from_slice(&((dma as u32 >> 16) as u16).to_le_bytes());
        dma = dma.wrapping_add(len as u64);
        n += 1;
    }
    Ok((n as u8, n * PCI_TX_ADDR_INFO_32_V1_BYTES))
}

/// WD 한 개: 몸통 + 정보(`en_wd_info` 일 때) + 쓰기 정보(`seq0 = slot | VALID`) + 주소 정보. (바이트 배열, 쓴 길이)
pub fn build_wd(d: &TxDesc, slot: u16, dma: u64) -> Result<([u8; WD_MAX], usize), TxwdErr> {
    if d.pkt_size == 0 || u32::from(d.pkt_size) > (RTW89_TXWD_BODY2_TXPKT_SIZE >> RTW89_TXWD_BODY2_TXPKT_SIZE.trailing_zeros()) {
        return Err(TxwdErr::BadLength);
    }
    let mut wd = [0u8; WD_MAX];
    let mut at = TXWD_BODY_V1_BYTES;
    if d.en_wd_info {
        at += TXWD_INFO_BYTES;
    }
    // 쓰기 정보: seq0 = 칸 번호 | VALID, 나머지 0
    wd[at..at + 2].copy_from_slice(&((slot & 0x7FFF) | RTW89_PCI_TXWP_VALID as u16).to_le_bytes());
    at += PCI_TX_WP_INFO_BYTES;
    let (n, bytes) = fill_addr_info_v1(&mut wd[at..], usize::from(d.pkt_size), dma)?;
    let end = at + bytes;
    let body = build_body_v1(d, n);
    wd[..TXWD_BODY_V1_BYTES].copy_from_slice(&body);
    if d.en_wd_info {
        wd[TXWD_BODY_V1_BYTES..TXWD_BODY_V1_BYTES + TXWD_INFO_BYTES].copy_from_slice(&build_info_v1(d));
    }
    Ok((wd, end))
}
