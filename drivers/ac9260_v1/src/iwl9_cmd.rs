// made in Kim.T.W. 수정일 : 2026-12-19
//! 인텔 8000 집안(Wireless-AC 8260·8265·8275·4165, 펌웨어 `iwlwifi-8265-36`·`iwlwifi-8000C-36`) 명령·레지스터·바이트 모양 — 리눅스 iwlwifi `pcie/trans.c`·`pcie/tx.c`·`pcie/rx.c`·
//! `mvm/fw.c`·`mvm/nvm.c`·`mvm/scan.c`·`mvm/mac-ctxt.c`·`mvm/phy-ctxt.c`·`mvm/binding.c`·`mvm/sta.c`·`mvm/time-event.c`·`mvm/quota.c`·`mvm/sf.c`·
//! `mvm/tx.c`·`mvm/rx.c`·`iwl-phy-db.c`·`iwl-nvm-parse.c` 와 `fw/api/*.h` 의 구조체를 옮겼다
//! (SPDX GPL-2.0 OR BSD-3-Clause, Copyright Intel Corporation · Intel Mobile Communications GmbH · Intel Deutschland GmbH, THIRD-PARTY-NOTICES 참조).
//!
//! 22000 집안([`crate::iwl_cmd`])과 다른 점: 묶음 0 명령은 **4 바이트 머리**(번호·묶음·순번), TFD 는 128 바이트(TB 20 개, 6 바이트씩),
//! 바이트 수 표는 31 큐 한 덩이(4 바이트 단위 + STA 번호), 수신은 4 바이트 빈 칸 링 하나, 명령은 옛 mvm 판(MAC_CONTEXT·BINDING·ADD_STA v10).
//! 7000 과 다른 점: 보안 부팅(CPU1/CPU2 조각 싣기 + 상태 비트), APMG 없음, NVM 확장판(구역 SW·HW(10)·REGULATORY·MAC_OVERRIDE·PHY_SKU), 페이징 명령.

use crate::iwl_cmd::{get16, get32};

fn put16(b: &mut [u8], o: usize, v: u16) {
    b[o..o + 2].copy_from_slice(&v.to_le_bytes());
}
fn put32(b: &mut [u8], o: usize, v: u32) {
    b[o..o + 4].copy_from_slice(&v.to_le_bytes());
}

// ---------------------------------------------------------------- CSR (7000 만 쓰는 것)
pub const CSR_DRAM_INT_TBL: u32 = 0x0a0;
pub const GIO_CHICKEN_DIS_L0S_EXIT_TIMER: u32 = 0x2000_0000;
/// 펌웨어 조각 DMA 끝 (`CSR_INT_BIT_FH_TX`)
pub const INT_FH_TX: u32 = 1 << 27;
pub const FH_INT_TX_MASK: u32 = 0x3;
pub const HBUS_TARG_MEM_WADDR: u32 = 0x410;
pub const HBUS_TARG_MEM_WDAT: u32 = 0x418;
/// 8000 집안: 펌웨어 싣기 상태 (`FH_UCODE_LOAD_STATUS`, CSR 바로 읽고 쓴다 — CPU1 은 아래 16 비트, CPU2 는 위 16 비트에 조각마다 비트를 하나씩 켠다)
pub const FH_UCODE_LOAD_STATUS: u32 = 0x1AF0;
/// 8000 집안: CPU 리셋 풀기 (`RELEASE_CPU_RESET` = APMG_PS_CTRL 자리, 비트 24) — 7000 은 마지막에 `CSR_RESET = 0`
pub const RELEASE_CPU_RESET: u32 = 0x300C;
pub const RELEASE_CPU_RESET_BIT: u32 = 1 << 24;
/// 디버그용 시작 값을 써 두는 자리 (`WFPM_GP2`, 기능과 상관없음)
pub const WFPM_GP2: u32 = 0xA030B4;
pub const WFPM_GP2_INIT: u32 = 0x0101_0101;
/// 보안 부팅 실패 때 읽는 CPU 상태 (`SB_CPU_1_STATUS`·`SB_CPU_2_STATUS`)
pub const SB_CPU_1_STATUS: u32 = 0xA01E30;
pub const SB_CPU_2_STATUS: u32 = 0xA01E34;
/// 칩의 MAC 주소 (OTP, `WFMP_MAC_ADDR_0/1` — MAC_OVERRIDE 구역이 없거나 쓸 수 없을 때)
/// 9000 집안의 CSR MAC 주소 (`CSR_MAC_ADDR0/1_OTP/STRAP`, 바닥 0x380 — **대조 못 함**)
pub const CSR_MAC_ADDR0_OTP: u32 = 0x380;
pub const CSR_MAC_ADDR1_OTP: u32 = 0x384;
pub const CSR_MAC_ADDR0_STRAP: u32 = 0x388;
pub const CSR_MAC_ADDR1_STRAP: u32 = 0x38C;
pub const WFMP_MAC_ADDR_0: u32 = 0xA03080;
pub const WFMP_MAC_ADDR_1: u32 = 0xA03084;
/// 지속 비트 (`iwl_trans_pcie_clear_persistence_bit`, 9000 갈래): `HPM_DEBUG` 의 비트 12 가 켜져 있으면 지우고 나서 리셋한다. 쓰기 보호 `PREG_PRPH_WPROT_9000` 의 비트 12 (`PREG_WFPM_ACCESS`) 가 켜져 있으면 지울 수 없다
pub const HPM_DEBUG: u32 = 0xA03440;
pub const PERSISTENCE_BIT: u32 = 1 << 12;
pub const PREG_PRPH_WPROT_9000: u32 = 0xA04CE0;
pub const PREG_WFPM_ACCESS: u32 = 1 << 12;
/// 칩이 "죽은" 값으로 답하는가 (`iwl_trans_is_hw_error_value`: 전부 1 이거나 `0xA5A5A5A0..F`)
pub const fn is_hw_error_value(v: u32) -> bool {
    v == 0xFFFF_FFFF || (v & 0xFFFF_FFF0) == 0xA5A5_A5A0
}
/// 8000 집안 끝낼 때 ME 에 알림 (`CSR_HW_IF_CONFIG_REG_WAKE_ME_PCIE_OWNER_EN`)
pub const HW_IF_WAKE_ME_PCIE_OWNER_EN: u32 = 0x1000_0000;

// ---------------------------------------------------------------- FH (DMA 엔진)
/// 송신 채널 설정 (`FH_TCSR_CHNL_TX_CONFIG_REG(ch)`)
pub const fn fh_tx_config(ch: u32) -> u32 {
    0x1D00 + 0x20 * ch
}
/// 서비스 채널 9 (펌웨어 싣기)
pub const FH_SRVC_CHNL: u32 = 9;
pub const FH_SRVC_SRAM_ADDR: u32 = 0x19C8;
pub const FH_TFDIB_CTRL0: u32 = 0x1900 + 8 * FH_SRVC_CHNL;
pub const FH_TFDIB_CTRL1: u32 = FH_TFDIB_CTRL0 + 4;
pub const FH_TX_BUF_STS: u32 = 0x1D00 + 0x20 * FH_SRVC_CHNL + 8;
/// `(1 << 20) | (1 << 12) | VALID(3)` — TB 하나, 버퍼 하나
pub const FH_TX_BUF_STS_VAL: u32 = 0x0010_1003;
/// 채널 켬 | 크레딧 끔 | 끝나면 끼어들기 (`iwl_pcie_load_firmware_chunk_fh`)
pub const FH_TX_CONFIG_LOAD: u32 = 0x8010_0000;
/// 채널 켬 | 크레딧 켬 (`iwl_pcie_tx_start`)
pub const FH_TX_CONFIG_RUN: u32 = 0x8000_0008;
pub const FH_KW_MEM_ADDR: u32 = 0x197C;
pub const FH_TSSR_TX_STATUS: u32 = 0x1EB0;
pub const FH_TX_CHICKEN_BITS: u32 = 0x1E98;
pub const FH_TX_CHICKEN_SCD_AUTO_RETRY_EN: u32 = 0x2;
/// 송신 링 바닥 주소 (`FH_MEM_CBBC_QUEUE`)
pub const fn fh_cbbc(q: u32) -> u32 {
    if q < 16 {
        0x19D0 + 4 * q
    } else if q < 20 {
        0x1BF0 + 4 * (q - 16)
    } else {
        0x1B20 + 4 * (q - 20)
    }
}
// 수신 (한 줄 링)
pub const FH_RX_STTS_WPTR: u32 = 0x1BC0;
pub const FH_RX_RBDCB_BASE: u32 = 0x1BC4;
pub const FH_RX_WPTR: u32 = 0x1BC8;
pub const FH_RX_RDPTR: u32 = 0x1BCC;
pub const FH_RX_CONFIG: u32 = 0x1C00;
pub const FH_RX_RBDCB_WPTR: u32 = 0x1C08;
pub const FH_RX_FLUSH: u32 = 0x1C10;
pub const FH_RX_STATUS: u32 = 0x1C44;
pub const FH_RX_STATUS_IDLE: u32 = 0x0100_0000;
/// 켬 | 빈 RXF 무시 | 호스트 끼어들기 | 4K 버퍼 | 시간 0x11 | 링 2^8 (`iwl_pcie_rx_hw_init`)
pub const FH_RX_CONFIG_VAL: u32 = 0x8080_1114;

// ---- 다중 큐 수신 (RFH, 9000 집안 `mq_rx_supported`: 리눅스 `iwl_pcie_rx_mq_hw_init`, `iwl-fh.h`)
/// 큐 `q` 의 빈 칸 표 바닥 (64 비트: 아래 낱말 `reg`, 위 낱말 `reg+4`)
pub const fn rfh_frbdcb_ba(q: u32) -> u32 {
    0xA0_8000 + q * 8
}
pub const fn rfh_frbdcb_widx(q: u32) -> u32 {
    0xA0_8080 + q * 4
}
pub const fn rfh_frbdcb_ridx(q: u32) -> u32 {
    0xA0_80C0 + q * 4
}
/// 쓴 칸 표 바닥 (64 비트)
pub const fn rfh_urbdcb_ba(q: u32) -> u32 {
    0xA0_8100 + q * 8
}
pub const fn rfh_urbdcb_widx(q: u32) -> u32 {
    0xA0_8180 + q * 4
}
/// 상태 블록 주소 (64 비트)
pub const fn rfh_urbd_stts(q: u32) -> u32 {
    0xA0_8200 + q * 8
}
/// 빈 칸 쓰기 자리 알림 (CSR, 프리퍼럴 아님)
pub const fn rfh_frbdcb_widx_trg(q: u32) -> u32 {
    0x1C80 + q * 4
}
pub const RFH_GEN_CFG: u32 = 0xA0_9800;
pub const RFH_RXF_RXQ_ACTIVE: u32 = 0xA0_980C;
pub const RFH_GEN_STATUS: u32 = 0xA0_9808;
pub const RFH_RXF_DMA_CFG: u32 = 0xA0_9820;
pub const RXF_DMA_IDLE: u32 = 1 << 31;
/// `RFH_DMA_EN_ENABLE_VAL | RB_SIZE_4K | MIN_RB_4_8 | DROP_TOO_LARGE | RBDCB_SIZE_512`
pub const RFH_RXF_DMA_CFG_VAL: u32 = (1 << 31) | (0x4 << 16) | (3 << 24) | 0x0400_0000 | (0x9 << 20);
/// `RFH_GEN_CFG`: 서비스 DMA 스누프 | RFH DMA 스누프 | 덩이 크기(칩셋 안 = 64 → 0, 따로 = 128 → 1) << 4
pub const fn rfh_gen_cfg(integrated: bool) -> u32 {
    1 | 2 | if integrated { 0 } else { 1 << 4 }
}
/// 빈 칸 표 한 칸: 버퍼 주소(4 KiB 맞춤) | vid (12 비트, 1.. 번)
pub const fn rfh_free_entry(page: u64, vid: u16) -> u64 {
    page | vid as u64
}
/// 수신 설명자 v1 (`IWL_RX_DESC_SIZE_V1`) 과 칸 (`iwl_rx_mpdu_desc`)
pub const RX_DESC_V1: usize = 48;
pub const RX_MFLG2_PAD: u8 = 0x20;
pub const RX_MFLG2_AMSDU: u8 = 0x40;
pub const RX_ST_CRC_OK: u32 = 1;
pub const RX_ST_OVERRUN_OK: u32 = 2;
/// 설명자에서 (mpdu 길이, 깃발2, 상태, 에너지 A, 에너지 B, 채널, 앞 gp2). 짧으면 `None`
pub fn parse_rx_desc(r: &[u8]) -> Option<(u16, u8, u32, u8, u8, u8, u32)> {
    (r.len() >= RX_DESC_V1).then(|| (u16::from_le_bytes([r[0], r[1]]), r[3], get32(r, 12), r[32], r[33], r[34], get32(r, 36)))
}
/// 802.11 머리 길이 (주소 3 개 24 + 주소 4 개 +6 + QoS +2 + HT 제어 +4)
pub fn hdr_len(fc: u16) -> usize {
    let ty = (fc >> 2) & 3;
    let st = (fc >> 4) & 15;
    let mut n = 24;
    if ty == 2 && st & 8 != 0 {
        n += 2;
        if fc & 0x8000 != 0 {
            n += 4;
        }
    }
    if fc & 0x0300 == 0x0300 {
        n += 6;
    }
    n
}

// ---------------------------------------------------------------- PRPH
pub const APMG_CLK_EN: u32 = 0x3004;
pub const APMG_CLK_DIS: u32 = 0x3008;
pub const APMG_PS_CTRL: u32 = 0x300C;
pub const APMG_PCIDEV_STT: u32 = 0x3010;
pub const APMG_RTC_INT_STT: u32 = 0x301C;
pub const APMG_CLK_DMA_RQT: u32 = 0x200;
pub const APMG_PS_VAL_MSK: u32 = 0x0300_0000;
pub const APMG_PS_EARLY_PWR_OFF_RESET_DIS: u32 = 0x0040_0000;
pub const APMG_STT_L1_ACT_DIS: u32 = 0x800;
pub const APMG_STT_WAKE_ME: u32 = 0x4000;
pub const APMG_RTC_INT_RFKILL: u32 = 0x1000_0000;
/// 0x40000~0x57FFF 로 싣는 동안 켜는 비트 (`LMPM_CHICK` · `EXTENDED_ADDR_SPACE`)
pub const LMPM_CHICK: u32 = 0xA01FF8;
pub const FW_MEM_EXT_START: u32 = 0x40000;
pub const FW_MEM_EXT_END: u32 = 0x57FFF;
// 스케줄러
pub const SCD_SRAM_BASE: u32 = 0xA02C00;
pub const SCD_DRAM_BASE: u32 = 0xA02C08;
pub const SCD_TXFACT: u32 = 0xA02C10;
pub const fn scd_rdptr(q: u32) -> u32 {
    0xA02C68 + 4 * q
}
pub const fn scd_status(q: u32) -> u32 {
    0xA02D0C + 4 * q
}
pub const SCD_GP_CTRL: u32 = 0xA02DA8;
pub const SCD_GP_AUTO_ACTIVE: u32 = 1 << 18;
pub const SCD_GP_31_QUEUES: u32 = 1 << 0;
pub const SCD_AGGR_SEL: u32 = 0xA02E48;
pub const SCD_EN_CTRL: u32 = 0xA02E54;
/// SCD SRAM: 큐 문맥 0x600~, 0x81C 까지 지운다 (31 큐)
pub const SCD_CTX_OFF: u32 = 0x600;
pub const SCD_CLEAR_DWORDS: usize = 135;
/// 명령 큐 상태: ACTIVE | FIFO 7 | WSL | 0x017F0000
pub const SCD_CMDQ_STATUS: u32 = (1 << 3) | 7 | (1 << 4) | 0x017F_0000;
pub const SCD_INACTIVE: u32 = 1 << 19;
/// 창 64 · 프레임 64
pub const SCD_CTX2_64: u32 = 0x0040_0040;

// ---------------------------------------------------------------- DQA 큐·FIFO
pub const Q_CMD: u16 = 0;
pub const Q_AUX: u16 = 1;
pub const Q_BSS: u16 = 4;
pub const Q_MGMT: u16 = 5;
pub const N_QUEUES: u32 = 31;
pub const FIFO_BE: u8 = 1;
pub const FIFO_VO: u8 = 3;
pub const FIFO_MCAST: u8 = 5;
/// STA: 공유기 0, 보조(스캔) 1
pub const STA_AP: u8 = 0;
pub const STA_AUX: u8 = 1;
/// MAC 문맥 번호 (보조 STA 는 `MAC_INDEX_AUX` 4)
pub const MAC_INDEX_AUX: u32 = 4;
pub const TID_NON_QOS: u8 = 8;

// ---------------------------------------------------------------- 명령 번호 (위 8 비트 = 묶음, 0 이면 4 바이트 머리)
pub const fn wide(grp: u8, cmd: u8) -> u16 {
    (grp as u16) << 8 | cmd as u16
}
pub const C_PHY_CONTEXT: u16 = 0x08;
pub const C_ADD_STA: u16 = 0x18;
pub const C_REMOVE_STA: u16 = 0x19;
pub const C_SCD_QUEUE_CFG: u16 = 0x1d;
pub const C_TXPATH_FLUSH: u16 = 0x1e;
pub const C_MAC_CONTEXT: u16 = 0x28;
pub const C_TIME_EVENT: u16 = 0x29;
pub const C_BINDING: u16 = 0x2b;
pub const C_TIME_QUOTA: u16 = 0x2c;
pub const C_PHY_CFG: u16 = 0x6a;
pub const C_PHY_DB: u16 = 0x6c;
pub const C_POWER_TABLE: u16 = 0x77;
pub const C_NVM_ACCESS: u16 = 0x88;
pub const C_TX_ANT: u16 = 0x98;
pub const C_BT_CONFIG: u16 = 0x9b;
pub const C_MCC_UPDATE: u16 = 0xc8;
pub const C_MAC_PM_POWER: u16 = 0xa9;
pub const C_BEACON_FILTER: u16 = 0xd2;
pub const C_SF_CFG: u16 = 0xd1;
pub const C_TEMP_THS: u16 = wide(4, 0x04);
pub const C_DQA_ENABLE: u16 = wide(5, 0x00);
// 알림 (묶음 0)
pub const N_ALIVE: u8 = 0x01;
pub const N_REPLY_ERROR: u8 = 0x02;
pub const N_INIT_COMPLETE: u8 = 0x04;
pub const N_TX: u8 = 0x1c;
pub const N_TIME_EVENT: u8 = 0x2a;
pub const N_CALIB_RES: u8 = 0x6b;
pub const N_SCAN_COMPLETE: u8 = 0x6d; // 7000 의 LMAC 스캔 끝 알림 (이 블록은 UMAC 의 N_SCAN_COMPLETE_UMAC 을 쓴다)
pub const N_RX_PHY: u8 = 0xc0;
pub const N_RX_MPDU: u8 = 0xc1;

pub const ACT_ADD: u32 = 1;
pub const ACT_MODIFY: u32 = 2;
pub const ACT_REMOVE: u32 = 3;

// ---------------------------------------------------------------- 머리·TFD·바이트 수
/// 명령 머리: 묶음 0 → 4 바이트 `{cmd, 0, seq}`, 아니면 8 바이트 넓은 머리 (`iwl_pcie_enqueue_hcmd`). 머리 길이를 돌려준다.
pub fn cmd_hdr(b: &mut [u8], id: u16, seq: u16, len: u16, ver: u8) -> usize {
    b[0] = id as u8;
    b[1] = (id >> 8) as u8;
    put16(b, 2, seq);
    if id >> 8 == 0 {
        return 4;
    }
    put16(b, 4, len);
    b[6] = 0;
    b[7] = ver;
    8
}

pub const TFD_SIZE: usize = 128;
pub const TFD_MAX_TBS: usize = 20;
/// TB0 = 앞 20 바이트 (`IWL_FIRST_TB_SIZE`)
pub const FIRST_TB: usize = 20;

/// 1세대 TFD (`struct iwl_tfd`): +3 TB 수, TB i 는 +4+6i 에 주소 아래 32 비트 · +8+6i 에 `길이 << 4 | 주소 위 4 비트`
pub fn tfd(b: &mut [u8; TFD_SIZE], tbs: &[(u32, u16)]) {
    b.fill(0);
    let n = tbs.len().min(TFD_MAX_TBS);
    b[3] = n as u8;
    for (i, &(a, l)) in tbs[..n].iter().enumerate() {
        put32(b, 4 + 6 * i, a);
        put16(b, 8 + 6 * i, (l & 0xFFF) << 4);
    }
}

/// 큐당 바이트 수 칸 (256 + 앞 64 칸 겹침, `TFD_QUEUE_BC_SIZE`)
pub const BC_PER_Q: usize = 320;
pub const BC_TBL_BYTES: usize = N_QUEUES as usize * BC_PER_Q * 2;

/// 바이트 수 칸 (`iwl_pcie_txq_update_byte_cnt_tbl`, 7000: 4 바이트 단위): (프레임 + FCS 4 + 구분 4) / 4 올림 | STA << 12
pub fn bc_entry(frame_len: usize, sta: u8) -> u16 {
    ((frame_len + 8).div_ceil(4) as u16 & 0xFFF) | u16::from(sta) << 12
}

// ---------------------------------------------------------------- 켜기 명령
/// NVM_ACCESS 읽기 (`iwl_nvm_access_cmd`, 8 바이트): op 0 · target 0 · 구역 · 자리 · 길이
pub fn nvm_read(b: &mut [u8], section: u16, offset: u16, len: u16) -> usize {
    b[..8].fill(0);
    put16(b, 2, section);
    put16(b, 4, offset);
    put16(b, 6, len);
    8
}

/// NVM_ACCESS 응답 (`iwl_nvm_access_resp`): (자리, 길이, 상태). 데이터는 +8.
pub fn parse_nvm_rsp(r: &[u8]) -> Option<(u16, u16, u16)> {
    if r.len() < 8 {
        return None;
    }
    let (off, len, st) = (get16(r, 0), get16(r, 2), get16(r, 6));
    if r.len() < 8 + usize::from(len) {
        return None;
    }
    Some((off, len, st))
}

/// HW 구역(0)의 MAC (낱말 0x15, 16 비트 짝이 뒤집혀 있다 — `iwl_set_hw_address` "214365")
pub fn nvm_mac(hw: &[u8]) -> Option<[u8; 6]> {
    let h = hw.get(0x2A..0x30)?;
    Some([h[1], h[0], h[3], h[2], h[5], h[4]])
}

/// SW 구역(1): (판, SKU 비트, 채널 39 칸의 깃발 시작 자리 0x40)
pub fn nvm_sw(sw: &[u8]) -> Option<(u16, u16)> {
    Some((get16(sw.get(..2)?, 0), get16(sw.get(4..6)?, 0)))
}
pub const NVM_SKU_5GHZ: u16 = 1 << 1;

/// PHY_CONFIGURATION v1 (12 바이트): phy_cfg · 보정 흐름 · 보정 사건
pub fn phy_cfg(b: &mut [u8], phy: u32, flow: u32, event: u32) -> usize {
    put32(b, 0, phy);
    put32(b, 4, flow);
    put32(b, 8, event);
    12
}

/// PHY_DB 한 칸 (`iwl_phy_db_cmd`): 종류 · 길이 · 받은 그대로
pub fn phy_db(b: &mut [u8], ty: u16, data: &[u8]) -> usize {
    put16(b, 0, ty);
    put16(b, 2, data.len() as u16);
    b[4..4 + data.len()].copy_from_slice(data);
    4 + data.len()
}

/// SF_CFG v2 (92 바이트), MAC 없음 → `SF_INIT_OFF` (`iwl_mvm_fill_sf_command`)
pub fn sf_cfg_init_off(b: &mut [u8]) -> usize {
    b[..92].fill(0);
    put32(b, 0, 3);
    put32(b, 4, 4096);
    put32(b, 8, 8192);
    for i in 0..10 {
        put32(b, 12 + 4 * i, 1_000_000);
    }
    for s in 0..5 {
        put32(b, 52 + 8 * s, 400);
        put32(b, 56 + 8 * s, 160);
    }
    92
}

/// DQA 켜기 (명령 큐 0) · 온도 문턱 (20 바이트 0 — CT-kill 을 펌웨어에 맡김) · 장치 전원 (0 = 늘 깨어 있음)
pub fn zeros(b: &mut [u8], n: usize) -> usize {
    b[..n].fill(0);
    n
}

/// MAC_PM_POWER_TABLE (`iwl_mac_power_cmd_v2`, 40 바이트): MAC 0, 늘 깨어 있음(깃발 0), keep-alive 25 초 (`POWER_KEEP_ALIVE_PERIOD_SEC`)
pub fn mac_power(b: &mut [u8]) -> usize {
    b[..40].fill(0);
    put16(b, 6, 25);
    40
}

/// 비콘 거르기 끔 (`iwl_beacon_filter_cmd` 모두 0): API 47(BEACON_FILTER_V4) 이면 60 바이트, 아니면 44
pub fn beacon_filter_off(b: &mut [u8], v4: bool) -> usize {
    let n = if v4 { 60 } else { 44 };
    b[..n].fill(0);
    n
}

/// SCD_QUEUE_CFG v1 (12 바이트, `iwl_scd_txq_cfg_cmd`)
pub fn scd_txq_cfg(b: &mut [u8], sta: u8, tid: u8, q: u16, enable: bool, fifo: u8) -> usize {
    b[..12].fill(0);
    b[1] = sta;
    b[2] = tid;
    b[3] = q as u8;
    b[4] = u8::from(enable);
    if enable {
        b[6] = fifo;
        b[7] = 64;
    }
    12
}

/// ADD_STA v10 (48 바이트, `iwl_mvm_add_sta_cmd`) 값 — 펌웨어가 API 30(`STA_TYPE`)을 알리면 이 모양이다 (8265-36 : ADD_STA 판 10)
#[derive(Clone, Copy, Debug, Default)]
pub struct Sta {
    pub modify: bool,
    pub sta_id: u8,
    pub mac_id: u32,
    pub addr: [u8; 6],
    pub modify_mask: u8,
    pub flags: u32,
    pub flags_msk: u32,
    pub aid: u16,
    pub queues: u32,
    /// `station_type` (`IWL_STA_LINK` 0 · `IWL_STA_AUX_ACTIVITY` 4)
    pub ty: u8,
}
/// `STA_MODIFY_QUEUES`
pub const STA_MODIFY_QUEUES: u8 = 1 << 7;
/// 20 MHz · SISO 를 알리는 가림 (`FAT_EN_MSK | MIMO_EN_MSK | RTS_MIMO_PROT`)
pub const STA_FLG_LEGACY_MSK: u32 = (3 << 26) | (3 << 28) | (1 << 17);
pub const STA_FLG_DRAIN_FLOW: u32 = 1 << 12;
pub const ADD_STA_SUCCESS: u32 = 1;

/// `station_type` 값 (`enum iwl_sta_type`)
pub const STA_TYPE_LINK: u8 = 0;
pub const STA_TYPE_AUX_ACTIVITY: u8 = 4;

pub fn add_sta(b: &mut [u8], s: &Sta) -> usize {
    b[..48].fill(0);
    b[0] = u8::from(s.modify);
    put16(b, 2, 0xFFFF);
    put32(b, 4, s.mac_id);
    b[8..14].copy_from_slice(&s.addr);
    b[16] = s.sta_id;
    b[17] = s.modify_mask;
    put32(b, 20, s.flags);
    put32(b, 24, s.flags_msk);
    b[35] = s.ty;
    put16(b, 36, s.aid);
    put32(b, 40, s.queues);
    48
}

/// REMOVE_STA v2 (4 바이트)
pub fn remove_sta(b: &mut [u8], sta: u8) -> usize {
    b[..4].fill(0);
    b[0] = sta;
    4
}

/// TXPATH_FLUSH v1 (8 바이트): 큐 가림 · `DUMP_TX_FIFO_FLUSH`
pub fn txpath_flush(b: &mut [u8], queues: u32) -> usize {
    put32(b, 0, queues);
    put16(b, 4, 1 << 1);
    put16(b, 6, 0);
    8
}

// ---------------------------------------------------------------- 문맥
/// MAC_CONTEXT (148 바이트, `iwl_mac_ctx_cmd`) 값
#[derive(Clone, Copy, Debug, Default)]
pub struct Mac {
    pub action: u32,
    pub mac: [u8; 6],
    pub bssid: [u8; 6],
    pub five: bool,
    /// 공유기 능력 (짧은 머리말 비트 5, 짧은 슬롯 비트 10)
    pub cap: u16,
    pub assoc: bool,
    pub aid: u16,
    pub bi: u32,
    pub dtim_period: u32,
    pub dtim_tsf: u64,
    pub dtim_time: u32,
    /// 마지막으로 받은 비콘의 GP2 (`assoc_beacon_arrive_time` = 리눅스 `sync_device_ts`)
    pub beacon_ts: u32,
}

pub const MAC_CTX_SIZE: usize = 148;
/// `FW_MAC_TYPE_BSS_STA`
pub const MAC_TYPE_BSS_STA: u32 = 5;
/// `MAC_FILTER_ACCEPT_GRP | MAC_FILTER_IN_BEACON` — 비콘을 늘 받아 끊김을 본다
pub const MAC_FILTER: u32 = 0x44;

/// AC 0 BK · 1 BE · 2 VI · 3 VO (cw_min, cw_max, aifsn, txop µs) — mac80211 의 WMM 없는 기본값
const EDCA: [(u16, u16, u8, u16); 4] = [(15, 1023, 7, 0), (15, 1023, 3, 0), (7, 15, 2, 3008), (3, 7, 2, 1504)];

pub fn mac_ctx(b: &mut [u8], m: &Mac) -> usize {
    b[..MAC_CTX_SIZE].fill(0);
    put32(b, 4, m.action);
    put32(b, 8, MAC_TYPE_BSS_STA);
    b[16..22].copy_from_slice(&m.mac);
    b[24..30].copy_from_slice(&m.bssid);
    // 기본 속도: 2.4 GHz CCK 1·2·5.5·11 + OFDM 6·12·24, 5 GHz OFDM 만 (`iwl_mvm_ack_rates`)
    put32(b, 32, 0x0F); // 5 GHz 에서도 리눅스는 CCK 칸을 채워 보낸다 (펌웨어가 쓰지 않을 뿐)
    put32(b, 36, 0x15);
    put32(b, 44, if m.cap & (1 << 5) != 0 { 0x20 } else { 0 });
    put32(b, 48, if m.five || m.cap & (1 << 10) != 0 { 0x10 } else { 0 });
    put32(b, 52, MAC_FILTER);
    for (i, &(cmin, cmax, aifsn, txop)) in EDCA.iter().enumerate() {
        let o = 60 + 8 * i;
        put16(b, o, cmin);
        put16(b, o + 2, cmax);
        b[o + 4] = aifsn;
        b[o + 5] = 1 << i;
        put16(b, o + 6, txop);
    }
    put32(b, 100, u32::from(m.assoc));
    if m.assoc {
        put32(b, 104, m.dtim_time);
        b[108..116].copy_from_slice(&m.dtim_tsf.to_le_bytes());
        put32(b, 140, m.beacon_ts);
    }
    put32(b, 116, m.bi);
    put32(b, 124, m.bi * m.dtim_period.max(1));
    put32(b, 132, 10);
    put32(b, 136, u32::from(m.aid));
    MAC_CTX_SIZE
}

/// PHY_CONTEXT v1 (36 바이트): 띠(1 = 2.4, 0 = 5) · 채널 · 20 MHz · 송신 사슬 · 수신 사슬(정지 1·활동 1)
pub fn phy_ctx(b: &mut [u8], action: u32, chan: u8, tx_ant: u8, rx_ant: u8) -> usize {
    // `iwl_phy_context_cmd_v1` + 새 채널 정보 `iwl_fw_channel_info` (능력 ULTRA_HB_CHANNELS(48)): 40 바이트
    // id_and_color@0 · action@4 · apply_time@8 · tx_param_color@12 · ci@16 (channel u32 · band · width · ctrl_pos) · tail@24 (tx · rx · acquisition · dsp)
    b[..PHY_CTX_SIZE].fill(0);
    put32(b, 4, action);
    put32(b, 16, u32::from(chan));
    b[20] = u8::from(chan <= 14);
    put32(b, 24, u32::from(tx_ant));
    put32(b, 28, u32::from(rx_ant) << 1 | 1 << 10 | 1 << 12);
    PHY_CTX_SIZE
}
/// PHY_CONTEXT 명령 크기 (`iwl_phy_context_cmd_v1`, 새 채널 정보)
pub const PHY_CTX_SIZE: usize = 40;

/// BINDING v1 (24 바이트): 묶음 0 = PHY 0 + MAC 0
pub fn binding(b: &mut [u8], action: u32) -> usize {
    put32(b, 0, 0);
    put32(b, 4, action);
    put32(b, 8, if action == ACT_REMOVE { 0xFFFF_FFFF } else { 0 });
    put32(b, 12, 0xFFFF_FFFF);
    put32(b, 16, 0xFFFF_FFFF);
    put32(b, 20, 0);
    24
}

/// TIME_QUOTA v1 (48 바이트): 켜면 묶음 0 에 128 (`IWL_MVM_MAX_QUOTA`), 끄면 모두 비움
pub fn time_quota(b: &mut [u8], on: bool) -> usize {
    b[..48].fill(0);
    for i in 0..4 {
        put32(b, 12 * i, 0xFFFF_FFFF);
    }
    if on {
        put32(b, 0, 0);
        put32(b, 4, 128);
    }
    48
}

/// TIME_EVENT v2 (**36 바이트** — `iwl_time_event_cmd`, 1218c 까지 40 으로 보냈음): 추가 = 결합 보호 (`TE_BSS_STA_AGGRESSIVE_ASSOC`, 최대 지연 500 TU, 길이 600 TU, 시작·끝 알림, 바로 시작) · 지우기 = uid
pub fn time_event(b: &mut [u8], add: bool, uid: u32) -> usize {
    b[..36].fill(0);
    put32(b, 4, if add { ACT_ADD } else { ACT_REMOVE });
    if add {
        put32(b, 16, 500);
        put32(b, 24, 1);
        put32(b, 28, 600);
        b[32] = 1;
        put16(b, 34, (1 << 0) | (1 << 1) | (1 << 11));
    } else {
        put32(b, 8, uid);
    }
    36
}

/// TIME_EVENT 응답 (16 바이트): 상태 · id · uid
pub fn parse_te_rsp(r: &[u8]) -> Option<(u32, u32)> {
    (r.len() >= 16).then(|| (get32(r, 0), get32(r, 8)))
}

/// TIME_EVENT 알림 (24 바이트): uid · 동작(1 시작, 2 끝) · 상태
pub fn parse_te_notif(r: &[u8]) -> Option<(u32, u32, u32)> {
    (r.len() >= 24).then(|| (get32(r, 8), get32(r, 16), get32(r, 20)))
}

// ---------------------------------------------------------------- 스캔 (UMAC, `iwl_mvm_scan_umac` — 8265-36 은 이것만 안다)
// 8265-36 의 능력: UMAC_SCAN(2) · API ADAPTIVE_DWELL(32) 있음, REDUCED_SCAN_CONFIG(56)·SCAN_EXT_CHAN_VER(58)·ADAPTIVE_DWELL_V2(42) 없음.
// 명령 판 표(TLV 48): SCAN_CFG(0x0c) 판 2 (= 옛 긴 설정) · SCAN_REQ_UMAC(0x0d) 판 7 → 요청은 `v7` 모양 + 채널 칸 + `tail_v1`.
/// 스캔 설정 (묶음 1 긴 머리, `SCAN_CFG_CMD`) · 요청 · 멈춤
pub const C_SCAN_CFG: u16 = wide(1, 0x0c);
pub const C_SCAN_REQ_UMAC: u16 = wide(1, 0x0d);
pub const C_SCAN_ABORT_UMAC: u16 = wide(1, 0x0e);
/// 끝 알림 (`iwl_umac_scan_complete`: uid 4 · last_schedule · last_iter · status @6 · ebs_status)
pub const N_SCAN_COMPLETE_UMAC: u8 = 0x0f;
/// 스캔 설정 앞부분 크기 (`iwl_scan_config_v1` 의 channel_array 앞)
pub const SCAN_CFG_FIXED: usize = 36;
/// 요청 고정부 (`IWL_SCAN_REQ_UMAC_SIZE_V8` = `sizeof(struct iwl_scan_req_umac)`) · 채널 칸 · tail_v1 (일정 12 + 탐색 틀 528 + 직접 SSID 20 × 34)
pub const SCAN_UMAC_FIXED: usize = 52;
pub const SCAN_UMAC_CHAN: usize = 8;
pub const SCAN_UMAC_TAIL: usize = 12 + 528 + 20 * 34;
pub const IWL_SCAN_PRIORITY_EXT_6: u32 = 6;
/// `IWL_UMAC_SCAN_GEN_FLAGS_*`
pub const SCAN_GEN_PASS_ALL: u16 = 1 << 2;
pub const SCAN_GEN_PASSIVE: u16 = 1 << 3;
pub const SCAN_GEN_ADAPTIVE_DWELL: u16 = 1 << 13;
/// `IWL_UMAC_SCAN_GEN_FLAGS2_ALLOW_CHNL_REORDER`
pub const SCAN_GEN2_ALLOW_CHNL_REORDER: u8 = 2;

/// 스캔 요청 전체 크기: `n_scan_ch` = 펌웨어가 알린 채널 칸 수 (TLV 31, 8265-36 은 52)
pub fn scan_umac_size(n_scan_ch: usize) -> usize {
    SCAN_UMAC_FIXED + SCAN_UMAC_CHAN * n_scan_ch + SCAN_UMAC_TAIL
}

/// 스캔 설정, 옛 모양 (`iwl_mvm_legacy_config_scan` → `iwl_scan_config_v1`): 8265-36 은 API REDUCED_SCAN_CONFIG(56)이 **없어서** 이 긴 모양을 쓴다.
/// 앞 36 바이트 + 채널 표 `n_scan_ch` 바이트 (펌웨어가 알린 칸 수, 8265-36 = 52). `chans` 는 쓸 채널 번호 (NVM 의 2.4 GHz + 5 GHz 채널, 칸 수까지)
pub fn scan_cfg(b: &mut [u8], tx_ant: u8, rx_ant: u8, mac: &[u8; 6], chans: &[u8], n_scan_ch: usize) -> usize {
    let n = SCAN_CFG_FIXED + n_scan_ch;
    b[..n].fill(0);
    let nc = chans.len().min(n_scan_ch);
    // ACTIVATE | ALLOW_CHUB_REQS | SET_TX/RX_CHAINS | SET_AUX_STA_ID | SET_ALL_TIMES | SET_LEGACY_RATES | SET_MAC_ADDR | SET_CHANNEL_FLAGS | n << 26 | CLEAR_FRAGMENTED
    let flags: u32 = 1 | 1 << 3 | 1 << 8 | 1 << 9 | 1 << 10 | 1 << 11 | 1 << 14 | 1 << 15 | 1 << 13 | 1 << 17 | (nc as u32) << 26;
    put32(b, 0, flags);
    put32(b, 4, u32::from(tx_ant));
    put32(b, 8, u32::from(rx_ant));
    // 12 가지 옛 속도 전부 (기본 + 지원)
    put32(b, 12, 0x0FFF | 0x0FFF << 16);
    // out_of_channel_time · suspend_time (UNASSOC) = 0 · dwell: active 10 · passive 110 · fragmented 44 · extended 90
    b[24] = 10;
    b[25] = 110;
    b[26] = 44;
    b[27] = 90;
    b[28..34].copy_from_slice(mac);
    b[34] = STA_AUX;
    // EBS | ACCURATE_EBS | EBS_ADD | PRE_SCAN_PASSIVE2ACTIVE
    b[35] = 0x0F;
    b[SCAN_CFG_FIXED..SCAN_CFG_FIXED + nc].copy_from_slice(&chans[..nc]);
    n
}

/// 수동 스캔 요청 (`iwl_mvm_scan_umac`, 판 8, 적응 대기 V2): PASS_ALL | PASSIVE | ADAPTIVE_DWELL, 일정 1 번, 채널마다 1 번
pub fn scan_req_umac(b: &mut [u8], uid: u32, mac_id: u8, chans: &[u8], n_scan_ch: usize, mac: &[u8; 6]) -> usize {
    let n = scan_umac_size(n_scan_ch);
    b[..n].fill(0);
    let nc = chans.len().min(n_scan_ch);
    // flags 0 · uid · ooc_priority · general_flags · scan_start_mac_id
    put32(b, 4, uid);
    put32(b, 8, IWL_SCAN_PRIORITY_EXT_6);
    put16(b, 12, SCAN_GEN_PASS_ALL | SCAN_GEN_PASSIVE | SCAN_GEN_ADAPTIVE_DWELL);
    b[15] = mac_id;
    // v8 (적응 대기 V2): active[0] 10 · n_aps 2 · n_aps_social 10 · general_flags2 = ALLOW_CHNL_REORDER · budget 300 (전체 스캔) · 우선순위 6 · passive[0] 110
    b[16] = 10;
    b[19] = 2;
    b[20] = 10;
    b[21] = SCAN_GEN2_ALLOW_CHNL_REORDER;
    put16(b, 22, 300);
    put32(b, 40, IWL_SCAN_PRIORITY_EXT_6);
    b[44] = 110;
    // channel: flags 0 · count
    b[49] = nc as u8;
    for (i, &ch) in chans[..nc].iter().enumerate() {
        let o = SCAN_UMAC_FIXED + SCAN_UMAC_CHAN * i;
        b[o + 4] = ch;
        b[o + 5] = 1; // iter_count (iter_interval 0)
    }
    // tail_v1: 일정[0] = 반복 1 · 틈 0 · 탐색 틀 (머리 24 + 빈 SSID = 26)
    let t = SCAN_UMAC_FIXED + SCAN_UMAC_CHAN * n_scan_ch;
    b[t + 2] = 1;
    let p = t + 12;
    put16(b, p, 0);
    put16(b, p + 2, 26);
    put16(b, p + 4, 26);
    put16(b, p + 8, 26);
    put16(b, p + 12, 26);
    let f = p + 16;
    b[f] = 0x40;
    b[f + 4..f + 10].fill(0xFF);
    b[f + 10..f + 16].copy_from_slice(mac);
    b[f + 16..f + 22].fill(0xFF);
    n
}

/// SCAN_COMPLETE_UMAC 알림에서 (uid, 상태): 상태 0 = 성공
pub fn parse_scan_complete_umac(r: &[u8]) -> Option<(u32, u8)> {
    (r.len() >= 16).then(|| (get32(r, 0), r[6]))
}

// ---------------------------------------------------------------- 송신
/// 속도 (`rate_n_flags` v1, 안테나 A)
pub const RATE_CCK1: u32 = 10 | 1 << 9 | 1 << 14;
pub const RATE_OFDM6: u32 = 13 | 1 << 14;
pub fn mgmt_rate(ch: u32) -> u32 {
    if ch > 14 { RATE_OFDM6 } else { RATE_CCK1 }
}
pub const TX_FLG_ACK: u32 = 1 << 3;
pub const TX_FLG_SEQ_CTL: u32 = 1 << 13;
/// 명령 머리 4 + `iwl_tx_cmd_v6_params` 56
pub const TX_HDR: usize = 60;

#[allow(clippy::too_many_arguments)] // 리눅스 `iwl_mvm_set_tx_cmd` 의 칸을 그대로 받는다
/// TX_CMD (4 바이트 머리 + 56): 길이 · 머리 크기(낱말) · 깃발 · 속도 · STA · TID · 다시 보내기 · scratch 주소 (`iwl_mvm_set_tx_cmd`)
pub fn tx_cmd(b: &mut [u8], seq: u16, len: u16, flags: u32, rate: u32, tid: u8, mgmt: bool, pm_timeout: u16, scratch: u32) {
    b[..TX_HDR].fill(0);
    b[0] = N_TX;
    put16(b, 2, seq);
    let p = 4;
    put16(b, p, len);
    put16(b, p + 2, 12 << 8);
    put32(b, p + 4, flags);
    put32(b, p + 12, rate);
    b[p + 16] = STA_AP;
    put32(b, p + 40, 0xFFFF_FFFF);
    put32(b, p + 44, scratch);
    // 관리 프레임 3 번 (`IWL_MGMT_DFAULT_RETRY_LIMIT`), 데이터 15 번 · RTS 60 번
    b[p + 49] = if mgmt { 3 } else { 60 };
    b[p + 50] = if mgmt { 3 } else { 15 };
    b[p + 51] = tid;
    put16(b, p + 52, pm_timeout);
}

/// 송신 응답 (`iwl_tx_resp_v3`): (첫 상태, SSN)
pub fn parse_tx_resp(r: &[u8]) -> Option<(u16, u16)> {
    let n = usize::from(*r.first()?).max(1);
    let so = 36 + 4 * n;
    (r.len() >= so + 4).then(|| (get16(r, 36), (get32(r, so) & 0xFFF) as u16))
}
pub const TX_STATUS_SUCCESS: u16 = 1;
pub const TX_STATUS_DIRECT_DONE: u16 = 2;

// ---------------------------------------------------------------- 수신
pub const RX_CRC_OK: u32 = 1 << 0;
pub const RX_OVERRUN_OK: u32 = 1 << 1;
/// 복호 종류 (비트 8-10): 0 = 칩이 안 풂
pub const RX_SEC_MSK: u32 = 7 << 8;

// ---------------------------------------------------------------- ALIVE·MCC
/// ALIVE v3 (68 바이트, `iwl_alive_ntf_v3`)
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Alive {
    pub status: u16,
    pub major: u32,
    pub minor: u32,
    pub lmac_err: u32,
    pub scd_base: u32,
    pub len: u16,
}

pub fn parse_alive(r: &[u8]) -> Option<Alive> {
    if r.len() < 68 {
        return None;
    }
    Some(Alive { status: get16(r, 0), major: get32(r, 4), minor: get32(r, 8), lmac_err: get32(r, 20), scd_base: get32(r, 40), len: r.len() as u16 })
}

/// 8000 집안(확장 NVM)의 5 GHz 채널 표 — 리눅스 `iwl_unii9_nvm_channels` 의 14~50 번째 37 개 (`IWL_NVM_NUM_CHANNELS_EXT` = 51, 7000 의 25 개 표와 다르다)
pub use crate::iwl_cmd::CH5;

/// MCC 응답 v3 (`iwl_mcc_update_resp_v3`: 채널 수 @12, 채널 u32 @16, 1~14 다음 [`CH5`]): (나라, 2.4 GHz 칸 비트, 5 GHz 칸 비트)
pub fn parse_mcc(r: &[u8]) -> Option<([u8; 2], u16, u64)> {
    if r.len() < 16 {
        return None;
    }
    let n = (get32(r, 12) as usize).min(14 + CH5.len());
    if r.len() < 16 + 4 * n {
        return None;
    }
    let (mut m2, mut m5) = (0u16, 0u64);
    for i in 0..n {
        if get32(r, 16 + 4 * i) & 1 != 0 {
            if i < 14 {
                m2 |= 1 << i;
            } else {
                m5 |= 1u64 << (i - 14);
            }
        }
    }
    Some(([r[5], r[4]], m2, m5))
}

// ---------------------------------------------------------------- 8000 집안 확장 NVM (`iwl_parse_nvm_data`, nvm_type = IWL_NVM_EXT)
/// NVM 구역 번호 (`enum iwl_nvm_section_type`; HW 는 `nvm_hw_section_num` = 10)
pub const NVM_SEC_SW: u16 = 1;
pub const NVM_SEC_REGULATORY: u16 = 3;
pub const NVM_SEC_HW: u16 = 10;
pub const NVM_SEC_MAC_OVERRIDE: u16 = 11;
pub const NVM_SEC_PHY_SKU: u16 = 12;
/// 읽는 구역 (리눅스는 0~12 를 모두 읽지만 해석에 쓰는 것은 이 다섯 — 낮은 번호부터)
pub const NVM_SECS: [u16; 5] = [NVM_SEC_SW, NVM_SEC_REGULATORY, NVM_SEC_HW, NVM_SEC_MAC_OVERRIDE, NVM_SEC_PHY_SKU];
/// 한 번에 읽는 크기 (`IWL_NVM_DEFAULT_CHUNK_SIZE`)
pub const NVM_CHUNK: u16 = 2048;
/// 응답 상태 (`READ_NVM_CHUNK_*`)
pub const NVM_READ_OK: u16 = 0;
pub const NVM_READ_NOT_VALID_ADDRESS: u16 = 1;
/// 리눅스가 "쓰지 말라" 하는 예약 MAC (`reserved_mac`)
pub const RESERVED_MAC: [u8; 6] = [0x02, 0xcc, 0xaa, 0xff, 0xee, 0x00];
/// LAR 설정 낱말 자리 (`NVM_LAR_OFFSET_OLD` · `NVM_LAR_OFFSET`, NVM 판 0xE39 미만이면 앞의 것) · 켜짐 값 (`NVM_LAR_ENABLED`)
pub const NVM_LAR_OFFSET_OLD: usize = 0x4C7;
pub const NVM_LAR_OFFSET: usize = 0x507;
pub const NVM_LAR_ENABLED: u16 = 0x7;
/// SKU 비트 (`NVM_SKU_CAP_*`)
pub const NVM_SKU_24GHZ: u32 = 1;
pub const NVM_SKU_52GHZ: u32 = 1 << 1;

/// 읽는 도중 모으는 값: 구역 조각이 올 때마다 필요한 바이트만 골라 둔다 (구역 전체를 담지 않는다 — 메모리를 아낀다)
#[derive(Clone, Copy, Debug, Default)]
pub struct Nvm8 {
    /// 구역별로 1 바이트 이상 읽혔나 (비트 = 구역 번호)
    pub present: u16,
    sw: [u8; 10],
    phy: [u8; 8],
    mao: [u8; 8],
    lar_old: [u8; 2],
    lar_new: [u8; 2],
}

fn cover(dst: &mut [u8], base: usize, off: usize, data: &[u8]) {
    let (a, b) = (base.max(off), (base + dst.len()).min(off + data.len()));
    if a < b {
        dst[a - base..b - base].copy_from_slice(&data[a - off..b - off]);
    }
}

impl Nvm8 {
    /// 구역 `sec` 의 `off` 바이트 자리부터 온 `data` 를 받는다
    pub fn feed(&mut self, sec: u16, off: usize, data: &[u8]) {
        if data.is_empty() || sec >= 16 {
            return;
        }
        self.present |= 1 << sec;
        match sec {
            NVM_SEC_SW => cover(&mut self.sw, 0, off, data),
            NVM_SEC_PHY_SKU => cover(&mut self.phy, 0, off, data),
            NVM_SEC_MAC_OVERRIDE => cover(&mut self.mao, 0, off, data),
            NVM_SEC_REGULATORY => {
                cover(&mut self.lar_old, 2 * NVM_LAR_OFFSET_OLD, off, data);
                cover(&mut self.lar_new, 2 * NVM_LAR_OFFSET, off, data);
            }
            _ => {}
        }
    }

    /// 구역을 버린다 (`-ENODATA`)
    pub fn drop_section(&mut self, sec: u16) {
        if sec >= 16 {
            return;
        }
        self.present &= !(1 << sec);
        match sec {
            NVM_SEC_SW => self.sw = [0; 10],
            NVM_SEC_PHY_SKU => self.phy = [0; 8],
            NVM_SEC_MAC_OVERRIDE => self.mao = [0; 8],
            NVM_SEC_REGULATORY => {
                self.lar_old = [0; 2];
                self.lar_new = [0; 2];
            }
            _ => {}
        }
    }

    pub fn has(&self, sec: u16) -> bool {
        self.present >> sec & 1 != 0
    }

    /// 필수 구역이 다 있나 (`iwl_parse_nvm_sections` EXT: SW·REGULATORY 필수, MAC_OVERRIDE 나 HW 중 하나, PHY_SKU 필수)
    pub fn complete(&self) -> bool {
        self.has(NVM_SEC_SW) && self.has(NVM_SEC_REGULATORY) && (self.has(NVM_SEC_HW) || self.has(NVM_SEC_MAC_OVERRIDE)) && self.has(NVM_SEC_PHY_SKU)
    }

    /// NVM 판 (`iwl_get_nvm_version`: SW 구역 u32 @0)
    pub fn version(&self) -> u32 {
        get32(&self.sw, 0)
    }

    /// 주소 수 (`iwl_get_n_hw_addrs`: SW 구역 u32 @6 & 0xF)
    pub fn n_hw_addrs(&self) -> u32 {
        get32(&self.sw, 6) & 0xF
    }

    /// 라디오 설정 (`iwl_get_radio_cfg`: PHY_SKU u32 @0)
    pub fn radio_cfg(&self) -> u32 {
        get32(&self.phy, 0)
    }

    /// SKU (`iwl_get_sku`: PHY_SKU u32 @4)
    pub fn sku(&self) -> u32 {
        get32(&self.phy, 4)
    }

    /// 쓸 수 있는 송신·수신 안테나 (`EXT_NVM_RF_CFG_TX/RX_ANT_MSK`: 비트 24~27 · 28~31)
    pub fn valid_tx_ant(&self) -> u8 {
        (self.radio_cfg() >> 24 & 0xF) as u8
    }

    pub fn valid_rx_ant(&self) -> u8 {
        (self.radio_cfg() >> 28 & 0xF) as u8
    }

    /// LAR 가 NVM 에서 켜졌나 (`NVM_LAR_ENABLED` 와 낱말 값 비교가 아니라 `!!(lar_config & 7)`)
    pub fn lar_enabled(&self) -> bool {
        let w = if self.version() < 0xE39 { &self.lar_old } else { &self.lar_new };
        get16(w, 0) & NVM_LAR_ENABLED != 0
    }

    /// MAC_OVERRIDE 구역의 주소 (낱말 1 = 바이트 2 부터 6 바이트, 바꿔 읽지 않는다). 쓸 수 있으면 `Some`
    pub fn mac_override(&self) -> Option<[u8; 6]> {
        if !self.has(NVM_SEC_MAC_OVERRIDE) {
            return None;
        }
        let m: [u8; 6] = [self.mao[2], self.mao[3], self.mao[4], self.mao[5], self.mao[6], self.mao[7]];
        (crate::iwl_cmd::mac_valid(&m) && m != RESERVED_MAC).then_some(m)
    }
}

/// OTP 의 MAC (`iwl_flip_hw_address`): `WFMP_MAC_ADDR_0` 의 네 바이트를 뒤집고 `WFMP_MAC_ADDR_1` 의 아래 두 바이트를 뒤집는다
pub fn wfmp_mac(a0: u32, a1: u32) -> [u8; 6] {
    let (x, y) = (a0.to_le_bytes(), a1.to_le_bytes());
    [x[3], x[2], x[1], x[0], y[1], y[0]]
}

/// NVM_ACCESS 응답을 읽은 결과 (`iwl_nvm_read_chunk` 의 갈래)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NvmChunk {
    /// 데이터 `n` 바이트
    Data(u16),
    /// 이 구역은 여기서 끝 (두 번째 이후 조각이 `NOT_VALID_ADDRESS` — 구역 크기가 2 KiB 의 배수일 때). 지금까지 읽은 것은 쓴다
    End,
    /// 구역이 없다 (오류 상태 — 리눅스는 `-ENODATA` 로 이 구역을 버리고 다음으로)
    Absent,
}

/// 응답이 모양이 틀렸다 (자리·길이가 요청과 다름)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NvmBad;

/// 응답 (`status`, 자리, 길이)를 보고 갈래를 정한다. 자리가 다르거나 길이가 요청보다 크면 `Err`
pub fn nvm_chunk(rsp: &[u8], want_off: u16, want_len: u16) -> Result<NvmChunk, NvmBad> {
    let (off, len, st) = parse_nvm_rsp(rsp).ok_or(NvmBad)?;
    if st != NVM_READ_OK {
        return Ok(if want_off != 0 && st == NVM_READ_NOT_VALID_ADDRESS { NvmChunk::End } else { NvmChunk::Absent });
    }
    if off != want_off || len > want_len {
        return Err(NvmBad);
    }
    Ok(NvmChunk::Data(len))
}

// ---------------------------------------------------------------- 페이징 (`fw/paging.c`)
/// FW_PAGING_BLOCK_CMD (`WIDE_ID(IWL_ALWAYS_LONG_GROUP, 0x4f)`): 묶음 1 의 긴 머리를 쓰는 옛 명령
pub const C_FW_PAGING: u16 = wide(1, 0x4f);
pub const PAGE_SIZE: usize = 4096;
/// 한 덩이 = 페이지 8 개 (32 KiB), 덩이 크기의 2 거듭제곱 지수 (`BLOCK_2_EXP_SIZE` = 12 + 3)
pub const PAGING_BLOCK: usize = 8 * PAGE_SIZE;
pub const BLOCK_2_EXP_SIZE: u32 = 15;
pub const PAGING_CMD_IS_SECURED: u32 = 1 << 9;
pub const PAGING_CMD_IS_ENABLED: u32 = 1 << 8;
/// 명령 안 주소 칸 수 (`NUM_OF_FW_PAGING_BLOCKS`: 데이터 32 + CSS 1)
pub const PAGING_ADDRS: usize = 33;
pub const PAGING_CMD_BYTES: usize = 12 + 4 * PAGING_ADDRS;

/// 페이징 덩이 수와 마지막 덩이의 페이지 수 (`iwl_alloc_fw_paging_mem`). 크기가 페이지의 배수가 아니거나 0 이면 `None`
pub fn paging_shape(size: u32) -> Option<(usize, usize)> {
    let size = size as usize;
    if size == 0 || !size.is_multiple_of(PAGE_SIZE) {
        return None;
    }
    let pages = size / PAGE_SIZE;
    let blocks = pages.div_ceil(8);
    Some((blocks, pages - 8 * (blocks - 1)))
}

/// FW_PAGING_BLOCK_CMD 내용 (`iwl_fw_paging_cmd`): 깃발 · 덩이 크기 지수 · 덩이 수 · 주소 33 칸(= 물리 주소 >> 12; CSS 먼저, 그다음 덩이들)
pub fn paging_cmd(b: &mut [u8], blocks: usize, last_pages: usize, addrs: &[u32]) -> usize {
    b[..PAGING_CMD_BYTES].fill(0);
    put32(b, 0, PAGING_CMD_IS_SECURED | PAGING_CMD_IS_ENABLED | last_pages as u32);
    put32(b, 4, BLOCK_2_EXP_SIZE);
    put32(b, 8, blocks as u32);
    for (i, a) in addrs.iter().take(PAGING_ADDRS).enumerate() {
        put32(b, 12 + 4 * i, *a);
    }
    PAGING_CMD_BYTES
}
