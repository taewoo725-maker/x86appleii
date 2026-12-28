// made in Kim.T.W. 수정일 : 2026-12-27
//! 5.25인치 섹터 이미지 ↔ 니블 트랙 (6&2 GCR). X86APPLEII 2.9.11 `src/nib.c` 를 옮김.
//! 보조 버퍼·XOR 순서는 DOS 3.3 RWTS 와 같다: 주소 D5 AA 96, 데이터 D5 AA AD, 끝 DE AA EB.

pub const TRACKS: usize = 35;
/// `.nib` 파일의 트랙 길이
pub const TRACK_LEN: usize = 6656;
/// 섹터 이미지 (35 × 16 × 256)
pub const DSK_SIZE: usize = 143_360;
pub const NIB_SIZE: usize = TRACKS * TRACK_LEN;

/// 섹터 이미지의 섹터 순서
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Order {
    /// `.dsk`·`.do`
    Dos,
    /// `.po`
    Prodos,
}

pub const WRITE_TABLE: [u8; 64] = [
    0x96, 0x97, 0x9A, 0x9B, 0x9D, 0x9E, 0x9F, 0xA6, 0xA7, 0xAB, 0xAC, 0xAD, 0xAE, 0xAF, 0xB2, 0xB3, 0xB4, 0xB5, 0xB6, 0xB7, 0xB9, 0xBA, 0xBB, 0xBC, 0xBD, 0xBE, 0xBF, 0xCB, 0xCD, 0xCE, 0xCF, 0xD3,
    0xD6, 0xD7, 0xD9, 0xDA, 0xDB, 0xDC, 0xDD, 0xDE, 0xDF, 0xE5, 0xE6, 0xE7, 0xE9, 0xEA, 0xEB, 0xEC, 0xED, 0xEE, 0xEF, 0xF2, 0xF3, 0xF4, 0xF5, 0xF6, 0xF7, 0xF9, 0xFA, 0xFB, 0xFC, 0xFD, 0xFE, 0xFF,
];
/// 물리 섹터 → 이미지 안의 섹터 (DOS 순서, ProDOS 순서)
pub const DOS_SKEW: [u8; 16] = [0, 7, 14, 6, 13, 5, 12, 4, 11, 3, 10, 2, 9, 1, 8, 15];
pub const PRODOS_SKEW: [u8; 16] = [0, 8, 1, 9, 2, 10, 3, 11, 4, 12, 5, 13, 6, 14, 7, 15];

fn skew(order: Order) -> &'static [u8; 16] {
    match order {
        Order::Dos => &DOS_SKEW,
        Order::Prodos => &PRODOS_SKEW,
    }
}

fn rev2(b: u8) -> u8 {
    ((b & 1) << 1) | ((b >> 1) & 1)
}

/// 256 바이트 → 343 니블 (마지막 = 체크섬)
fn encode_sector(data: &[u8], out: &mut [u8]) {
    let mut v = [0u8; 342];
    for x in 0..86usize {
        v[85 - x] = (rev2(data[(257 - x) & 0xFF]) << 4) | (rev2(data[171 - x]) << 2) | rev2(data[85 - x]);
    }
    for (d, s) in v[86..].iter_mut().zip(data) {
        *d = s >> 2;
    }
    let mut prev = 0;
    for (o, &b) in out.iter_mut().zip(&v) {
        *o = WRITE_TABLE[usize::from(b ^ prev)];
        prev = b;
    }
    out[342] = WRITE_TABLE[usize::from(prev)];
}

/// 343 니블 → 256 바이트. 모르는 니블·체크섬 틀림이면 `None`
fn decode_sector(input: &[u8; 343]) -> Option<[u8; 256]> {
    let mut v = [0u8; 342];
    let mut prev = 0u8;
    for (i, &n) in input.iter().enumerate() {
        let t = WRITE_TABLE.binary_search(&n).ok()? as u8;
        if i == 342 {
            if t != prev {
                return None;
            }
        } else {
            prev ^= t;
            v[i] = prev;
        }
    }
    let mut data = [0; 256];
    for (y, d) in data.iter_mut().enumerate() {
        *d = (v[86 + y] << 2) | rev2((v[y % 86] >> (2 * (y / 86))) & 3);
    }
    Some(data)
}

/// 물리 섹터 16개로 니블 트랙 만들기 (`sector(p)` = 물리 섹터 p 의 256 바이트)
pub fn encode_track<'a>(sector: impl Fn(usize) -> &'a [u8], track: u8, volume: u8, out: &mut [u8; TRACK_LEN]) {
    fn put(out: &mut [u8; TRACK_LEN], n: &mut usize, bytes: &[u8]) {
        out[*n..*n + bytes.len()].copy_from_slice(bytes);
        *n += bytes.len();
    }
    let pair = |v: u8| [(v >> 1) | 0xAA, v | 0xAA];
    out.fill(0xFF);
    let mut n = 48; // 앞 틈
    for ps in 0..16u8 {
        put(out, &mut n, &[0xD5, 0xAA, 0x96]);
        for v in [volume, track, ps, volume ^ track ^ ps] {
            put(out, &mut n, &pair(v));
        }
        put(out, &mut n, &[0xDE, 0xAA, 0xEB]);
        n += 6;
        put(out, &mut n, &[0xD5, 0xAA, 0xAD]);
        encode_sector(sector(usize::from(ps)), &mut out[n..n + 343]);
        n += 343;
        put(out, &mut n, &[0xDE, 0xAA, 0xEB]);
        n += 27;
    }
}

/// 섹터 이미지의 한 트랙 → 니블 트랙
pub fn encode_image_track(img: &[u8], order: Order, track: usize, out: &mut [u8; TRACK_LEN]) {
    let k = skew(order);
    encode_track(|p| &img[(track * 16 + usize::from(k[p])) * 256..][..256], track as u8, 254, out);
}

/// 니블 트랙에서 주소 필드를 차례로 찾아 `f(볼륨, 트랙, 섹터, 데이터)` 를 부른다. `f` 가 `true` 면 멈춘다
fn each_sector(nib: &[u8; TRACK_LEN], mut want: impl FnMut(u8, u8) -> bool, mut f: impl FnMut(u8, u8, Option<[u8; 256]>) -> bool) {
    let at = |i: usize| nib[i % TRACK_LEN];
    let pair = |i: usize| ((at(i) << 1) | 1) & at(i + 1);
    for i in 0..TRACK_LEN {
        if at(i) != 0xD5 || at(i + 1) != 0xAA || at(i + 2) != 0x96 {
            continue;
        }
        let (vol, trk, sec, chk) = (pair(i + 3), pair(i + 5), pair(i + 7), pair(i + 9));
        if vol ^ trk ^ sec != chk || !want(trk, sec) {
            continue;
        }
        let Some(j) = (i + 11..i + 51).find(|&j| at(j) == 0xD5 && at(j + 1) == 0xAA && at(j + 2) == 0xAD) else { continue };
        let buf = core::array::from_fn(|k| at(j + 3 + k));
        if f(vol, sec, decode_sector(&buf)) {
            return;
        }
    }
}

/// 물리 섹터 하나 (`track` 이 `None` 이면 트랙 번호를 안 봄). `(데이터, 볼륨)`
pub fn read_phys(nib: &[u8; TRACK_LEN], track: Option<u8>, sector: u8) -> Option<([u8; 256], u8)> {
    let mut got = None;
    each_sector(
        nib,
        |t, s| s == sector && track.is_none_or(|w| w == t),
        |vol, _, data| {
            got = data.map(|d| (d, vol));
            true
        },
    );
    got
}

/// 니블 트랙 → 섹터 이미지의 한 트랙. 16 섹터를 모두 찾았으면 `true`
pub fn decode_image_track(nib: &[u8; TRACK_LEN], order: Order, track: usize, img: &mut [u8]) -> bool {
    let k = skew(order);
    let mut found = 0u16;
    each_sector(
        nib,
        |t, s| usize::from(t) == track && s < 16,
        |_, sec, data| {
            if let Some(d) = data {
                img[(track * 16 + usize::from(k[usize::from(sec)])) * 256..][..256].copy_from_slice(&d);
                found |= 1 << sec;
            }
            false
        },
    );
    found == 0xFFFF
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::{vec, vec::Vec};

    fn image() -> Vec<u8> {
        (0..DSK_SIZE).map(|i| (i.wrapping_mul(31) ^ (i >> 9)) as u8).collect()
    }

    #[test]
    fn table_is_sorted() {
        assert!(WRITE_TABLE.is_sorted());
    }

    #[test]
    fn round_trip_both_orders() {
        let img = image();
        for order in [Order::Dos, Order::Prodos] {
            let mut out = vec![0; DSK_SIZE];
            let mut nib = [0; TRACK_LEN];
            for t in 0..TRACKS {
                encode_image_track(&img, order, t, &mut nib);
                assert!(decode_image_track(&nib, order, t, &mut out));
            }
            assert_eq!(img, out, "{order:?}");
        }
    }

    #[test]
    fn damaged_sector_is_reported() {
        let mut nib = [0; TRACK_LEN];
        encode_image_track(&image(), Order::Dos, 3, &mut nib);
        nib[48 + 30] = 0x00;
        assert!(!decode_image_track(&nib, Order::Dos, 3, &mut vec![0; DSK_SIZE]));
    }
}
