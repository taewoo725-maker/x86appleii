// made in Kim.T.W. 수정일 : 2026-12-26
//! 부팅 기록 — 드라이버·장치 단계가 남기는 줄을 메모리에 모은다. 화면에 끝 몇 줄을 보이고, 끝낼 때 USB 에 적는다.
//! 안전한 원자 바이트만 써서 `static` 으로 둔다 (쓰는 쪽은 메인 코어).

use core::fmt::Write;
use core::sync::atomic::{AtomicU8, AtomicUsize, Ordering};

/// 들고 있는 줄 수 (넘치면 오래된 줄부터 덮음)
pub const LINES: usize = 160;
/// 한 줄의 가장 긴 바이트 수
// 파일 경로도 이것으로 만들므로 긴 한글 경로가 잘리지 않을 만큼
pub const WIDTH: usize = 384;

static TEXT: [[AtomicU8; WIDTH]; LINES] = [const { [const { AtomicU8::new(0) }; WIDTH] }; LINES];
static COUNT: AtomicUsize = AtomicUsize::new(0);

/// 할당 없는 한 줄 글 (넘치는 글자는 버림)
pub struct Line {
    b: [u8; WIDTH],
    n: usize,
}

impl Line {
    pub fn new() -> Self {
        Self { b: [0; WIDTH], n: 0 }
    }
    pub fn as_str(&self) -> &str {
        core::str::from_utf8(&self.b[..self.n]).unwrap_or("?")
    }
}

impl Write for Line {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        for c in s.chars() {
            let n = c.len_utf8();
            if self.n + n > WIDTH {
                break;
            }
            c.encode_utf8(&mut self.b[self.n..]);
            self.n += n;
        }
        Ok(())
    }
}

/// 기록 한 줄
pub fn diag_note(args: core::fmt::Arguments<'_>) {
    let mut l = Line::new();
    let _ = l.write_fmt(args);
    let at = COUNT.fetch_add(1, Ordering::Relaxed) % LINES;
    for (i, c) in TEXT[at].iter().enumerate() {
        c.store(l.b[i], Ordering::Relaxed);
    }
}

/// 부팅 단계 표시 (멈췄을 때 어느 단계인지 화면에 남게)
pub fn diag_stage(s: &str) {
    diag_note(format_args!("> {s}"));
}

/// 지금까지 남긴 줄 수
pub fn count() -> usize {
    COUNT.load(Ordering::Relaxed)
}

/// 남아 있는 줄 가운데 `i` 번째(0 = 처음 남긴 줄)를 `out` 에 — 덮였거나 없으면 `None`
pub fn line(i: usize, out: &mut [u8; WIDTH]) -> Option<&str> {
    let n = count();
    if i >= n || i + LINES < n {
        return None;
    }
    let mut len = 0;
    for (o, c) in out.iter_mut().zip(&TEXT[i % LINES]) {
        *o = c.load(Ordering::Relaxed);
        if *o == 0 {
            break;
        }
        len += 1;
    }
    core::str::from_utf8(&out[..len]).ok()
}
