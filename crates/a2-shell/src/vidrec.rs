// made in Kim.T.W. 수정일 : 2026-12-28
//! 영상 녹화(MJPEG AVI) 만들기 — X86MSX `msx-core/src/vidrec.rs` 를 그대로 옮긴 것(MSX 화면만 담는 길은 빼고 보이는 화면만).
//! 영상 = JPEG 품질 80, 소리 = 48 kHz 16비트 모노, 두 장(큰 화면은 네 장)에 한 장. 녹화 중에는 버퍼에만 쌓고 멈출 때 한 번에 쓴다.

use crate::jpegw::encode_rgb;

/// 앞 머리 자리 (hdrl + LIST movi 머리)
pub const HDR: usize = 512;
/// 색인 최대 개수 (영상 + 소리 덩이 합계)
pub const IDX_MAX: usize = 200_000;
/// 버퍼 끝의 색인 자리
pub const IDX_BYTES: usize = IDX_MAX * 16;
/// JPEG 품질
pub const QUALITY: i32 = 80;
/// 폴더·확장자
pub const DIR: &str = "Video";
pub const EXT: &str = ".avi";

fn le32(p: &mut [u8], v: u32) {
    p[..4].copy_from_slice(&v.to_le_bytes());
}
fn le16(p: &mut [u8], v: u32) {
    p[..2].copy_from_slice(&(v as u16).to_le_bytes());
}
fn fourcc(s: &[u8; 4]) -> u32 {
    u32::from_le_bytes(*s)
}

/// 녹화 크기: 보이는 화면을 가로 640 이하로 줄인다. 돌려줌 = (폭, 높이, 줄임 배수)
pub fn dims(scr_w: u32, scr_h: u32) -> Option<(u32, u32, u32)> {
    let sc = scr_w.div_ceil(640).max(1);
    let (w, h) = ((scr_w / sc) & !7, (scr_h / sc) & !7);
    (w >= 64 && h >= 64 && w * h * 3 <= (2 << 20)).then_some((w, h, sc))
}

/// 몇 프레임에 한 장
pub fn step(w: u32, h: u32) -> u32 {
    if w * h > 200_000 { 4 } else { 2 }
}

/// `Video/X86APPLE_0000.avi` 의 번호 부분을 읽는다
pub fn number_of(name: &str) -> Option<u32> {
    name.strip_prefix("X86APPLE_")?.strip_suffix(EXT)?.parse().ok()
}

/// 한 장 만들기 — 보이는 화면 전체 (9.0.23 `vrec_fill` 의 `shot_full`): 프레임 버퍼 `fb`(`fw × fh`, 한 점 u32)를 `sc` 분의 1 로 줄임
/// (줄일 때는 가로 두 점 평균). `bgr` = 점이 `0x00RRGGBB`. 크기가 안 맞으면 검정.
#[allow(clippy::too_many_arguments)]
pub fn fill_fb(fb: &[u32], fw: u32, fh: u32, bgr: bool, sc: u32, w: u32, h: u32, rgb: &mut [u8]) {
    let (sc, w, h, fw) = (sc.max(1) as usize, w as usize, h as usize, fw as usize);
    let row = w * 3;
    if rgb.len() < row * h {
        return;
    }
    rgb[..row * h].fill(0);
    if w * sc > fw || h * sc > fh as usize || fb.len() < fw * fh as usize {
        return;
    }
    let near = usize::from(sc > 1);
    let (ri, bi) = if bgr { (16, 0) } else { (0, 16) };
    for (y, o) in rgb[..row * h].chunks_exact_mut(row).enumerate() {
        let src = &fb[y * sc * fw..y * sc * fw + fw];
        for (x, d) in o.as_chunks_mut::<3>().0.iter_mut().enumerate() {
            let (a, b) = (src[x * sc], src[x * sc + near]);
            let mix = |s: u32| ((((a >> s) & 255) + ((b >> s) & 255)) >> 1) as u8;
            d.copy_from_slice(&[mix(ri), mix(8), mix(bi)]);
        }
    }
}

/// 녹화 상태 (버퍼는 부른 쪽이 줌: `[머리 512][movi 덩이들 …][색인 자리 IDX_BYTES]`)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VidRec {
    /// 지금까지 쓴 바이트 (머리 포함)
    pub n: u32,
    pub frames: u32,
    pub samples: u32,
    pub idx_n: u32,
    pub w: u32,
    pub h: u32,
    pub maxchunk: u32,
    movi: u32,
}

impl VidRec {
    /// 녹화 시작 (`w`·`h` = [`dims`] 가 준 크기)
    pub fn new(w: u32, h: u32) -> Self {
        Self { n: HDR as u32, frames: 0, samples: 0, idx_n: 0, w, h, maxchunk: 0, movi: HDR as u32 - 4 }
    }

    /// 덩이 하나를 `n` 자리에 이어 붙이는 데 쓸 수 있는 한도 (색인·여유 뺀 것)
    fn limit(buf: &[u8]) -> usize {
        buf.len().saturating_sub(IDX_BYTES)
    }

    /// 9.0.23 `vrec_chunk`: `data`(`None` 이면 `n + 8` 자리에 이미 있음, 길이 `len`)를 `id` 덩이로 붙임. 모자라면 `false`
    fn chunk(&mut self, buf: &mut [u8], id: &[u8; 4], data: Option<&[u8]>, len: usize) -> bool {
        let need = 8 + len + (len & 1);
        if self.n as usize + need + 16 * (self.idx_n as usize + 2) + 64 > Self::limit(buf) || self.idx_n as usize >= IDX_MAX {
            return false;
        }
        let p = self.n as usize;
        buf[p..p + 4].copy_from_slice(id);
        le32(&mut buf[p + 4..], len as u32);
        if let Some(d) = data {
            buf[p + 8..p + 8 + len].copy_from_slice(&d[..len]);
        }
        if len & 1 != 0 {
            buf[p + 8 + len] = 0;
        }
        let at = buf.len() - IDX_BYTES + self.idx_n as usize * 16;
        le32(&mut buf[at..], fourcc(id));
        le32(&mut buf[at + 4..], 0x10);
        le32(&mut buf[at + 8..], self.n - self.movi);
        le32(&mut buf[at + 12..], len as u32);
        self.idx_n += 1;
        self.n += need as u32;
        self.maxchunk = self.maxchunk.max(len as u32);
        true
    }

    /// 한 장 + 그 사이 소리(`audio`, 모노 i16 표본)를 붙임: `rgb`(`w × h × 3`)를 JPEG 로 압축해 바로 버퍼에 둔다 (9.0.23 `vrec_frame` 끝부분).
    /// 모자라거나 압축이 안 되면 `false` (녹화를 멈출 때)
    pub fn add_frame(&mut self, buf: &mut [u8], rgb: &[u8], audio: &[i16]) -> bool {
        let dst = self.n as usize + 8;
        let used = dst + 16 * (self.idx_n as usize + 2) + 64 + audio.len() * 2 + 16;
        let room = Self::limit(buf).saturating_sub(used);
        let jl = if room > 1024 { encode_rgb(rgb, self.w as usize, self.h as usize, self.w as usize * 3, QUALITY, &mut buf[dst..dst + room.min(0x7FFF_FFFF)]) } else { 0 };
        self.emit(buf, jl, audio)
    }

    fn emit(&mut self, buf: &mut [u8], jl: usize, audio: &[i16]) -> bool {
        if jl == 0 || !self.chunk(buf, b"00dc", None, jl) {
            return false;
        }
        self.add_audio(buf, audio)
    }

    fn add_audio(&mut self, buf: &mut [u8], audio: &[i16]) -> bool {
        let mut tmp = [0u8; 8192];
        let n = audio.len().min(tmp.len() / 2);
        for (i, s) in audio[..n].iter().enumerate() {
            tmp[i * 2..i * 2 + 2].copy_from_slice(&s.to_le_bytes());
        }
        if !self.chunk(buf, b"01wb", Some(&tmp[..n * 2]), n * 2) {
            return false;
        }
        self.frames += 1;
        self.samples += n as u32;
        true
    }

    /// 9.0.23 `vrec_stop` 의 머리 조립: `idx1` 을 붙이고 앞 512 바이트에 AVI 머리를 씀. 돌려줌 = 파일 전체 길이, 한 장도 없으면 `None`.
    pub fn finish(&mut self, buf: &mut [u8]) -> Option<usize> {
        if self.frames == 0 {
            return None;
        }
        let movi_end = self.n;
        let n = self.n as usize;
        buf[n..n + 4].copy_from_slice(b"idx1");
        le32(&mut buf[n + 4..], self.idx_n * 16);
        let ix = buf.len() - IDX_BYTES;
        for i in 0..self.idx_n as usize {
            let (src, dst) = (ix + i * 16, n + 8 + i * 16);
            buf.copy_within(src..src + 16, dst);
        }
        let total = self.n + 8 + self.idx_n * 16;
        buf[..HDR].fill(0);
        let sr = if self.samples != 0 { self.samples } else { self.frames * 1600 };
        let us = u64::from(sr) * 1_000_000 / (48_000 * u64::from(self.frames));
        let (w, h, frames, maxchunk) = (self.w, self.h, self.frames, self.maxchunk);
        let b = &mut buf[..];
        let mut p = 0usize;
        b[p..p + 4].copy_from_slice(b"RIFF");
        le32(&mut b[p + 4..], total - 8);
        b[p + 8..p + 12].copy_from_slice(b"AVI ");
        p += 12;
        let hdrl = p;
        b[p..p + 4].copy_from_slice(b"LIST");
        b[p + 8..p + 12].copy_from_slice(b"hdrl");
        p += 12;
        b[p..p + 4].copy_from_slice(b"avih");
        le32(&mut b[p + 4..], 56);
        le32(&mut b[p + 8..], us as u32);
        le32(&mut b[p + 12..], (u64::from(movi_end - HDR as u32) * 1_000_000 / (us * u64::from(frames) + 1) + 1) as u32);
        le32(&mut b[p + 16..], 0);
        le32(&mut b[p + 20..], 0x10 | 0x100);
        le32(&mut b[p + 24..], frames);
        le32(&mut b[p + 28..], 0);
        le32(&mut b[p + 32..], 2);
        le32(&mut b[p + 36..], maxchunk + 8);
        le32(&mut b[p + 40..], w);
        le32(&mut b[p + 44..], h);
        p += 64;
        // 영상
        let mut sl = p;
        b[p..p + 4].copy_from_slice(b"LIST");
        b[p + 8..p + 12].copy_from_slice(b"strl");
        p += 12;
        b[p..p + 4].copy_from_slice(b"strh");
        le32(&mut b[p + 4..], 56);
        b[p + 8..p + 12].copy_from_slice(b"vids");
        b[p + 12..p + 16].copy_from_slice(b"MJPG");
        le32(&mut b[p + 28..], sr);
        le32(&mut b[p + 32..], frames * 48_000);
        le32(&mut b[p + 40..], frames);
        le32(&mut b[p + 44..], maxchunk + 8);
        le32(&mut b[p + 48..], 0xFFFF_FFFF);
        le16(&mut b[p + 60..], w);
        le16(&mut b[p + 62..], h);
        p += 64;
        b[p..p + 4].copy_from_slice(b"strf");
        le32(&mut b[p + 4..], 40);
        le32(&mut b[p + 8..], 40);
        le32(&mut b[p + 12..], w);
        le32(&mut b[p + 16..], h);
        le16(&mut b[p + 20..], 1);
        le16(&mut b[p + 22..], 24);
        b[p + 24..p + 28].copy_from_slice(b"MJPG");
        le32(&mut b[p + 28..], w * h * 3);
        p += 48;
        le32(&mut b[sl + 4..], (p - sl - 8) as u32);
        // 소리
        sl = p;
        b[p..p + 4].copy_from_slice(b"LIST");
        b[p + 8..p + 12].copy_from_slice(b"strl");
        p += 12;
        b[p..p + 4].copy_from_slice(b"strh");
        le32(&mut b[p + 4..], 56);
        b[p + 8..p + 12].copy_from_slice(b"auds");
        le32(&mut b[p + 28..], 2);
        le32(&mut b[p + 32..], 96_000);
        le32(&mut b[p + 40..], self.samples);
        le32(&mut b[p + 44..], maxchunk + 8);
        le32(&mut b[p + 48..], 0xFFFF_FFFF);
        le32(&mut b[p + 52..], 2);
        p += 64;
        b[p..p + 4].copy_from_slice(b"strf");
        le32(&mut b[p + 4..], 18);
        le16(&mut b[p + 8..], 1);
        le16(&mut b[p + 10..], 1);
        le32(&mut b[p + 12..], 48_000);
        le32(&mut b[p + 16..], 96_000);
        le16(&mut b[p + 20..], 2);
        le16(&mut b[p + 22..], 16);
        le16(&mut b[p + 24..], 0);
        p += 26;
        le32(&mut b[sl + 4..], (p - sl - 8) as u32);
        le32(&mut b[hdrl + 4..], (p - hdrl - 8) as u32);
        let junk_at = p;
        let movi_list = HDR - 12;
        b[p..p + 4].copy_from_slice(b"JUNK");
        le32(&mut b[p + 4..], (movi_list - junk_at - 8) as u32);
        b[movi_list..movi_list + 4].copy_from_slice(b"LIST");
        le32(&mut b[movi_list + 4..], movi_end - movi_list as u32 - 8);
        b[movi_list + 8..movi_list + 12].copy_from_slice(b"movi");
        Some(total as usize)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_avi_has_header_and_index() {
        let (w, h, sc) = dims(1280, 800).unwrap();
        assert_eq!((w, h, sc, step(w, h)), (640, 400, 2, 4));
        let fb = std::vec![0x0040_8020u32; 1280 * 800];
        let mut rgb = std::vec![0u8; (w * h * 3) as usize];
        fill_fb(&fb, 1280, 800, true, sc, w, h, &mut rgb);
        assert_eq!(&rgb[..3], &[0x40, 0x80, 0x20]);
        let mut buf = std::vec![0u8; IDX_BYTES + (1 << 20)];
        let mut v = VidRec::new(w, h);
        assert!(v.finish(&mut buf).is_none());
        assert!(v.add_frame(&mut buf, &rgb, &[0; 800]));
        let n = v.finish(&mut buf).unwrap();
        assert_eq!((&buf[..4], &buf[8..12]), (&b"RIFF"[..], &b"AVI "[..]));
        assert!(n > HDR && n < buf.len());
        assert_eq!(number_of("X86APPLE_0007.avi"), Some(7));
    }
}
