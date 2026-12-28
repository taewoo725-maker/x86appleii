// made in Kim.T.W. 수정일 : 2026-12-19
//! QEMU `edu` 시험 장치 확인 (켜기 때 한 번) — 레지스터 읽기·쓰기와 DMA 엔진 왕복으로 본체의 MMIO·DMA 길을 진짜로 쓴다.
//!
//! edu 레지스터 (QEMU `hw/misc/edu.c`): 0x00 이름표 `0xRRrr00ED`, 0x04 살아 있나(쓴 값의 반대가 읽힘), 0x24 끼어들기 상태(0x100 = DMA 끝),
//! 0x64 끼어들기 지움, 0x80 DMA 출발 주소, 0x88 도착 주소, 0x90 바이트 수, 0x98 명령(1 시작 · 2 장치→메모리 · 4 끝나면 끼어들기).
//! 장치 안 버퍼는 0x40000 부터 4 KiB. 명령 칸(0x98)을 읽으면 QEMU 가 DMA 시계를 다시 맞추므로, 끝은 0x24 로만 본다.

/// 칩을 만지는 길 (본체의 호스트 함수 표 또는 호스트 시험의 가짜)
pub trait Hw {
    fn r32(&mut self, off: u32) -> u32;
    fn w32(&mut self, off: u32, v: u32);
    fn dma_write(&mut self, off: usize, data: &[u8]);
    fn dma_read(&mut self, off: usize, out: &mut [u8]);
    fn dma_addr(&mut self, off: usize) -> u64;
    fn dma_size(&mut self) -> usize;
    fn ms(&mut self) -> u32;
    fn delay_us(&mut self, us: u32);
    fn fence(&mut self);
    fn log(&mut self, a: core::fmt::Arguments<'_>);
}

pub const REG_ID: u32 = 0x00;
pub const REG_LIVE: u32 = 0x04;
pub const REG_IRQ_STATUS: u32 = 0x24;
pub const REG_IRQ_ACK: u32 = 0x64;
pub const REG_DMA_SRC: u32 = 0x80;
pub const REG_DMA_DST: u32 = 0x88;
pub const REG_DMA_CNT: u32 = 0x90;
pub const REG_DMA_CMD: u32 = 0x98;
pub const DMA_RUN: u32 = 1;
pub const DMA_TO_RAM: u32 = 2;
pub const DMA_IRQ: u32 = 4;
pub const IRQ_DMA: u32 = 0x100;
/// 장치 안 버퍼 주소
pub const EDU_BUF: u32 = 0x40000;
/// 왕복할 바이트 수
pub const PROBE_LEN: usize = 64;

/// 확인 실패 까닭 (켜기 실패 번호로 쓴다)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProbeErr {
    /// 이름표가 edu 가 아님
    Id = 1,
    /// 살아 있나 칸이 반대 값을 주지 않음
    Live = 2,
    /// DMA 영역이 모자라거나 4 GiB 위
    DmaArea = 3,
    /// DMA 가 시간 안에 안 끝남
    DmaTimeout = 4,
    /// 돌아온 바이트가 다름
    DmaData = 5,
}

/// DMA 한 번 (`cmd` = 방향·끼어들기), 끝날 때까지 (최대 2 초)
fn dma(hw: &mut dyn Hw, src: u64, dst: u64, cmd: u32) -> Result<u32, ProbeErr> {
    hw.w32(REG_IRQ_ACK, IRQ_DMA);
    hw.w32(REG_DMA_SRC, src as u32);
    hw.w32(REG_DMA_DST, dst as u32);
    hw.w32(REG_DMA_CNT, PROBE_LEN as u32);
    hw.fence();
    hw.w32(REG_DMA_CMD, DMA_RUN | DMA_IRQ | cmd);
    let t0 = hw.ms();
    loop {
        if hw.r32(REG_IRQ_STATUS) & IRQ_DMA != 0 {
            hw.w32(REG_IRQ_ACK, IRQ_DMA);
            return Ok(hw.ms().wrapping_sub(t0));
        }
        if hw.ms().wrapping_sub(t0) > 2000 {
            return Err(ProbeErr::DmaTimeout);
        }
        hw.delay_us(1000);
    }
}

/// 장치 확인: 이름표 → 살아 있나 → DMA (메모리 → 장치 → 메모리 다른 자리) → 같은 바이트인가
pub fn probe(hw: &mut dyn Hw) -> Result<(), ProbeErr> {
    let id = hw.r32(REG_ID);
    hw.log(format_args!("QEMUTEST: edu id={id:#010x}"));
    if id & 0xFFFF != 0x00ED {
        return Err(ProbeErr::Id);
    }
    let x = 0x5A5A_1234u32;
    hw.w32(REG_LIVE, x);
    let back = hw.r32(REG_LIVE);
    if back != !x {
        hw.log(format_args!("QEMUTEST: edu liveness wrote {x:#x} read {back:#x}"));
        return Err(ProbeErr::Live);
    }
    let size = hw.dma_size();
    let (a0, a1) = (hw.dma_addr(0), hw.dma_addr(256));
    if size < 512 || a1 + PROBE_LEN as u64 > 0x1_0000_0000 {
        hw.log(format_args!("QEMUTEST: dma area size={size} at={a0:#x} not usable"));
        return Err(ProbeErr::DmaArea);
    }
    let mut pat = [0u8; PROBE_LEN];
    for (i, b) in pat.iter_mut().enumerate() {
        *b = (i as u8).wrapping_mul(37) ^ 0xA5;
    }
    hw.dma_write(0, &pat);
    hw.dma_write(256, &[0u8; PROBE_LEN]);
    let t1 = dma(hw, a0, u64::from(EDU_BUF), 0)?;
    let t2 = dma(hw, u64::from(EDU_BUF), a1, DMA_TO_RAM)?;
    let mut back = [0u8; PROBE_LEN];
    hw.dma_read(256, &mut back);
    let same = back == pat;
    hw.log(format_args!("QEMUTEST: edu dma {PROBE_LEN} bytes ram->dev {t1} ms dev->ram {t2} ms same={} (dma at {a0:#x})", u8::from(same)));
    if !same {
        return Err(ProbeErr::DmaData);
    }
    Ok(())
}
