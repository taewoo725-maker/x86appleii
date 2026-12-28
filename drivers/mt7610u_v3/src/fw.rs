// made in Kim.T.W. 수정일 : 2026-12-19
//! MCU 펌웨어 (`mt7610u.bin`) 머리 읽기와 조각 올리기.
//!
//! 파일 = 머리 32 바이트 (ILM 길이·DLM 길이·빌드 판·펌웨어 판·빈칸 4·빌드 시각 16) + ILM + DLM.
//! ILM 앞 64 바이트는 인터럽트 벡터(IVB) — 조각으로 보내지 않고 맨 끝에 `DEV_MODE 0x12` 요청의 자료로 보낸다 (그 순간 MCU 가 시작한다).
//! 조각 하나 = FCE DMA 주소(16 비트 둘)·길이(16 비트 둘) 제어 요청 넷 → 명령 끝점 벌크 OUT [TXINFO | 자료 | 4 바이트 맞춤 0 | 0 넷]
//! → `TX_CPU_FROM_FCE_CPU_DESC_IDX` 를 하나 올림 → 5 ms 쉼.
//!
//! 조각 크기: 리눅스 0x38F8 − 8 = 14576 바이트 (원본 드라이버는 14592 − 8 = 14584 — 둘 다 칩이 받는다, 리눅스를 따름).
//! ILM 의 칩 안 주소는 0x40 부터(IVB 자리를 비움), DLM 은 0x80000 부터 — 두 쪽 같다.

use crate::bus::{EP_OUT_CMD, Regs, UsbBus};
use crate::regs::*;

pub const HDR_LEN: usize = 32;
pub const IVB_LEN: usize = 0x40;
pub const DLM_OFFSET: u32 = 0x8_0000;
/// 리눅스 `MCU_FW_URB_MAX_PAYLOAD`
pub const URB_MAX_PAYLOAD: usize = 0x38F8;
/// 조각 하나의 자료 최대 길이
pub const CHUNK_MAX: usize = URB_MAX_PAYLOAD - 8;
/// 벌크 버퍼 크기 (TXINFO 4 + 자료 + 맞춤 3 + 0 넷)
pub const BUF_LEN: usize = 4 + CHUNK_MAX + 4 + 4;
/// 벌크 하나의 시간 한도 (리눅스 1000 ms)
pub const BULK_TIMEOUT_MS: u32 = 1000;

/// 펌웨어 파일 오류
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FwErr {
    /// 머리보다 짧음
    Short,
    /// ILM 이 IVB 보다 짧음
    NoIlm,
    /// 머리의 길이 합과 파일 크기가 다름
    Size,
}

/// 읽은 펌웨어
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FwImage<'a> {
    /// IVB 64 바이트
    pub ivb: &'a [u8],
    /// IVB 를 뺀 ILM
    pub ilm: &'a [u8],
    pub dlm: &'a [u8],
    pub fw_ver: u16,
    pub build_ver: u16,
}

impl<'a> FwImage<'a> {
    pub fn parse(f: &'a [u8]) -> Result<Self, FwErr> {
        if f.len() < HDR_LEN {
            return Err(FwErr::Short);
        }
        let le32 = |o: usize| u32::from_le_bytes([f[o], f[o + 1], f[o + 2], f[o + 3]]) as usize;
        let (ilm, dlm) = (le32(0), le32(4));
        if ilm <= IVB_LEN {
            return Err(FwErr::NoIlm);
        }
        if HDR_LEN.checked_add(ilm).and_then(|n| n.checked_add(dlm)) != Some(f.len()) {
            return Err(FwErr::Size);
        }
        let body = &f[HDR_LEN..];
        Ok(Self {
            ivb: &body[..IVB_LEN],
            ilm: &body[IVB_LEN..ilm],
            dlm: &body[ilm..ilm + dlm],
            build_ver: u16::from_le_bytes([f[8], f[9]]),
            fw_ver: u16::from_le_bytes([f[10], f[11]]),
        })
    }

    /// 조각 수 (ILM + DLM)
    pub fn chunks(&self) -> usize {
        self.ilm.len().div_ceil(CHUNK_MAX) + self.dlm.len().div_ceil(CHUNK_MAX)
    }

    /// `i` 번째 조각 = (자료, 칩 안 주소)
    pub fn chunk(&self, i: usize) -> Option<(&'a [u8], u32)> {
        let n_ilm = self.ilm.len().div_ceil(CHUNK_MAX);
        let (seg, base, k) = if i < n_ilm { (self.ilm, IVB_LEN as u32, i) } else { (self.dlm, DLM_OFFSET, i - n_ilm) };
        let at = k * CHUNK_MAX;
        if at >= seg.len() {
            return None;
        }
        let end = (at + CHUNK_MAX).min(seg.len());
        Some((&seg[at..end], base + at as u32))
    }
}

/// 조각 하나를 올린다 (`buf` 는 [`BUF_LEN`] 이상). 벌크가 실패하면 그 오류
pub fn send_chunk<B: UsbBus + ?Sized>(r: &mut Regs<'_, B>, buf: &mut [u8], data: &[u8], dst: u32) -> Result<(), i32> {
    let len = data.len();
    let info = (CPU_TX_PORT << MSG_PORT_SHIFT) | (len as u32 & 0xFFFF) | MSG_TYPE_CMD;
    let padded = len.next_multiple_of(4);
    let total = 4 + padded + 4;
    buf[..4].copy_from_slice(&info.to_le_bytes());
    buf[4..4 + len].copy_from_slice(data);
    buf[4 + len..total].fill(0);
    r.single_wr(VEND_WRITE_FCE, FCE_DMA_ADDR, dst);
    r.single_wr(VEND_WRITE_FCE, FCE_DMA_LEN, (padded as u32) << 16);
    r.bus.bulk_out(EP_OUT_CMD, &buf[..total], BULK_TIMEOUT_MS)?;
    let idx = r.rr(TX_CPU_FROM_FCE_CPU_DESC_IDX);
    r.wr(TX_CPU_FROM_FCE_CPU_DESC_IDX, idx.wrapping_add(1));
    Ok(())
}
