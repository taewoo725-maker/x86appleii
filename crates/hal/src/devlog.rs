// made in Kim.T.W. 수정일 : 2026-12-28
// [시험용 소스] diag 전용 — 제품판·개인판에 들어가면 안 됨
//! [오류 기록] 패닉(멈춤)의 위치와 까닭을 화면에 내고 UEFI 변수에 남긴다. 다음에 켤 때 앱이 `LOG\PANIC.TXT` 로 옮긴다.
//! 지울 때: 이 파일, `a2-shell/src/devlog.rs`, 그리고 `[오류 기록]` 표시가 붙은 줄을 지우면 된다.

use crate::BspToken;
use core::fmt::Write;

/// UEFI 변수 이름
const NAME: &str = "X86ApplePanic";
/// 남기는 글의 가장 긴 바이트 수
pub const MAX: usize = 400;

struct Buf {
    b: [u8; MAX],
    n: usize,
}

impl Write for Buf {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        for c in s.chars() {
            let len = c.len_utf8();
            if self.n + len > MAX {
                break;
            }
            c.encode_utf8(&mut self.b[self.n..]);
            self.n += len;
        }
        Ok(())
    }
}

/// 패닉 처리기에서 부른다. 펌웨어는 메인 코어에서만 부르므로 다른 코어의 패닉은 남기지 못한다.
pub fn panic_report(info: &core::panic::PanicInfo<'_>) {
    let Some(t) = crate::uefi::panic_token() else { return };
    let mut w = Buf { b: [0; MAX], n: 0 };
    if let Some(l) = info.location() {
        let _ = write!(w, "{}:{}:{}: ", l.file(), l.line(), l.column());
    }
    let _ = write!(w, "{}", info.message());
    let text = core::str::from_utf8(&w.b[..w.n]).unwrap_or("?");
    crate::uefi::diag::nv_set(&t, NAME, text.as_bytes());
    let mut con = crate::uefi::Console::new(&t);
    let _ = writeln!(con, "\nX86APPLEII PANIC\n{text}\n(power off and on; the next boot writes LOG\\PANIC.TXT)");
    con.flush();
}

/// 지난번 패닉 글을 읽고 지운다
pub fn take_panic(t: &BspToken, out: &mut [u8]) -> Option<usize> {
    let n = crate::uefi::diag::nv_get(t, NAME, out)?;
    crate::uefi::diag::nv_set(t, NAME, &[]);
    Some(n)
}
