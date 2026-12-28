// made in Kim.T.W. 수정일 : 2026-12-28
// [시험용 소스] diag 전용 — 제품판·개인판에 들어가면 안 됨
//! [오류 기록] 개발자용의 USB 기록. `LOG\DIAG.TXT` = 부팅 기록(일이 있을 때마다 다시 씀), `LOG\PANIC.TXT` = 지난번 패닉.
//! 지울 때: 이 파일, `hal/src/devlog.rs`, 그리고 `[오류 기록]` 표시가 붙은 줄을 지우면 된다.

use crate::files::Files;
use crate::log::{self, diag_note};
use hal::BspToken;
use io_boot::Storage;

/// 지금까지의 기록을 `LOG/DIAG.TXT` 에
fn save(files: &mut Files, st: &mut Storage) {
    let mut out = [0u8; log::LINES * (log::WIDTH + 2)];
    let mut n = 0;
    let mut buf = [0u8; log::WIDTH];
    for i in log::count().saturating_sub(log::LINES)..log::count() {
        if let Some(l) = log::line(i, &mut buf) {
            out[n..n + l.len()].copy_from_slice(l.as_bytes());
            out[n + l.len()..n + l.len() + 2].copy_from_slice(b"\r\n");
            n += l.len() + 2;
        }
    }
    if files.mkdirs(st, &["LOG"]) {
        files.write(st, "LOG/DIAG.TXT", &out[..n]);
    }
}

/// 한 단계를 적고 바로 USB 에 (바로 뒤에서 멈춰도 남게)
pub fn stage(files: &mut Files, st: Option<&mut Storage>, what: core::fmt::Arguments<'_>) {
    diag_note(what);
    if let Some(st) = st {
        save(files, st);
    }
}

/// 켤 때: 지난번 패닉이 있으면 `LOG/PANIC.TXT` 로 옮긴다
pub fn boot(t: &BspToken, files: &mut Files, st: &mut Storage) {
    let mut text = [0u8; hal::devlog::MAX];
    if let Some(n) = hal::devlog::take_panic(t, &mut text) {
        diag_note(format_args!("last run: PANIC (see LOG/PANIC.TXT)"));
        if files.mkdirs(st, &["LOG"]) {
            files.write(st, "LOG/PANIC.TXT", &text[..n]);
        }
    }
    save(files, st);
}
