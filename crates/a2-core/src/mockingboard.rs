// made in Kim.T.W. 수정일 : 2026-12-29
//! Mockingboard: 6522 VIA 두 개와 AY-3-8913 두 개. X86APPLEII 2.9.11 `src/mockingboard.c` 의 짜임을 옮기되,
//! AY 부분(잡음·엔벨로프·음량)은 그 파일이 참고한 다른 에뮬레이터의 표 대신 칩 자료표대로 새로 썼다.
//!
//! `$Cn00~7F` = VIA 1, `$Cn80~FF` = VIA 2 (레지스터 = 주소 & 15). 포트 A = 자료, 포트 B = 비트 0 BC1, 1 BDIR, 2 /RESET.
//!
//! Phasor(Applied Engineering)도 여기: AY 가 넷이고 `$C0nX` 의 비트 0 으로 모드를 고른다 (0 = Mockingboard 호환, 1 = Phasor).
//! Phasor 모드: `$Cn10` 비트 = VIA 1, `$Cn80` 비트 = VIA 2 (둘 다도 됨), 포트 B 의 비트 3·4 (0 = 고름)가 VIA 마다 AY 둘 중 어느 것인지, AY 시계는 두 배.
//! (동작은 MAME `a2mockingboard.cpp`(BSD-3)를 읽고 새로 씀)
//!
//! 소리는 레지스터가 바뀔 때마다 그 시각까지 미리 그려서 프레임 안의 때가 맞는다.

use crate::state::{Reader, Writer};

/// 48 kHz 표본 하나 (사이클 × 65536)
const SAMPLE_FX: i64 = 1_393_298;
/// AY 의 한 걸음 = 8 사이클
const TICK_FX: i64 = 8 << 16;
const MAX_SAMPLES: usize = 1024;

/// 음량 16단계: 한 단계에 √2 배(3 dB), 0 은 소리 없음
const LEVEL: [u16; 16] = [0, 2, 3, 4, 6, 8, 11, 16, 23, 32, 45, 64, 90, 128, 180, 255];
/// 레지스터에서 쓰는 비트
const MASK: [u8; 16] = [0xFF, 0x0F, 0xFF, 0x0F, 0xFF, 0x0F, 0x1F, 0xFF, 0x1F, 0x1F, 0x1F, 0xFF, 0xFF, 0x0F, 0xFF, 0xFF];

#[derive(Clone, Copy)]
struct Ay {
    reg: [u8; 16],
    addr: u8,
    tone: [u16; 3],
    out: [bool; 3],
    noise: u8,
    lfsr: u32,
    env: u32,
    /// 엔벨로프의 걸음 0~31 (16 부터는 둘째 바퀴), 끝나면 그 자리에 멈춤
    step: u8,
}

impl Ay {
    const fn new() -> Self {
        let mut reg = [0; 16];
        reg[7] = 0xFF; // 모두 끔
        Self { reg, addr: 0, tone: [0; 3], out: [false; 3], noise: 0, lfsr: 1, env: 0, step: 0 }
    }

    fn write(&mut self, v: u8) {
        let r = usize::from(self.addr & 15);
        self.reg[r] = v & MASK[r];
        if r == 13 {
            (self.env, self.step) = (0, 0);
        }
    }

    fn period(&self, lo: usize) -> u16 {
        u16::from_le_bytes([self.reg[lo], self.reg[lo + 1]]).max(1)
    }

    /// 지금 엔벨로프 음량. 모양 비트: 3 계속, 2 올라감, 1 번갈아, 0 멈춤
    fn envelope(&self) -> u8 {
        let shape = self.reg[13];
        let (up, second) = (shape & 4 != 0, self.step >= 16);
        let ramp = |up: bool| if up { self.step & 15 } else { 15 - (self.step & 15) };
        if !second {
            return ramp(up);
        }
        match (shape & 8 != 0, shape & 1 != 0, shape & 2 != 0) {
            (false, ..) => 0,
            (true, true, alternate) => if up != alternate { 15 } else { 0 },
            (true, false, alternate) => ramp(up != alternate),
        }
    }

    fn tick(&mut self) {
        for ch in 0..3 {
            self.tone[ch] += 1;
            if self.tone[ch] >= self.period(ch * 2) {
                (self.tone[ch], self.out[ch]) = (0, !self.out[ch]);
            }
        }
        self.noise += 1;
        if self.noise >= (self.reg[6] & 31).max(1) * 2 {
            self.noise = 0;
            // 17비트 되먹임 (탭 0·3)
            self.lfsr = self.lfsr >> 1 | ((self.lfsr ^ self.lfsr >> 3) & 1) << 16;
        }
        self.env += 1;
        if self.env >= u32::from(self.period(11)) * 2 {
            self.env = 0;
            self.step = if self.step == 31 { if self.reg[13] & 9 == 8 { 0 } else { 31 } } else { self.step + 1 };
        }
    }

    /// 세 채널의 합 (0~765)
    fn level(&self) -> u32 {
        let (mix, noise) = (self.reg[7], self.lfsr & 1 != 0);
        (0..3)
            .filter(|&ch| (self.out[ch] || mix >> ch & 1 != 0) && (noise || mix >> (ch + 3) & 1 != 0))
            .map(|ch| {
                let v = self.reg[8 + ch];
                u32::from(LEVEL[usize::from(if v & 0x10 != 0 { self.envelope() } else { v & 15 })])
            })
            .sum()
    }
}

#[derive(Clone, Copy)]
struct Via {
    ora: u8,
    orb: u8,
    ddra: u8,
    ddrb: u8,
    sr: u8,
    acr: u8,
    pcr: u8,
    ifr: u8,
    ier: u8,
    latch1: u16,
    latch2: u8,
    /// 인터럽트까지 남은 사이클
    left1: i64,
    left2: i64,
    /// 한 번만 우는 타이머가 아직 울 수 있음
    armed1: bool,
    armed2: bool,
    last: u64,
}

const T1: u8 = 0x40;
const T2: u8 = 0x20;

impl Via {
    const fn new(now: u64) -> Self {
        Self { ora: 0, orb: 0, ddra: 0, ddrb: 0, sr: 0, acr: 0, pcr: 0, ifr: 0, ier: 0, latch1: 0xFFFF, latch2: 0xFF, left1: 0x10000, left2: 0x10000, armed1: false, armed2: false, last: now }
    }

    fn free_run(&self) -> bool {
        self.acr & 0x40 != 0
    }

    fn advance(&mut self, now: u64) {
        let dt = now.saturating_sub(self.last) as i64;
        self.last = now;
        self.left1 -= dt;
        while self.left1 <= 0 {
            if self.armed1 {
                self.ifr |= T1;
            }
            if self.free_run() {
                self.left1 += i64::from(self.latch1) + 2;
            } else {
                self.armed1 = false;
                self.left1 += 0x10000;
            }
        }
        self.left2 -= dt;
        while self.left2 <= 0 {
            if self.armed2 {
                self.ifr |= T2;
            }
            self.armed2 = false;
            self.left2 += 0x10000;
        }
    }

    fn irq(&self) -> bool {
        self.ifr & self.ier & 0x7F != 0
    }

    /// 타이머의 지금 값: 인터럽트가 나는 사이클에 $FFFF
    fn count(left: i64) -> [u8; 2] {
        ((left - 1) as u16).to_le_bytes()
    }

    fn count1(&self) -> [u8; 2] {
        if self.free_run() && self.left1 == i64::from(self.latch1) + 2 { [0xFF; 2] } else { Self::count(self.left1) }
    }

    fn read(&mut self, reg: u8) -> u8 {
        match reg {
            // 아무것도 안 물린 입력 핀은 1
            0 => self.orb & self.ddrb | !self.ddrb,
            1 | 15 => self.ora & self.ddra | !self.ddra,
            2 => self.ddrb,
            3 => self.ddra,
            4 => {
                self.ifr &= !T1;
                self.count1()[0]
            }
            5 => self.count1()[1],
            6 => self.latch1 as u8,
            7 => (self.latch1 >> 8) as u8,
            8 => {
                self.ifr &= !T2;
                Self::count(self.left2)[0]
            }
            9 => Self::count(self.left2)[1],
            10 => self.sr,
            11 => self.acr,
            12 => self.pcr,
            13 => self.ifr & 0x7F | u8::from(self.irq()) << 7,
            _ => self.ier | 0x80,
        }
    }

    fn write(&mut self, reg: u8, v: u8) {
        match reg {
            0 => self.orb = v,
            1 | 15 => self.ora = v,
            2 => self.ddrb = v,
            3 => self.ddra = v,
            4 | 6 => self.latch1 = self.latch1 & 0xFF00 | u16::from(v),
            5 | 7 => {
                self.latch1 = self.latch1 & 0xFF | u16::from(v) << 8;
                self.ifr &= !T1;
                if reg == 5 {
                    (self.left1, self.armed1) = (i64::from(self.latch1) + 2, true);
                }
            }
            8 => self.latch2 = v,
            9 => {
                self.ifr &= !T2;
                (self.left2, self.armed2) = (i64::from(u16::from_le_bytes([self.latch2, v])) + 2, true);
            }
            10 => self.sr = v,
            11 => self.acr = v,
            12 => self.pcr = v,
            13 => self.ifr &= !(v & 0x7F),
            _ if v & 0x80 != 0 => self.ier |= v & 0x7F,
            _ => self.ier &= !v,
        }
    }
}

pub(crate) struct Mockingboard {
    via: [Via; 2],
    /// Mockingboard 는 앞의 둘(VIA 마다 하나), Phasor 는 넷(VIA 마다 둘)
    ay: [Ay; 4],
    /// 이 판이 Phasor 인지 (슬롯이 알려 줌), 그리고 Phasor 모드인지
    phasor: bool,
    native: bool,
    /// 다음 표본의 시작 (프레임 시작 기준, 사이클 × 65536) 과 AY 걸음의 나머지
    at: i64,
    rest: i64,
    buf: [i16; MAX_SAMPLES],
    n: usize,
    /// 직류 걸러내기: 지난 입력과 출력
    dc: (i32, i32),
}

impl Mockingboard {
    pub const STATE: usize = 2 * 48 + 2 * 48 + 16;
    /// Phasor 가 더 남기는 것: AY 둘과 모드
    pub const PHASOR_STATE: usize = 2 * 48 + 1;

    pub const fn new() -> Self {
        Self { via: [Via::new(0); 2], ay: [Ay::new(); 4], phasor: false, native: false, at: 0, rest: 0, buf: [0; MAX_SAMPLES], n: 0, dc: (0, 0) }
    }

    /// 리셋 선
    pub fn reset(&mut self, now: u64) {
        (self.via, self.ay, self.dc) = ([Via::new(now); 2], [Ay::new(); 4], (0, 0));
        self.native = false;
    }

    /// 이 판의 종류 (슬롯에 꽂힌 것)
    pub fn set_phasor(&mut self, phasor: bool) {
        self.phasor = phasor;
        self.native &= phasor;
    }

    /// Phasor 의 `$C0nX`: 모드를 고른다
    pub fn mode(&mut self, lo: u8, now: u64, frame: u64) {
        let native = lo & 1 != 0;
        if self.phasor && native != self.native {
            // 바뀌기 전의 소리를 이 시각까지
            self.render(((now - frame) << 16) as i64);
            self.native = native;
        }
    }

    /// VIA `n` 이 포트 B 로 고른 AY 들
    fn chips(&self, n: usize, orb: u8) -> [bool; 4] {
        let mut on = [false; 4];
        if self.native {
            (on[2 * n], on[2 * n + 1]) = (orb & 0x08 == 0, orb & 0x10 == 0);
        } else {
            // Phasor 의 호환 모드는 VIA 마다 첫째 AY
            on[if self.phasor { 2 * n } else { n }] = true;
        }
        on
    }

    /// `$CnXX` 가 닿는 VIA
    fn vias(&self, lo: u8) -> [bool; 2] {
        if !self.native {
            return [lo < 0x80, lo >= 0x80];
        }
        let decoded = lo & 0x60 == 0;
        [decoded && lo & 0x10 != 0, decoded && lo & 0x80 != 0]
    }

    /// 프레임 시작: 표본을 스피커와 같은 자리에서 시작한다
    pub fn begin(&mut self, first_sample: i64) {
        (self.at, self.n) = (first_sample, 0);
    }

    /// 프레임 시작 기준 `until`(× 65536) 까지 그린다
    fn render(&mut self, until: i64) {
        while self.at + SAMPLE_FX <= until && self.n < MAX_SAMPLES {
            self.at += SAMPLE_FX;
            self.rest += SAMPLE_FX;
            let (mut sum, mut steps) = (0, 0);
            // 소리를 내는 AY 와 시계 배수
            let (used, clock): (&[usize], u32) = match (self.phasor, self.native) {
                (false, _) => (&[0, 1], 1),
                (true, false) => (&[0, 2], 1),
                (true, true) => (&[0, 1, 2, 3], 2),
            };
            while self.rest >= TICK_FX {
                self.rest -= TICK_FX;
                for _ in 0..clock {
                    for &i in used {
                        self.ay[i].tick();
                        sum += self.ay[i].level();
                    }
                    steps += 1;
                }
            }
            let x = (sum * 16 / steps.max(1)) as i32;
            let y = x - self.dc.0 + self.dc.1 - (self.dc.1 >> 8);
            self.dc = (x, y);
            self.buf[self.n] = y.clamp(-16000, 16000) as i16;
            self.n += 1;
        }
    }

    /// 프레임 끝까지 그려 스피커 소리에 더한다
    pub fn mix(&mut self, end: i64, out: &mut [i16]) {
        self.render(end);
        for (o, &s) in out.iter_mut().zip(&self.buf[..self.n]) {
            *o = o.saturating_add(s);
        }
    }

    /// 인터럽트 선
    pub fn irq(&mut self, now: u64) -> bool {
        for v in &mut self.via {
            v.advance(now);
        }
        self.via.iter().any(Via::irq)
    }

    pub fn read(&mut self, lo: u8, now: u64) -> u8 {
        let on = self.vias(lo);
        let mut got = 0;
        for n in 0..2 {
            if on[n] {
                got |= self.read_via(n, lo & 15, now);
            }
        }
        got
    }

    fn read_via(&mut self, n: usize, reg: u8, now: u64) -> u8 {
        self.via[n].advance(now);
        let (orb, ora, ddra) = (self.via[n].orb, self.via[n].ora, self.via[n].ddra);
        // 제어 = 읽기(BC1 만)이고 포트 A 가 입력이면 AY 가 자료를 낸다
        if matches!(reg, 1 | 15) && orb & 7 == 5 {
            let chips = self.chips(n, orb);
            if let Some(a) = (0..4).rev().find(|&i| chips[i]).map(|i| &self.ay[i]) {
                return ora & ddra | a.reg[usize::from(a.addr & 15)] & !ddra;
            }
        }
        self.via[n].read(reg)
    }

    /// `frame` = 이 프레임이 시작된 사이클
    pub fn write(&mut self, lo: u8, v: u8, now: u64, frame: u64) {
        let on = self.vias(lo);
        for n in 0..2 {
            if on[n] {
                self.write_via(n, lo & 15, v, now, frame);
            }
        }
    }

    fn write_via(&mut self, n: usize, reg: u8, v: u8, now: u64, frame: u64) {
        self.via[n].advance(now);
        self.via[n].write(reg, v);
        if reg != 0 {
            return;
        }
        // 바뀌기 전의 소리를 이 시각까지
        self.render(((now - frame) << 16) as i64);
        let data = self.via[n].ora;
        // 리셋 선은 고른 것과 상관없이 그 VIA 의 AY 모두
        let chips = if v & 4 == 0 && self.native { self.chips(n, 0) } else { self.chips(n, v) };
        for (a, _) in self.ay.iter_mut().zip(chips).filter(|x| x.1) {
            match v & 7 {
                0..4 => *a = Ay::new(),
                6 => a.write(data),
                // 위 4비트가 0 이 아니면 이 칩이 아니다
                7 => a.addr = data & 15,
                _ => {}
            }
        }
    }

    pub fn write_state(&self, w: &mut Writer<'_>) {
        for v in &self.via {
            w.bytes(&[v.ora, v.orb, v.ddra, v.ddrb, v.sr, v.acr, v.pcr, v.ifr, v.ier, v.latch2, u8::from(v.armed1), u8::from(v.armed2)]);
            w.u16(v.latch1);
            w.u16(0);
            w.u64(v.left1 as u64);
            w.u64(v.left2 as u64);
            w.u64(v.last);
            w.u64(0);
        }
        for a in &self.ay[..2] {
            write_ay(a, w);
        }
        w.u64(self.rest as u64);
        w.u32(self.dc.0 as u32);
        w.u32(self.dc.1 as u32);
        if self.phasor {
            self.ay[2..].iter().for_each(|a| write_ay(a, w));
            w.flag(self.native);
        }
    }

    pub fn read_state(&mut self, r: &mut Reader<'_>, now: u64) {
        for v in &mut self.via {
            for b in [&mut v.ora, &mut v.orb, &mut v.ddra, &mut v.ddrb, &mut v.sr, &mut v.acr, &mut v.pcr, &mut v.ifr, &mut v.ier, &mut v.latch2] {
                *b = r.u8();
            }
            (v.armed1, v.armed2) = (r.flag(), r.flag());
            v.latch1 = r.u16();
            r.u16();
            v.left1 = (r.u64() as i64).clamp(1, 0x10001);
            v.left2 = (r.u64() as i64).clamp(1, 0x10001);
            v.last = r.u64().clamp(now.saturating_sub(0x10000), now);
            r.u64();
        }
        for a in &mut self.ay[..2] {
            read_ay(a, r);
        }
        self.rest = (r.u64() as i64).clamp(0, TICK_FX);
        self.dc = ((r.u32() as i32).clamp(0, 30000), (r.u32() as i32).clamp(-60000, 60000));
        if self.phasor {
            self.ay[2..].iter_mut().for_each(|a| read_ay(a, r));
            self.native = r.flag();
        }
    }
}

fn write_ay(a: &Ay, w: &mut Writer<'_>) {
    w.bytes(&a.reg);
    w.bytes(&[a.addr, a.noise, a.step]);
    for (t, o) in a.tone.iter().zip(a.out) {
        w.u16(*t);
        w.flag(o);
    }
    w.u32(a.lfsr);
    w.u32(a.env);
    w.bytes(&[0; 12]);
}

fn read_ay(a: &mut Ay, r: &mut Reader<'_>) {
    r.bytes(&mut a.reg);
    (a.addr, a.noise, a.step) = (r.u8() & 15, r.u8().min(62), r.u8().min(31));
    for (t, o) in a.tone.iter_mut().zip(&mut a.out) {
        (*t, *o) = (r.u16().min(0xFFF), r.flag());
    }
    a.lfsr = (r.u32() & 0x1FFFF).max(1);
    a.env = r.u32().min(0x20000);
    r.bytes(&mut [0; 12]);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn psg(m: &mut Mockingboard, reg: u8, v: u8) {
        for (port, data) in [(1, reg), (0, 7), (0, 4), (1, v), (0, 6), (0, 4)] {
            m.write(port, data, 0, 0);
        }
    }

    /// 엔벨로프 모양 (자료표의 그림): 두 바퀴 동안의 음량
    #[test]
    fn envelope_shapes() {
        let run = |shape: u8| {
            let mut a = Ay::new();
            (a.reg[11], a.addr) = (1, 13);
            a.write(shape);
            let mut got = [0; 48];
            for g in &mut got {
                *g = a.envelope();
                a.tick();
                a.tick();
            }
            got
        };
        let (down, up) = (|i: usize| 15 - (i % 16) as u8, |i: usize| (i % 16) as u8);
        for i in 0..48 {
            let first = i < 16;
            let odd = i / 16 % 2 == 1;
            assert_eq!(run(0)[i], if first { down(i) } else { 0 }, "{i}");
            assert_eq!(run(4)[i], if first { up(i) } else { 0 }, "{i}");
            assert_eq!(run(8)[i], down(i), "{i}");
            assert_eq!(run(10)[i], if odd { up(i) } else { down(i) }, "{i}");
            assert_eq!(run(11)[i], if first { down(i) } else { 15 }, "{i}");
            assert_eq!(run(12)[i], up(i), "{i}");
            assert_eq!(run(13)[i], if first { up(i) } else { 15 }, "{i}");
            assert_eq!(run(14)[i], if odd { down(i) } else { up(i) }, "{i}");
            assert_eq!(run(15)[i], if first { up(i) } else { 0 }, "{i}");
        }
    }

    #[test]
    fn timer_one_counts_and_interrupts() {
        let mut m = Mockingboard::new();
        m.write(0x0B, 0x40, 0, 0);
        m.write(0x0E, 0xC0, 0, 0);
        m.write(0x04, 10, 0, 0);
        m.write(0x05, 0, 100, 0);
        // 쓴 다음 사이클에 래치 값, 래치 + 2 사이클 뒤 인터럽트, 그때부터 되풀이
        assert_eq!(m.read(0x05, 101), 0);
        assert_eq!(m.via[0].count1()[0], 10);
        assert!(!m.irq(111) && m.irq(112));
        assert_eq!(m.read(0x04, 113), 10, "읽으면 요청이 내려간다");
        assert!(!m.irq(123) && m.irq(124));
        // 한 번만: 다시 쓰기 전에는 울지 않는다
        m.write(0x0B, 0, 200, 0);
        m.write(0x05, 0, 200, 0);
        assert!(m.irq(212));
        m.write(0x0D, 0x7F, 213, 0);
        assert!(!m.irq(80_000));
    }

    /// 톤 A 주기 $100 → 시계 / 16 / 256 ≈ 249 Hz
    #[test]
    fn tone_has_the_right_pitch() {
        let mut m = Mockingboard::new();
        for (r, v) in [(1, 1), (7, 0x3E), (8, 15)] {
            psg(&mut m, r, v);
        }
        let mut crossings = 0;
        let mut last = 0i16;
        for _ in 0..60 {
            m.begin(0);
            let mut out = [0i16; 800];
            m.mix(SAMPLE_FX * 800, &mut out);
            for v in out {
                if v > 0 && last <= 0 {
                    crossings += 1;
                }
                last = v;
            }
        }
        assert!((247..=251).contains(&crossings), "{crossings}");
    }

    /// Phasor: 모드 전환, VIA 둘을 한꺼번에, AY 넷
    #[test]
    fn phasor_native_mode() {
        let mut m = Mockingboard::new();
        m.set_phasor(true);
        // 호환 모드: VIA 2 는 셋째 AY
        for (port, data) in [(0x81, 8), (0x80, 7), (0x80, 4), (0x81, 9), (0x80, 6)] {
            m.write(port, data, 0, 0);
        }
        assert_eq!((m.ay[2].reg[8], m.ay[1].reg[8]), (9, 0));
        m.mode(1, 0, 0);
        // $Cn10 = VIA 1. 비트 3 = 1, 4 = 0 이면 둘째 AY 만
        for (port, data) in [(0x11, 8), (0x10, 0x0F), (0x10, 0x0C), (0x11, 5), (0x10, 0x0E)] {
            m.write(port, data, 0, 0);
        }
        assert_eq!((m.ay[0].reg[8], m.ay[1].reg[8]), (0, 5));
        // $Cn00 은 Phasor 모드에서 아무 VIA 도 아니다
        m.write(0x01, 0x77, 0, 0);
        assert_eq!(m.via[0].ora, 5);
        // $Cn90 = 둘 다
        m.write(0x91, 0x33, 0, 0);
        assert_eq!((m.via[0].ora, m.via[1].ora), (0x33, 0x33));
        m.reset(0);
        assert!(!m.native);
    }

    #[test]
    fn state_round_trip() {
        let mut m = Mockingboard::new();
        for (r, v) in [(0, 0x34), (1, 2), (7, 0x36), (8, 0x1F), (11, 9), (13, 14)] {
            psg(&mut m, r, v);
        }
        m.write(0x05, 3, 500, 0);
        m.irq(900);
        m.mix(SAMPLE_FX * 50, &mut [0; 50]);
        let mut a = [0; Mockingboard::STATE];
        m.write_state(&mut Writer::new(&mut a));
        let mut n = Mockingboard::new();
        n.read_state(&mut Reader::new(&a), 900);
        let mut b = [0; Mockingboard::STATE];
        n.write_state(&mut Writer::new(&mut b));
        assert_eq!(a, b);
    }
}
