// made in Kim.T.W. 수정일 : 2026-12-27
//! 프린터 카드와 Super Serial 이 내보낸 글을 USB 의 `PRINTER/PRINTnnnn.TXT`·`SERIALnnnn.TXT` 에 모은다.
//! 한 번 켠 동안은 같은 파일에 이어지고 (모은 것을 통째로 다시 씀), 다시 켜면 새 파일이다.

use crate::Line;
use crate::files::Files;
use a2_core::machine::Machine;
use a2_core::video::{HEIGHT, WIDTH};
use a2_shell::png;
use a2_shell::screen::Monitor;
use a2_shell::cardio::{self, Page};
use core::fmt::Write;
use hal::BspToken;
use io_boot::Storage;

/// 이만큼(프레임) 더 안 오면 쓴다
const SETTLE: u32 = 120;

struct Port {
    page: Page,
    /// 지금 쓰고 있는 파일의 번호 (0 = 아직 없음)
    number: u32,
    /// 아직 안 쓴 글이 있음
    dirty: bool,
    /// 지난번에 쓰지 못함
    failed: bool,
    last: u32,
}

pub struct Printer {
    ports: [Port; 2],
    buf: &'static mut [u8],
    /// Grappler+ 의 그림: 점과 PNG
    dots: &'static mut [u8],
    png: &'static mut [u8],
}

impl Printer {
    pub fn new(t: &BspToken) -> Option<Self> {
        let port = || Some(Port { page: Page::new(hal::uefi::alloc_pages(t, cardio::MAX, false)?), number: 0, dirty: false, failed: false, last: 0 });
        let dots = hal::uefi::alloc_pages(t, WIDTH * HEIGHT, false)?;
        let png = hal::uefi::alloc_pages(t, png::SIZE, false)?;
        Some(Self { ports: [port()?, port()?], buf: hal::uefi::alloc_pages(t, 4096, false)?, dots, png })
    }

    /// Apple 프레임마다 나온 글자를 가져온다
    pub fn take(&mut self, apple: &mut Machine, frame: u32) {
        for (i, p) in self.ports.iter_mut().enumerate() {
            let n = apple.take_printed(i, self.buf);
            if n > 0 {
                p.page.feed(&self.buf[..n]);
                (p.dirty, p.last) = (true, frame);
            }
        }
    }

    /// 화면 프레임마다: 인쇄가 끝났으면 쓴다. 알릴 말을 돌려준다
    pub fn tick(&mut self, files: &mut Files, st: &mut Storage, frame: u32) -> &'static str {
        let mut said = "";
        for i in 0..2 {
            let p = &self.ports[i];
            if p.dirty && (p.page.full() || frame.wrapping_sub(p.last) >= SETTLE) {
                said = if self.save(files, st, i) { ["프린터로 나온 글을 PRINTER 폴더에 저장했습니다", "직렬로 나온 글을 PRINTER 폴더에 저장했습니다"][i] } else { "인쇄한 글 저장 실패" };
            }
        }
        said
    }

    /// Grappler+ 로 시킨 그림을 `PRINTER/PICTnnnn.PNG` 로
    pub fn picture(&mut self, files: &mut Files, st: &mut Storage, apple: &mut Machine) -> &'static str {
        let Ok(dots) = <&mut [u8; WIDTH * HEIGHT]>::try_from(&mut *self.dots) else { return "" };
        if !apple.take_printer_picture(dots) {
            return "";
        }
        let mut last = 0u32;
        if !files.mkdirs(st, &[cardio::DIR]) || files.list(st, cardio::DIR, |n, _| last = last.max(n.strip_prefix("PICT").and_then(|d| d.get(..4)).and_then(|d| d.parse().ok()).unwrap_or(0))).is_err() || last >= 9999 {
            return "그림 인쇄 저장 실패";
        }
        let mut path = Line::new();
        let _ = write!(path, "{}/PICT{:04}.PNG", cardio::DIR, last + 1);
        let ok = png::encode(dots, Monitor::Gray, self.png).is_some_and(|n| files.write(st, path.as_str(), &self.png[..n]));
        crate::diag_note(format_args!("printer: picture {} {}", path.as_str(), if ok { "OK" } else { "FAILED" }));
        if ok { "그림을 PRINTER 폴더에 저장했습니다" } else { "그림 인쇄 저장 실패" }
    }

    /// 끄기 전: 남은 것을 바로
    pub fn flush(&mut self, files: &mut Files, st: &mut Storage) -> bool {
        (0..2).fold(true, |ok, i| if self.ports[i].dirty || self.ports[i].failed { self.save(files, st, i) && ok } else { ok })
    }

    fn save(&mut self, files: &mut Files, st: &mut Storage, i: usize) -> bool {
        let (p, stem) = (&mut self.ports[i], cardio::STEM[i]);
        // 실패해도 새 글이 올 때까지 되풀이하지 않는다 (끄기 전에는 다시)
        (p.dirty, p.failed) = (false, true);
        if p.number == 0 {
            let mut last = 0;
            if !files.mkdirs(st, &[cardio::DIR]) || files.list(st, cardio::DIR, |n, _| last = last.max(cardio::number(stem, n))).is_err() || last >= 9999 {
                return false;
            }
            p.number = last + 1;
        }
        let mut path = Line::new();
        let _ = write!(path, "{}/{stem}{:04}.TXT", cardio::DIR, p.number);
        let ok = files.write(st, path.as_str(), &p.page.text[..p.page.n]);
        crate::diag_note(format_args!("printer: {} {} bytes {}", path.as_str(), p.page.n, if ok { "OK" } else { "FAILED" }));
        p.failed = !ok;
        if ok && p.page.full() {
            p.page.clear();
            p.number = 0;
        }
        ok
    }
}
