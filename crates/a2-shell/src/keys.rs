// made in Kim.T.W. 수정일 : 2026-12-30
//! PC 키보드 → Apple II 글자. PS/2(세트 1 스캔 코드)와 USB(HID 보고) 둘 다 같은 키 번호로 바꾼 뒤 한 곳에서 다룬다.
//! Apple II 는 눌린 키 하나의 7비트 ASCII 를 읽으므로, 여기서 나오는 것도 그 글자다(영문 대소문자는 Caps Lock 과 Shift, ][+ 는 코어가 대문자로 바꿈. 화살표는 $08·$15·$0B·$0A).

use crate::hotkeys;

/// 세트 1 번호 (확장 키는 + 0x80)
pub type Code = u8;

pub const F1: Code = 0x3B;
pub const F2: Code = 0x3C;
pub const F3: Code = 0x3D;
pub const F4: Code = 0x3E;
pub const F5: Code = 0x3F;
pub const F6: Code = 0x40;
pub const F7: Code = 0x41;
pub const F8: Code = 0x42;
pub const F9: Code = 0x43;
pub const F10: Code = 0x44;
pub const F11: Code = 0x57;
pub const F12: Code = 0x58;
pub const PRTSC: Code = 0xB7;
/// Pause (PS/2 는 E1 1D 45 로 옴). 번호는 C 판과 같음
pub const PAUSE: Code = 0xC5;
/// Alt+PrtSc 가 내는 SysRq
const SYSRQ: Code = 0x54;
const LSHIFT: Code = 0x2A;
const RSHIFT: Code = 0x36;
const LCTRL: Code = 0x1D;
const RCTRL: Code = 0x9D;
const LALT: Code = 0x38;
const RALT: Code = 0xB8;
const CAPS: Code = 0x3A;

/// USB 키보드의 키 반복: 처음까지·그 뒤 간격 (ms). PS/2 는 키보드가 스스로 되풀이한다
pub const REPEAT_DELAY_MS: u64 = 500;
pub const REPEAT_MS: u64 = 67;

/// 누른 키 하나
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Key {
    /// Apple II 키보드가 내는 7비트 ASCII
    Ascii(u8),
    /// 프로그램 자체 기능 키 (F1~F12 등)
    Fn(Code),
    /// 아무 글자도 내지 않는 그 밖의 키 (단축키로만 씀)
    Other(Code),
}

/// 시프트·컨트롤 상태와 PS/2 확장 접두
pub struct Keyboard {
    /// Caps Lock (대문자 고정). 켤 때 켜져 있음
    pub caps: bool,
    /// 마지막에 누른 키 (0 = 없음)
    held: Code,
    /// 반복할 USB 키와 다음 때 (때가 없으면 다음 [`Self::repeat`] 부터 잼)
    repeating: Option<(Code, Option<u64>)>,
    shift: [bool; 2],
    ctrl: [bool; 2],
    alt: [bool; 2],
    e0: bool,
    skip: u8,
    /// 키패드에서 누르고 있는 키 (세트 1 번호 $47~$53)
    pub keypad: [bool; 13],
    /// 지금 눌려 있는 키 (세트 1 번호)
    pub down: [bool; 256],
    /// 내보낸 [`Key`] 마다 그때의 (키 번호, 수식 키). 앱이 [`Self::press_info`] 로 차례대로 꺼냄
    log: [(Code, u8); 16],
    logged: usize,
    taken: usize,
}

/// 세트 1 0x02~0x35 의 (그냥, 시프트) 글자. 0 = 글자 없음
const PLAIN: &[u8; 0x36] = b"\0\x1b1234567890-=\x08\tQWERTYUIOP[]\r\0ASDFGHJKL;'`\0\\ZXCVBNM,./";
const SHIFTED: &[u8; 0x36] = b"\0\x1b!@#$%^&*()_+\x08\tQWERTYUIOP{}\r\0ASDFGHJKL:\"~\0|ZXCVBNM<>?";

impl Default for Keyboard {
    fn default() -> Self {
        Self::new()
    }
}

impl Keyboard {
    pub fn new() -> Self {
        Self { caps: true, held: 0, repeating: None, shift: [false; 2], ctrl: [false; 2], alt: [false; 2], e0: false, skip: 0, keypad: [false; 13], down: [false; 256], log: [(0, 0); 16], logged: 0, taken: 0 }
    }

    /// 글자 키를 하나라도 누르고 있는지 (//e 의 `$C010` 비트 7)
    pub fn key_down(&self) -> bool {
        (0..=u8::MAX).any(|code| self.down[usize::from(code)] && matches!(self.translate(code), Some(Key::Ascii(_))))
    }

    /// USB 키보드에서 누르고 있는 글자 키의 반복. 화면마다 부르며, 때가 되면 그 글자를 한 번 더 낸다
    pub fn repeat(&mut self, now_ms: u64) -> Option<Key> {
        let (code, due) = self.repeating?;
        let Some(due) = due else {
            self.repeating = Some((code, Some(now_ms + REPEAT_DELAY_MS)));
            return None;
        };
        if now_ms < due {
            return None;
        }
        // 화면이 밀렸어도 한꺼번에 몰아 내지 않는다
        self.repeating = Some((code, Some(now_ms + REPEAT_MS)));
        let k = self.translate(code)?;
        self.emit(code, k)
    }

    /// 지금 누른 글자 키가 Backspace 인지 (← 와 같은 글자를 내므로 창에서 가릴 때)
    pub fn backspace(&self) -> bool {
        self.held == 0x0E
    }

    /// 왼쪽·오른쪽 Alt (//e 의 Open·Solid Apple)
    pub fn apple_keys(&self) -> [bool; 2] {
        self.alt
    }

    /// Ctrl 이 눌려 있는지
    pub fn ctrl_down(&self) -> bool {
        self.ctrl[0] || self.ctrl[1]
    }

    pub fn alt_down(&self) -> bool {
        self.alt[0] || self.alt[1]
    }

    pub fn shift_down(&self) -> bool {
        self.shift[0] || self.shift[1]
    }

    /// 지금 눌린 수식 키 ([`crate::hotkeys`] 의 비트)
    pub fn mods(&self) -> u8 {
        let on = |down: [bool; 2], bit: u8| if down[0] || down[1] { bit } else { 0 };
        on(self.shift, hotkeys::SHIFT) | on(self.ctrl, hotkeys::CTRL) | on(self.alt, hotkeys::ALT)
    }

    /// 다음 [`Key`] 의 (키 번호, 수식 키). 키를 받은 차례와 같다
    pub fn press_info(&mut self) -> (Code, u8) {
        let at = self.taken;
        self.taken += 1;
        self.log[..self.logged].get(at).copied().unwrap_or((0, 0))
    }

    /// 이번에 받은 키를 다 처리함
    pub fn presses_done(&mut self) {
        (self.logged, self.taken) = (0, 0);
    }

    /// PS/2 바이트 하나
    pub fn ps2(&mut self, b: u8) -> Option<Key> {
        if self.skip > 0 {
            self.skip -= 1;
            // 누름은 E1 1D 45, 뗌은 E1 9D C5
            return if self.skip == 0 && b == 0x45 { self.emit(PAUSE, Key::Other(PAUSE)) } else { None };
        }
        match b {
            0xE0 => {
                self.e0 = true;
                None
            }
            0xE1 => {
                self.skip = 2; // Pause 키
                None
            }
            _ => {
                let ext = core::mem::take(&mut self.e0);
                let code = (b & 0x7F) | if ext { 0x80 } else { 0 };
                self.event(code, b & 0x80 == 0)
            }
        }
    }

    fn emit(&mut self, code: Code, k: Key) -> Option<Key> {
        let mods = self.mods();
        if let Some(slot) = self.log.get_mut(self.logged) {
            *slot = (if code == SYSRQ { PRTSC } else { code }, mods);
            self.logged += 1;
        }
        Some(k)
    }

    /// 키 번호의 누름·뗌
    pub fn event(&mut self, code: Code, press: bool) -> Option<Key> {
        let was_down = self.down[usize::from(code)];
        self.down[usize::from(code)] = press;
        if !press && self.repeating.is_some_and(|(c, _)| c == code) {
            self.repeating = None;
        }
        if let Some(k) = code.checked_sub(0x47).and_then(|i| self.keypad.get_mut(usize::from(i))) {
            *k = press;
        }
        match code {
            LSHIFT => self.shift[0] = press,
            RSHIFT => self.shift[1] = press,
            LCTRL => self.ctrl[0] = press,
            RCTRL => self.ctrl[1] = press,
            LALT => self.alt[0] = press,
            RALT => self.alt[1] = press,
            CAPS => {
                // 누르고 있어 되풀이되는 것은 세지 않음
                if press && !was_down {
                    self.caps = !self.caps;
                }
            }
            _ if press => {
                self.held = code;
                self.repeating = None;
                let k = self.translate(code).or_else(|| hotkeys::name(code).map(|_| Key::Other(code)))?;
                return self.emit(code, k);
            }
            _ if self.held == code => self.held = 0,
            _ => {}
        }
        None
    }

    fn translate(&self, code: Code) -> Option<Key> {
        let shift = self.shift[0] || self.shift[1];
        let ctrl = self.ctrl[0] || self.ctrl[1];
        let c = match code {
            0x01..=0x35 => {
                let t = if shift { SHIFTED } else { PLAIN };
                t[usize::from(code)]
            }
            0x39 => b' ',
            0x9C => b'\r',       // 숫자판 Enter
            0xCB => 0x08,        // ←
            0xCD => 0x15,        // →
            0xC8 => 0x0B,        // ↑
            0xD0 => 0x0A,        // ↓
            0xD3 => 0x7F,        // Delete
            0x3B..=0x44 | F11 | F12 | PRTSC => return Some(Key::Fn(code)),
            SYSRQ => return Some(Key::Fn(PRTSC)),
            _ => 0,
        };
        if c == 0 {
            return None;
        }
        let c = match c {
            b'A'..=b'Z' if ctrl => c - b'A' + 1,
            b'A'..=b'Z' if self.caps == shift => c | 0x20,
            _ => c,
        };
        Some(Key::Ascii(c))
    }
}

/// HID 사용 코드 0x04~0x65 → 세트 1 번호 (확장 키 + 0x80). 0x53 부터 키패드
const HID2SC: [u8; 0x66] = [
    0, 0, 0, 0, 0x1E, 0x30, 0x2E, 0x20, 0x12, 0x21, 0x22, 0x23, 0x17, 0x24, 0x25, 0x26, 0x32, 0x31, 0x18, 0x19, 0x10, 0x13, 0x1F, 0x14, 0x16, 0x2F, 0x11,
    0x2D, 0x15, 0x2C, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0A, 0x0B, 0x1C, 0x01, 0x0E, 0x0F, 0x39, 0x0C, 0x0D, 0x1A, 0x1B, 0x2B, 0x2B, 0x27,
    0x28, 0x29, 0x33, 0x34, 0x35, 0x3A, 0x3B, 0x3C, 0x3D, 0x3E, 0x3F, 0x40, 0x41, 0x42, 0x43, 0x44, 0x57, 0x58, 0xB7, 0x46, PAUSE, 0xD2, 0xC7, 0xC9, 0xD3,
    0xCF, 0xD1, 0xCD, 0xCB, 0xD0, 0xC8, 0x45, 0xB5, 0x37, 0x4A, 0x4E, 0x9C, 0x4F, 0x50, 0x51, 0x4B, 0x4C, 0x4D, 0x47, 0x48, 0x49, 0x52, 0x53, 0x56, 0xDD,
];
/// HID 수식 키 비트 0~7 → 세트 1 번호
const MOD2SC: [u8; 8] = [LCTRL, LSHIFT, LALT, 0xDB, RCTRL, RSHIFT, RALT, 0xDC];

/// USB 키보드 하나의 지난 보고
#[derive(Default, Clone, Copy)]
pub struct UsbKbd {
    prev: [u8; 8],
}

impl UsbKbd {
    /// 새 보고에서 뗀 키·누른 키를 `kb` 에 넣고, 글자가 나오면 `out` 으로
    pub fn report(&mut self, r: &[u8; 8], kb: &mut Keyboard, out: &mut dyn FnMut(Key)) {
        if r[2] == 0x01 {
            return; // 동시 누름 넘침
        }
        for (bit, &sc) in MOD2SC.iter().enumerate() {
            if (r[0] ^ self.prev[0]) & (1 << bit) != 0 {
                kb.event(sc, r[0] & (1 << bit) != 0);
            }
        }
        // 뗀 키
        for &u in &self.prev[2..] {
            if u > 3
                && !r[2..].contains(&u)
                && let Some(&sc) = HID2SC.get(usize::from(u))
                && sc != 0
            {
                kb.event(sc, false);
            }
        }
        for &u in &r[2..] {
            if u > 3
                && !self.prev[2..].contains(&u)
                && let Some(&sc) = HID2SC.get(usize::from(u))
                && sc != 0
                && let Some(k) = kb.event(sc, true)
            {
                // 글자만 반복한다 (F 키·단축키 전용 키는 한 번)
                if matches!(k, Key::Ascii(_)) {
                    kb.repeating = Some((sc, None));
                }
                out(k);
            }
        }
        self.prev = *r;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ps2_letters_shift_ctrl_arrows() {
        let mut k = Keyboard::new();
        assert_eq!(k.ps2(0x1E), Some(Key::Ascii(b'A')));
        assert_eq!(k.ps2(0x9E), None);
        k.ps2(0x2A); // 시프트
        assert_eq!(k.ps2(0x02), Some(Key::Ascii(b'!')));
        k.ps2(0xAA);
        assert_eq!(k.ps2(0x02), Some(Key::Ascii(b'1')));
        k.ps2(0x1D); // 컨트롤
        assert_eq!(k.ps2(0x2E), Some(Key::Ascii(3))); // Ctrl-C
        k.ps2(0x9D);
        k.ps2(0xE0);
        assert_eq!(k.ps2(0x4B), Some(Key::Ascii(0x08)));
        assert_eq!(k.ps2(0x58), Some(Key::Fn(F12)));
        assert_eq!(k.ps2(0x1C), Some(Key::Ascii(b'\r')));
        assert_eq!(k.ps2(0x0E), Some(Key::Ascii(0x08)));
        assert_eq!(k.ps2(0x2B), Some(Key::Ascii(b'\\')));
    }

    #[test]
    fn caps_lock_case_and_key_down() {
        let mut k = Keyboard::new();
        assert_eq!(k.ps2(0x1E), Some(Key::Ascii(b'A')));
        assert!(k.key_down());
        k.ps2(0x9E);
        assert!(!k.key_down());
        k.ps2(0x3A); // Caps Lock 끔 (되풀이는 무시)
        k.ps2(0x3A);
        k.ps2(0xBA);
        assert_eq!(k.ps2(0x1E), Some(Key::Ascii(b'a')));
        k.ps2(0x2A);
        assert_eq!(k.ps2(0x1E), Some(Key::Ascii(b'A')));
        let (mut kb, mut u) = (Keyboard::new(), UsbKbd::default());
        u.report(&[0, 0, 0x04, 0, 0, 0, 0, 0], &mut kb, &mut |_| {});
        assert!(kb.key_down());
        u.report(&[0; 8], &mut kb, &mut |_| {});
        assert!(!kb.key_down());
    }

    /// 키패드는 글자를 내지 않고 누르고 있는지만 남긴다. 누른 키마다 번호와 수식 키를 차례대로 꺼낸다
    #[test]
    fn keypad_and_press_info() {
        let (mut k, mut u) = (Keyboard::new(), UsbKbd::default());
        assert_eq!(k.ps2(0x4B), Some(Key::Other(0x4B))); // 키패드 4
        assert!(k.keypad[4]);
        k.ps2(0xCB);
        assert!(!k.keypad[4]);
        // E0 48 = 화살표 위: 키패드 8 이 아님
        k.ps2(0xE0);
        assert_eq!(k.ps2(0x48), Some(Key::Ascii(0x0B)));
        assert!(!k.keypad[1]);
        k.ps2(0x1D); // Ctrl
        k.ps2(0x38); // Alt + PrtSc = SysRq
        assert_eq!(k.ps2(0x54), Some(Key::Fn(PRTSC)));
        // Pause 는 누를 때만 (뗌은 E1 9D C5). PrtSc 앞의 가짜 시프트 E0 2A 는 키가 아님
        assert_eq!([0xE1, 0x1D, 0x45, 0xE1, 0x9D, 0xC5].map(|b| k.ps2(b)), [None, None, Some(Key::Other(PAUSE)), None, None, None]);
        k.ps2(0xE0);
        assert_eq!(k.ps2(0x2A), None);
        assert_eq!([(); 5].map(|()| k.press_info()), [(0x4B, 0), (0xC8, 0), (PRTSC, 6), (PAUSE, 6), (0, 0)]);
        k.presses_done();
        // USB: 키패드 4 · 0 (HID 0x5C · 0x62)
        u.report(&[0, 0, 0x5C, 0x62, 0, 0, 0, 0], &mut k, &mut |_| {});
        assert!(k.keypad[4] && k.keypad[11]);
        u.report(&[0; 8], &mut k, &mut |_| {});
        assert!(!k.keypad.contains(&true));
        assert_eq!(k.press_info().0, 0x4B);
    }

    #[test]
    fn key_down_counts_every_held_key() {
        let mut k = Keyboard::new();
        k.ps2(0x1E); // A
        k.ps2(0x30); // B
        k.ps2(0xB0); // B 뗌
        assert!(k.key_down(), "A 는 아직 눌려 있음");
        k.ps2(0x3A); // Caps Lock 눌렀다 뗌
        k.ps2(0xBA);
        assert!(k.key_down());
        k.ps2(0x9E);
        assert!(!k.key_down());
        k.ps2(0x3B); // F1 은 글자 키가 아님
        assert!(!k.key_down());
    }

    #[test]
    fn usb_keys_repeat_until_released() {
        let (mut k, mut u) = (Keyboard::new(), UsbKbd::default());
        u.report(&[0, 0, 0x4F, 0, 0, 0, 0, 0], &mut k, &mut |_| {}); // →
        assert_eq!(k.repeat(1000), None, "여기서부터 잼");
        assert_eq!(k.repeat(1499), None);
        assert_eq!(k.repeat(1500), Some(Key::Ascii(0x15)));
        assert_eq!(k.repeat(1566), None);
        assert_eq!(k.repeat(1567), Some(Key::Ascii(0x15)));
        assert_eq!(k.repeat(9000), Some(Key::Ascii(0x15)));
        assert_eq!(k.repeat(9001), None, "밀린 만큼 몰아 내지 않음");
        u.report(&[0; 8], &mut k, &mut |_| {});
        assert_eq!(k.repeat(20000), None);
        // F8 은 반복하지 않고, PS/2 키는 키보드가 스스로 반복한다
        u.report(&[0, 0, 0x41, 0, 0, 0, 0, 0], &mut k, &mut |_| {});
        assert_eq!((k.repeat(30000), k.repeat(40000)), (None, None));
        k.ps2(0x1E);
        assert_eq!((k.repeat(50000), k.repeat(60000)), (None, None));
    }

    /// 키보드마다 지난 보고를 따로 두면, 한쪽의 보고가 다른 쪽의 Shift 를 풀지 않는다
    #[test]
    fn two_usb_keyboards_keep_their_own_keys() {
        let (mut k, mut kbds) = (Keyboard::new(), [UsbKbd::default(); 2]);
        kbds[0].report(&[0x02, 0, 0, 0, 0, 0, 0, 0], &mut k, &mut |_| {});
        kbds[1].report(&[0, 0, 0x04, 0, 0, 0, 0, 0], &mut k, &mut |_| {});
        assert!(k.shift_down());
        kbds[1].report(&[0; 8], &mut k, &mut |_| {});
        assert!(k.shift_down());
        kbds[0].report(&[0; 8], &mut k, &mut |_| {});
        assert!(!k.shift_down());
    }

    #[test]
    fn usb_report_presses_once() {
        let (mut k, mut u) = (Keyboard::new(), UsbKbd::default());
        let mut got = [Key::Ascii(0); 4];
        let mut n = 0;
        let mut put = |x| {
            got[n] = x;
            n += 1;
        };
        u.report(&[0x02, 0, 0x04, 0, 0, 0, 0, 0], &mut k, &mut put); // 시프트 + a
        u.report(&[0x02, 0, 0x04, 0, 0, 0, 0, 0], &mut k, &mut put); // 그대로 누름
        u.report(&[0, 0, 0, 0, 0, 0, 0, 0], &mut k, &mut put);
        u.report(&[0, 0, 0x50, 0, 0, 0, 0, 0], &mut k, &mut put); // ←
        assert_eq!(n, 2);
        assert_eq!(&got[..2], &[Key::Ascii(b'a'), Key::Ascii(0x08)]); // Caps Lock + 시프트 = 소문자 (C 판·PC 와 같음)
    }
}
