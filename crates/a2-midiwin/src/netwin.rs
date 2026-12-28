// made in Kim.T.W. 수정일 : 2026-12-28
//! X86MSX 네트워크 창에서 무선 창이 쓰는 것만 (유선 창은 옮기지 않았다)

use crate::toolwin::Txt;

/// 부팅 때 주소를 기다리는 시간 기본값 (초)
pub const BOOT_WAIT_DEFAULT: u8 = 15;

/// 창이 보는 망 상태 (IO 코어가 알려 줌)
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NetSt {
    /// `NET_DOWN`·`NET_SETUP`·`NET_UP`
    pub state: i32,
    pub link: bool,
    pub has_ip: bool,
    pub rx: u32,
    pub tx: u32,
    /// IP·마스크·게이트웨이·DNS1·DNS2
    pub info: [u8; 20],
    pub manual: bool,
}

/// 주소 → "a.b.c.d"
pub fn ip_text(a: [u8; 4]) -> Txt<16> {
    let mut t = Txt::new();
    for (i, v) in a.iter().enumerate() {
        if i > 0 {
            t.push(".");
        }
        t.num(u64::from(*v));
    }
    t
}
