// made in Kim.T.W. 수정일 : 2026-12-27
//! 작은 카드 셋: S.A.M. 음성 DAC, Grappler+ 의 그림 인쇄, Passport 방식 MIDI (6840 타이머 + 6850 ACIA).
//! 펌웨어는 Apple 이나 카드 회사의 것이 아니다.

/// 48 kHz 표본 하나 (사이클 × 65536)
const SAMPLE_FX: i64 = 1_393_298;
const MAX_SAMPLES: usize = 1024;

/// S.A.M.: `$C0n0` 에 쓴 값이 그대로 8 비트 DAC 로 나간다
pub(crate) struct Sam {
    level: u8,
    at: i64,
    buf: [i16; MAX_SAMPLES],
    n: usize,
    /// 직류 걸러내기: 지난 입력과 출력
    dc: (i32, i32),
}

impl Sam {
    pub const fn new() -> Self {
        Self { level: 0x80, at: 0, buf: [0; MAX_SAMPLES], n: 0, dc: (0, 0) }
    }

    pub fn reset(&mut self) {
        (self.level, self.dc) = (0x80, (0, 0));
    }

    pub fn begin(&mut self, first_sample: i64) {
        (self.at, self.n) = (first_sample, 0);
    }

    fn render(&mut self, until: i64) {
        while self.at + SAMPLE_FX <= until && self.n < MAX_SAMPLES {
            self.at += SAMPLE_FX;
            let x = (i32::from(self.level) - 0x80) * 80;
            let y = x - self.dc.0 + self.dc.1 - (self.dc.1 >> 8);
            self.dc = (x, y);
            self.buf[self.n] = y.clamp(-16000, 16000) as i16;
            self.n += 1;
        }
    }

    /// `frame` = 이 프레임이 시작된 사이클
    pub fn write(&mut self, v: u8, now: u64, frame: u64) {
        self.render(((now - frame) << 16) as i64);
        self.level = v;
    }

    pub fn mix(&mut self, end: i64, out: &mut [i16]) {
        self.render(end);
        for (o, &s) in out.iter_mut().zip(&self.buf[..self.n]) {
            *o = o.saturating_add(s);
        }
    }
}

/// Grappler+ 의 명령: Ctrl-I `G` = 고해상도 1 쪽을 그림으로, Ctrl-I `H` = 2 쪽
#[derive(Default)]
pub(crate) struct Grappler {
    command: bool,
    dump: Option<bool>,
}

impl Grappler {
    /// 인쇄할 글자면 돌려준다 (명령은 삼킨다)
    pub fn put(&mut self, c: u8) -> Option<u8> {
        if core::mem::take(&mut self.command) {
            match c & 0x7F {
                b'G' | b'g' => self.dump = Some(false),
                b'H' | b'h' => self.dump = Some(true),
                _ => {}
            }
            return None;
        }
        if c & 0x7F == 0x09 {
            self.command = true;
            return None;
        }
        Some(c)
    }

    /// 그림 인쇄를 시켰으면 한 번만 (참 = 2 쪽)
    pub fn take_dump(&mut self) -> Option<bool> {
        self.dump.take()
    }
}

/// 6840 의 타이머 하나 (이어 도는 방식만)
#[derive(Clone, Copy, Default)]
struct Timer {
    control: u8,
    latch: u16,
    /// 다음에 0 을 지나는 사이클
    next: u64,
    flag: bool,
}

/// Passport 방식 MIDI: `$C0n0~7` = 6840, `$C0n8` = ACIA 제어·상태, `$C0n9` = 자료
pub(crate) struct Midi {
    timer: [Timer; 3],
    msb: u8,
    lsb: u8,
    /// 상태를 읽은 뒤 카운터를 읽으면 깃발을 지운다
    seen: u8,
    control: u8,
    rx: [u8; 256],
    rr: u8,
    rw: u8,
    tx: [u8; 1024],
    n: usize,
}

impl Midi {
    /// 상태 파일에 들어가는 크기: 타이머 셋 + 레지스터 넷
    pub(crate) const STATE: usize = 3 * 12 + 4;

    pub(crate) fn write_state(&self, w: &mut crate::state::Writer<'_>) {
        for t in &self.timer {
            w.u8(t.control);
            w.u16(t.latch);
            w.u64(t.next);
            w.u8(u8::from(t.flag));
        }
        for v in [self.msb, self.lsb, self.seen, self.control] {
            w.u8(v);
        }
    }

    pub(crate) fn read_state(&mut self, r: &mut crate::state::Reader<'_>) {
        for t in &mut self.timer {
            t.control = r.u8();
            t.latch = r.u16();
            t.next = r.u64();
            t.flag = r.u8() != 0;
        }
        for v in [&mut self.msb, &mut self.lsb, &mut self.seen, &mut self.control] {
            *v = r.u8();
        }
    }

    pub const fn new() -> Self {
        const T: Timer = Timer { control: 0, latch: 0xFFFF, next: 0, flag: false };
        Self { timer: [T; 3], msb: 0, lsb: 0, seen: 0, control: 0, rx: [0; 256], rr: 0, rw: 0, tx: [0; 1024], n: 0 }
    }

    pub fn reset(&mut self) {
        let (tx, n) = (self.tx, self.n);
        *self = Self::new();
        (self.tx, self.n) = (tx, n);
        self.timer[0].control = 1;
    }

    /// CR1 의 비트 0 = 모든 타이머 멈춤
    fn held(&self) -> bool {
        self.timer[0].control & 1 != 0
    }

    fn advance(&mut self, now: u64) {
        if self.held() {
            return;
        }
        for t in &mut self.timer {
            if t.next != 0 && now >= t.next {
                t.flag = true;
                let period = u64::from(t.latch) + 1;
                t.next += period * (1 + (now - t.next) / period);
            }
        }
    }

    fn flags(&self) -> u8 {
        let mut s = 0;
        for (i, t) in self.timer.iter().enumerate() {
            if t.flag {
                s |= 1 << i;
                if t.control & 0x40 != 0 {
                    s |= 0x80;
                }
            }
        }
        s
    }

    fn pending(&self) -> bool {
        self.rr != self.rw
    }

    fn acia_irq(&self) -> bool {
        self.control & 0x80 != 0 && self.pending() || self.control & 0x60 == 0x20
    }

    pub fn irq(&mut self, now: u64) -> bool {
        self.advance(now);
        self.flags() & 0x80 != 0 || self.acia_irq()
    }

    pub fn io(&mut self, reg: u8, write: bool, v: u8, now: u64) -> Option<u8> {
        self.advance(now);
        match (reg, write) {
            (0, true) => {
                let i = if self.timer[1].control & 1 != 0 { 0 } else { 2 };
                let was = self.held();
                self.timer[i].control = v;
                // 멈춤을 풀면 처음부터 센다
                if was && !self.held() {
                    for t in &mut self.timer {
                        t.next = now + u64::from(t.latch) + 1;
                    }
                }
            }
            (1, true) => self.timer[1].control = v,
            (2 | 4 | 6, true) => self.msb = v,
            (3 | 5 | 7, true) => {
                let t = &mut self.timer[usize::from(reg - 3) / 2];
                t.latch = u16::from_be_bytes([self.msb, v]);
                t.next = now + u64::from(t.latch) + 1;
                t.flag = false;
            }
            (1, false) => {
                let s = self.flags();
                self.seen = s;
                return Some(s);
            }
            (2 | 4 | 6, false) => {
                let i = usize::from(reg - 2) / 2;
                let t = &mut self.timer[i];
                let left = t.next.saturating_sub(now).saturating_sub(1).min(u64::from(t.latch)) as u16;
                if self.seen & 1 << i != 0 {
                    (t.flag, self.seen) = (false, self.seen & !(1 << i));
                }
                self.lsb = left as u8;
                return Some((left >> 8) as u8);
            }
            (3 | 5 | 7, false) => return Some(self.lsb),
            (8, true) => {
                self.control = v;
                if v & 3 == 3 {
                    (self.control, self.rr) = (0, self.rw);
                }
            }
            // 보낼 자리는 늘 비어 있다
            (8, false) => return Some(2 | u8::from(self.pending()) | if self.acia_irq() { 0x80 } else { 0 }),
            (9, true) => {
                if let Some(b) = self.tx.get_mut(self.n) {
                    (*b, self.n) = (v, self.n + 1);
                }
            }
            (9, false) => {
                let c = self.rx[usize::from(self.rr)];
                if self.pending() {
                    self.rr = self.rr.wrapping_add(1);
                }
                return Some(c);
            }
            _ => return None,
        }
        Some(0)
    }

    /// 밖에서 온 바이트. 가득이면 버린다
    pub fn receive(&mut self, b: u8) {
        if self.rw.wrapping_add(1) != self.rr {
            self.rx[usize::from(self.rw)] = b;
            self.rw = self.rw.wrapping_add(1);
        }
    }

    pub fn take(&mut self, out: &mut [u8]) -> usize {
        let n = self.n.min(out.len());
        out[..n].copy_from_slice(&self.tx[..n]);
        self.tx.copy_within(n..self.n, 0);
        self.n -= n;
        n
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grappler_commands_are_not_printed() {
        let mut g = Grappler::default();
        let printed = [0xC1, 0x89, 0xC7, 0xC2].map(|c| g.put(c));
        assert_eq!(printed, [Some(0xC1), None, None, Some(0xC2)]);
        assert_eq!((g.take_dump(), g.take_dump()), (Some(false), None));
    }

    #[test]
    fn midi_sends_and_times() {
        let mut m = Midi::new();
        m.reset();
        for b in [0x90, 60, 100] {
            m.io(9, true, b, 0);
        }
        let mut out = [0; 8];
        assert_eq!((m.take(&mut out), &out[..3]), (3, &[0x90, 60, 100][..]));
        // 타이머 1: 100 사이클마다 인터럽트
        m.io(2, true, 0, 0);
        m.io(3, true, 99, 0);
        m.io(1, true, 1, 0);
        m.io(0, true, 0x42, 0);
        assert!(!m.irq(50) && m.irq(100));
        assert_eq!(m.io(1, false, 0, 100), Some(0x81));
        m.io(2, false, 0, 100);
        assert!(!m.irq(101));
        m.receive(0xF8);
        assert_eq!((m.io(8, false, 0, 101), m.io(9, false, 0, 101)), (Some(3), Some(0xF8)));
    }
}
