// made in Kim.T.W. 수정일 : 2026-12-28
//! 힙 없는 글 조각(X86MSX `toolwin::Txt`)

/// 짧은 글 만들기용 고정 크기 글 상자
#[derive(Clone, Copy)]
pub struct Txt<const N: usize> {
    b: [u8; N],
    n: usize,
}

impl<const N: usize> Txt<N> {
    pub const fn new() -> Self {
        Self { b: [0; N], n: 0 }
    }
    pub fn from(s: &str) -> Self {
        let mut t = Self::new();
        t.push(s);
        t
    }
    /// 덧붙이기 (넘치면 글자 경계에서 자름)
    pub fn push(&mut self, s: &str) -> &mut Self {
        for ch in s.chars() {
            let mut tmp = [0u8; 4];
            let e = ch.encode_utf8(&mut tmp).as_bytes();
            if self.n + e.len() > N {
                break;
            }
            self.b[self.n..self.n + e.len()].copy_from_slice(e);
            self.n += e.len();
        }
        self
    }
    pub fn num(&mut self, v: u64) -> &mut Self {
        let mut d = [0u8; 20];
        let mut k = 0;
        let mut v = v;
        loop {
            d[k] = b'0' + (v % 10) as u8;
            k += 1;
            v /= 10;
            if v == 0 {
                break;
            }
        }
        while k > 0 {
            k -= 1;
            if self.n < N {
                self.b[self.n] = d[k];
                self.n += 1;
            }
        }
        self
    }
    pub fn as_str(&self) -> &str {
        core::str::from_utf8(&self.b[..self.n]).unwrap_or("")
    }
    pub fn len(&self) -> usize {
        self.n
    }
    pub fn is_empty(&self) -> bool {
        self.n == 0
    }
    pub fn clear(&mut self) {
        self.n = 0;
    }
}

impl<const N: usize> core::fmt::Write for Txt<N> {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        self.push(s);
        Ok(())
    }
}

impl<const N: usize> Default for Txt<N> {
    fn default() -> Self {
        Self::new()
    }
}

/// 창 위 PC 포인터 한 번 (9.0.23 `mouse_frame` 의 창 쪽): 움직임·눌림·휠
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Ptr {
    /// 포인터 자리 (화면 화소)
    pub x: i32,
    pub y: i32,
    /// 이번에 움직였는가
    pub moved: bool,
    /// 이번에 새로 눌린 단추 비트 (1 왼쪽, 2 오른쪽)
    pub press: u8,
    /// 왼쪽 단추를 누르고 있는가
    pub held: bool,
    /// 휠 줄 수 (양수 = 위, 한 번에 15 까지)
    pub wheel: i32,
}

// ---- 키 (PS/2 세트 1 눌림 코드, 확장 키는 0x80 더함)
pub const K_ESC: u8 = 0x01;
pub const K_BACK: u8 = 0x0E;
pub const K_TAB: u8 = 0x0F;
pub const K_ENTER: u8 = 0x1C;
pub const K_LSHIFT: u8 = 0x2A;
pub const K_RSHIFT: u8 = 0x36;
pub const K_SPACE: u8 = 0x39;
pub const K_F2: u8 = 0x3C;
/// 오른쪽 Alt (한글 자판의 한/영 키도 같은 번호)
pub const K_RALT: u8 = 0xB8;
pub const K_F3: u8 = 0x3D;
pub const K_F4: u8 = 0x3E;
pub const K_F5: u8 = 0x3F;
pub const K_UP: u8 = 0xC8;
pub const K_DOWN: u8 = 0xD0;
pub const K_LEFT: u8 = 0xCB;
pub const K_RIGHT: u8 = 0xCD;
pub const K_PGUP: u8 = 0xC9;
pub const K_PGDN: u8 = 0xD1;
pub const K_HOME: u8 = 0xC7;
pub const K_END: u8 = 0xCF;
pub const K_INS: u8 = 0xD2;
pub const K_DEL: u8 = 0xD3;

/// 키패드 화살표(확장 접두 없는 48·50·4B·4D)도 화살표로 본다
pub fn nav(code: u8) -> u8 {
    match code {
        0x48 => K_UP,
        0x50 => K_DOWN,
        0x4B => K_LEFT,
        0x4D => K_RIGHT,
        0x49 => K_PGUP,
        0x51 => K_PGDN,
        0x47 => K_HOME,
        0x4F => K_END,
        0x52 => K_INS,
        0x53 => K_DEL,
        c => c,
    }
}

/// 창이 알리는 일
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flow {
    /// 계속
    Stay,
    /// 닫기
    Close,
}

/// US 배열 세트 1 눌림 코드 → 글자 (`upper` = 대문자·윗 기호)
pub fn scan_char(code: u8, upper: bool) -> Option<u8> {
    if code == K_SPACE {
        return Some(b' ');
    }
    KEYTAB
        .iter()
        .find(|(k, _, _)| *k == code)
        .map(|&(_, lo, up)| if upper { up } else { lo })
}

/// (코드, 낮은 글자, 윗 글자)
const KEYTAB: [(u8, u8, u8); 47] = [
    (0x02, b'1', b'!'),
    (0x03, b'2', b'@'),
    (0x04, b'3', b'#'),
    (0x05, b'4', b'$'),
    (0x06, b'5', b'%'),
    (0x07, b'6', b'^'),
    (0x08, b'7', b'&'),
    (0x09, b'8', b'*'),
    (0x0A, b'9', b'('),
    (0x0B, b'0', b')'),
    (0x0C, b'-', b'_'),
    (0x0D, b'=', b'+'),
    (0x10, b'q', b'Q'),
    (0x11, b'w', b'W'),
    (0x12, b'e', b'E'),
    (0x13, b'r', b'R'),
    (0x14, b't', b'T'),
    (0x15, b'y', b'Y'),
    (0x16, b'u', b'U'),
    (0x17, b'i', b'I'),
    (0x18, b'o', b'O'),
    (0x19, b'p', b'P'),
    (0x1E, b'a', b'A'),
    (0x1F, b's', b'S'),
    (0x20, b'd', b'D'),
    (0x21, b'f', b'F'),
    (0x22, b'g', b'G'),
    (0x23, b'h', b'H'),
    (0x24, b'j', b'J'),
    (0x25, b'k', b'K'),
    (0x26, b'l', b'L'),
    (0x2C, b'z', b'Z'),
    (0x2D, b'x', b'X'),
    (0x2E, b'c', b'C'),
    (0x2F, b'v', b'V'),
    (0x30, b'b', b'B'),
    (0x31, b'n', b'N'),
    (0x32, b'm', b'M'),
    (0x33, b',', b'<'),
    (0x34, b'.', b'>'),
    (0x35, b'/', b'?'),
    (0x27, b';', b':'),
    (0x28, b'\'', b'"'),
    (0x1A, b'[', b'{'),
    (0x1B, b']', b'}'),
    (0x2B, b'\\', b'|'),
    (0x29, b'`', b'~'),
];

use crate::font::Font;
use crate::overlay::Canvas;

/// 창이 쓰는 USB 길 (무선 창은 쓰지 않아 X86MSX 의 것에서 비웠다)
pub trait ToolHost {}

/// 도구 창 하나 (X86MSX `ToolWin` 에서 무선 창이 쓰는 것만)
pub trait ToolWin {
    /// 화면 가운데에 그린다. 그린 사각형 `(x, y, w, h)`
    fn draw(&mut self, c: &mut Canvas<'_>, f: &Font, sc: u32, h: &dyn ToolHost) -> (u32, u32, u32, u32);
    /// 지금 눌려 있는 수식 키 (비트 0·1 = 왼쪽·오른쪽 Shift)
    fn mods(&mut self, _m: u8) {}
    /// 키 하나(PS/2 세트 1 눌림 코드)를 처리한다
    fn key(&mut self, code: u8, h: &mut dyn ToolHost) -> Flow;
    /// 키가 없어도 프레임마다 불린다. 다시 그려야 하면 `true`
    fn tick(&mut self, _now_ms: u32) -> bool {
        false
    }
}
