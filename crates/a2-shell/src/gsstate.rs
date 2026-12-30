// made in Kim.T.W. 수정일 : 2026-12-28
//! Apple IIgs 의 상태 저장·불러오기. 규칙은 `store.rs` 와 같다: 디스크는 이름만 남기고, 불러올 때 파일에서 다시 넣는다.
//! IIgs 는 하드 디스크로 켜는 일이 많아 하드 디스크도 함께 맞춘다.

use crate::disks::{Disks, Note};
use crate::files::Files;
use crate::gs::Gs;
use crate::harddisk::HardDisks;
use crate::store::{Store, state_name};
use a2_core::state::StateError;
use a2_core::machine::System;
use a2_shell::disklist::Name;
use a2_shell::gsfile::{HEAD, Head};
use a2_shell::{machines, statefile};
use core::fmt::Write;
use io_boot::Storage;
use io_svc::status;

const FAILED: Note = "상태 저장 실패";
const BAD: Note = "상태 파일이 아니거나 다른 판입니다";

fn dir() -> &'static str {
    machines::info(System::Gs).states
}

fn path(name: &str) -> crate::Line {
    let mut p = crate::Line::new();
    let _ = write!(p, "{}/{name}", dir());
    p
}

/// 상태 저장. `quick` 이면 `QUICK.STA`, 아니면 다음 번호의 새 파일
pub fn save(files: &mut Files, st: &mut Storage, disks: &mut Disks, hard: &HardDisks, g: &mut Gs, speed: u8, fixed: Option<&str>) -> Note {
    if !disks.save_all(files, st, &mut g.iigs) {
        return "디스크를 저장하지 못해 상태를 저장하지 않았습니다";
    }
    if !files.mkdirs(st, &[statefile::DIR, dir()]) {
        return FAILED;
    }
    let Some(name) = state_name(files, st, dir(), fixed) else { return FAILED };
    let ([d1, d2, ..], [h1, h2]) = (disks.names, hard.names());
    let ([p1, p2, ..], [q1, q2]) = (disks.protect, hard.protect);
    Head { speed, protect: [p1, p2, q1, q2], disk: [d1, d2, h1, h2] }.write(g.state);
    let Some(n) = g.iigs.save_state(&mut g.state[HEAD..]) else { return FAILED };
    let from = hal::time::tsc();
    if !files.write(st, path(name.as_str()).as_str(), &g.state[..HEAD + n]) {
        return FAILED;
    }
    hard.save_marks(files, st, path(name.as_str()).as_str());
    crate::diag_note(format_args!("state: saved {} ({} KB, {} ms)", name.as_str(), (HEAD + n) / 1024, files.millis(from)));
    if fixed.is_some() { "빠른 저장했습니다 (F7 로 불러오기)" } else { "새 파일에 상태를 저장했습니다 (Alt+F7 목록)" }
}

/// 상태 파일 목록을 고르기 창의 목록에 (크기가 저마다 달라 이름과 가장 작은 크기만 본다)
pub fn scan(files: &mut Files, st: &mut Storage, disks: &mut Disks) {
    disks.list.clear();
    let list = &mut disks.list;
    // 폴더가 없으면 빈 목록
    let _ = files.list(st, dir(), |name, size| {
        let ours = name.len() > 4 && name.get(name.len() - 4..).is_some_and(|e| e.eq_ignore_ascii_case(".sta"));
        if ours
            && size > HEAD as u64
            && let Some(n) = Name::new(name)
        {
            list.add(n);
        }
    });
}

/// 상태 불러오기. 성공하면 속도를 함께 돌려준다
pub fn load(t: &hal::BspToken, files: &mut Files, st: &mut Storage, disks: &mut Disks, hard: &mut HardDisks, g: &mut Gs, name: &str) -> (Note, Option<u8>) {
    let n = match files.read(st, path(name).as_str(), g.state) {
        Ok(n) => n,
        Err(status::NOT_FOUND) => return ("저장한 상태가 없습니다 (F8 = 빠른 저장)", None),
        Err(_) => return ("상태 파일을 읽을 수 없습니다", None),
    };
    let Some((head, body)) = Head::read(&g.state[..n]) else { return (BAD, None) };
    // 디스크를 바꾸기 전에: 넣을 수 있는 상태인지, 지금 디스크의 바뀐 내용이 저장되는지
    match g.iigs.check_state(body) {
        Ok(()) => {}
        Err(StateError::OtherRom) => return ("다른 ROM 에서 저장한 상태입니다", None),
        Err(StateError::OtherMemory) => return ("메모리 크기가 다를 때 저장한 상태입니다", None),
        Err(StateError::Bad) => return (BAD, None),
    }
    if !disks.save_all(files, st, &mut g.iigs) {
        return ("디스크를 저장하지 못해 불러오지 않았습니다", None);
    }
    let mut missing = false;
    // 1번과 2번을 맞바꾼 상태도 되게 먼저 모두 꺼낸다. 플로피는 넣을 파일이 다른 드라이브에 있어도
    for d in 0..4 {
        if d < 2 || disks.names[d].is_some() && head.disk[..2].contains(&disks.names[d]) {
            disks.eject(files, Some(st), &mut g.iigs, d);
        }
    }
    // 가상 하드에 쓴 것을 먼저 폴더에. 같은 폴더의 가상 하드는 다시 만들지 않고 그대로 둔다
    if !hard.flush_all(files, st) {
        return ("가상 하드를 USB 에 쓰지 못해 불러오지 않았습니다", None);
    }
    let mounted = hard.names();
    let keep = [0, 1].map(|u| head.disk[2 + u].is_some_and(|name| crate::harddisk::is_virtual(&name) && mounted[u] == Some(name)));
    for u in 0..2 {
        if !keep[u] {
            hard.eject(&mut g.iigs, u);
        }
    }
    for d in 0..2 {
        disks.protect[d] = head.protect[d];
        if let Some(name) = head.disk[d] {
            missing |= !disks.insert(files, st, &mut g.iigs, d, name).is_empty();
        }
        hard.protect[d] = head.protect[2 + d];
        if keep[d] {
            hard.set_protect(&mut g.iigs, d, head.protect[2 + d]);
        } else if let Some(name) = head.disk[2 + d] {
            missing |= !hard.insert(t, files, st, &mut g.iigs, d, name).is_empty();
        }
    }
    if g.iigs.load_state(body).is_err() {
        return (BAD, None);
    }
    if !hard.check_marks(files, st, &mut g.iigs, path(name).as_str()) {
        crate::diag_note(format_args!("state: loaded {name}, vhd protected"));
        return ("상태를 불러왔지만 가상 하드 내용이 저장 때와 달라 쓰기 금지로 했습니다", Some(head.speed));
    }
    crate::diag_note(format_args!("state: loaded {name}"));
    (if missing { "상태를 불러왔지만 디스크 파일을 찾지 못했습니다" } else { "상태를 불러왔습니다" }, Some(head.speed))
}

/// 화면을 `SCREENSHOTS/X86APPLEII_nnnn.PNG` 로 (640×400)
pub fn screenshot(files: &mut Files, st: &mut Storage, g: &mut Gs, monitor: a2_shell::screen::Monitor) -> Note {
    use a2_core::iigs::{SCREEN_H, SCREEN_W};
    g.iigs.screen(g.screen);
    let (screen, out) = (&*g.screen, &mut *g.state);
    Store::save_picture(files, st, |files, st, path| a2_shell::png::encode_rgb(screen, SCREEN_W, SCREEN_H, monitor, out).is_some_and(|n| files.write(st, path, &out[..n])))
}
