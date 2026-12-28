// made in Kim.T.W. 수정일 : 2026-12-27
//! Laser 128 계열 (VTech): //e Enhanced 처럼 동작하는 본체에 //c 의 장치를 슬롯 자리마다 붙박이로 넣은 기계.
//! ROM 을 풀어 읽은 것과 MAME `apple2e.cpp`·`laser128.cpp` (BSD-3) 의 동작을 참고했고, 둘이 다르면 펌웨어를 따랐다.
//!
//! ROM 32 KB: 앞 16 KB = 내장 ROM ($C100~$FFFF, INTCXROM 을 따름), 뒤 16 KB = 슬롯 ROM.
//!   $4n00 = `$Cn00` (슬롯 1 은 직렬 프린터일 때 $5100). `$C800~$CFFF` 는 마지막에 건드린 슬롯의 것:
//!   1 = $4800, 2 = $5800, 5 = $5000, 6 = $7800 (초기판 $6800), 7 = RAM 1 KB + $6000 부터 1 KB 뱅크 8개.
//!
//! 붙박이: 1·2 직렬, 4 마우스 (`$C0C0~$C0CF`), 5 확장 RAM (`$C0D0~$C0D3`), 6 Disk II (IWM), 7 3.5 컨트롤러 (EX/2).
//! EX·EX/2: `$C074` 비트 7·6 = CPU 속도 (2 = 2.38 MHz, 3 = 3.58 MHz). 드라이브 모터를 켜면 1 MHz.
//! EX/2: `$C078` = 시계 칩 (Oki M6242).

use crate::machine::System;
use crate::state::{Reader, Writer};

/// 확장 RAM 1 MB
pub(crate) const RAM: usize = 0x10_0000;
/// 상태에 더해지는 크기 (확장 RAM 빼고)
pub(crate) const STATE: usize = 32 + 0x400;
/// 14.318 MHz 로 잰 CPU 한 사이클: 1 MHz, 2.38 MHz, 3.58 MHz
const SLOW: u8 = 14;
const MEDIUM: u8 = 6;
const FAST: u8 = 4;
/// 슬롯 1·2·6 을 건드리면 잠시 1 MHz (MAME 의 52 ms). 1 MHz 사이클
const SLOW_SLOTS: u8 = 0b0100_0110;
const SLOW_TIME: u64 = 53_065;
/// 스피커를 건드려도 잠시 1 MHz (시간은 //c+ 와 같은 5 ms 로 둠). MAME 에는 없지만 펌웨어의 벨이 그렇게 짜여 있다:
/// 3.58 MHz 일 때 기다리는 고리가 더 짧아서, 그대로 빠르게 돌면 936 Hz 대신 5,100 Hz 가 된다
const SLOW_SPEAKER: u64 = 5_102;

/// ROM 내용으로 가린 기종. 둘째 값 = 초기판 (확장 RAM 이 없고 슬롯 6 ROM 자리가 다름)
pub fn identify(rom: &[u8]) -> Option<(System, bool)> {
    if rom.len() != 0x8000 || rom[0x3BB3] != 0x06 || rom[0x3BC0] != 0xE0 {
        return None;
    }
    let find = |area: core::ops::Range<usize>, word: &[u8]| rom[area.clone()].windows(word.len()).position(|w| w.iter().zip(word).all(|(a, b)| a & 0x7F == *b)).map(|i| area.start + i);
    let Some(at) = find(0xC00..0x1000, b"LASER 128") else {
        // 1986년의 첫 판들은 판 글자가 없다
        return find(0x3500..0x3700, b"VIDEO TECHNOLOGY").map(|_| (System::Laser, true));
    };
    if rom[at + 9..at + 13].iter().zip(b"EX/2").all(|(a, b)| a & 0x7F == *b) {
        return Some((System::LaserEx2, false));
    }
    // "ROM Version 4.3": 3 = 초기판, 4.1~4.3 = 128, 4.5·6.0 = 128EX
    let version = find(at..at + 40, b"Version ")? + 8;
    let digit = |i: usize| (rom[version + i] & 0x7F).wrapping_sub(b'0');
    match (digit(0), digit(2)) {
        (0..=3, _) => Some((System::Laser, true)),
        (4, 0..=4) => Some((System::Laser, false)),
        _ => Some((System::LaserEx, false)),
    }
}

/// 문자 ROM `VT27-0706-0` (8 KB) 의 둘째 2 KB = 미국 글자 (첫 2 KB 는 프랑스). 값이 Apple 것과 반대다
pub(crate) fn char_rom(image: &[u8; 0x2000]) -> [u8; 4096] {
    core::array::from_fn(|i| !image[0x800 + i % 0x800])
}

pub(crate) struct Laser {
    /// 초기판 (ROM 3.x 이하)
    pub orig: bool,
    /// `$C800~$CFFF` 를 차지한 슬롯 (0 = 없음)
    pub c8slot: u8,
    /// `$C0ED` 에 쓴 값: 비트 4~6 = 슬롯 7 ROM 뱅크, 2 = 3.5 드라이브 고르기
    pub udc: u8,
    pub speed: u8,
    pub fdc_on: bool,
    slow_until: u64,
    frac: u8,
    pub ram7: [u8; 0x400],
    pub ram: [u8; RAM],
    ptr: u32,
    pub clock: Clock,
}

impl Laser {
    pub(crate) const fn new() -> Self {
        Self { orig: false, c8slot: 0, udc: 0, speed: 0, fdc_on: false, slow_until: 0, frac: 0, ram7: [0; 0x400], ram: [0; RAM], ptr: 0, clock: Clock::new() }
    }

    pub(crate) fn reset(&mut self) {
        (self.c8slot, self.udc, self.speed, self.fdc_on, self.slow_until) = (0, 0, 0, false, 0);
    }

    pub(crate) fn power_on(&mut self) {
        self.reset();
        (self.frac, self.ptr) = (0, 0);
        self.ram7.fill(0);
        self.ram.fill(0);
    }

    /// 버스 접근 하나에 1 MHz 시계를 올릴지
    pub(crate) fn tick(&mut self, now: u64) -> bool {
        self.frac += match self.speed >> 6 {
            _ if self.fdc_on || now < self.slow_until => SLOW,
            2 => MEDIUM,
            3 => FAST,
            _ => SLOW,
        };
        let up = self.frac >= SLOW;
        if up {
            self.frac -= SLOW;
        }
        up
    }

    /// 슬롯을 건드림
    pub(crate) fn touch(&mut self, slot: u8, now: u64) {
        if SLOW_SLOTS & (1 << slot) != 0 {
            self.slow_until = now + SLOW_TIME;
        }
    }

    pub(crate) fn touch_speaker(&mut self, now: u64) {
        self.slow_until = self.slow_until.max(now + SLOW_SPEAKER);
    }

    /// 슬롯 `n` 이 본체에 붙어 있는지 (바깥 확장 슬롯은 7 로 고른 것으로 본다)
    pub(crate) fn builtin(&self, system: System, n: u8) -> bool {
        match n {
            5 => !self.orig,
            7 => system == System::LaserEx2,
            _ => true,
        }
    }

    /// 슬롯 쪽 `$C100~$CFFF` 읽기. `rom` = ROM 뒤 16 KB. 붙박이가 아니면 `None`
    pub(crate) fn slot_rom(&self, rom: &[u8; 0x4000], a: u16) -> Option<u8> {
        let low = usize::from(a & 0x7FF);
        let at = match a {
            // 슬롯 1 은 직렬 프린터 펌웨어
            0xC100..0xC200 => 0x1100 + (low & 0xFF),
            0xC200..0xC800 => usize::from(a - 0xC000),
            _ => match self.c8slot {
                1 => 0x0800 + low,
                2 => 0x1800 + low,
                5 => 0x1000 + low,
                6 => if self.orig { 0x2800 + low } else { 0x3800 + low },
                7 if low < 0x400 => return Some(self.ram7[low]),
                7 => 0x2000 + usize::from(self.udc >> 4 & 7) * 0x400 + (low & 0x3FF),
                _ => return None,
            },
        };
        Some(rom[at])
    }

    /// 확장 RAM 레지스터: 0~2 = 주소, 3 = 자료 (읽고 쓸 때마다 다음 주소)
    pub(crate) fn ram_io(&mut self, reg: u8, write: bool, v: u8) -> u8 {
        let shift = reg * 8;
        if reg == 3 {
            let cell = &mut self.ram[self.ptr as usize % RAM];
            if write {
                *cell = v;
            }
            let value = *cell;
            self.ptr = (self.ptr + 1) & 0xFF_FFFF;
            return value;
        }
        if write {
            self.ptr = self.ptr & !(0xFF << shift) | u32::from(v) << shift;
        }
        (self.ptr >> shift) as u8 | if reg == 2 { 0xF0 } else { 0 }
    }

    /// [`STATE`] 바이트, 초기판이 아니면 확장 RAM 도. 시계는 넣지 않는다
    pub(crate) fn write_state(&self, w: &mut Writer<'_>) {
        w.flag(self.fdc_on);
        for v in [self.c8slot, self.udc, self.speed, self.frac] {
            w.u8(v);
        }
        w.u64(self.slow_until);
        w.u32(self.ptr);
        w.bytes(&[0; 15]);
        w.bytes(&self.ram7);
        if !self.orig {
            w.bytes(&self.ram);
        }
    }

    pub(crate) fn read_state(&mut self, r: &mut Reader<'_>) {
        self.fdc_on = r.flag();
        for v in [&mut self.c8slot, &mut self.udc, &mut self.speed, &mut self.frac] {
            *v = r.u8();
        }
        (self.c8slot, self.frac) = (self.c8slot & 7, self.frac.min(SLOW - 1));
        self.slow_until = r.u64();
        self.ptr = r.u32() & 0xFF_FFFF;
        r.bytes(&mut [0; 15]);
        r.bytes(&mut self.ram7);
        if !self.orig {
            r.bytes(&mut self.ram);
        }
    }
}

/// EX/2 의 시계 칩 M6242: 십진 숫자 하나씩 12개 (초·분·시·일·월·년의 1자리와 10자리), 요일, 제어 3개.
/// `$C078` 하나로 쓴다: 읽은 뒤의 첫 쓰기 = 번호, 다음 쓰기 = 값. 읽으면 고른 번호의 값
pub(crate) struct Clock {
    /// PC 시계 (1904-01-01 부터의 초, 현지 시각)
    now: i64,
    /// 펌웨어에서 맞춘 시각과 PC 시계의 차이
    offset: i64,
    reg: u8,
    /// 다음 쓰기는 번호가 아니라 값
    data: bool,
    control: [u8; 3],
    /// 숫자를 하나씩 바꾸는 가운데 아직 날짜가 안 되는 것
    editing: Option<[u8; 12]>,
}

const DAY: i64 = 86_400;

fn month_days(year: i64, month: i64) -> i64 {
    match month {
        2 => 28 + i64::from(year % 4 == 0),
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

impl Clock {
    const fn new() -> Self {
        Self { now: 0, offset: 0, reg: 0, data: false, control: [0, 0, 4], editing: None }
    }

    pub(crate) fn set_now(&mut self, seconds: i64) {
        self.now = seconds;
    }

    fn digits(&self) -> [u8; 12] {
        if let Some(d) = self.editing {
            return d;
        }
        let t = (self.now + self.offset).max(0);
        // 1904 는 윤년이라 4년 묶음으로 나뉜다 (2099년까지)
        let (mut days, s) = (t / DAY, t % DAY);
        let mut year = 1904 + days / 1461 * 4;
        days %= 1461;
        while days >= 365 + i64::from(year % 4 == 0) {
            days -= 365 + i64::from(year % 4 == 0);
            year += 1;
        }
        let mut month = 1;
        while days >= month_days(year, month) {
            days -= month_days(year, month);
            month += 1;
        }
        let fields = [s % 60, s / 60 % 60, s / 3600, days + 1, month, year % 100];
        core::array::from_fn(|i| (if i & 1 == 0 { fields[i / 2] % 10 } else { fields[i / 2] / 10 }) as u8)
    }

    /// 있는 날짜면 그 초
    fn seconds(d: &[u8; 12]) -> Option<i64> {
        let [s, mi, h, day, month, yy]: [i64; 6] = core::array::from_fn(|i| i64::from(d[i * 2]) + 10 * i64::from(d[i * 2 + 1]));
        let year = if yy < 40 { 2000 + yy } else { 1900 + yy };
        if d.iter().any(|&v| v > 9) || s > 59 || mi > 59 || h > 23 || !(1..=12).contains(&month) || !(1..=month_days(year, month)).contains(&day) {
            return None;
        }
        let days = (year - 1904) * 365 + (year - 1904 + 3) / 4 + (1..month).map(|m| month_days(year, m)).sum::<i64>() + day - 1;
        Some(days * DAY + h * 3600 + mi * 60 + s)
    }

    pub(crate) fn read(&mut self) -> u8 {
        self.data = false;
        match self.reg {
            n @ 0..12 => self.digits()[usize::from(n)],
            // 1904-01-01 은 금요일 (0 = 일요일)
            12 => (((self.now + self.offset).max(0) / DAY + 5) % 7) as u8,
            // 바쁨 비트(1)는 늘 0
            n => self.control[usize::from(n) - 13],
        }
    }

    pub(crate) fn write(&mut self, v: u8) {
        let v = v & 15;
        if !self.data {
            (self.reg, self.data) = (v, true);
            return;
        }
        self.data = false;
        match self.reg {
            n @ 0..12 => {
                let mut d = self.digits();
                // 시의 10자리에는 오전·오후 비트가 붙는다 (24시간제라 안 씀)
                d[usize::from(n)] = if n == 5 { v & 3 } else { v };
                self.editing = Some(d);
                if let Some(t) = Self::seconds(&d) {
                    (self.offset, self.editing) = (t - self.now, None);
                }
            }
            12 => {}
            13 => self.control[0] = v & 0x0D,
            n => self.control[usize::from(n) - 13] = v,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rom(text: &[u8]) -> [u8; 0x8000] {
        let mut r = [0xFF; 0x8000];
        (r[0x3BB3], r[0x3BC0]) = (6, 0xE0);
        for (d, s) in r[0xEAC..].iter_mut().zip(text) {
            *d = s | 0x80;
        }
        r
    }

    #[test]
    fn versions_pick_the_model() {
        let id = |t: &[u8]| identify(&rom(t));
        assert_eq!(id(b"LASER 128  ROM Version 3.3 "), Some((System::Laser, true)));
        assert_eq!(id(b"LASER 128  ROM Version 4.2 "), Some((System::Laser, false)));
        assert_eq!(id(b"LASER 128  ROM Version 4.5 "), Some((System::LaserEx, false)));
        assert_eq!(id(b"LASER 128EX/2  ROM Version 6.1"), Some((System::LaserEx2, false)));
        assert_eq!(id(b""), None);
        assert_eq!(identify(&rom(b"LASER 128  ROM Version 4.2 ")[..0x4000]), None);
    }

    #[test]
    fn clock_reads_and_sets() {
        let mut c = Clock::new();
        let get = |c: &mut Clock, n: u8| {
            c.read();
            c.write(n);
            c.read()
        };
        let set = |c: &mut Clock, n: u8, v: u8| {
            c.read();
            c.write(n);
            c.write(v);
        };
        // 2026-12-27 21:34:05 일요일
        let t = Clock::seconds(&[5, 0, 4, 3, 1, 2, 7, 2, 2, 1, 6, 2]).unwrap();
        // 1904 와 1970 의 차이 2,082,844,800 초
        assert_eq!(t - 2_082_844_800, 1_798_407_245);
        c.set_now(t);
        assert_eq!([0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12].map(|n| get(&mut c, n)), [5, 0, 4, 3, 1, 2, 7, 2, 2, 1, 6, 2, 0]);
        // 10자리부터 하나씩: 중간에 없는 날짜(31일 → 2월)를 거쳐도 끝은 맞는다
        for (n, v) in [(11, 2), (10, 4), (9, 0), (8, 2), (7, 2), (6, 9), (5, 0), (4, 8), (3, 0), (2, 1), (1, 3), (0, 0)] {
            set(&mut c, n, v);
        }
        assert_eq!([6, 7, 8, 9, 10, 11].map(|n| get(&mut c, n)), [9, 2, 2, 0, 4, 2]);
        c.set_now(t + DAY);
        assert_eq!([6, 7, 8, 9, 10, 11].map(|n| get(&mut c, n)), [1, 0, 3, 0, 4, 2]);
    }

    #[test]
    fn speeds() {
        extern crate std;
        let mut l = std::boxed::Box::new(Laser::new());
        let count = |l: &mut Laser, now| (0..1400).filter(|_| l.tick(now)).count();
        assert_eq!(count(&mut l, 0), 1400);
        l.speed = 0x80;
        assert_eq!(count(&mut l, 0), 600);
        l.speed = 0xC0;
        assert_eq!(count(&mut l, 0), 400);
        l.touch(6, 0);
        assert_eq!(count(&mut l, SLOW_TIME - 1), 1400);
        assert_eq!(count(&mut l, SLOW_TIME), 400);
        l.fdc_on = true;
        assert_eq!(count(&mut l, SLOW_TIME), 1400);
    }
    #[test]
    fn state_holds_expansion_ram() {
        extern crate std;
        std::thread::Builder::new()
            .stack_size(16 << 20)
            .spawn(|| {
                let mut m = std::boxed::Box::new(crate::machine::Machine::new());
                m.set_system(System::LaserEx2);
                assert!(m.load_rom(&rom(b"LASER 128EX/2  ROM Version 6.1")));
                m.power_on();
                let mut a = std::vec![0; crate::state::STATE_SIZE_LASER];
                assert_eq!(m.save_state(&mut a), Some(a.len()));
                assert!(m.load_state(&a).is_ok());
                let mut b = std::vec![0; a.len()];
                m.save_state(&mut b);
                assert!(a == b);
                // Laser 만의 것이 그대로 돌아오는지
                let mut l = std::boxed::Box::new(Laser::new());
                (l.ram[0x1_2345], l.ram7[9], l.speed, l.ptr, l.udc) = (0x5A, 7, 0xC0, 0x1_2345, 0x34);
                let mut out = std::vec![0; STATE + RAM];
                l.write_state(&mut Writer { out: &mut out, n: 0 });
                let mut back = std::boxed::Box::new(Laser::new());
                back.read_state(&mut Reader { data: &out });
                assert_eq!((back.ram[0x1_2345], back.ram7[9], back.speed, back.ptr, back.udc), (0x5A, 7, 0xC0, 0x1_2345, 0x34));
            })
            .unwrap()
            .join()
            .unwrap();
    }
}
