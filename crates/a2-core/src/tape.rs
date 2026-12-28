// made in Kim.T.W. 수정일 : 2026-12-27
//! 카세트 테이프: 출력 `$C020`(접근할 때마다 뒤집힘)을 녹음하고, 재생하는 소리를 입력 `$C060` 비트 7 로 준다.
//! 테이프에는 모터 제어가 없어 재생·녹음·멈춤·되감기는 사람이 누른다. 시간은 CPU 사이클이라 빠르게 돌려도 맞다.
//!
//! 메모리에는 WAV 파일 모양(머리 44 바이트 + 부호 없는 8비트 모노) 그대로 두어, 저장할 때 옮겨 담지 않는다.

use crate::machine::CLOCK_HZ_X100;

/// WAV 머리 크기
pub const HEADER: usize = 44;
/// 테이프 메모리 크기 (44.1 kHz 로 약 9분 30초). USB 파일 서비스가 한 번에 안전하게 바꿔 쓰는 크기 안
pub const CAPACITY: usize = 24 << 20;
/// 새 테이프의 표본 수 (초당)
pub const RATE: u32 = 44_100;
/// 녹음 크기 (가운데 128 에서)
const LEVEL: i64 = 90;
/// 1초의 사이클
const SECOND: u64 = CLOCK_HZ_X100 / 100;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Motion {
    #[default]
    Stop,
    Play,
    Record,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum WavError {
    /// WAV 가 아니거나 잘림
    NotWav,
    /// PCM 8·16비트, 모노·스테레오가 아님
    Format,
    /// 테이프 메모리보다 김
    TooLong,
    /// 테이프 메모리가 없음
    NoMemory,
}

/// WAV 파일의 머리에서 읽은 것
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Wav {
    pub channels: u16,
    pub bits: u16,
    pub rate: u32,
    /// 소리 자료의 자리와 길이 (바이트, 표본 경계까지)
    pub data_at: u64,
    pub data_len: u64,
    /// 이 프로그램이 쓰는 모양 그대로 (덮어 녹음해도 잃을 것이 없음)
    pub native: bool,
}

fn le16(d: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes([*d.get(at)?, *d.get(at + 1)?]))
}

fn le32(d: &[u8], at: usize) -> Option<u32> {
    Some(u32::from(le16(d, at)?) | u32::from(le16(d, at + 2)?) << 16)
}

impl Wav {
    /// `head` = 파일의 앞부분 (소리 자료의 머리가 이 안에 있어야 함)
    pub fn parse(head: &[u8], file_len: u64) -> Result<Self, WavError> {
        if head.get(..4) != Some(b"RIFF") || head.get(8..12) != Some(b"WAVE") {
            return Err(WavError::NotWav);
        }
        let mut at = 12;
        let mut format = None;
        while let (Some(id), Some(size)) = (head.get(at..at + 4), le32(head, at + 4)) {
            let body = at + 8;
            if id == b"fmt " {
                let field = |o| le16(head, body + o).ok_or(WavError::NotWav);
                let mut tag = field(0)?;
                // 확장 형식: 진짜 형식 번호는 뒤에
                if tag == 0xFFFE && size >= 40 {
                    tag = field(24)?;
                }
                let (channels, rate, bits) = (field(2)?, le32(head, body + 4).ok_or(WavError::NotWav)?, field(14)?);
                if tag != 1 || !matches!(channels, 1 | 2) || !matches!(bits, 8 | 16) || !(4000..=192_000).contains(&rate) {
                    return Err(WavError::Format);
                }
                format = Some((channels, rate, bits));
            } else if id == b"data" {
                let (channels, rate, bits) = format.ok_or(WavError::NotWav)?;
                let frame = u64::from(channels * bits / 8);
                let room = file_len.saturating_sub(body as u64);
                // 길이를 안 적고 끝난 파일(0 이나 아주 큰 값)은 파일 끝까지
                let len = if size == 0 { room } else { u64::from(size).min(room) };
                let native = body == HEADER && frame == 1 && rate <= 48_000 && len + (len & 1) == room;
                return Ok(Self { channels, bits, rate, data_at: body as u64, data_len: len / frame * frame, native });
            }
            at = body.saturating_add(size as usize).saturating_add(size as usize & 1);
        }
        Err(WavError::NotWav)
    }
}

/// 테이프 하나와 녹음기
pub struct Tape {
    buf: &'static mut [u8],
    loaded: bool,
    /// 표본 수
    len: usize,
    rate: u32,
    /// 한 사이클에 가는 표본 (<< 32)
    step: u64,
    /// 녹음 방지
    locked: bool,
    dirty: bool,
    motion: Motion,
    /// 지금 자리 (표본 << 32)
    pos: u64,
    /// 여기까지 돌렸다 (사이클)
    now: u64,
    /// 마지막으로 `$C020`·`$C060` 을 건드린 때
    used_at: u64,
    /// 마지막 저장 뒤에 신호가 녹음됨
    signal: bool,
    peak: u8,
    // 재생: 다음에 살필 표본, 느린 평균(<< 16), 입력 회로의 출력
    scanned: usize,
    dc: i32,
    input: bool,
    // 녹음: 출력 상태와 지금 표본에 쌓인 넓이
    out: bool,
    area: i64,
    /// 이 프레임에 지나간 자리 (소리 내기용)
    heard: (u64, u64),
    /// 넣는 중: 표본 몇 개를 하나로 줄이는지와 모으는 중인 값
    shrink: (u32, u32, i32),
    /// 스피커에 섞는 크기 (0 = 끔)
    pub volume: u8,
}

impl Default for Tape {
    fn default() -> Self {
        Self::new()
    }
}

impl Tape {
    pub const fn new() -> Self {
        Self {
            buf: &mut [],
            loaded: false,
            len: 0,
            rate: RATE,
            step: 0,
            locked: false,
            dirty: false,
            motion: Motion::Stop,
            pos: 0,
            now: 0,
            used_at: 0,
            signal: false,
            peak: 0,
            scanned: 0,
            dc: 0,
            input: false,
            out: false,
            area: 0,
            heard: (0, 0),
            shrink: (1, 0, 0),
            volume: 0,
        }
    }

    /// 테이프 메모리를 준다 (한 번만, 크기는 [`CAPACITY`])
    pub fn attach(&mut self, buf: &'static mut [u8]) {
        self.eject();
        self.buf = buf;
    }

    pub fn attached(&self) -> bool {
        self.room() > 0
    }

    /// 담을 수 있는 표본 수 (늘 짝수)
    fn room(&self) -> usize {
        self.buf.len().saturating_sub(HEADER) & !1
    }

    fn set_rate(&mut self, rate: u32, shrink: u32) {
        self.rate = rate / shrink;
        self.step = ((u128::from(rate) << 32) * 100 / (u128::from(CLOCK_HZ_X100) * u128::from(shrink))) as u64;
    }

    // ───────── 넣기·꺼내기 ─────────

    pub fn eject(&mut self) {
        (self.loaded, self.len, self.locked, self.dirty, self.signal, self.peak) = (false, 0, false, false, false, 0);
        (self.motion, self.pos, self.heard) = (Motion::Stop, 0, (0, 0));
    }

    /// 빈 새 테이프
    pub fn blank(&mut self) -> bool {
        self.eject();
        self.set_rate(RATE, 1);
        self.loaded = self.attached();
        self.loaded
    }

    /// 파일을 넣기 시작한다. 이어서 소리 자료를 차례로 [`Self::push`], 끝에 [`Self::finish`]
    pub fn begin(&mut self, w: &Wav) -> Result<(), WavError> {
        if !self.attached() {
            return Err(WavError::NoMemory);
        }
        let frames = w.data_len / u64::from(w.channels * w.bits / 8);
        // 48 kHz 가 넘거나 메모리보다 길면 몇 개를 하나로 줄인다. 11 kHz 아래로는 신호가 뭉개짐
        let shrink = w.rate.div_ceil(48_000).max(u32::try_from(frames.div_ceil(self.room() as u64)).unwrap_or(u32::MAX)).max(1);
        if shrink > 1 && w.rate / shrink < 11_000 {
            return Err(WavError::TooLong);
        }
        self.eject();
        self.set_rate(w.rate, shrink);
        self.locked = !w.native || shrink > 1;
        self.shrink = (shrink, 0, 0);
        Ok(())
    }

    /// 소리 자료 조각 (표본 경계에서 자른 것)
    pub fn push(&mut self, w: &Wav, data: &[u8]) {
        let wide = w.bits == 16;
        for f in data.chunks_exact(usize::from(w.channels * w.bits / 8)) {
            // 16비트로 맞춰 채널을 평균
            let sum: i32 = if wide { f.as_chunks::<2>().0.iter().map(|&s| i32::from(i16::from_le_bytes(s))).sum() } else { f.iter().map(|&b| (i32::from(b) - 128) << 8).sum() };
            let (every, n, total) = &mut self.shrink;
            *total += sum / i32::from(w.channels);
            *n += 1;
            if *n < *every {
                continue;
            }
            let v = (((*total / *every as i32) + 128) >> 8).clamp(-128, 127);
            (*n, *total) = (0, 0);
            if self.len < self.room() {
                self.buf[HEADER + self.len] = (v + 128) as u8;
                self.len += 1;
                self.peak = self.peak.max(v.unsigned_abs().min(127) as u8);
            }
        }
    }

    pub fn finish(&mut self) {
        self.loaded = true;
    }

    /// 저장할 WAV 파일 전체
    pub fn file(&mut self) -> &[u8] {
        // 자료 길이는 짝수여야 한다
        if self.len & 1 != 0 {
            self.buf[HEADER + self.len] = 128;
            self.len += 1;
        }
        let n = self.len as u32;
        let words = [u32::from_le_bytes(*b"RIFF"), n + 36, u32::from_le_bytes(*b"WAVE"), u32::from_le_bytes(*b"fmt "), 16, 1 | 1 << 16, self.rate, self.rate, 1 | 8 << 16, u32::from_le_bytes(*b"data"), n];
        for (d, v) in self.buf[..HEADER].as_chunks_mut::<4>().0.iter_mut().zip(words) {
            *d = v.to_le_bytes();
        }
        &self.buf[..HEADER + self.len]
    }

    /// 저장이 끝났다고 표시
    pub fn saved(&mut self) {
        (self.dirty, self.signal) = (false, false);
    }

    // ───────── 단추 ─────────

    fn start(&mut self, m: Motion) {
        self.pos &= !0xFFFF_FFFF;
        (self.motion, self.area, self.dc, self.input) = (m, 0, 0, false);
        self.scanned = (self.pos >> 32) as usize;
        self.used_at = self.now;
    }

    /// 재생. 테이프가 없거나 끝이면 `false`
    pub fn play(&mut self) -> bool {
        if !self.loaded || (self.pos >> 32) as usize >= self.len {
            return false;
        }
        self.start(Motion::Play);
        true
    }

    /// 지금 자리부터 녹음. 녹음 방지거나 자리가 없으면 `false`
    pub fn record(&mut self) -> bool {
        if !self.loaded || self.locked || (self.pos >> 32) as usize >= self.room() {
            return false;
        }
        self.start(Motion::Record);
        true
    }

    pub fn stop(&mut self) {
        self.motion = Motion::Stop;
        self.pos &= !0xFFFF_FFFF;
    }

    pub fn rewind(&mut self) {
        self.stop();
        self.pos = 0;
    }

    /// 빨리감기: 반 초 넘게 조용한 곳 다음의 소리로, 없으면 끝으로
    pub fn forward(&mut self) {
        self.stop();
        let block = (self.rate / 50).max(1) as usize;
        let gate = (self.peak / 8).max(3);
        let from = (self.pos >> 32) as usize;
        let (mut quiet, mut to) = (0, self.len);
        for (i, b) in self.buf[HEADER..HEADER + self.len][from..].chunks(block).enumerate() {
            let (lo, hi) = b.iter().fold((255, 0), |(lo, hi), &s| (s.min(lo), s.max(hi)));
            if hi - lo < gate {
                quiet += 1;
            } else if quiet >= 25 {
                to = from + (i - 1) * block;
                break;
            } else {
                quiet = 0;
            }
        }
        self.pos = (to as u64) << 32;
    }

    // ───────── 상태 ─────────

    pub fn loaded(&self) -> bool {
        self.loaded
    }
    pub fn motion(&self) -> Motion {
        self.motion
    }
    pub fn locked(&self) -> bool {
        self.locked
    }
    /// 저장하지 않은 녹음이 있는지
    pub fn dirty(&self) -> bool {
        self.dirty
    }
    /// 지금 자리·길이·담을 수 있는 길이 (1/10초)
    pub fn tenths(&self) -> (u32, u32, u32) {
        let t = |n: u64| (n * 10 / u64::from(self.rate)) as u32;
        (t(self.pos >> 32), t(self.len as u64), t(self.room() as u64))
    }
    /// 테이프가 도는 동안 프로그램이 반 초 안에 카세트 단자를 썼는지 (읽거나 쓰는 중)
    pub fn busy(&self) -> bool {
        self.motion != Motion::Stop && self.now.saturating_sub(self.used_at) < SECOND / 2
    }
    /// 녹음하다가 신호가 2초 그쳤고 아직 저장하지 않았는지 (멈춤을 안 눌러도 저장하게)
    pub fn settled(&self) -> bool {
        self.motion == Motion::Record && self.signal && self.now.saturating_sub(self.used_at) > SECOND * 2
    }

    // ───────── 기계 쪽 ─────────

    /// 사이클 수가 건너뛰었다 (기종 바꾸기, 상태 불러오기)
    pub(crate) fn rebase(&mut self, now: u64) {
        (self.now, self.used_at) = (now, now);
    }

    pub(crate) fn begin_frame(&mut self, now: u64) {
        self.advance(now);
        self.heard = (self.pos, self.pos);
    }

    /// 사이클 `now` 까지 테이프를 돌린다
    pub(crate) fn advance(&mut self, now: u64) {
        let Some(gone) = now.checked_sub(self.now) else { return };
        self.now = now;
        match self.motion {
            Motion::Stop => return,
            Motion::Play => {
                self.pos += gone * self.step;
                if (self.pos >> 32) as usize >= self.len {
                    self.pos = (self.len as u64) << 32;
                    self.heard.1 = self.pos;
                    self.stop();
                    return;
                }
                // 지나간 표본으로 느린 평균(직류 빼기)과 입력 회로의 상태를 맞춘다
                while self.scanned <= (self.pos >> 32) as usize {
                    let s = self.sample(self.scanned) << 16;
                    self.scanned += 1;
                    self.dc += (s - self.dc) >> (self.rate.ilog2() - 6);
                    self.compare(s);
                }
            }
            Motion::Record => self.write(gone * self.step),
        }
        self.heard.1 = self.pos;
    }

    fn sample(&self, i: usize) -> i32 {
        i32::from(self.buf[HEADER + i.min(self.len - 1)]) - 128
    }

    /// 0 을 지나는 비교기. 잡음에 떨지 않게 폭을 조금 둔다
    fn compare(&mut self, v: i32) {
        let gate = i32::from((self.peak / 16).max(1)) << 16;
        let v = v - self.dc;
        if v > gate {
            self.input = true;
        } else if v < -gate {
            self.input = false;
        }
    }

    /// 지금 출력 상태로 `by`(표본 << 32)만큼 녹음한다. 표본 값은 그 동안의 평균
    fn write(&mut self, by: u64) {
        const ONE: u64 = 1 << 32;
        let end = self.pos + by;
        let level = if self.out { LEVEL } else { -LEVEL };
        while self.pos < end {
            let i = (self.pos >> 32) as usize;
            if i >= self.room() {
                self.stop();
                return;
            }
            let next = (((i as u64) + 1) * ONE).min(end);
            self.area += level * (next - self.pos) as i64;
            self.pos = next;
            if next & (ONE - 1) == 0 {
                self.buf[HEADER + i] = ((self.area >> 32) + 128) as u8;
                self.area = 0;
                self.len = self.len.max(i + 1);
                self.dirty = true;
                self.peak = self.peak.max(LEVEL as u8);
            }
        }
    }

    /// `$C020`: 출력을 뒤집는다
    pub(crate) fn toggle(&mut self, now: u64) {
        self.advance(now);
        self.out = !self.out;
        self.used_at = now;
        self.signal |= self.motion == Motion::Record;
    }

    /// `$C060` 비트 7. 재생 중이 아니면 0
    pub(crate) fn read(&mut self, now: u64) -> bool {
        self.advance(now);
        self.used_at = now;
        if self.motion != Motion::Play {
            return false;
        }
        // 표본 사이는 곧은 선으로 이어 엣지의 시각을 살린다
        let i = (self.pos >> 32) as usize;
        let (a, b) = (self.sample(i), self.sample(i + 1));
        let f = (self.pos as u32 >> 16) as i32;
        self.compare((a << 16) + (b - a) * f);
        self.input
    }

    /// 이 프레임에 지나간 테이프 소리를 스피커 소리에 섞는다
    pub(crate) fn mix(&self, out: &mut [i16]) {
        let (from, to) = self.heard;
        if self.volume == 0 || to <= from || self.len == 0 {
            return;
        }
        let n = out.len().max(1) as u64;
        for (k, o) in out.iter_mut().enumerate() {
            let at = from + (to - from) / n * k as u64;
            *o = o.saturating_add((self.sample((at >> 32) as usize) * i32::from(self.volume)) as i16);
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use crate::machine::{Machine, System};
    use std::boxed::Box;
    use std::vec;
    use std::vec::Vec;

    fn tape() -> Tape {
        let mut t = Tape::new();
        t.attach(vec![0u8; HEADER + 200_000].leak());
        t
    }

    /// 모니터 ROM 과 같은 간격: 머리 소리 650, 1 = 500, 0 = 250 사이클의 반 주기
    fn halves() -> Vec<u64> {
        let mut v = vec![650; 400];
        for i in 0..400u32 {
            v.extend([if i.wrapping_mul(2_654_435_761) >> 31 == 1 { 500 } else { 250 }; 2]);
        }
        v
    }

    fn record(t: &mut Tape) {
        assert!(t.blank() && t.record());
        let mut now = 0;
        for h in halves() {
            now += h;
            t.toggle(now);
        }
        t.advance(now + 2000);
        t.stop();
    }

    /// ROM 처럼 자주 들여다보며 엣지 사이를 잰다
    fn edges(t: &mut Tape) -> Vec<u64> {
        t.rewind();
        t.rebase(0);
        assert!(t.play());
        let (mut last, mut at, mut now, mut v) = (t.read(0), 0, 0, vec![]);
        while t.motion() == Motion::Play {
            now += 11;
            let b = t.read(now);
            if b != last && t.motion() == Motion::Play {
                v.push(now - at);
                (last, at) = (b, now);
            }
        }
        v
    }

    fn check(got: &[u64]) {
        let want = halves();
        // 앞 머리 소리는 평균이 자리잡을 때까지 몇 개 놓쳐도 된다: 뒤에서부터 맞춘다
        let n = 950;
        for (g, w) in got.iter().rev().zip(want.iter().rev()).take(n) {
            assert!(g.abs_diff(*w) < 40, "{g} != {w}");
        }
        assert!(got.len() >= n, "{}", got.len());
    }

    #[test]
    fn what_is_recorded_plays_back() {
        let mut t = tape();
        record(&mut t);
        assert!(t.dirty());
        check(&edges(&mut t));
    }

    fn load(t: &mut Tape, file: &[u8]) -> Result<Wav, WavError> {
        let w = Wav::parse(file, file.len() as u64)?;
        t.begin(&w)?;
        for part in file[w.data_at as usize..][..w.data_len as usize].chunks(4096) {
            t.push(&w, part);
        }
        t.finish();
        Ok(w)
    }

    #[test]
    fn saved_file_loads_and_can_be_recorded_again() {
        let mut t = tape();
        record(&mut t);
        let file = t.file().to_vec();
        t.saved();
        assert!(!t.dirty() && file.len() & 1 == 0);
        let mut u = tape();
        let w = load(&mut u, &file).unwrap();
        assert!(w.native && !u.locked());
        check(&edges(&mut u));
        assert_eq!(u.file(), &file[..], "고치지 않으면 같은 파일");
    }

    fn wav(channels: u16, bits: u16, rate: u32, extra: &[u8], data: &[u8]) -> Vec<u8> {
        let frame = channels * bits / 8;
        let mut o = vec![];
        o.extend(b"RIFF");
        o.extend((36 + extra.len() as u32 + data.len() as u32).to_le_bytes());
        o.extend(b"WAVEfmt ");
        o.extend(16u32.to_le_bytes());
        for v in [1, channels] {
            o.extend(v.to_le_bytes());
        }
        o.extend(rate.to_le_bytes());
        o.extend((rate * u32::from(frame)).to_le_bytes());
        for v in [frame, bits] {
            o.extend(v.to_le_bytes());
        }
        o.extend(extra);
        o.extend(b"data");
        o.extend((data.len() as u32).to_le_bytes());
        o.extend(data);
        o
    }

    /// 다른 데서 만든 파일: 16비트 스테레오 96 kHz, 작은 소리, 직류가 섞임, 앞에 다른 조각
    #[test]
    fn foreign_wav_reads_but_is_locked() {
        let mut data = vec![];
        let (mut high, mut t_edge, mut it) = (false, 0.0, halves().into_iter());
        let mut n = 0u32;
        'all: loop {
            let t = f64::from(n) / 96_000.0 * 1_020_484.32;
            while t >= t_edge {
                let Some(h) = it.next() else { break 'all };
                (high, t_edge) = (!high, t_edge + h as f64);
            }
            let s: i16 = if high { 5000 } else { -3000 };
            data.extend(s.to_le_bytes());
            data.extend(s.to_le_bytes());
            n += 1;
        }
        let file = wav(2, 16, 96_000, b"LIST\x03\0\0\0abc\0", &data);
        let mut t = tape();
        let w = load(&mut t, &file).unwrap();
        assert!(!w.native && t.locked() && t.play());
        t.stop();
        assert!(!t.record());
        // 마지막 엣지는 파일이 끝나 없다
        let got = edges(&mut t);
        let want = &halves()[..799 + 401];
        let n = got.len().min(want.len()).min(900);
        assert!(n >= 900);
        for (g, w) in got.iter().rev().zip(want[..want.len() - 1].iter().rev()).take(n) {
            assert!(g.abs_diff(*w) < 40, "{g} != {w}");
        }
    }

    #[test]
    fn bad_files_are_refused() {
        assert_eq!(Wav::parse(b"RIFF", 4), Err(WavError::NotWav));
        assert_eq!(Wav::parse(&[0; 100], 100), Err(WavError::NotWav));
        let ok = wav(1, 8, 44_100, b"", &[128; 10]);
        for n in 0..HEADER {
            assert!(Wav::parse(&ok[..n], n as u64).is_err(), "{n}");
        }
        let f = wav(1, 24, 44_100, b"", &[0; 30]);
        assert_eq!(Wav::parse(&f, f.len() as u64), Err(WavError::Format));
        // 조각 길이가 엉터리여도 넘치지 않는다
        let mut f = ok.clone();
        f[40..44].fill(0xFF);
        assert_eq!(Wav::parse(&f, f.len() as u64).map(|w| w.data_len), Ok(10));
        f[16..20].fill(0xFF);
        assert!(Wav::parse(&f, f.len() as u64).is_err());
        // 너무 긴 파일
        let mut t = tape();
        let w = Wav { data_len: 100_000_000, ..Wav::parse(&ok, ok.len() as u64).unwrap() };
        assert_eq!(t.begin(&w), Err(WavError::TooLong));
        assert_eq!(Tape::new().begin(&w), Err(WavError::NoMemory));
    }

    #[test]
    fn stops_at_the_ends_and_forward_finds_the_next_program() {
        let mut t = tape();
        assert!(!t.play() && !t.record(), "테이프가 없음");
        t.blank();
        assert!(!t.play(), "빈 테이프는 재생할 것이 없음");
        record(&mut t);
        let first = t.tenths().0;
        // 1.5초 쉬고 두 번째 프로그램
        assert!(t.record());
        let mut now = t.now + SECOND * 3 / 2;
        for _ in 0..200 {
            now += 500;
            t.toggle(now);
        }
        assert!(t.busy() && !t.settled());
        t.advance(now + SECOND * 21 / 10);
        assert!(!t.busy() && t.settled());
        t.rewind();
        t.forward();
        assert!(t.tenths().0.abs_diff(first + 15) <= 1, "{:?} {first}", t.tenths());
        t.forward();
        assert_eq!(t.tenths().0, t.tenths().1, "더 없으면 끝");
        // 메모리가 차면 멈춘다
        assert!(t.record());
        t.advance(now + SECOND * 60);
        assert_eq!(t.motion(), Motion::Stop);
        assert_eq!(t.file().len(), HEADER + 200_000);
    }

    /// 기계에서: ][+ 는 `$C020`·`$C060` 이 테이프, //c 는 아니다
    #[test]
    fn wired_to_the_machine() {
        std::thread::Builder::new()
            .stack_size(16 << 20)
            .spawn(|| {
                let mut m = Box::new(Machine::new());
                m.tape_mut().attach(vec![0u8; HEADER + 200_000].leak());
                for (s, works) in [(System::Plus, true), (System::E, true), (System::Enhanced, true), (System::C, false), (System::CPlus, false)] {
                    assert_eq!(s.has_tape(), works);
                    m.set_system(s);
                    m.power_on();
                    m.tape_mut().blank();
                    assert!(m.tape_mut().record());
                    // 0300: LDA $C020 / LDX #$60 / DEX / BNE / JMP $0300
                    m.poke(0x300, &[0xAD, 0x20, 0xC0, 0xA2, 0x60, 0xCA, 0xD0, 0xFD, 0x4C, 0x00, 0x03]);
                    m.set_pc(0x300);
                    (0..20).for_each(|_| m.run_frame());
                    m.tape_mut().rewind();
                    assert_eq!(m.tape_mut().file()[HEADER..].iter().any(|&b| b > 200), works, "{s:?}");
                    assert!(m.tape_mut().play());
                    // 0310: LDA $C060 / BPL $0310 / STA $0320 / JMP $0318
                    m.poke(0x310, &[0xAD, 0x60, 0xC0, 0x10, 0xFB, 0x8D, 0x20, 0x03, 0x4C, 0x18, 0x03]);
                    m.poke(0x320, &[0]);
                    m.set_pc(0x310);
                    (0..5).for_each(|_| m.run_frame());
                    assert_eq!(m.peek(0x320) & 0x80 != 0, works, "{s:?}");
                }
            })
            .unwrap()
            .join()
            .unwrap();
    }
}
