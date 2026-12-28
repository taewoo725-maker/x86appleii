// made in Kim.T.W. 수정일 : 2026-12-26
//! 부팅 USB 읽기 — 드라이버 블록은 USB 를 넘겨받기 전에 펌웨어 길로 한 번만 읽는다.

use hal::BspToken;
use hal::uefi::file::{BootVolume, Error};

pub struct BootVol(pub BootVolume);

impl BootVol {
    pub fn size(&self, t: &BspToken, path: &str) -> Option<u64> {
        self.0.size(t, path)
    }

    pub fn read(&self, t: &BspToken, path: &str, out: &mut [u8]) -> Result<usize, Error> {
        self.0.read(t, path, out)
    }

    /// 폴더 목록은 여기서 주지 않는다 — 부르는 쪽(`drv::list`)이 펌웨어 SimpleFS 로 읽는다
    pub fn list(&self, _dir: &str, _f: &mut dyn FnMut(&str, bool) -> bool) -> bool {
        false
    }
}
