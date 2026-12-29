// made in Kim.T.W. 수정일 : 2026-12-29
//! `.woz` (1·2) 5.25 디스크: 트랙을 비트 줄로 읽고 쓴다. 규격: WOZ Disk Image Reference.
//!
//! 트랙 비트는 [`crate::disk2`] 의 트랙 칸(칸마다 6,656 바이트)에 옮겨 두고, 저장할 때는
//! 원래 파일의 그 자리만 바꾼다. 3.5 디스크와 플럭스(FLUX) 트랙은 읽지 않는다.

use crate::nib::TRACK_LEN;

/// 한 디스크에서 쓸 수 있는 서로 다른 트랙 수 (1/4 트랙 포함)
pub const SLOTS: usize = 64;
/// 받는 `.woz` 파일의 최대 크기
pub const WOZ_MAX: usize = 1 << 20;
const QUARTERS: usize = 160;
const NONE: u8 = 0xFF;
/// 빈 트랙의 길이 (비트)
const EMPTY_BITS: u32 = 51_200;

#[derive(Clone, Copy)]
pub(crate) struct Woz {
    /// 1/4 트랙 → 트랙 칸 (`NONE` = 빈 트랙)
    map: [u8; QUARTERS],
    bits: [u32; SLOTS],
    /// 파일에서 비트가 있는 자리
    at: [u32; SLOTS],
    file_len: u32,
    /// 비트 하나의 길이 (1/8 사이클). 보통 32 = 4 µs
    timing: u8,
    /// 파일이 쓰기 금지로 만들어짐
    pub(crate) protected: bool,
    /// 읽기 순서 회로: 모으는 중, 보이는 값, 다 모인 값을 더 보여 줄 비트 수
    shift: u8,
    pub(crate) latch: u8,
    hold: u8,
    /// 최근 4 비트 (모두 0 이면 잡음)
    window: u8,
    noise: u32,
    /// 비트 하나에 못 미친 남은 시간 (1/8 사이클)
    frac: u32,
    /// 지금 머리가 읽는 칸
    slot: u8,
}

pub(crate) fn is_woz(data: &[u8]) -> bool {
    data.len() > 12 && (data.starts_with(b"WOZ1") || data.starts_with(b"WOZ2")) && data[4..8] == [0xFF, 0x0A, 0x0D, 0x0A]
}

fn le(d: &[u8], at: usize, n: usize) -> Option<u32> {
    Some(d.get(at..at + n)?.iter().rev().fold(0, |v, &b| v << 8 | u32::from(b)))
}

/// 이름이 `id` 인 덩어리의 (자리, 길이)
fn chunk(d: &[u8], id: &[u8; 4]) -> Option<(usize, usize)> {
    let mut at = 12;
    while at + 8 <= d.len() {
        let n = le(d, at + 4, 4)? as usize;
        let end = (at + 8).checked_add(n)?;
        if &d[at..at + 4] == id {
            return (end <= d.len()).then_some((at + 8, n));
        }
        at = end;
    }
    None
}

fn crc32(d: &[u8]) -> u32 {
    let mut c = !0u32;
    for &b in d {
        c ^= u32::from(b);
        for _ in 0..8 {
            c = c >> 1 ^ (0xEDB8_8320 & 0u32.wrapping_sub(c & 1));
        }
    }
    !c
}

impl Woz {
    pub(crate) const EMPTY: Self = Self {
        map: [NONE; QUARTERS],
        bits: [0; SLOTS],
        at: [0; SLOTS],
        file_len: 0,
        timing: 32,
        protected: false,
        shift: 0,
        latch: 0,
        hold: 0,
        window: 0,
        noise: 0x2545_F491,
        frac: 0,
        slot: NONE,
    };

    /// 파일을 읽어 트랙 비트를 `tracks` 에 옮긴다. 못 읽는 파일이면 `None` (`tracks` 는 그대로)
    pub(crate) fn load(data: &[u8], tracks: &mut [[u8; TRACK_LEN]; SLOTS]) -> Option<Self> {
        if !is_woz(data) || data.len() > WOZ_MAX {
            return None;
        }
        let two = data[3] == b'2';
        let (info, info_n) = chunk(data, b"INFO")?;
        let (tmap, tmap_n) = chunk(data, b"TMAP")?;
        let (trks, trks_n) = chunk(data, b"TRKS")?;
        if info_n < 3 || tmap_n < QUARTERS || data[info + 1] != 1 {
            return None;
        }
        let mut w = Self::EMPTY;
        w.file_len = data.len() as u32;
        w.protected = data[info + 2] != 0;
        if two && info_n > 39 && (24..=40).contains(&data[info + 39]) {
            w.timing = data[info + 39];
        }
        // TRKS 번호 → 우리 칸
        let mut slot_of = [NONE; 256];
        let mut used = 0;
        for q in 0..QUARTERS {
            let t = usize::from(data[tmap + q]);
            if t == usize::from(NONE) {
                continue;
            }
            if slot_of[t] == NONE {
                let (at, bits) = if two {
                    if (t + 1) * 8 > trks_n {
                        return None;
                    }
                    let e = trks + t * 8;
                    (le(data, e, 2)? as usize * 512, le(data, e + 4, 4)?)
                } else {
                    let e = trks + t * 6656;
                    if (t + 1) * 6656 > trks_n {
                        return None;
                    }
                    (e, le(data, e + 6648, 2)?)
                };
                if bits == 0 {
                    continue;
                }
                let n = (bits as usize).div_ceil(8);
                if used == SLOTS || n > TRACK_LEN || at + n > data.len() {
                    return None;
                }
                (w.at[used], w.bits[used]) = (at as u32, bits);
                slot_of[t] = used as u8;
                used += 1;
            }
            w.map[q] = slot_of[t];
        }
        if used == 0 {
            return None;
        }
        for (s, track) in tracks.iter_mut().enumerate().take(used) {
            let (at, n) = (w.at[s] as usize, (w.bits[s] as usize).div_ceil(8));
            track.fill(0);
            track[..n].copy_from_slice(&data[at..at + n]);
        }
        Some(w)
    }

    /// 원래 파일(`out` 의 앞부분)에 트랙 비트를 옮겨 넣고 검사값을 고친다. 파일 길이를 돌려준다
    pub(crate) fn store(&self, tracks: &[[u8; TRACK_LEN]; SLOTS], out: &mut [u8]) -> Option<usize> {
        let len = self.file_len as usize;
        let out = out.get_mut(..len)?;
        if !is_woz(out) {
            return None;
        }
        for (s, track) in tracks.iter().enumerate().filter(|(s, _)| self.bits[*s] != 0) {
            let (at, n) = (self.at[s] as usize, (self.bits[s] as usize).div_ceil(8));
            out.get_mut(at..at + n)?.copy_from_slice(&track[..n]);
        }
        let crc = crc32(&out[12..]);
        out[8..12].copy_from_slice(&crc.to_le_bytes());
        Some(len)
    }

    fn len(slot: u8, bits: &[u32; SLOTS]) -> u32 {
        bits.get(usize::from(slot)).copied().filter(|&n| n != 0).unwrap_or(EMPTY_BITS)
    }

    /// 머리를 1/4 트랙 `q` 에 둔다. 트랙 길이가 다르면 비트 자리를 비례로 옮긴다
    pub(crate) fn seek(&mut self, q: usize, pos: &mut usize) {
        let slot = self.map[q.min(QUARTERS - 1)];
        if slot != self.slot {
            let (old, new) = (Self::len(self.slot, &self.bits), Self::len(slot, &self.bits));
            *pos = (*pos as u64 * u64::from(new) / u64::from(old)) as usize % new as usize;
            self.slot = slot;
        }
    }

    /// 흐른 사이클 → 지나간 비트 수
    pub(crate) fn elapsed(&mut self, cycles: u64) -> u64 {
        let t = u64::from(self.frac) + cycles.saturating_mul(8);
        self.frac = (t % u64::from(self.timing)) as u32;
        t / u64::from(self.timing)
    }

    /// 사이클 수에 가장 가까운 비트 수 (쓰기)
    pub(crate) fn cells(&self, cycles: u64) -> u64 {
        (cycles.saturating_mul(8) + u64::from(self.timing) / 2) / u64::from(self.timing)
    }

    /// 비트 `n` 개만큼 돌며 읽는다
    pub(crate) fn run(&mut self, tracks: &[[u8; TRACK_LEN]; SLOTS], pos: &mut usize, n: u64) {
        let len = Self::len(self.slot, &self.bits) as u64;
        // 오래 읽지 않았으면 끝의 64 비트만 회로에 넣는다
        let skip = n.saturating_sub(64);
        *pos = ((*pos as u64 + skip) % len) as usize;
        let track = tracks.get(usize::from(self.slot));
        for _ in skip..n {
            let p = *pos % len as usize;
            let raw = track.map_or(0, |t| t[p / 8] >> (7 - p % 8) & 1);
            self.window = (self.window << 1 | raw) & 0x0F;
            let bit = if self.window != 0 {
                raw
            } else {
                // 자기 신호가 없는 구간: 드라이브가 아무 비트나 낸다
                self.noise ^= self.noise << 13;
                self.noise ^= self.noise >> 17;
                self.noise ^= self.noise << 5;
                u8::from(self.noise % 10 < 3)
            };
            self.shift = self.shift << 1 | bit;
            if self.shift & 0x80 != 0 {
                // 다 모인 바이트는 2 비트 시간(8 사이클) 동안 보인다. 더 길면 로더가 같은 바이트를 두 번 읽는다
                (self.latch, self.shift, self.hold) = (self.shift, 0, 1);
            } else if self.hold != 0 {
                self.hold -= 1;
            } else {
                self.latch = self.shift;
            }
            *pos = (p + 1) % len as usize;
        }
    }

    /// 바이트 `v` 를 비트 `n` 개로 쓴다 (8 을 넘는 비트는 0 = 동기 바이트의 틈). 빈 트랙에는 못 쓴다
    pub(crate) fn write(&mut self, tracks: &mut [[u8; TRACK_LEN]; SLOTS], pos: &mut usize, v: u8, n: u64) -> bool {
        let len = Self::len(self.slot, &self.bits) as usize;
        let mut track = tracks.get_mut(usize::from(self.slot));
        for i in 0..n {
            let p = *pos % len;
            if let Some(t) = &mut track {
                let mask = 0x80 >> (p % 8);
                if i < 8 && v & (0x80 >> i) != 0 {
                    t[p / 8] |= mask;
                } else {
                    t[p / 8] &= !mask;
                }
            }
            *pos = (p + 1) % len;
        }
        track.is_some()
    }

    /// 트랙 `t` 를 니블로 푼다 (대체 부팅 ROM 이 섹터를 찾을 때)
    pub(crate) fn nibbles(&self, tracks: &[[u8; TRACK_LEN]; SLOTS], t: usize, out: &mut [u8; TRACK_LEN]) {
        let slot = self.map[(t * 4).min(QUARTERS - 1)];
        let len = Self::len(slot, &self.bits) as usize;
        let Some(track) = tracks.get(usize::from(slot)) else { return };
        let (mut shift, mut n) = (0u8, 0);
        for i in 0..len * 3 {
            let p = i % len;
            shift = shift << 1 | track[p / 8] >> (7 - p % 8) & 1;
            if shift & 0x80 != 0 {
                (out[n], shift) = (shift, 0);
                n += 1;
                if n == TRACK_LEN {
                    break;
                }
            }
        }
    }

    pub(crate) fn file_len(&self) -> usize {
        self.file_len as usize
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::disk2::Disk2;
    use crate::nib::{self, DOS_SKEW, Order, TRACKS};
    extern crate std;
    use std::{boxed::Box, vec, vec::Vec};

    /// DOS 3.3 섹터 이미지 → WOZ2 (동기 FF 는 10 비트)
    fn make(dsk: &[u8], protected: bool) -> Vec<u8> {
        let mut file = vec![0u8; 1536];
        file[..8].copy_from_slice(b"WOZ2\xFF\x0A\x0D\x0A");
        let chunk = |f: &mut Vec<u8>, at: usize, id: &[u8; 4], n: u32| {
            f[at..at + 4].copy_from_slice(id);
            f[at + 4..at + 8].copy_from_slice(&n.to_le_bytes());
        };
        chunk(&mut file, 12, b"INFO", 60);
        (file[20], file[21], file[22], file[20 + 39]) = (2, 1, u8::from(protected), 32);
        chunk(&mut file, 80, b"TMAP", 160);
        for q in 0..160 {
            let t = (q + 1) / 4;
            file[88 + q] = if q % 4 != 2 && t < TRACKS { t as u8 } else { 0xFF };
        }
        chunk(&mut file, 248, b"TRKS", 0);
        for t in 0..TRACKS {
            let mut nibs = [0u8; TRACK_LEN];
            nib::encode_image_track(dsk, Order::Dos, t, &mut nibs);
            let mut bits = vec![0u8; TRACK_LEN];
            let mut n = 0;
            for (i, &b) in nibs.iter().enumerate() {
                // 뒤에 FF 가 더 있거나 앞이 FF 인 것은 동기 바이트
                let sync = b == 0xFF && (nibs[(i + 1) % TRACK_LEN] == 0xFF || nibs[(i + TRACK_LEN - 1) % TRACK_LEN] == 0xFF);
                let width = if sync { 10 } else { 8 };
                for k in 0..width {
                    if n < TRACK_LEN * 8 && k < 8 && b & 0x80 >> k != 0 {
                        bits[n / 8] |= 0x80 >> (n % 8);
                    }
                    n += 1;
                }
            }
            let n = n.min(TRACK_LEN * 8);
            let block = file.len() / 512;
            let e = 256 + t * 8;
            file[e..e + 2].copy_from_slice(&(block as u16).to_le_bytes());
            file[e + 2..e + 4].copy_from_slice(&13u16.to_le_bytes());
            file[e + 4..e + 8].copy_from_slice(&(n as u32).to_le_bytes());
            file.extend_from_slice(&bits);
        }
        let n = (file.len() - 256) as u32;
        file[252..256].copy_from_slice(&n.to_le_bytes());
        file
    }

    fn sample() -> Vec<u8> {
        (0..nib::DSK_SIZE).map(|i| (i * 7 + i / 256) as u8).collect()
    }

    struct Rig {
        d: Box<Disk2>,
        now: u64,
    }

    impl Rig {
        fn new(file: &[u8]) -> Self {
            let mut d = Box::new(Disk2::new());
            assert!(d.insert(0, file, Order::Dos, false));
            d.io(9, false, 0, 100);
            Self { d, now: 100 }
        }

        /// 9 사이클마다 래치를 보며 니블 `n` 개 (진짜 RWTS 처럼 비트 7 이 선 것만)
        fn read(&mut self, n: usize) -> Vec<u8> {
            let mut got = Vec::new();
            let mut last = false;
            while got.len() < n {
                self.now += 7;
                let v = self.d.io(12, false, 0, self.now);
                if v & 0x80 != 0 && !last {
                    got.push(v);
                    last = true;
                    self.now += 7;
                } else if v & 0x80 == 0 {
                    last = false;
                }
            }
            got
        }
    }

    /// 읽은 니블 흐름에서 16 섹터를 모두 찾아 원래 내용과 견준다
    fn check(stream: &[u8], dsk: &[u8], t: usize) {
        let mut trk = [0xFFu8; TRACK_LEN];
        trk[..TRACK_LEN].copy_from_slice(&stream[..TRACK_LEN]);
        for (s, &at) in DOS_SKEW.iter().enumerate() {
            let (data, _) = nib::read_phys(&trk, Some(t as u8), s as u8).expect("섹터");
            assert_eq!(&data[..], &dsk[t * 4096 + usize::from(at) * 256..][..256], "트랙 {t} 섹터 {s}");
        }
    }

    #[test]
    fn reads_every_sector_through_the_latch() {
        let dsk = sample();
        let mut r = Rig::new(&make(&dsk, false));
        check(&r.read(TRACK_LEN), &dsk, 0);
    }

    #[test]
    fn written_bytes_come_back_and_the_file_is_patched() {
        let dsk = sample();
        let file = make(&dsk, false);
        let mut r = Rig::new(&file);
        r.read(20);
        // 쓰기: 동기 5 개(40 사이클) 뒤에 표시와 값
        let text = [0xD5, 0xAA, 0xAD, 0x96, 0xBC, 0xDE, 0xEF, 0xF3];
        r.d.io(13, false, 0, r.now);
        r.d.io(15, true, 0xFF, r.now);
        for i in 0..5 + text.len() {
            let v = if i < 5 { 0xFF } else { text[i - 5] };
            r.d.io(13, true, v, r.now);
            r.d.io(12, false, 0, r.now);
            r.now += if i < 5 { 40 } else { 32 };
        }
        r.d.io(14, false, 0, r.now);
        assert!(r.d.d[0].dirty);
        let stream = r.read(TRACK_LEN * 2);
        assert!(stream.windows(text.len()).any(|w| w == text), "쓴 값이 안 읽힘");

        let mut out = file.clone();
        assert_eq!(r.d.save(0, &mut out), Some(file.len()));
        assert_ne!(out, file);
        assert_eq!(u32::from_le_bytes(out[8..12].try_into().unwrap()), crc32(&out[12..]));
        assert_eq!(out[..8], file[..8]);
        let mut again = Rig::new(&out);
        assert!(again.read(TRACK_LEN * 2).windows(text.len()).any(|w| w == text));
    }

    #[test]
    fn a_protected_file_is_not_written() {
        let mut r = Rig::new(&make(&sample(), true));
        r.d.io(13, false, 0, r.now);
        assert_eq!(r.d.io(14, false, 0, r.now) & 0x80, 0x80);
        r.d.io(13, true, 0xD5, r.now);
        r.d.io(15, true, 0xD5, r.now);
        r.d.io(14, false, 0, r.now + 32);
        assert!(!r.d.d[0].dirty);
    }

    #[test]
    fn whole_tracks_decode_to_nibbles() {
        let dsk = sample();
        let mut d = Box::new(Disk2::new());
        assert!(d.insert(0, &make(&dsk, false), Order::Dos, false));
        let mut buf = [0; TRACK_LEN];
        for t in [0, 17, 34] {
            check(d.d[0].nibbles(t, &mut buf), &dsk, t);
        }
    }

    #[test]
    fn bad_files_are_refused() {
        let good = make(&sample(), false);
        let mut d = Box::new(Disk2::new());
        let mut big = good.clone();
        big[21] = 2; // 3.5 디스크
        assert!(!d.insert(0, &big, Order::Dos, false));
        assert!(!d.insert(0, &good[..2000], Order::Dos, false));
        assert!(!d.insert(0, b"WOZ2\xFF\x0A\x0D\x0A\0\0\0\0\0", Order::Dos, false));
    }
}
