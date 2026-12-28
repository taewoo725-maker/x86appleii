// made in Kim.T.W. 수정일 : 2026-12-19
//! 블록이 호스트에게 바라는 USB 길 ([`UsbBus`]) 과 그 위의 레지스터 읽기·쓰기 ([`Regs`]).
//!
//! `UsbBus` 는 drvabi 에 더할 "USB 무선 호스트 표"의 모양 그대로다 (설계 문서 "약속에 더할 것"): 제어 전송 하나, 논리 끝점 번호의 벌크 OUT·IN,
//! ms 시계, 짧은 기다림, 기록 한 줄. 끝점 주소(0x08·0x84 …)는 호스트가 서술자 순서로 정해 두고, 블록은 역할 번호만 쓴다.

use crate::regs::*;

/// 보내기 끝점 역할 (리눅스 `mt76u_out_ep` 순서 — 서술자의 보내기 끝점 차례)
pub const EP_OUT_CMD: u8 = 0;
pub const EP_OUT_AC_BE: u8 = 1;
/// 받기 끝점 역할 (리눅스 `mt76u_in_ep` 순서)
pub const EP_IN_RX: u8 = 0;
pub const EP_IN_CMD_RESP: u8 = 1;

/// 제어 전송 한 번의 시간 한도 (리눅스 `MT_VEND_REQ_TOUT_MS` = 300 보다 짧게 — 동글이 빠지면 빨리 알아챈다)
pub const CTL_TIMEOUT_MS: u32 = 100;
/// 오류 난 제어 요청을 다시 해 보는 횟수 (리눅스는 10번·5 ms 간격 — 한 걸음이 길어지지 않게 줄였다)
pub const CTL_TRIES: u32 = 3;

/// 호스트가 주는 USB 길. 오류 값은 호스트의 음수 번호 (`-0x100 - 완료 코드`, 시간 초과 등)
pub trait UsbBus {
    /// 제어 전송 하나 (방향 = `req_type` 비트 7). 옮긴 바이트 수
    fn ctl(&mut self, req_type: u8, req: u8, value: u16, index: u16, buf: &mut [u8], timeout_ms: u32) -> Result<usize, i32>;
    /// 논리 보내기 끝점 `ep` 로 벌크 OUT 하나 (끝날 때까지 — 호스트가 `timeout_ms` 로 끊는다)
    fn bulk_out(&mut self, ep: u8, data: &[u8], timeout_ms: u32) -> Result<(), i32>;
    /// 논리 받기 끝점 `ep` 에 와 있는 꾸러미 하나 (없으면 `Ok(0)` — 기다리지 않는다)
    fn bulk_in(&mut self, ep: u8, buf: &mut [u8]) -> Result<usize, i32>;
    fn ms(&mut self) -> u32;
    /// 짧은 간격만 (수십 µs)
    fn delay_us(&mut self, us: u32);
    fn log(&mut self, line: &str);
}

/// 끝내 실패한 제조사 요청 하나 (기록용 — 무엇을 어디로 보냈고 호스트가 왜 거절했나)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct UsbErr {
    pub req_type: u8,
    pub req: u8,
    pub value: u16,
    pub index: u16,
    pub len: u16,
    pub err: i32,
}

/// 호스트 오류 값의 뜻 (drvabi `usbwifi`: -1 예산, -2 금지, -3 장치 없음, `-0x100 - 완료 코드`)
pub fn cause(e: i32) -> &'static str {
    match e {
        -1 => "budget (this call went over 60 ms or 64 requests - an earlier request in the same step was slow)",
        -2 => "forbidden by host",
        -3 => "no device",
        e if e <= -0x100 => match -0x100 - e {
            0xFF => "timeout",
            6 => "stall",
            4 => "usb transaction error",
            3 => "data buffer error",
            13 => "short packet",
            _ => "xhci completion code",
        },
        _ => "other",
    }
}

/// 레지스터 길 (제조사 요청). 실패를 세어 두고, 읽기 실패는 리눅스처럼 `!0` 을 돌려준다.
pub struct Regs<'a, B: UsbBus + ?Sized> {
    pub bus: &'a mut B,
    /// 끝내 실패한 요청 수
    pub errs: u32,
    pub last_err: i32,
    /// 이 걸음에서 처음 실패한 요청 (뒤의 실패는 예산 초과(-1)로 가려지기 쉬워 처음 것을 남긴다)
    pub first: Option<UsbErr>,
}

impl<'a, B: UsbBus + ?Sized> Regs<'a, B> {
    pub fn new(bus: &'a mut B) -> Self {
        Self { bus, errs: 0, last_err: 0, first: None }
    }

    /// 결과를 보지 않는 요청 (한 번만, 실패로 세지 않음 — 원본 `RTUSBVenderReset` 처럼). 걸음의 **마지막** 요청으로만 쓴다
    /// (시간이 다 돼 끝나도 같은 걸음의 다른 요청이 예산 초과로 막히지 않게)
    pub fn vendor_best_effort(&mut self, req_type: u8, req: u8, value: u16, index: u16, buf: &mut [u8]) -> Result<usize, i32> {
        self.bus.ctl(req_type, req, value, index, buf, CTL_TIMEOUT_MS)
    }

    /// 제조사 요청 하나 (다시 해 보기 포함)
    pub fn vendor(&mut self, req_type: u8, req: u8, value: u16, index: u16, buf: &mut [u8]) -> Result<usize, i32> {
        let mut r = Err(0);
        for i in 0..CTL_TRIES {
            r = self.bus.ctl(req_type, req, value, index, buf, CTL_TIMEOUT_MS);
            if r.is_ok() {
                return r;
            }
            if i + 1 < CTL_TRIES {
                self.bus.delay_us(1000);
            }
        }
        self.errs += 1;
        self.last_err = r.err().unwrap_or(0);
        if self.first.is_none() {
            self.first = Some(UsbErr { req_type, req, value, index, len: buf.len() as u16, err: self.last_err });
        }
        r
    }

    pub fn rr(&mut self, addr: u32) -> u32 {
        let req = match addr & TYPE_MASK {
            TYPE_EEPROM => VEND_READ_EEPROM,
            TYPE_CFG => VEND_READ_CFG,
            _ => VEND_MULTI_READ,
        };
        let a = addr & !TYPE_MASK;
        let mut v = [0u8; 4];
        match self.vendor(RT_IN, req, (a >> 16) as u16, a as u16, &mut v) {
            Ok(4) => u32::from_le_bytes(v),
            _ => !0,
        }
    }

    pub fn wr(&mut self, addr: u32, val: u32) {
        let req = if addr & TYPE_MASK == TYPE_CFG { VEND_WRITE_CFG } else { VEND_MULTI_WRITE };
        let a = addr & !TYPE_MASK;
        let mut v = val.to_le_bytes();
        let _ = self.vendor(RT_OUT, req, (a >> 16) as u16, a as u16, &mut v);
    }

    pub fn rmw(&mut self, addr: u32, mask: u32, val: u32) -> u32 {
        let v = (self.rr(addr) & !mask) | val;
        self.wr(addr, v);
        v
    }

    pub fn set(&mut self, addr: u32, bits: u32) -> u32 {
        self.rmw(addr, 0, bits)
    }

    pub fn clear(&mut self, addr: u32, bits: u32) -> u32 {
        self.rmw(addr, bits, 0)
    }

    /// 16 비트 두 번으로 쓰는 요청 (FCE 등, 리눅스 `mt76u_single_wr`): 아래 반 → `off`, 위 반 → `off + 2`
    pub fn single_wr(&mut self, req: u8, off: u16, val: u32) {
        let _ = self.vendor(RT_OUT, req, val as u16, off, &mut []);
        let _ = self.vendor(RT_OUT, req, (val >> 16) as u16, off + 2, &mut []);
    }
}
