// made in Kim.T.W. 수정일 : 2026-12-19
//! 칩 켜기 1단계를 걸음 단위로 ([`Bringup::step`]). 차례는 리눅스 mt76x0u 의 `probe` → `init_hardware` 앞부분과 같다:
//!
//! 1. 알아보기: 칩 끄기(WLAN_EN 내림, 클록은 둠) → MAC_CSR0 이 0·!0 이 아닐 때까지 → ASIC_VERSION·MAC_CSR0·eFuse 있음
//! 2. 켜기: 리셋(GPIO 출력 켬, 안테나 강제 끔, 켜져 있었으면 WLAN·RF 리셋 20 µs) → WLAN_EN·CLK_EN → PLL·수정 발진 준비 → MAC 기다림
//! 3. 펌웨어: USB DMA 켬 → 이미 돌면 건너뜀 → 0x1004=0x2C → USB DMA(+모으기 시간 0x20) → 펌웨어 리셋 → 5 ms
//!    → FCE 설정 5개 → TX_WL_DROP 켰다 끔 → 조각마다(5 ms 쉼) → IVB → COM_REG0 비트 0 (1 s 안)
//! 4. USB DMA 설정 (모으기 끔, DROP_OR_PAD 켰다 끔) → WPDMA 한가함 → MAC 기다림 → CSR·BBP 리셋 200 ms → MCU Q_SELECT
//! 5. eFuse 첫 16 바이트 → MAC 주소 → 준비 끝
//!
//! 원본 드라이버와 다른 곳 (리눅스를 따름): 끌 때 클록(WLAN_CLK_EN)은 내리지 않는다(원본은 내림 — 리눅스 주석: 다시 알아볼 때 장치가 답을 안 함),
//! PLL 이 안 서면 원본은 끄고 켜기를 끝없이 되풀이하지만 리눅스처럼 한 번 기록만 하고 간다. eFuse 는 리눅스보다 앞(4 끝)에서 읽는다(읽기만 — MAC 주소를 1단계 기록에 쓰려고).

use core::fmt::Write;

use crate::bus::{PROBE_TIMEOUT_MS, Regs, ReqRec, UsbBus};
use crate::fw::{self, FwErr, FwImage};
use crate::mcu::{self, Seq};
use crate::regs::*;

/// 걸음 결과
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Busy,
    Ready,
    Failed(Fail),
}

/// 실패 까닭
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fail {
    /// MAC 이 깨어나지 않음 (몇 번째 기다림인지 1·2·3)
    NoMac(u8),
    /// MT76x0 이 아님 (읽은 ASIC_VERSION)
    NotMt76x0(u32),
    FwFile(FwErr),
    /// 펌웨어 조각 벌크 실패 (조각 번호, 호스트 오류)
    FwBulk(u8, i32),
    /// IVB 뒤 1 초 안에 MCU 가 안 섬
    FwNoStart,
    /// 펌웨어 리셋 요청 뒤 제어 요청에 끝내 답이 없음 (마지막 오류)
    FwNoWake(i32),
    Wpdma,
    Efuse,
    Mcu(i32),
    /// 제어 요청이 끝내 실패 (동글 빠짐 등)
    Usb(i32),
}

impl Fail {
    pub fn code(&self) -> i32 {
        match self {
            Self::NoMac(n) => 10 + i32::from(*n),
            Self::NotMt76x0(_) => 20,
            Self::FwFile(_) => 30,
            Self::FwBulk(..) => 31,
            Self::FwNoStart => 32,
            Self::FwNoWake(_) => 33,
            Self::Wpdma => 40,
            Self::Efuse => 50,
            Self::Mcu(_) => 60,
            Self::Usb(_) => 70,
        }
    }
}

/// 켜면서 알게 된 것 (기록·카드 목록용)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Info {
    pub rev: u32,
    pub mac_rev: u32,
    pub efuse: bool,
    pub fw_ver: u16,
    pub build_ver: u16,
    pub chunks: u8,
    /// 펌웨어 올리기 시작부터 MCU 가 설 때까지 (ms)
    pub fw_ms: u32,
    /// 이미 펌웨어가 돌고 있었다 (따뜻한 다시 켜기)
    pub fw_was_running: bool,
    pub mac: [u8; 6],
    /// 처음부터 준비 끝까지 (ms)
    pub total_ms: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Start,
    ProbeMac,
    PowerOn,
    Pll,
    PowerMac,
    FwCheck,
    FwWake,
    FwPrep,
    FwChunk,
    FwIvb,
    FwRun,
    UsbDma,
    Wpdma,
    Mac3,
    CsrReset,
    CsrRelease,
    QSelect,
    Efuse,
    EfuseWait,
    Done,
    Dead,
}

/// MAC 기다림 한도 (리눅스 500 × 5~10 ms)
const MAC_WAIT_MS: u32 = 3000;
const MAC_STEP_MS: u32 = 5;
/// PLL·수정 발진 기다림 한도
const PLL_WAIT_MS: u32 = 20;
const FW_RUN_MS: u32 = 1000;
/// 펌웨어 리셋 요청 뒤 MCU 가 제어 요청에 다시 답할 때까지 기다리는 한도 (리눅스·원본: 요청마다 300 ms × 10번 + 5 ms 쉼 = 약 3 초)
const FW_WAKE_MS: u32 = 3000;
/// 답이 없을 때 다음 시도까지 쉬는 시간 (리눅스·원본 5 ms 쉼)
const WAKE_GAP_MS: u32 = 10;
const WPDMA_MS: u32 = 10;
const EFUSE_MS: u32 = 1000;
/// CSR·BBP 리셋을 잡고 있는 시간 (리눅스·원본 200 ms)
const CSR_RESET_MS: u32 = 200;

/// 켜기 1단계 (한 동글에 하나)
pub struct Bringup {
    phase: Phase,
    /// 이 시각(ms) 전에는 버스를 만지지 않는다
    due: u32,
    deadline: u32,
    t0: u32,
    fw_t0: u32,
    chunk: usize,
    seq: Seq,
    pub info: Info,
    fail: Option<Fail>,
    /// 마지막으로 잘 끝난 걸음의 단계 3 개 (실패 기록용, 앞이 오래된 것)
    ok: [Phase; 3],
    buf: [u8; fw::BUF_LEN],
    /// 지금까지 보낸 제어 요청 수와 마지막으로 잘 끝난 셋 (실패 기록용 — 걸음을 넘어 이어진다)
    nreq: u32,
    ring: [ReqRec; 3],
    /// 펌웨어 리셋 뒤 답을 기다린 횟수와 마지막 오류
    wake_tries: u16,
    wake_err: i32,
}

impl Default for Bringup {
    fn default() -> Self {
        Self::new()
    }
}

/// 기록 한 줄 (ASCII, 할당 없음)
struct Line {
    b: [u8; 256],
    n: usize,
}

impl Write for Line {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        let k = s.len().min(self.b.len() - self.n);
        self.b[self.n..self.n + k].copy_from_slice(&s.as_bytes()[..k]);
        self.n += k;
        Ok(())
    }
}

pub(crate) fn log<B: UsbBus + ?Sized>(bus: &mut B, a: core::fmt::Arguments<'_>) {
    let mut l = Line { b: [0; 256], n: 0 };
    let _ = l.write_fmt(a);
    if let Ok(s) = core::str::from_utf8(&l.b[..l.n]) {
        bus.log(s);
    }
}

fn past(now: u32, t: u32) -> bool {
    now.wrapping_sub(t) as i32 >= 0
}

fn mac_alive(v: u32) -> bool {
    v != 0 && v != !0
}

impl Bringup {
    pub const fn new() -> Self {
        Self { phase: Phase::Start, due: 0, deadline: 0, t0: 0, fw_t0: 0, chunk: 0, seq: Seq(0), info: Info { rev: 0, mac_rev: 0, efuse: false, fw_ver: 0, build_ver: 0, chunks: 0, fw_ms: 0, fw_was_running: false, mac: [0; 6], total_ms: 0 }, fail: None, ok: [Phase::Start; 3], buf: [0; fw::BUF_LEN], nreq: 0, ring: [ReqRec { n: 0, req_type: 0, req: 0, value: 0, index: 0, len: 0, data: 0 }; 3], wake_tries: 0, wake_err: 0 }
    }

    pub fn status(&self) -> Status {
        match (self.phase, self.fail) {
            (_, Some(f)) => Status::Failed(f),
            (Phase::Done, _) => Status::Ready,
            _ => Status::Busy,
        }
    }

    fn fail<B: UsbBus + ?Sized>(&mut self, bus: &mut B, f: Fail) -> Status {
        let ms = bus.ms().wrapping_sub(self.t0);
        log(bus, format_args!("MT76U.fail code={} why={:?} ms={ms}", f.code(), f));
        self.fail = Some(f);
        self.phase = Phase::Dead;
        Status::Failed(f)
    }

    /// 한 걸음. 기다리는 중이면 버스를 만지지 않고 곧 돌아온다. `fw_file` = `mt7610u.bin` 전체
    pub fn step<B: UsbBus + ?Sized>(&mut self, bus: &mut B, fw_file: &[u8]) -> Status {
        if matches!(self.phase, Phase::Done | Phase::Dead) {
            return self.status();
        }
        let now = bus.ms();
        if self.phase != Phase::Start && !past(now, self.due) {
            return Status::Busy;
        }
        let mut r = Regs::new(bus);
        (r.n, r.ring) = (self.nreq, self.ring);
        let phase = self.phase;
        let next = self.run(&mut r, now, fw_file);
        let (errs, first, nreq, ring) = (r.errs, r.first, r.n, r.ring);
        (self.nreq, self.ring) = (nreq, ring);
        if let Some(e) = first {
            let o = self.ok;
            let ms = now.wrapping_sub(self.t0);
            log(bus, format_args!("MT76U.usbfail #{} {:?} {:02X}/{:02X}/{:04X}/{:04X}/{} err={} ({}) fails={} ms={}", e.n, phase, e.req_type, e.req, e.value, e.index, e.len, e.err, crate::bus::cause(e.err), errs, ms));
            log(bus, format_args!("MT76U.phases ok={:?},{:?},{:?}", o[0], o[1], o[2]));
        }
        if errs > 0 || next.is_err() {
            let k = self.ring;
            log(bus, format_args!("MT76U.sent={} (rt/req/val/idx/len=data of the last 3 OK requests:)", self.nreq));
            for q in k {
                log(bus, format_args!("MT76U.ok #{} {:02X}/{:02X}/{:04X}/{:04X}/{}={:08X}", q.n, q.req_type, q.req, q.value, q.index, q.len, q.data));
            }
        }
        match next {
            Err(f) => self.fail(bus, f),
            Ok(()) if errs > 0 => self.fail(bus, Fail::Usb(first.map_or(-1, |e| e.err))),
            Ok(()) => {
                if self.ok[2] != phase {
                    self.ok = [self.ok[1], self.ok[2], phase];
                }
                self.status()
            }
        }
    }

    fn wait(&mut self, now: u32, ms: u32) {
        self.due = now.wrapping_add(ms);
    }

    fn to(&mut self, p: Phase, now: u32, limit_ms: u32) {
        self.phase = p;
        self.deadline = now.wrapping_add(limit_ms);
    }

    fn run<B: UsbBus + ?Sized>(&mut self, r: &mut Regs<'_, B>, now: u32, fw_file: &[u8]) -> Result<(), Fail> {
        match self.phase {
            Phase::Start => {
                self.t0 = now;
                chip_onoff(r, false, false);
                self.to(Phase::ProbeMac, now, MAC_WAIT_MS);
            }
            Phase::ProbeMac => {
                if !self.mac_ready(r, now, 1)? {
                    return Ok(());
                }
                self.info.rev = r.rr(ASIC_VERSION);
                self.info.mac_rev = r.rr(MAC_CSR0);
                self.info.efuse = r.rr(EFUSE_CTRL) & EFUSE_CTRL_SEL != 0;
                let i = self.info;
                log(r.bus, format_args!("MT76U.found rev={:08X} macrev={:08X} efuse={} ms={}", i.rev, i.mac_rev, u8::from(i.efuse), now.wrapping_sub(self.t0)));
                if !is_mt76x0(i.rev) {
                    return Err(Fail::NotMt76x0(i.rev));
                }
                self.phase = Phase::PowerOn;
            }
            Phase::PowerOn => {
                chip_onoff(r, true, true);
                self.to(Phase::Pll, now, PLL_WAIT_MS);
            }
            Phase::Pll => {
                let m = CMB_CTRL_XTAL_RDY | CMB_CTRL_PLL_LD;
                let v = r.rr(CMB_CTRL);
                if v & m != m {
                    if !past(now, self.deadline) {
                        self.wait(now, 1);
                        return Ok(());
                    }
                    log(r.bus, format_args!("MT76U.pll not locked cmb={v:08X} (go on, like Linux)"));
                }
                self.to(Phase::PowerMac, now, MAC_WAIT_MS);
            }
            Phase::PowerMac => {
                if self.mac_ready(r, now, 2)? {
                    self.phase = Phase::FwCheck;
                }
            }
            Phase::FwCheck => {
                r.wr(USB_DMA_CFG, USB_DMA_RX_BULK_EN | USB_DMA_TX_BULK_EN);
                if r.rr(COM_REG0) == 1 {
                    self.info.fw_was_running = true;
                    log(r.bus, format_args!("MT76U.fw already running (skip upload)"));
                    self.phase = Phase::UsbDma;
                    return Ok(());
                }
                let img = FwImage::parse(fw_file).map_err(Fail::FwFile)?;
                (self.info.fw_ver, self.info.build_ver, self.info.chunks) = (img.fw_ver, img.build_ver, img.chunks() as u8);
                r.wr(MAC_SYS_CTRL, 0x2C);
                r.set(USB_DMA_CFG, USB_DMA_RX_BULK_EN | USB_DMA_TX_BULK_EN | 0x20);
                // 펌웨어 리셋 (원본 `RTUSBVenderReset`·리눅스 `mt76x02u_mcu_fw_reset` 모두 결과를 보지 않는다). MCU 가 리셋되며 답을 늦게·안 줄 수 있어
                // 한 번만, 이 걸음의 마지막 요청으로, 실패로 세지 않는다 (1219h 시험 PC 1번: 여기서 시간이 다 돼 code 70 Usb(-1))
                if let Err(e) = r.vendor_best_effort(RT_OUT, VEND_DEV_MODE, DEV_MODE_FW_RESET, 0, &mut []) {
                    log(r.bus, format_args!("MT76U.fw reset request err={} ({}) - ignored like the vendor driver", e, crate::bus::cause(e)));
                }
                self.to(Phase::FwWake, now, FW_WAKE_MS);
                self.wake_tries = 0;
                self.wait(now, 5);
            }
            Phase::FwWake => {
                // 리눅스·원본은 리셋 뒤 5 ms 쉬고 FCE_PSE_CTRL=1 을 쓰는데, 그 요청이 시간 초과면 300 ms 씩 10 번 다시 한다 (리셋 뒤 MCU 가 늦게 깨어나도 견딤).
                // 여기서는 같은 쓰기를 걸음마다 한 번씩(시간 한도 짧게) 해 보며 최대 FW_WAKE_MS 기다린다. 잘 되면 바로 FwPrep (이 쓰기가 곧 FCE_PSE_CTRL=1)
                match r.wr_once(FCE_PSE_CTRL, 1, PROBE_TIMEOUT_MS) {
                    Ok(()) => {
                        if self.wake_tries > 0 {
                            log(r.bus, format_args!("MT76U.fw woke after {} tries ms={} (last err={})", self.wake_tries, now.wrapping_sub(self.t0), self.wake_err));
                        }
                        self.phase = Phase::FwPrep;
                    }
                    Err(e) => {
                        self.wake_tries = self.wake_tries.saturating_add(1);
                        self.wake_err = e;
                        let t = self.wake_tries;
                        if t == 1 || t.is_multiple_of(20) {
                            log(r.bus, format_args!("MT76U.fw wake try={t} err={e} ({}) ms={}", crate::bus::cause(e), now.wrapping_sub(self.t0)));
                        }
                        if e == -2 || e == -3 || past(now, self.deadline) {
                            log(r.bus, format_args!("MT76U.fw no answer after reset: tries={t} err={e} ({})", crate::bus::cause(e)));
                            return Err(Fail::FwNoWake(e));
                        }
                        self.wait(now, WAKE_GAP_MS);
                    }
                }
            }
            Phase::FwPrep => {
                r.wr(TX_CPU_FROM_FCE_BASE_PTR, 0x0040_0230);
                r.wr(TX_CPU_FROM_FCE_MAX_COUNT, 1);
                r.wr(FCE_PDMA_GLOBAL_CONF, 0x44);
                r.wr(FCE_SKIP_FS, 3);
                let v = r.rr(USB_DMA_CFG) | USB_DMA_UDMA_TX_WL_DROP;
                r.wr(USB_DMA_CFG, v);
                r.wr(USB_DMA_CFG, v & !USB_DMA_UDMA_TX_WL_DROP);
                self.fw_t0 = now;
                self.chunk = 0;
                self.phase = Phase::FwChunk;
            }
            Phase::FwChunk => {
                let img = FwImage::parse(fw_file).map_err(Fail::FwFile)?;
                match img.chunk(self.chunk) {
                    Some((data, dst)) => {
                        fw::send_chunk(r, &mut self.buf, data, dst).map_err(|e| Fail::FwBulk(self.chunk as u8, e))?;
                        self.chunk += 1;
                        self.wait(now, 5);
                    }
                    None => self.phase = Phase::FwIvb,
                }
            }
            Phase::FwIvb => {
                let img = FwImage::parse(fw_file).map_err(Fail::FwFile)?;
                let mut ivb = [0u8; fw::IVB_LEN];
                ivb.copy_from_slice(img.ivb);
                let _ = r.vendor(RT_OUT, VEND_DEV_MODE, DEV_MODE_LOAD_IVB, 0, &mut ivb);
                self.to(Phase::FwRun, now, FW_RUN_MS);
            }
            Phase::FwRun => {
                let v = r.rr_once(COM_REG0, PROBE_TIMEOUT_MS);
                if let Err(e) = v {
                    self.wake_err = e; // 읽기 실패는 "아직" (리눅스는 읽기 실패를 !0 으로 보아 켜진 것으로 착각하지만 우리는 아님)
                }
                if v.is_ok_and(|x| x & 1 == 1) {
                    self.info.fw_ms = now.wrapping_sub(self.fw_t0);
                    let i = self.info;
                    log(r.bus, format_args!("MT76U.fw res=ok ver={:04X} build={:04X} chunks={} ms={}", i.fw_ver, i.build_ver, i.chunks, i.fw_ms));
                    r.wr(FCE_PSE_CTRL, 1);
                    self.phase = Phase::UsbDma;
                } else if past(now, self.deadline) {
                    if v.is_ok() {
                        r.wr(FCE_PSE_CTRL, 1); // 읽기가 막혀 있으면 쓰기도 막혀 걸음이 길어지므로 건너뜀
                    }
                    log(r.bus, format_args!("MT76U.fw res=fail mcu not started ms={} last_read={:?} last_err={}", now.wrapping_sub(self.fw_t0), v, self.wake_err));
                    return Err(Fail::FwNoStart);
                } else {
                    self.wait(now, 10);
                }
            }
            Phase::UsbDma => {
                let mut v = r.rr(USB_DMA_CFG);
                v = (v | USB_DMA_RX_BULK_EN | USB_DMA_TX_BULK_EN) & !USB_DMA_RX_BULK_AGG_EN;
                r.wr(USB_DMA_CFG, v);
                let _ = r.rr(COM_REG0);
                let v = r.rr(USB_DMA_CFG) | USB_DMA_RX_DROP_OR_PAD;
                r.wr(USB_DMA_CFG, v);
                r.wr(USB_DMA_CFG, v & !USB_DMA_RX_DROP_OR_PAD);
                self.to(Phase::Wpdma, now, WPDMA_MS);
            }
            Phase::Wpdma => {
                if r.rr(WPDMA_GLO_CFG) & (WPDMA_TX_BUSY | WPDMA_RX_BUSY) == 0 {
                    self.to(Phase::Mac3, now, MAC_WAIT_MS);
                } else if past(now, self.deadline) {
                    return Err(Fail::Wpdma);
                } else {
                    self.wait(now, 1);
                }
            }
            Phase::Mac3 => {
                if self.mac_ready(r, now, 3)? {
                    self.phase = Phase::CsrReset;
                }
            }
            Phase::CsrReset => {
                r.wr(MAC_SYS_CTRL, MAC_SYS_RESET_CSR | MAC_SYS_RESET_BBP);
                self.phase = Phase::CsrRelease;
                self.wait(now, CSR_RESET_MS);
            }
            Phase::CsrRelease => {
                r.clear(MAC_SYS_CTRL, MAC_SYS_RESET_CSR | MAC_SYS_RESET_BBP);
                self.phase = Phase::QSelect;
            }
            Phase::QSelect => {
                mcu::function_select(r.bus, &mut self.seq, FUNC_Q_SELECT, 1).map_err(Fail::Mcu)?;
                self.phase = Phase::Efuse;
            }
            Phase::Efuse => {
                let v = (r.rr(EFUSE_CTRL) & !(EFUSE_CTRL_AIN | EFUSE_CTRL_MODE)) | EFUSE_CTRL_KICK; // 주소 0, 읽기 방식 0
                r.wr(EFUSE_CTRL, v);
                self.to(Phase::EfuseWait, now, EFUSE_MS);
            }
            Phase::EfuseWait => {
                if r.rr(EFUSE_CTRL) & EFUSE_CTRL_KICK != 0 {
                    if past(now, self.deadline) {
                        return Err(Fail::Efuse);
                    }
                    self.wait(now, 1);
                    return Ok(());
                }
                r.bus.delay_us(2);
                let mut e = [0xFFu8; 16];
                if r.rr(EFUSE_CTRL) & EFUSE_CTRL_AOUT != EFUSE_CTRL_AOUT {
                    for i in 0..4 {
                        e[i * 4..i * 4 + 4].copy_from_slice(&r.rr(EFUSE_DATA_BASE + 4 * i as u32).to_le_bytes());
                    }
                }
                self.info.mac.copy_from_slice(&e[4..10]);
                self.info.total_ms = now.wrapping_sub(self.t0);
                let (m, t) = (self.info.mac, self.info.total_ms);
                log(r.bus, format_args!("MT76U.mac {:02x}:{:02x}:{:02x}:xx:xx:xx", m[0], m[1], m[2]));
                log(r.bus, format_args!("MT76U.stage1 res=ok ms={t} (MAC/BBP/RF tables = stage 2)"));
                self.phase = Phase::Done;
            }
            Phase::Done | Phase::Dead => {}
        }
        Ok(())
    }

    /// MAC_CSR0 이 살아났나 (아직이면 5 ms 뒤 다시, 한도를 넘으면 실패)
    fn mac_ready<B: UsbBus + ?Sized>(&mut self, r: &mut Regs<'_, B>, now: u32, which: u8) -> Result<bool, Fail> {
        if mac_alive(r.rr(MAC_CSR0)) {
            return Ok(true);
        }
        if past(now, self.deadline) {
            return Err(Fail::NoMac(which));
        }
        self.wait(now, MAC_STEP_MS);
        Ok(false)
    }
}

/// WLAN 켜기·끄기 (원본 `RT65xx_WLAN_ChipOnOff` 와 같은 차례 — 끌 때 클록은 둔다, 리눅스를 따름). PLL 기다림은 부른 쪽이 걸음으로 한다.
pub fn chip_onoff<B: UsbBus + ?Sized>(r: &mut Regs<'_, B>, enable: bool, reset: bool) {
    let mut v = r.rr(WLAN_FUN_CTRL);
    if reset {
        v |= WLAN_GPIO_OUT_EN;
        v &= !WLAN_FRC_WL_ANT_SEL;
        if v & WLAN_EN != 0 {
            v |= WLAN_RESET | WLAN_RESET_RF;
            r.wr(WLAN_FUN_CTRL, v);
            r.bus.delay_us(20);
            v &= !(WLAN_RESET | WLAN_RESET_RF);
        }
    }
    r.wr(WLAN_FUN_CTRL, v);
    r.bus.delay_us(20);
    if enable {
        v |= WLAN_EN | WLAN_CLK_EN;
    } else {
        v &= !WLAN_EN;
    }
    r.wr(WLAN_FUN_CTRL, v);
    r.bus.delay_us(20);
}
