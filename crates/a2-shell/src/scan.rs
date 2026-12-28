// made in Kim.T.W. 수정일 : 2026-12-27
//! 디스크 고르기 화면이 읽을 것을 USB 에서 하나씩 가져온다. 기다리지 않는다: 부탁을 넣어 두고, 다음에 불릴 때 답이 왔는지만 본다.

use crate::files::{Files, Side};
use a2_shell::menu::picker::{Need, Picker};
use io_boot::Storage;
use io_svc::dirent::{self, Kind};

/// 한 걸음. 화면에 보일 것이 달라졌으면 `true`
pub fn step(p: &mut Picker, files: &mut Files, st: &mut Storage) -> bool {
    if !p.is_open() {
        files.side_drop();
        return false;
    }
    match files.side_poll(st) {
        Side::Waiting => false,
        // 아직 안 넣었거나 답을 잃음: 지금 필요한 것을 (다시) 부탁한다
        Side::Free => {
            match p.need() {
                Need::Nothing => {}
                Need::List(dir, skip) => files.side_post(st, true, |st, tag| st.client().list(tag, dir.0.as_str(), skip)),
                Need::Read(path, at, len) => files.side_post(st, false, |st, tag| st.client().read(tag, path.0.as_str(), at, len)),
            }
            false
        }
        Side::Failed => {
            p.failed();
            true
        }
        Side::List(count, more, data) => {
            for e in dirent::entries(data) {
                p.add(e.name, e.size, e.mtime, e.kind == Kind::Dir);
            }
            p.listed(count, more);
            true
        }
        Side::Read(data) => {
            p.got(data);
            true
        }
    }
}
