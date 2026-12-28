// made in Kim.T.W. 수정일 : 2026-12-27
//! Apple IIgs 의 소리: Ensoniq 5503 DOC (오실레이터 32개, 소리 RAM 64 KB), 그 앞의 GLU (`$C03C-$C03F`), 스피커 (`$C030`).
//!
//! 동작 자료: MAME `es5503.cpp`·`apple2gs.cpp` (BSD-3-Clause) 의 설명. 코드는 새로 썼다.
//! 시간은 모두 마스터 클럭 (14.318 MHz). 칩은 오실레이터를 차례로 돌아 한 바퀴에 표본 하나를 내고,
//! 그 계단 모양과 스피커를 48 kHz 표본의 폭으로 평균 낸다.

use crate::state::Fields;

pub const RAM_SIZE: usize = 0x10000;
const OSCS: usize = 32;
/// 마스터 클럭 / 48000, 소수 16비트
const SAMPLE_FX: i64 = (157_500_000i64 << 16) / 11 / 48_000;
/// [`Sound::samples`] 의 가장 큰 길이 (한 화면은 801 개쯤)
const OUT: usize = 1024;
/// 스피커 막의 진폭 (음량 15 에서, 8비트 기종과 같은 크기)
const SPEAKER: i32 = 12_000;

// 제어 레지스터
const HALT: u8 = 0x01;
const IRQ: u8 = 0x08;
// 모드 (비트 1-2)
const ONE_SHOT: u8 = 1;
const SYNC_AM: u8 = 2;
const SWAP: u8 = 3;

#[derive(Clone, Copy)]
struct Osc {
    freq: u16,
    volume: u8,
    /// 마지막으로 읽은 바이트 ($60-$7F)
    data: u8,
    pointer: u8,
    control: u8,
    /// $C0-$DF: 비트 3-5 표 크기, 0-2 해상도
    size: u8,
    acc: u32,
    pending: bool,
}

impl Osc {
    const OFF: Self = Self { freq: 0, volume: 0, data: 0x80, pointer: 0, control: HALT, size: 0, acc: 0, pending: false };

    fn mode(&self) -> u8 {
        self.control >> 1 & 3
    }
    fn halted(&self) -> bool {
        self.control & HALT != 0
    }
    /// 멈춘 교대 모드: 짝(짝수 쪽)이 끝나면 다시 돌게 한다
    fn idle_swap(&self) -> bool {
        self.halted() && self.mode() == SWAP
    }
}

/// 5503 칩
pub struct Doc {
    osc: [Osc; OSCS],
    /// 켜진 오실레이터 수 (1~32)
    count: usize,
    /// 마지막으로 알린 인터럽트의 오실레이터 번호
    last_irq: u8,
    pub ram: [u8; RAM_SIZE],
}

impl Doc {
    fn new() -> Self {
        Self { osc: [Osc::OFF; OSCS], count: 1, last_irq: 0, ram: [0; RAM_SIZE] }
    }

    fn reset(&mut self) {
        (self.osc, self.count, self.last_irq) = ([Osc::OFF; OSCS], 1, 0);
    }

    fn irq(&self) -> bool {
        self.osc.iter().any(|o| o.pending)
    }

    /// 표본 하나의 길이: 오실레이터마다 8 클럭 (7.159 MHz), 쉬는 자리 둘
    fn period(&self) -> u32 {
        16 * (self.count as u32 + 2)
    }

    fn write(&mut self, reg: u8, v: u8) {
        let o = &mut self.osc[usize::from(reg & 31)];
        match reg >> 5 {
            0 => o.freq = o.freq & 0xFF00 | u16::from(v),
            1 => o.freq = o.freq & 0x00FF | u16::from(v) << 8,
            2 => o.volume = v,
            4 => o.pointer = v,
            5 => {
                // 한 번·교대 모드는 켤 때 표의 처음부터. 자유·동기는 멈춘 자리에서 이어 감
                if o.halted() && v & HALT == 0 && v >> 1 & 1 != 0 {
                    o.acc = 0;
                }
                (o.control, o.pending) = (v, false);
            }
            6 => o.size = v & 0x7F,
            7 if reg == 0xE1 => self.count = usize::from(v >> 1 & 31) + 1,
            _ => {}
        }
    }

    /// 읽기. `$E0` 은 기다리는 인터럽트 하나를 받아 간다
    fn read(&mut self, reg: u8) -> u8 {
        let o = &self.osc[usize::from(reg & 31)];
        match (reg >> 5, reg) {
            (0, _) => o.freq as u8,
            (1, _) => (o.freq >> 8) as u8,
            (2, _) => o.volume,
            (3, _) => o.data,
            (4, _) => o.pointer,
            (5, _) => o.control,
            (6, _) => o.size,
            (_, 0xE0) => {
                // 비트 7 = 0 이 '요청 있음'
                let none = match self.osc.iter().position(|o| o.pending) {
                    Some(i) => {
                        self.osc[i].pending = false;
                        self.last_irq = i as u8;
                        0
                    }
                    None => 0x80,
                };
                none | 0x41 | self.last_irq << 1
            }
            (_, 0xE1) => ((self.count - 1) << 1) as u8,
            // 소리 입력은 없음: 가운데 값
            (_, 0xE2) => 0x80,
            _ => 0,
        }
    }

    /// 한 바퀴. 켜진 오실레이터의 합 (하나에 ±32640)
    fn step(&mut self) -> i32 {
        let mut sum = 0;
        for i in 0..self.count {
            let o = self.osc[i];
            if o.halted() {
                continue;
            }
            // 표는 256 << 크기 바이트이고, 그 크기의 경계에 놓인다
            let (size, res) = (o.size >> 3 & 7, o.size & 7);
            let mask = (0x100u32 << size) - 1;
            let index = o.acc >> (9 + res - size) & mask;
            let v = self.ram[((u32::from(o.pointer) << 8) & !mask | index) as usize];
            // 자료 0 은 끝 표시라 소리로 나가지 않는다
            if v == 0 {
                self.ended(i, true);
                continue;
            }
            self.osc[i].data = v;
            let width = 1u32 << (17 + res);
            let next = o.acc + u32::from(o.freq);
            self.osc[i].acc = next & (width - 1);
            if o.mode() == SYNC_AM && i & 1 != 0 {
                // 홀수의 동기/AM: 들리지 않고 다음 오실레이터의 음량이 된다
                if let Some(n) = self.osc.get_mut(i + 1).filter(|n| !n.halted()) {
                    n.volume = v;
                }
            } else {
                sum += (i32::from(v) - 0x80) * i32::from(o.volume);
            }
            if next >= width {
                self.ended(i, false);
            }
        }
        sum
    }

    /// 표의 끝(또는 자료 0)에 닿음
    fn ended(&mut self, i: usize, zero: bool) {
        let mode = self.osc[i].mode();
        let even = i & 1 == 0;
        let again = even && mode == ONE_SHOT && self.osc[i ^ 1].idle_swap();
        let o = &mut self.osc[i];
        if again {
            o.acc = 0;
        } else if zero || mode & 1 != 0 {
            o.control |= HALT;
        }
        o.pending |= o.control & IRQ != 0;
        if mode == SWAP {
            let p = &mut self.osc[i ^ 1];
            p.control &= !HALT;
            p.acc = 0;
        } else if mode == SYNC_AM && even && !zero {
            // 짝수의 동기: 자기와 짝을 함께 처음으로
            self.osc[i].acc = 0;
            self.osc[i + 1].acc = 0;
        }
    }
}

/// GLU + 칩 + 스피커, 그리고 48 kHz 로 바꾸기
pub struct Sound {
    pub doc: Doc,
    /// $C03C: 비트 6 = 소리 RAM (아니면 레지스터), 5 = 주소 자동 증가, 0-3 = 음량
    control: u8,
    address: u16,
    /// $C03D 는 바로 앞에서 읽어 둔 것을 준다
    latch: u8,
    speaker: bool,
    /// 아직 소리로 바꾸지 않은 시간, 칩의 다음 표본까지 남은 시간
    since: u32,
    left: u32,
    /// 지금 칩이 내는 값
    doc_out: i32,
    /// 만드는 중인 표본: 채운 길이와 합 (소수 16비트)
    filled: i64,
    sum: i64,
    out: [i16; OUT],
    n: usize,
}

impl Sound {
    pub fn new() -> Self {
        let doc = Doc::new();
        let left = doc.period();
        Self { doc, control: 0, address: 0, latch: 0, speaker: false, since: 0, left, doc_out: 0, filled: 0, sum: 0, out: [0; OUT], n: 0 }
    }

    /// 리셋 선: 칩과 GLU. 소리 RAM 은 그대로
    pub fn reset(&mut self) {
        self.catch_up();
        self.doc.reset();
        (self.control, self.address, self.latch, self.doc_out) = (0, 0, 0, 0);
    }

    pub fn irq(&self) -> bool {
        self.doc.irq()
    }

    /// 시간이 흐른다. 칩의 다음 표본이 되기 전에는 모아만 둔다
    #[inline]
    pub fn advance(&mut self, ticks: u32) {
        self.since += ticks;
        if self.since >= self.left {
            self.catch_up();
        }
    }

    fn catch_up(&mut self) {
        while self.since > 0 {
            let ticks = self.since.min(self.left);
            self.emit(ticks);
            self.since -= ticks;
            self.left -= ticks;
            if self.left == 0 {
                self.doc_out = self.doc.step();
                self.left = self.doc.period();
            }
        }
    }

    /// 지금 높이로 `ticks` 만큼
    fn emit(&mut self, ticks: u32) {
        // 제어판의 음량은 칩과 스피커 모두에. 칩은 오실레이터 하나가 최대일 때 약 1/4 크기
        let volume = i32::from(self.control & 15);
        let level = i64::from((self.doc_out / 4 + if self.speaker { SPEAKER } else { 0 }) * volume / 15);
        let mut ticks = i64::from(ticks) << 16;
        while ticks > 0 {
            let part = ticks.min(SAMPLE_FX - self.filled);
            self.sum += level * part;
            self.filled += part;
            ticks -= part;
            if self.filled == SAMPLE_FX {
                if let Some(s) = self.out.get_mut(self.n) {
                    *s = (self.sum / SAMPLE_FX).clamp(-32768, 32767) as i16;
                    self.n += 1;
                }
                (self.filled, self.sum) = (0, 0);
            }
        }
    }

    /// 화면 하나의 시작: 앞 화면의 표본을 버린다
    pub fn begin(&mut self) {
        self.n = 0;
    }

    /// [`Self::begin`] 뒤로 만든 표본 (48 kHz 모노)
    pub fn samples(&mut self) -> &[i16] {
        self.catch_up();
        &self.out[..self.n]
    }

    /// $C030
    pub fn click(&mut self) {
        self.catch_up();
        self.speaker = !self.speaker;
    }

    /// $C03C-$C03F 읽기
    pub fn read(&mut self, n: u8) -> u8 {
        match n & 3 {
            0 => self.control,
            1 => {
                self.catch_up();
                let v = if self.control & 0x40 != 0 { self.doc.ram[usize::from(self.address)] } else { self.doc.read(self.address as u8) };
                self.next();
                core::mem::replace(&mut self.latch, v)
            }
            2 => self.address as u8,
            _ => (self.address >> 8) as u8,
        }
    }

    /// $C03C-$C03F 쓰기
    pub fn write(&mut self, n: u8, v: u8) {
        self.catch_up();
        match n & 3 {
            // 비트 7 (바쁨) 은 언제나 0
            0 => self.control = v & 0x7F,
            1 => {
                if self.control & 0x40 != 0 {
                    self.doc.ram[usize::from(self.address)] = v;
                } else {
                    self.doc.write(self.address as u8, v);
                    self.left = self.left.min(self.doc.period());
                }
                self.next();
            }
            2 => self.address = self.address & 0xFF00 | u16::from(v),
            _ => self.address = self.address & 0x00FF | u16::from(v) << 8,
        }
    }

    fn next(&mut self) {
        if self.control & 0x20 != 0 {
            self.address = self.address.wrapping_add(1);
        }
    }

    /// 상태 저장·불러오기 (소리 RAM 은 따로)
    pub(crate) fn fields(&mut self, f: &mut Fields<'_>) {
        self.catch_up();
        for v in [&mut self.control, &mut self.latch, &mut self.doc.last_irq] {
            f.u8(v);
        }
        f.u16(&mut self.address);
        f.flag(&mut self.speaker);
        f.u32(&mut self.left);
        let mut count = self.doc.count as u8;
        f.u8(&mut count);
        self.doc.count = usize::from(count).clamp(1, OSCS);
        self.left = self.left.clamp(1, self.doc.period());
        for o in &mut self.doc.osc {
            f.u16(&mut o.freq);
            for v in [&mut o.volume, &mut o.data, &mut o.pointer, &mut o.control, &mut o.size] {
                f.u8(v);
            }
            f.u32(&mut o.acc);
            f.flag(&mut o.pending);
            (o.acc, o.size) = (o.acc & 0xFF_FFFF, o.size & 0x7F);
        }
    }
}

impl Default for Sound {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::boxed::Box;
    use std::vec::Vec;

    fn set(s: &mut Sound, reg: u8, v: u8) {
        s.write(2, reg);
        s.write(1, v);
    }

    fn get(s: &mut Sound, reg: u8) -> u8 {
        s.write(2, reg);
        s.read(1);
        s.read(1)
    }

    /// 32 개를 켜고, 소리 RAM 의 뱅크 0 에 네모파 한 바퀴 (256 바이트)
    fn ready() -> Box<Sound> {
        let mut s = Box::new(Sound::new());
        s.write(0, 0x6F);
        s.write(3, 0);
        s.write(2, 0);
        for i in 0..256 {
            s.write(1, if i < 128 { 0xFF } else { 0x01 });
        }
        s.write(0, 0x0F);
        set(&mut s, 0xE1, 62);
        s
    }

    fn start(s: &mut Sound, osc: u8, freq: u16, control: u8) {
        set(s, osc, freq as u8);
        set(s, 0x20 + osc, (freq >> 8) as u8);
        set(s, 0x40 + osc, 0xFF);
        set(s, 0x80 + osc, 0);
        set(s, 0xC0 + osc, 0);
        set(s, 0xA0 + osc, control);
    }

    /// 한 바퀴 (표본 하나) 를 `n` 번
    fn rounds(s: &mut Sound, n: u32) {
        for _ in 0..n {
            s.advance(16 * 34);
        }
    }

    #[test]
    fn glu_latch_and_auto_increment() {
        let mut s = ready();
        s.write(0, 0x60);
        s.write(3, 0);
        s.write(2, 0x7F);
        s.read(1);
        // 첫 읽기는 앞의 것, 그다음부터 $7F, $80 ...
        assert_eq!([s.read(1), s.read(1)], [0xFF, 0x01]);
        assert_eq!((s.read(2), s.read(3)), (0x82, 0));
        s.write(0, 0);
        assert_eq!(get(&mut s, 0xE1), 62);
    }

    /// 높이: 표본율 26320 Hz × 512 / 2^17 = 102.8 Hz, 크기와 직류
    #[test]
    fn free_run_pitch() {
        let mut s = ready();
        start(&mut s, 0, 512, 0);
        let mut wave = Vec::new();
        for _ in 0..120 {
            s.begin();
            for _ in 0..238_944 / 14 {
                s.advance(14);
            }
            wave.extend_from_slice(s.samples());
        }
        let secs = wave.len() as f64 / 48_000.0;
        assert!((secs - 120.0 * 238_944.0 / 14_318_181.8).abs() < 0.001, "{secs}");
        let ups = wave.windows(2).filter(|w| w[0] < 0 && w[1] >= 0).count() as f64 / secs;
        assert!((ups - 102.8).abs() < 1.0, "{ups}");
        let (lo, hi) = (*wave.iter().min().unwrap(), *wave.iter().max().unwrap());
        assert_eq!((lo, hi), (-8096, 8096));
    }

    #[test]
    fn one_shot_stops_with_interrupt() {
        let mut s = ready();
        // 바퀴마다 표를 한 칸씩: 256 바퀴에 끝
        start(&mut s, 3, 512, ONE_SHOT << 1 | IRQ);
        rounds(&mut s, 255);
        assert!(!s.irq());
        rounds(&mut s, 2);
        assert!(s.irq());
        assert_eq!(get(&mut s, 0xA3) & HALT, HALT);
        // 비트 7 = 0 이고 번호 3. 읽으면 지워진다
        s.write(2, 0xE0);
        s.read(1);
        assert!(!s.irq());
        assert_eq!(s.read(1), 0x41 | 3 << 1);
        assert_eq!(s.read(1), 0xC1 | 3 << 1);
    }

    #[test]
    fn swap_alternates_and_zero_halts() {
        let mut s = ready();
        start(&mut s, 5, 512, SWAP << 1 | HALT);
        start(&mut s, 4, 512, SWAP << 1);
        let halted = |s: &mut Sound| [get(s, 0xA4) & HALT, get(s, 0xA5) & HALT];
        rounds(&mut s, 100);
        assert_eq!(halted(&mut s), [0, 1]);
        rounds(&mut s, 200);
        assert_eq!(halted(&mut s), [1, 0]);
        rounds(&mut s, 256);
        assert_eq!(halted(&mut s), [0, 1]);
        // 자료 0 을 만나면 자유 모드도 멈춘다
        start(&mut s, 8, 512, 0);
        s.doc.ram[10] = 0;
        rounds(&mut s, 5);
        assert_eq!(get(&mut s, 0xA8) & HALT, 0);
        rounds(&mut s, 10);
        assert_eq!(get(&mut s, 0xA8) & HALT, 1);
    }

    #[test]
    fn am_sets_next_volume_and_sync_resets_partner() {
        let mut s = ready();
        start(&mut s, 2, 0, 0);
        start(&mut s, 1, 0, SYNC_AM << 1);
        s.doc.ram[0] = 0x55;
        rounds(&mut s, 2);
        assert_eq!(get(&mut s, 0x42), 0x55);
        // 짝수의 동기: 한 바퀴를 돌면 홀수 짝의 자리도 처음으로
        start(&mut s, 7, 300, 0);
        start(&mut s, 6, 512, SYNC_AM << 1);
        rounds(&mut s, 255);
        assert!(s.doc.osc[7].acc > 1000);
        rounds(&mut s, 2);
        assert!(s.doc.osc[7].acc < 1000);
    }

    #[test]
    fn speaker_follows_volume() {
        for (volume, high) in [(0, 0), (15, SPEAKER as i16), (5, SPEAKER as i16 / 3)] {
            let mut s = Box::new(Sound::new());
            s.write(0, volume);
            s.click();
            s.advance(3000);
            assert_eq!(s.samples()[5], high);
        }
    }
}
