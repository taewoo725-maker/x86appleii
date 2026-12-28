// made in Kim.T.W. 수정일 : 2026-12-28
//! 영상 녹화(시작·멈춤). X86MSX `shell/src/recctl.rs` 의 영상 쪽을 옮긴 것: 보이는 화면과 그 사이 소리를 버퍼에 쌓고, 멈추면 `Video/` 에 AVI 한 파일로 쓴다.

use crate::files::Files;
use a2_shell::vidrec::{self, VidRec};
use hal::BspToken;
use io_boot::Storage;

/// 화면 오른쪽 위의 녹화 표시가 차지하는 크기 (점)
pub const MARK: usize = 32;
/// 녹화 버퍼 (파일 하나가 USB 쓰기 한도를 넘지 않게)
const BUF: usize = io_boot::STAGE;
/// 화면 한 장 (RGB)
const RGB: usize = 2 << 20;
/// 한 장 사이에 모으는 소리 표본
const ACC: usize = 4096;

pub struct Rec {
    buf: Option<&'static mut [u8]>,
    rgb: Option<&'static mut [u8]>,
    vid: Option<VidRec>,
    acc: [i16; ACC / 4],
    n: usize,
    ctr: u32,
    step: u32,
    sc: u32,
}

impl Rec {
    pub const fn new() -> Self {
        Self { buf: None, rgb: None, vid: None, acc: [0; ACC / 4], n: 0, ctr: 0, step: 4, sc: 1 }
    }

    pub fn on(&self) -> bool {
        self.vid.is_some()
    }

    /// 녹화를 시작한다. 화면이 너무 크거나 메모리가 없으면 `false`
    pub fn start(&mut self, t: &BspToken, scr_w: usize, scr_h: usize) -> bool {
        let Some((w, h, sc)) = vidrec::dims(scr_w as u32, scr_h as u32) else {
            return false;
        };
        if self.buf.is_none() {
            self.buf = hal::uefi::alloc_pages(t, BUF, false);
        }
        if self.rgb.is_none() {
            self.rgb = hal::uefi::alloc_pages(t, RGB, false);
        }
        if self.buf.is_none() || self.rgb.is_none() {
            return false;
        }
        (self.vid, self.n, self.ctr, self.step, self.sc) = (Some(VidRec::new(w, h)), 0, 0, vidrec::step(w, h), sc);
        true
    }

    /// Apple 이 한 프레임 돌 때마다. `sound` = 이번 프레임의 모노 소리, `px` = 지금 보이는 화면. 버퍼가 차면 `false` (멈춰서 저장할 때)
    pub fn feed(&mut self, sound: impl Iterator<Item = i16>, px: &[u32], w: usize, h: usize) -> bool {
        let (Some(v), Some(buf), Some(rgb)) = (self.vid.as_mut(), self.buf.as_deref_mut(), self.rgb.as_deref_mut()) else {
            return true;
        };
        for s in sound {
            if let Some(slot) = self.acc.get_mut(self.n) {
                *slot = s;
                self.n += 1;
            }
        }
        self.ctr += 1;
        if self.ctr < self.step {
            return true;
        }
        self.ctr = 0;
        vidrec::fill_fb(px, w as u32, h as u32, true, self.sc, v.w, v.h, rgb);
        // 녹화 중 표시 자리는 검정으로
        let mark = MARK / self.sc as usize + 1;
        for y in 0..mark.min(v.h as usize) {
            let row = v.w as usize * 3;
            rgb[y * row + row.saturating_sub(mark * 3)..(y + 1) * row].fill(0);
        }
        let ok = v.add_frame(buf, rgb, &self.acc[..self.n]);
        self.n = 0;
        ok
    }

    /// 멈추고 저장한다. 알림 글
    pub fn save(&mut self, files: &mut Files, st: &mut Storage) -> &'static str {
        let (Some(mut v), Some(buf)) = (self.vid.take(), self.buf.as_deref_mut()) else {
            return "";
        };
        let Some(len) = v.finish(buf) else {
            return "녹화한 화면이 없습니다";
        };
        let _ = files.mkdirs(st, &[vidrec::DIR]);
        let mut next = 0;
        let _ = files.list(st, vidrec::DIR, |name, _| {
            if let Some(k) = vidrec::number_of(name) {
                next = next.max(k + 1);
            }
        });
        let mut path = a2_shell::textbuf::Buf::<64>::default();
        let _ = core::fmt::Write::write_fmt(&mut path, format_args!("{}/X86APPLE_{:04}{}", vidrec::DIR, next % 10000, vidrec::EXT));
        let ok = files.write(st, path.as_str(), &buf[..len]);
        crate::diag_note(format_args!("video: {} {} bytes, {} frames {}", path.as_str(), len, v.frames, if ok { "OK" } else { "FAILED" }));
        if ok { "녹화를 Video 폴더에 저장했습니다" } else { "녹화 저장 실패" }
    }
}
