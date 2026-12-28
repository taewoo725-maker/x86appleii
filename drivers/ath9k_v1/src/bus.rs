// made in Kim.T.W. 수정일 : 2026-12-19
//! 칩에 붙는 버스: BAR0 레지스터(32 비트) + PCI 설정 공간 + 마이크로초 기다림.
//! 호스트 시험에서는 가짜 칩이, 나중에 블록 연결부에서는 호스트 함수 표(MMIO·PCI 설정·시계)가 구현한다.

/// 단계 기록 받는 곳 (한 줄씩)
pub trait Log {
    fn line(&mut self, a: core::fmt::Arguments<'_>);
}

/// 버스 특성 — 모든 호출은 짧게 돌아온다(기다림은 `delay_us` 로 수 µs 단위만)
pub trait Bus: Log {
    /// BAR0 + `off` 32 비트 읽기·쓰기 (리눅스 `REG_READ` · `REG_WRITE`)
    fn rd(&mut self, off: u32) -> u32;
    fn wr(&mut self, off: u32, v: u32);
    /// PCI 설정 공간 (`off` 는 바이트 번호)
    fn cfg_rd8(&mut self, off: u16) -> u8;
    fn cfg_wr8(&mut self, off: u16, v: u8);
    fn cfg_rd32(&mut self, off: u16) -> u32;
    fn cfg_wr32(&mut self, off: u16, v: u32);
    /// 마이크로초 기다림 (`udelay`)
    fn delay_us(&mut self, us: u32);
    /// DMA 영역(칩이 PCI 로 읽고 쓰는 자리) 읽기·쓰기 — `off` 는 영역 시작부터의 바이트 번호
    fn dma_wr(&mut self, off: usize, data: &[u8]);
    fn dma_rd(&mut self, off: usize, out: &mut [u8]);
    /// 영역 `off` 의 칩이 보는 주소 (32 비트 — AR9565 는 32 비트 DMA 만)
    fn dma_addr(&self, off: usize) -> u32;
    /// 영역 크기(바이트)
    fn dma_len(&self) -> usize;
}

/// 기다림 한 번의 한계 (µs) — 한 걸음 안에서 끝내려고 50 ms 로 자른다 (규칙: 한 걸음 60 ms 이하)
pub const STEP_WAIT_US: u32 = 50_000;
