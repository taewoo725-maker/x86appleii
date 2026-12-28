// made in Kim.T.W. 수정일 : 2026-12-19
//! 펌웨어가 돈 뒤의 MCU 명령 (리눅스 `mt76x02u_mcu_send_msg`·`mt76x02u_mcu_wait_resp`, 원본 `andes_send_cmd_msg` 와 같은 모양).
//!
//! 명령 = 명령 끝점 벌크 OUT [TXINFO(길이·순번·명령 번호·CPU 보내기 포트·명령 표시) | 자료 | 4 바이트 맞춤 | 0 넷].
//! 응답을 기다리는 명령은 순번 1..15 를 쓰고, 응답 끝점에서 첫 낱말의 순번·사건(0 = 끝)을 본다.
//! 기다림은 [`Pending`] 로 돌려준다 — 부른 쪽이 걸음마다 [`poll_resp`] 를 불러 본다 (막지 않음).

use crate::bus::{EP_IN_CMD_RESP, EP_OUT_CMD, UsbBus};
use crate::regs::*;

/// 명령 자료 최대 (리눅스 `MT_INBAND_PACKET_MAX_LEN`)
pub const MAX_DATA: usize = 192;
/// 응답 꾸러미 최대 (리눅스 `MCU_RESP_URB_SIZE`)
pub const RESP_LEN: usize = 1024;

/// 응답을 기다리는 명령
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pending {
    pub seq: u8,
    /// 이 시각(ms)까지 응답이 없으면 실패
    pub deadline: u32,
}

/// 순번 기억 (1..15, 0 은 "응답 없음" 명령)
#[derive(Debug, Default)]
pub struct Seq(pub u8);

impl Seq {
    pub fn bump(&mut self) -> u8 {
        self.0 = self.0 % 15 + 1;
        self.0
    }
}

/// 명령 TXINFO 한 낱말
pub fn cmd_info(len: usize, seq: u8, cmd: u32) -> u32 {
    (len.next_multiple_of(4) as u32 & 0xFFFF) | (CPU_TX_PORT << MSG_PORT_SHIFT) | (u32::from(seq & 0xF) << MSG_SEQ_SHIFT) | ((cmd & 0x7F) << MSG_CMD_SHIFT) | MSG_TYPE_CMD
}

/// 명령 하나를 보낸다. `wait` 면 순번을 매겨 [`Pending`] 을 돌려준다
pub fn send<B: UsbBus + ?Sized>(bus: &mut B, seq: &mut Seq, cmd: u32, data: &[u8], wait: bool, timeout_ms: u32) -> Result<Option<Pending>, i32> {
    if data.len() > MAX_DATA {
        return Err(-1);
    }
    let s = if wait { seq.bump() } else { 0 };
    let mut b = [0u8; 4 + MAX_DATA + 4 + 4];
    let padded = data.len().next_multiple_of(4);
    b[..4].copy_from_slice(&cmd_info(data.len(), s, cmd).to_le_bytes());
    b[4..4 + data.len()].copy_from_slice(data);
    let total = 4 + padded + 4;
    bus.bulk_out(EP_OUT_CMD, &b[..total], 500)?;
    let now = bus.ms();
    Ok(wait.then_some(Pending { seq: s, deadline: now.wrapping_add(timeout_ms) }))
}

/// 응답 끝점을 한 번 본다: `Some(Ok)` = 내 명령 끝, `Some(Err)` = 실패·시간 지남, `None` = 아직
pub fn poll_resp<B: UsbBus + ?Sized>(bus: &mut B, p: &Pending) -> Option<Result<(), i32>> {
    let mut b = [0u8; RESP_LEN];
    match bus.bulk_in(EP_IN_CMD_RESP, &mut b) {
        Ok(n) if n >= 4 => {
            let w = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
            let (seq, evt) = (((w >> 16) & 0xF) as u8, (w >> 20) & 0xF);
            if seq == p.seq && evt == RESP_EVT_CMD_DONE {
                return Some(Ok(()));
            }
            // 다른 순번·다른 사건: 리눅스처럼 버리고 계속 기다린다
        }
        Ok(_) => {}
        Err(e) => return Some(Err(e)),
    }
    (bus.ms().wrapping_sub(p.deadline) as i32 >= 0).then_some(Err(-2))
}

/// 응답 끝점을 한 번 본다 — [`poll_resp`] 와 같되 응답 자료(첫 4 바이트 머리 뒤)를 `out` 에 담고 길이를 돌려준다
pub fn poll_resp_data<B: UsbBus + ?Sized>(bus: &mut B, p: &Pending, out: &mut [u8]) -> Option<Result<usize, i32>> {
    let mut b = [0u8; RESP_LEN];
    match bus.bulk_in(EP_IN_CMD_RESP, &mut b) {
        Ok(n) if n >= 4 => {
            let w = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
            let (seq, evt) = (((w >> 16) & 0xF) as u8, (w >> 20) & 0xF);
            if seq == p.seq && evt == RESP_EVT_CMD_DONE {
                let k = (n - 4).min(out.len());
                out[..k].copy_from_slice(&b[4..4 + k]);
                return Some(Ok(k));
            }
        }
        Ok(_) => {}
        Err(e) => return Some(Err(e)),
    }
    (bus.ms().wrapping_sub(p.deadline) as i32 >= 0).then_some(Err(-2))
}

/// 한 꾸러미에 담는 (주소, 값) 쌍 수 (192 / 8)
pub const PAIRS_PER_MSG: usize = MAX_DATA / 8;

/// MAC·BBP 레지스터 여러 개를 MCU 로 쓴다 (원본 `andes_random_write`): 주소에 `WLAN_MEMMAP_OFFSET` 을 더한다. 최대 [`PAIRS_PER_MSG`] 쌍
pub fn random_write<B: UsbBus + ?Sized>(bus: &mut B, seq: &mut Seq, pairs: &[(u32, u32)], wait: bool) -> Result<Option<Pending>, i32> {
    let mut d = [0u8; MAX_DATA];
    let n = pairs.len().min(PAIRS_PER_MSG);
    for (i, &(a, v)) in pairs[..n].iter().enumerate() {
        d[i * 8..i * 8 + 4].copy_from_slice(&(a + WLAN_MEMMAP_OFFSET).to_le_bytes());
        d[i * 8 + 4..i * 8 + 8].copy_from_slice(&v.to_le_bytes());
    }
    send(bus, seq, CMD_RANDOM_WRITE, &d[..n * 8], wait, 300)
}

/// RF 주소 낱말 (원본: RF 고름 비트 31 · 뱅크 23..16 · 번호)
pub fn rf_word(bank: u8, reg: u8) -> u32 {
    RF_SELECT | (u32::from(bank) << 16) | u32::from(reg)
}

/// RF 레지스터 여러 개를 MCU 로 쓴다 (원본 `andes_rf_random_write`). 최대 [`PAIRS_PER_MSG`] 개
pub fn rf_random_write<B: UsbBus + ?Sized>(bus: &mut B, seq: &mut Seq, regs: &[(u8, u8, u8)], wait: bool) -> Result<Option<Pending>, i32> {
    let mut d = [0u8; MAX_DATA];
    let n = regs.len().min(PAIRS_PER_MSG);
    for (i, &(b, r, v)) in regs[..n].iter().enumerate() {
        d[i * 8..i * 8 + 4].copy_from_slice(&rf_word(b, r).to_le_bytes());
        d[i * 8 + 4..i * 8 + 8].copy_from_slice(&u32::from(v).to_le_bytes());
    }
    send(bus, seq, CMD_RANDOM_WRITE, &d[..n * 8], wait, 300)
}

/// RF 레지스터 하나 읽기 요청 (원본 `andes_rf_random_read`, 한 개): 응답 자료 = [주소 4 | 값 4] → 값은 [`poll_resp_data`] 자료의 4 번째 바이트
pub fn rf_read_req<B: UsbBus + ?Sized>(bus: &mut B, seq: &mut Seq, bank: u8, reg: u8) -> Result<Option<Pending>, i32> {
    let mut d = [0u8; 8];
    d[..4].copy_from_slice(&rf_word(bank, reg).to_le_bytes());
    send(bus, seq, CMD_RANDOM_READ, &d, true, 300)
}

/// 기능 고르기 (`CMD_FUN_SET_OP`): 자료 = 기능 번호·값 (둘 다 32 비트). Q_SELECT 는 응답을 기다리지 않는다 (리눅스와 같음)
pub fn function_select<B: UsbBus + ?Sized>(bus: &mut B, seq: &mut Seq, func: u32, val: u32) -> Result<Option<Pending>, i32> {
    let mut d = [0u8; 8];
    d[..4].copy_from_slice(&func.to_le_bytes());
    d[4..].copy_from_slice(&val.to_le_bytes());
    send(bus, seq, CMD_FUN_SET_OP, &d, func != FUNC_Q_SELECT, 300)
}
