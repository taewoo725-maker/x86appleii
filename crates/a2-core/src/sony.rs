// made in Kim.T.W. 수정일 : 2026-12-27
//! Sony 3.5인치 드라이브 (800 KB: 양면 80 트랙, 다섯 속도 구역, GCR 6&2). //c+ 의 내장 드라이브이고 IIgs 도 같이 쓴다.
//!
//! 이미지는 [`BlockIo`] 로 블록씩 읽고 쓴다. 머리가 있는 원통의 두 면만 니블로 펴 두고, 원통을 옮기거나 쓰기가 멎으면
//! 바뀐 섹터를 되돌려 쓴다. 드라이브 하나는 [`UNIT`] 부터의 장치 번호를 쓴다 (0·1 은 하드 디스크).
//!
//! 드라이브의 선: CA0~CA2 = 위상 0~2, LSTRB = 위상 3, SEL = 머리 고르기 줄. 네 줄의 값 = CA0 | CA1<<1 | CA2<<2 | SEL<<3

use crate::hdd::BlockIo;
use crate::nib::WRITE_TABLE as GCR;
use crate::state::{Reader, Writer};

/// 3.5 드라이브 1 의 [`BlockIo`] 장치 번호
pub const UNIT: usize = 2;
pub const DRIVES: usize = 2;
/// 양면 800 KB, 단면 400 KB 의 블록 수
pub const BLOCKS_800K: u32 = 1600;
pub const BLOCKS_400K: u32 = 800;

const CYLS: u8 = 80;
/// 빠른 모드(비트 2 마이크로초)의 한 바이트 = 1 MHz 16 사이클
const BYTE: u64 = 16;
/// 구역마다 한 바퀴의 바이트 수 (394·429·472·525·590 rpm)
const LENS: [usize; 5] = [9713, 8920, 8108, 7289, 6486];
const LEN_MAX: usize = LENS[0];
/// 섹터의 꼬리표 12 + 내용 512
const SECTOR: usize = 524;
/// 섹터 하나의 데이터 니블 (체크섬 4 포함)
const DATA_NIBS: usize = 703;
/// 마지막으로 쓴 뒤 이만큼 (1 MHz 사이클) 지나면 이미지에 옮긴다
const SETTLE: u64 = 100_000;
const SYNC: [u8; 5] = [0x3F, 0xCF, 0xF3, 0xFC, 0xFF];

fn zone(cyl: u8) -> usize {
    usize::from(cyl / 16).min(4)
}

/// 트랙 하나의 섹터 수 (바깥 12 ~ 안쪽 8)
fn sectors(cyl: u8) -> usize {
    12 - zone(cyl)
}

/// 이 트랙 첫 섹터의 블록 번호
fn first_block(cyl: u8, side: usize, double: bool) -> u32 {
    let before: usize = (0..cyl).map(sectors).sum();
    (if double { before * 2 + side * sectors(cyl) } else { before }) as u32
}

/// 원통 한 면의 니블
struct Track {
    /// 담긴 원통 (`None` = 비어 있음)
    cyl: Option<u8>,
    dirty: bool,
    data: [u8; LEN_MAX],
}

pub(crate) struct Sony {
    /// 디스크의 블록 수 (0 = 디스크 없음)
    blocks: u32,
    pub(crate) wp: bool,
    pub(crate) cyl: u8,
    /// 바깥(트랙 0) 쪽으로 움직임
    pub(crate) outward: bool,
    pub(crate) motor: bool,
    /// 디스크를 갈아 넣었음 (펌웨어가 지울 때까지)
    switched: bool,
    /// 펌웨어가 꺼냈음 (앱이 파일을 놓을 때까지)
    ejected: bool,
    tracks: [Track; 2],
    /// 읽거나 쓰려는 트랙이 아직 안 펴져 있음
    want: bool,
    /// 마지막으로 준 바이트의 시각 (바이트 단위)
    given: u64,
    /// 쓰기: 지금 나가는 바이트가 끝나는 시각, 기다리는 바이트, 다음에 적을 자리
    tx_end: u64,
    tx_wait: Option<(u8, usize)>,
    tx_at: usize,
    last_write: u64,
    /// 이미지에 쓰지 못함: 다시 쓰거나 꺼내려 할 때까지 저절로 되풀이하지 않는다
    stuck: bool,
    busy_until: u64,
    /// 섹터를 늘어놓는 간격 (//c+ 4, IIgs 2)
    pub(crate) interleave: u8,
}

impl Sony {
    pub(crate) const fn new() -> Self {
        const EMPTY: Track = Track { cyl: None, dirty: false, data: [0; LEN_MAX] };
        Self {
            blocks: 0,
            wp: false,
            cyl: 0,
            outward: false,
            motor: false,
            switched: false,
            ejected: false,
            tracks: [EMPTY, EMPTY],
            want: false,
            given: 0,
            tx_end: 0,
            tx_wait: None,
            tx_at: 0,
            last_write: 0,
            stuck: false,
            busy_until: 0,
            interleave: 4,
        }
    }

    /// 디스크를 넣는다. 800 KB·400 KB 가 아니면 `false`. 먼저 있던 디스크는 부르는 쪽이 [`Self::flush`] 한다
    pub(crate) fn insert(&mut self, blocks: u32, wp: bool) -> bool {
        if !matches!(blocks, BLOCKS_800K | BLOCKS_400K) {
            return false;
        }
        self.eject();
        (self.blocks, self.wp, self.ejected) = (blocks, wp, false);
        true
    }

    pub(crate) fn eject(&mut self) {
        self.forget();
        (self.blocks, self.switched) = (0, true);
    }

    pub(crate) fn loaded(&self) -> bool {
        self.blocks != 0
    }

    /// 펌웨어가 꺼냈으면 한 번만 `true`
    pub(crate) fn take_ejected(&mut self) -> bool {
        core::mem::take(&mut self.ejected)
    }

    /// 펴 둔 니블을 버린다
    pub(crate) fn forget(&mut self) {
        for t in &mut self.tracks {
            (t.cyl, t.dirty) = (None, false);
        }
        (self.want, self.tx_wait) = (false, None);
    }

    pub(crate) fn dirty(&self) -> bool {
        self.tracks.iter().any(|t| t.dirty)
    }

    pub(crate) fn busy(&self, now: u64) -> bool {
        self.loaded() && now < self.busy_until
    }

    /// LSTRB 가 올라갈 때: 네 줄의 값이 명령이다
    pub(crate) fn strobe(&mut self, reg: u8) {
        match reg {
            0 => self.outward = false,
            4 => self.outward = true,
            1 if self.outward => self.cyl = self.cyl.saturating_sub(1),
            1 => self.cyl = (self.cyl + 1).min(CYLS - 1),
            2 => self.motor = true,
            6 => self.motor = false,
            // 꺼내기: 바뀐 내용을 옮긴 다음 [`Self::service`] 가 뺀다
            7 if self.loaded() => self.ejected = true,
            3 | 11 | 12 => self.switched = false,
            _ => {}
        }
    }

    /// 감지 선 (참 = 높음)
    pub(crate) fn sense(&self, reg: u8, now: u64) -> bool {
        match reg {
            0 => self.outward,
            2 => !self.motor,
            3 => self.switched,
            // MFM 드라이브가 아님, 양면 드라이브, 드라이브 있음
            5 | 7 => false,
            8 => !self.loaded() || self.ejected,
            9 => !self.wp,
            10 => self.cyl != 0,
            // 회전계: 한 바퀴에 60 번
            11 => {
                let turn = LENS[zone(self.cyl)] as u64 * BYTE;
                self.motor && ((now % turn) * 120 / turn) & 1 != 0
            }
            14 => !self.motor,
            _ => true,
        }
    }

    /// 상태 저장: 머리 자리와 방향·모터 (3 바이트). 디스크 내용은 이미지에 있다
    pub(crate) fn write_state(&self, w: &mut Writer<'_>) {
        w.u8(self.cyl);
        w.flag(self.outward);
        w.flag(self.motor);
    }

    pub(crate) fn read_state(&mut self, r: &mut Reader<'_>) {
        self.cyl = r.u8().min(CYLS - 1);
        self.outward = r.flag();
        self.motor = r.flag();
        self.forget();
        (self.tx_end, self.busy_until, self.last_write) = (0, 0, 0);
    }

    fn len(&self) -> usize {
        LENS[zone(self.cyl)]
    }

    fn here(&self, side: usize) -> bool {
        self.tracks[side].cyl == Some(self.cyl)
    }

    /// 데이터 읽기: 새 바이트면 비트 7 이 서 있고, 한 번 읽은 것이면 내려가 있다
    pub(crate) fn read(&mut self, side: usize, now: u64) -> u8 {
        if !self.loaded() || !self.motor {
            return 0;
        }
        self.busy_until = now + SETTLE;
        if !self.here(side) {
            self.want = true;
            return 0;
        }
        let at = now / BYTE;
        let v = self.tracks[side].data[(at % self.len() as u64) as usize];
        if at == self.given {
            return v & 0x7F;
        }
        self.given = at;
        v
    }

    fn put(&mut self, v: u8, side: usize) {
        let (len, here) = (self.len(), self.here(side));
        if here && !self.wp && self.motor {
            let t = &mut self.tracks[side];
            t.data[self.tx_at % len] = v;
            t.dirty = true;
        }
        self.tx_at = (self.tx_at + 1) % len;
    }

    fn advance(&mut self, now: u64) {
        while now >= self.tx_end
            && let Some((v, side)) = self.tx_wait.take()
        {
            self.put(v, side);
            self.tx_end += BYTE;
        }
    }

    /// 쓸 바이트를 IWM 에 넣는다
    pub(crate) fn write(&mut self, v: u8, side: usize, now: u64) {
        if !self.loaded() {
            return;
        }
        self.advance(now);
        (self.last_write, self.busy_until, self.stuck) = (now, now + SETTLE, false);
        self.want |= !self.here(side);
        if now < self.tx_end {
            self.tx_wait = Some((v, side));
            return;
        }
        // 이어 쓰는 것이 아니면 지금 머리 밑의 자리부터
        if now - self.tx_end >= BYTE {
            self.tx_at = (now / BYTE % self.len() as u64) as usize;
        }
        self.put(v, side);
        self.tx_end = now + BYTE;
    }

    /// 보내기 상태: 비트 7 = 더 받을 수 있음, 6 = 아직 나가는 중
    pub(crate) fn handshake(&mut self, now: u64) -> u8 {
        self.advance(now);
        u8::from(self.tx_wait.is_none()) << 7 | u8::from(now < self.tx_end) << 6
    }

    /// [`Self::service`] 를 불러야 하는지
    pub(crate) fn pending(&self) -> bool {
        self.want || self.ejected && self.loaded()
    }

    /// 프레임마다: 쓰기가 멎었으면 이미지로 옮길 때
    pub(crate) fn settled(&self, now: u64) -> bool {
        self.dirty() && !self.stuck && now >= self.last_write + SETTLE
    }

    /// 필요한 트랙을 펴거나, 펌웨어가 꺼낸 디스크를 뺀다
    pub(crate) fn service(&mut self, unit: usize, io: &mut dyn BlockIo) {
        if self.ejected && self.loaded() {
            self.flush(unit, io);
            self.eject();
            return;
        }
        self.want = false;
        if self.tracks.iter().any(|t| t.cyl != Some(self.cyl)) {
            self.flush(unit, io);
            for side in 0..2 {
                self.load(side, unit, io);
            }
        }
    }

    fn load(&mut self, side: usize, unit: usize, io: &mut dyn BlockIo) {
        let (cyl, double) = (self.cyl, self.blocks == BLOCKS_800K);
        let t = &mut self.tracks[side];
        (t.cyl, t.dirty) = (Some(cyl), false);
        // 단면 디스크의 뒷면은 포맷되지 않은 채
        t.data.fill(if side == 0 || double { 0xFF } else { 0 });
        if side == 1 && !double {
            return;
        }
        let (n, first) = (sectors(cyl), first_block(cyl, side, double));
        let format = self.interleave & 0x1F | u8::from(double) << 5;
        let mut out = Out { t: &mut t.data, n: 0 };
        for s in order(n, usize::from(self.interleave)).into_iter().take(n) {
            let mut block = [0; 512];
            // 못 읽은 블록은 데이터 없이 둔다: 펌웨어가 읽기 오류로 안다
            let good = io.read(unit, first + u32::from(s), &mut block);
            sector(&mut out, cyl, side as u8, s, format, good.then_some(&block));
        }
    }

    /// 바뀐 트랙을 풀어, 내용이 달라진 블록만 쓴다. 하나라도 실패하면 `false`
    pub(crate) fn flush(&mut self, unit: usize, io: &mut dyn BlockIo) -> bool {
        let double = self.blocks == BLOCKS_800K;
        let mut ok = true;
        for (side, t) in self.tracks.iter_mut().enumerate() {
            let Some(cyl) = t.cyl.filter(|_| core::mem::take(&mut t.dirty)) else { continue };
            if side == 1 && !double {
                continue;
            }
            let first = first_block(cyl, side, double);
            let mut good = true;
            decode(&t.data[..LENS[zone(cyl)]], cyl, side as u8, |s, new| {
                let mut old = [0; 512];
                let block = first + u32::from(s);
                if !(io.read(unit, block, &mut old) && old == *new) {
                    good &= io.write(unit, block, new);
                }
            });
            t.dirty = !good;
            ok &= good;
        }
        self.stuck = !ok;
        ok
    }
}

/// 섹터를 늘어놓는 차례 (펌웨어의 포맷과 같음: 간격만큼 건너뛰고 차 있으면 다음 빈 자리)
fn order(n: usize, interleave: usize) -> [u8; 12] {
    let mut o = [0xFF; 12];
    let mut at = 0;
    for s in 0..n {
        while o[at] != 0xFF {
            at = (at + 1) % n;
        }
        o[at] = s as u8;
        at = (at + interleave) % n;
    }
    o
}

struct Out<'a> {
    t: &'a mut [u8; LEN_MAX],
    n: usize,
}

impl Out<'_> {
    fn put(&mut self, b: &[u8]) {
        self.t[self.n..self.n + b.len()].copy_from_slice(b);
        self.n += b.len();
    }
}

fn sector(out: &mut Out<'_>, cyl: u8, side: u8, s: u8, format: u8, block: Option<&[u8; 512]>) {
    let g = |v: u8| GCR[usize::from(v & 0x3F)];
    for _ in 0..12 {
        out.put(&SYNC);
    }
    let (track, high) = (cyl & 0x3F, side << 5 | cyl >> 6);
    out.put(&[0xD5, 0xAA, 0x96, g(track), g(s), g(high), g(format), g(track ^ s ^ high ^ format), 0xDE, 0xAA, 0xFF]);
    out.put(&SYNC);
    let Some(block) = block else {
        out.n += DATA_NIBS + 7;
        return;
    };
    out.put(&[0xD5, 0xAA, 0xAD, g(s)]);
    let mut data = [0; SECTOR];
    data[SECTOR - 512..].copy_from_slice(block);
    let mut nibs = [0; DATA_NIBS];
    encode(&data, &mut nibs);
    out.put(&nibs);
    out.put(&[0xDE, 0xAA, 0xFF]);
}

/// 524 바이트 → 703 니블: 세 바이트가 네 니블(위 2비트 셋, 아래 6비트 셋), 끝에 세 합
fn encode(data: &[u8; SECTOR], out: &mut [u8; DATA_NIBS]) {
    let mut sum = [0u8; 3];
    let mut n = 0;
    let mut put = |v: [u8; 3], count: usize| {
        let top = v[0] >> 6 << 4 | v[1] >> 6 << 2 | v[2] >> 6;
        for x in [top, v[0], v[1], v[2]].into_iter().take(count) {
            out[n] = GCR[usize::from(x & 0x3F)];
            n += 1;
        }
    };
    for group in data.chunks(3) {
        let mut v = [0; 3];
        sums(&mut sum, group.len(), |i, key| {
            v[i] = group[i] ^ key;
            group[i]
        });
        put(v, group.len() + 1);
    }
    put(sum, 4);
}

/// 한 묶음의 합: 바이트마다 `f(자리, 섞을 값)` 이 원래 바이트를 준다
fn sums(sum: &mut [u8; 3], count: usize, mut f: impl FnMut(usize, u8) -> u8) {
    sum[2] = sum[2].rotate_left(1);
    let mut carry = u16::from(sum[2] & 1);
    let mut key = sum[2];
    for (i, s) in sum.iter_mut().enumerate().take(count) {
        let total = u16::from(*s) + u16::from(f(i, key)) + carry;
        (*s, carry) = (total as u8, total >> 8);
        key = *s;
    }
}

fn value(n: u8) -> Option<u8> {
    GCR.binary_search(&n).ok().map(|v| v as u8)
}

/// 트랙에서 온전한 섹터마다 `f(섹터, 512 바이트)`
fn decode(t: &[u8], cyl: u8, side: u8, mut f: impl FnMut(u8, &[u8; 512])) {
    let at = |i: usize| t[i % t.len()];
    let mark = |i: usize, last: u8| at(i) == 0xD5 && at(i + 1) == 0xAA && at(i + 2) == last;
    for i in (0..t.len()).filter(|&i| mark(i, 0x96)) {
        let mut head = [0; 5];
        if !head.iter_mut().enumerate().all(|(k, h)| value(at(i + 3 + k)).map(|v| *h = v).is_some()) {
            continue;
        }
        let [track, s, high, _, _] = head;
        if head.iter().fold(0, |a, b| a ^ b) != 0 || track != cyl & 0x3F || high != side << 5 | cyl >> 6 || usize::from(s) >= sectors(cyl) {
            continue;
        }
        let Some(j) = (i + 8..i + 60).find(|&j| mark(j, 0xAD)) else { continue };
        let nibs = core::array::from_fn(|k| at(j + 4 + k));
        if value(at(j + 3)) == Some(s)
            && let Some(d) = decode_sector(&nibs)
        {
            f(s, &d);
        }
    }
}

fn decode_sector(nibs: &[u8; DATA_NIBS]) -> Option<[u8; 512]> {
    let mut data = [0; SECTOR];
    let mut sum = [0u8; 3];
    let mut n = 0;
    let mut take = |count: usize| {
        let top = value(nibs[n])?;
        let mut v = [0; 3];
        for (i, v) in v.iter_mut().enumerate().take(count) {
            *v = value(nibs[n + 1 + i])? | (top << (2 * i + 2)) & 0xC0;
        }
        n += count + 1;
        Some(v)
    };
    for group in data.chunks_mut(3) {
        let v = take(group.len())?;
        sums(&mut sum, group.len(), |i, key| {
            group[i] = v[i] ^ key;
            group[i]
        });
    }
    (take(3)? == sum).then(|| core::array::from_fn(|i| data[SECTOR - 512 + i]))
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::vec::Vec;

    struct Ram(Vec<u8>, usize);

    impl BlockIo for Ram {
        fn read(&mut self, _: usize, b: u32, d: &mut [u8; 512]) -> bool {
            d.copy_from_slice(&self.0[b as usize * 512..][..512]);
            true
        }
        fn write(&mut self, _: usize, b: u32, d: &[u8; 512]) -> bool {
            self.0[b as usize * 512..][..512].copy_from_slice(d);
            self.1 += 1;
            true
        }
    }

    fn image(blocks: u32) -> Ram {
        Ram((0..blocks as usize * 512).map(|i| (i.wrapping_mul(167) ^ (i >> 9) ^ (i >> 3)) as u8).collect(), 0)
    }

    #[test]
    fn blocks_cover_the_disk() {
        for (double, blocks) in [(true, BLOCKS_800K), (false, BLOCKS_400K)] {
            let mut next = 0;
            for cyl in 0..CYLS {
                for side in 0..if double { 2 } else { 1 } {
                    assert_eq!(first_block(cyl, side, double), next);
                    next += sectors(cyl) as u32;
                }
            }
            assert_eq!(next, blocks);
        }
    }

    #[test]
    fn every_track_round_trips() {
        for blocks in [BLOCKS_800K, BLOCKS_400K] {
            let mut io = image(blocks);
            let (want, mut got) = (io.0.clone(), 0);
            let mut d = Sony::new();
            assert!(d.insert(blocks, false) && !d.insert(1599, false));
            for cyl in 0..CYLS {
                d.cyl = cyl;
                d.service(UNIT, &mut io);
                for side in 0..blocks as usize / 800 {
                    let first = first_block(cyl, side, blocks == BLOCKS_800K);
                    decode(&d.tracks[side].data[..d.len()], cyl, side as u8, |s, data| {
                        assert_eq!(data[..], want[(first + u32::from(s)) as usize * 512..][..512]);
                        got += 1;
                    });
                }
            }
            assert_eq!((got, io.1), (blocks, 0));
        }
    }

    /// 니블을 고쳐 쓰면 바뀐 블록 하나만 이미지에 적힌다. 쓰기 금지면 안 적힌다
    #[test]
    fn only_changed_sectors_are_written() {
        for wp in [false, true] {
            let mut io = image(BLOCKS_800K);
            let mut d = Sony::new();
            d.insert(BLOCKS_800K, wp);
            (d.cyl, d.motor) = (79, true);
            d.service(UNIT, &mut io);
            let mut full = [0xFF; LEN_MAX];
            let mut out = Out { t: &mut full, n: 0 };
            sector(&mut out, 79, 1, 5, 0x24, Some(&[0x5A; 512]));
            let (n, mut now) = (out.n, 1_000_000);
            // 그 섹터가 있는 자리에 맞춰 시작한다
            let place = order(8, 4).iter().position(|&s| s == 5).unwrap() * n;
            now += ((place + d.len() * 4 - (now / BYTE) as usize % d.len()) % d.len()) as u64 * BYTE;
            for &v in &full[..n] {
                while d.handshake(now) & 0x80 == 0 {
                    now += 1;
                }
                d.write(v, 1, now);
            }
            while d.handshake(now) & 0x40 != 0 {
                now += 1;
            }
            assert!(!d.settled(now) && d.settled(now + SETTLE) != wp);
            assert!(d.flush(UNIT, &mut io));
            assert_eq!(io.1, usize::from(!wp));
            assert_eq!(io.0[(first_block(79, 1, true) as usize + 5) * 512] == 0x5A, !wp);
        }
    }

    #[test]
    fn firmware_lines() {
        let mut d = Sony::new();
        d.strobe(0);
        assert!(!d.sense(0, 0));
        d.strobe(4);
        assert!(d.sense(0, 0) && d.sense(8, 0) && !d.sense(10, 0) && !d.sense(7, 0));
        d.strobe(0);
        d.strobe(1);
        assert!(d.sense(10, 0) && d.sense(14, 0));
        d.strobe(2);
        assert!(!d.sense(14, 0) && !d.sense(2, 0));
        // 펌웨어의 꺼내기
        let mut io = image(BLOCKS_800K);
        d.insert(BLOCKS_800K, false);
        assert!(!d.sense(8, 0));
        d.strobe(7);
        assert!(d.pending() && d.sense(8, 0));
        d.service(UNIT, &mut io);
        assert!(!d.loaded() && !d.pending() && d.take_ejected() && !d.take_ejected());
    }
}
