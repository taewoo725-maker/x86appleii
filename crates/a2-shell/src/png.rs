// made in Kim.T.W. 수정일 : 2026-12-27
//! 화면 저장용 PNG (압축 없는 zlib 저장 블록). X86APPLEII 2.9.11 `kernel/fe_state.inc` 의 `do_screenshot` 과 같은 모양:
//! 560×384 (한 줄을 두 번), RGB 8비트, 지금 모니터 색. IIgs 는 보이는 그대로 640×400.

use crate::screen::{self, Monitor};
use a2_core::video::{HEIGHT, WIDTH};

const W: usize = WIDTH;
const H: usize = HEIGHT * 2;
const BLOCK: usize = 65535;
/// 가장 넓은 그림의 한 줄
const ROW_MAX: usize = 640 * 3 + 1;

/// `w`×`h` 그림의 파일 크기: 머리 33 + IDAT(12 + zlib 2 + 블록 머리 + 화면 + 4) + IEND 12
pub const fn size_of(w: usize, h: usize) -> usize {
    let raw = (w * 3 + 1) * h;
    33 + 12 + 2 + raw.div_ceil(BLOCK) * 5 + raw + 4 + 12
}
/// [`encode`] 가 쓰는 크기
pub const SIZE: usize = size_of(W, H);

pub const DIR: &str = "SCREENSHOTS";

fn crc32(data: &[u8]) -> u32 {
    !data.iter().fold(!0u32, |mut c, &b| {
        c ^= u32::from(b);
        for _ in 0..8 {
            c = (c >> 1) ^ (0xEDB8_8320 & (c & 1).wrapping_neg());
        }
        c
    })
}

struct Out<'a> {
    b: &'a mut [u8],
    n: usize,
}

impl Out<'_> {
    fn put(&mut self, d: &[u8]) {
        self.b[self.n..self.n + d.len()].copy_from_slice(d);
        self.n += d.len();
    }

    /// 덩어리를 마친다: `start` = 길이 칸 자리
    fn end_chunk(&mut self, start: usize) {
        let len = (self.n - start - 8) as u32;
        self.b[start..start + 4].copy_from_slice(&len.to_be_bytes());
        let crc = crc32(&self.b[start + 4..self.n]);
        self.put(&crc.to_be_bytes());
    }

    fn chunk(&mut self, kind: &[u8; 4]) -> usize {
        let start = self.n;
        self.put(&[0; 4]);
        self.put(kind);
        start
    }
}

/// `X86APPLEII_0001.PNG` 꼴 이름의 다음 번호 (다른 이름이면 1)
pub fn next_number(name: &str) -> u32 {
    let b = name.as_bytes();
    let ours = b.len() == 19 && b[..11].eq_ignore_ascii_case(b"X86APPLEII_") && b[15..].eq_ignore_ascii_case(b".PNG") && b[11..15].iter().all(u8::is_ascii_digit);
    if ours { b[11..15].iter().fold(0, |v, &c| v * 10 + u32::from(c - b'0')) + 1 } else { 1 }
}

/// `frame`(560×192 색 번호) 을 `out` 에. `out` 이 [`SIZE`] 보다 작으면 `None`
pub fn encode(frame: &[u8], monitor: Monitor, out: &mut [u8]) -> Option<usize> {
    if out.len() < SIZE || frame.len() < WIDTH * HEIGHT {
        return None;
    }
    let pal = screen::palette(monitor);
    write(W, H, out, |y, line| {
        for (rgb, &c) in line.iter_mut().zip(&frame[(y / 2) * WIDTH..]) {
            rgb.copy_from_slice(&pal[usize::from(c & 15)].to_be_bytes()[1..]);
        }
    })
}

/// `0x00RRGGBB` 그림(`w`×`h`, 폭은 640 까지)을 `out` 에. `out` 이 [`size_of`] 보다 작으면 `None`
pub fn encode_rgb(src: &[u32], w: usize, h: usize, monitor: Monitor, out: &mut [u8]) -> Option<usize> {
    if out.len() < size_of(w, h) || src.len() < w * h || w * 3 + 1 > ROW_MAX {
        return None;
    }
    write(w, h, out, |y, line| {
        for (rgb, &c) in line.iter_mut().zip(&src[y * w..]) {
            rgb.copy_from_slice(&screen::tint(c, monitor).to_be_bytes()[1..]);
        }
    })
}

/// 줄마다 `fill(줄 번호, 점들)` 로 채운다. `out` 의 크기는 부르는 쪽이 보았다
fn write(w: usize, h: usize, out: &mut [u8], mut fill: impl FnMut(usize, &mut [[u8; 3]])) -> Option<usize> {
    let row = w * 3 + 1;
    let mut o = Out { b: out, n: 0 };
    o.put(&[0x89, b'P', b'N', b'G', 13, 10, 26, 10]);
    let at = o.chunk(b"IHDR");
    o.put(&(w as u32).to_be_bytes());
    o.put(&(h as u32).to_be_bytes());
    o.put(&[8, 2, 0, 0, 0]);
    o.end_chunk(at);
    let at = o.chunk(b"IDAT");
    o.put(&[0x78, 0x01]);
    let (mut a1, mut a2) = (1u32, 0u32);
    let (mut left, mut blk) = (row * h, 0);
    let mut line = [0u8; ROW_MAX];
    let line = &mut line[..row];
    for y in 0..h {
        fill(y, line[1..].as_chunks_mut::<3>().0);
        for &v in &*line {
            a1 = (a1 + u32::from(v)) % 65521;
            a2 = (a2 + a1) % 65521;
        }
        let mut rest = &line[..];
        while !rest.is_empty() {
            if blk == 0 {
                blk = left.min(BLOCK);
                o.put(&[u8::from(left <= BLOCK)]);
                o.put(&(blk as u16).to_le_bytes());
                o.put(&(!(blk as u16)).to_le_bytes());
            }
            let k = blk.min(rest.len());
            o.put(&rest[..k]);
            rest = &rest[k..];
            blk -= k;
            left -= k;
        }
    }
    o.put(&((a2 << 16) | a1).to_be_bytes());
    o.end_chunk(at);
    let at = o.chunk(b"IEND");
    o.end_chunk(at);
    Some(o.n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbering() {
        assert_eq!(next_number("x86appleii_0007.png"), 8);
        assert_eq!(next_number("OTHER.PNG"), 1);
    }

    #[test]
    fn iigs_picture() {
        let (w, h) = (640, 400);
        let src: Vec<u32> = (0..w * h).map(|i| (i as u32).wrapping_mul(0x01_23_45) & 0xFF_FF_FF).collect();
        let mut out = vec![0; size_of(w, h)];
        assert_eq!(encode_rgb(&src, w, h, Monitor::Color, &mut out), Some(size_of(w, h)));
        let (mut idat, mut raw) = (vec![0; out.len()], vec![0; (w * 3 + 1) * h]);
        let png = crate::pngdec::decode(&out, &mut idat, &mut raw, w as u32, h as u32).expect("풀기");
        for (i, &c) in src.iter().enumerate() {
            let [r, g, b, _] = png.rgba((i % w) as u32, (i / w) as u32);
            assert_eq!((r << 16 | g << 8 | b) as u32, c);
        }
        assert_eq!(encode_rgb(&src, w, h, Monitor::Color, &mut [0; 100]), None);
    }

    /// `A2_PNG=파일` 을 주면 파일로도 남긴다 (다른 해독기로 확인용)
    #[test]
    fn size_and_markers() {
        let mut frame = vec![0u8; WIDTH * HEIGHT];
        for (i, p) in frame.iter_mut().enumerate() {
            *p = ((i % WIDTH) * 16 / WIDTH) as u8;
        }
        let mut out = vec![0; SIZE];
        assert_eq!(encode(&frame, Monitor::Color, &mut out), Some(SIZE));
        assert_eq!(&out[..8], b"\x89PNG\r\n\x1a\n");
        assert_eq!(&out[SIZE - 8..], b"IEND\xAE\x42\x60\x82");
        assert_eq!(encode(&frame, Monitor::Color, &mut [0; 100]), None);
        // 앱의 PNG 해독기로 되읽어 모든 점을 확인
        let (mut idat, mut raw) = (vec![0; SIZE], vec![0; (W * 3 + 1) * H]);
        let png = crate::pngdec::decode(&out, &mut idat, &mut raw, W as u32, H as u32).expect("풀기");
        let pal = screen::palette(Monitor::Color);
        for (x, y) in (0..H).flat_map(|y| (0..W).map(move |x| (x, y))) {
            let [r, g, b, _] = png.rgba(x as u32, y as u32);
            assert_eq!((r << 16 | g << 8 | b) as u32, pal[usize::from(frame[(y / 2) * W + x])]);
        }
        if let Ok(path) = std::env::var("A2_PNG") {
            std::fs::write(path, &out).unwrap();
        }
    }
}
