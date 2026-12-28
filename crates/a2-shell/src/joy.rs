// made in Kim.T.W. 수정일 : 2026-12-27
//! 조이스틱 — 키패드·USB 게임패드·마우스를 Apple 의 패들 0·1 과 단추 0·1 로 (X86APPLEII 2.9.11 `joy_frame` 과 같은 규칙).
//! 순수한 계산만 한다. 받은 것을 모으는 일은 앱의 메인 루프.

/// 연결 방식. 설정 `Joystick=` 의 0~3 (C 판과 같음)
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Joy {
    #[default]
    None,
    Keypad,
    Pad,
    Mouse,
    /// 둘째 게임패드
    Pad2,
}

/// 키보드 조이스틱의 처음 키 [위, 아래, 왼쪽, 오른쪽, 단추 0, 단추 1] (숫자판 8 2 4 6 0 . 의 세트 1 번호)
pub const DEFAULT_KEYS: [u8; 6] = [0x48, 0x50, 0x4B, 0x4D, 0x52, 0x53];

impl Joy {
    pub const ALL: [Self; 5] = [Self::None, Self::Keypad, Self::Pad, Self::Mouse, Self::Pad2];
}

/// 게임 단자에 넣을 값
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Stick {
    pub x: u8,
    pub y: u8,
    pub buttons: [bool; 2],
}

/// `usb_host::hidpad` 의 비트 (위·아래·왼쪽·오른쪽·A·B)
const PAD_UP: i16 = 0x01;
const PAD_DOWN: i16 = 0x02;
const PAD_LEFT: i16 = 0x04;
const PAD_RIGHT: i16 = 0x08;
const PAD_A: i16 = 0x10;
const PAD_B: i16 = 0x20;
/// 스틱이 이보다 적게 움직이면 가운데 (±32768 가운데)
const DEAD: i32 = 4000;
const CENTER: u8 = 127;

/// 모아 둔 입력
pub struct Input {
    /// 게임패드 1·2 의 비트와 X·Y 축 (안 꽂혔으면 없음)
    pad: [Option<(i16, [i16; 2])>; 2],
    mouse: [i32; 2],
    mouse_buttons: u8,
}

impl Default for Input {
    fn default() -> Self {
        Self::new()
    }
}

/// 방향 단추가 눌렸으면 끝, 아니면 스틱의 자리
fn axis(low: bool, high: bool, v: i16) -> u8 {
    let v = i32::from(v);
    match (low, high) {
        // 스틱도 이 비트를 켜므로, 스틱이 움직였으면 스틱의 자리를 쓴다
        _ if v.abs() > DEAD => ((v + 32768) >> 8) as u8,
        (true, false) => 0,
        (false, true) => 255,
        _ => CENTER,
    }
}

impl Input {
    pub const fn new() -> Self {
        Self { pad: [None; 2], mouse: [CENTER as i32; 2], mouse_buttons: 0 }
    }

    /// 게임패드 보고 하나. 풀지 못한 보고(음수)는 버린다
    pub fn pad(&mut self, joy: i16, axes: [i16; 2]) {
        if joy >= 0 {
            self.pad[0] = Some((joy, axes));
        }
    }

    pub fn pad_gone(&mut self) {
        self.pad[0] = None;
    }

    pub fn pad2(&mut self, joy: i16, axes: [i16; 2]) {
        if joy >= 0 {
            self.pad[1] = Some((joy, axes));
        }
    }

    pub fn pad2_gone(&mut self) {
        self.pad[1] = None;
    }

    /// 키보드 조이스틱: 처음 키면 숫자판 규칙(대각선 7·9·1·3 포함), 바꿨으면 고른 여섯 키
    pub fn keyboard(&self, keys: &[u8; 6], keypad: &[bool; 13], down: &[bool; 256]) -> Stick {
        if *keys == DEFAULT_KEYS
            && let Some(s) = self.stick(Joy::Keypad, keypad)
        {
            return s;
        }
        let on = |i: usize| keys[i] != 0 && down[usize::from(keys[i])];
        Stick { x: axis(on(2), on(3), 0), y: axis(on(0), on(1), 0), buttons: [on(4), on(5)] }
    }

    /// 마우스 움직임: 1칸 = 패들 1칸
    pub fn mouse(&mut self, dx: i32, dy: i32, buttons: u8) {
        for (p, d) in self.mouse.iter_mut().zip([dx, dy]) {
            *p = p.saturating_add(d).clamp(0, 255);
        }
        self.mouse_buttons = buttons;
    }

    /// 지금 조이스틱의 자리. 없으면 (게임패드가 안 꽂혔을 때도) `None`. `keypad` 는 [`crate::keys::Keyboard::keypad`]
    pub fn stick(&self, mode: Joy, keypad: &[bool; 13]) -> Option<Stick> {
        match mode {
            Joy::None => None,
            Joy::Keypad => {
                // 세트 1 번호 $47~$53: 7 8 9 - 4 5 6 + 1 2 3 0 .
                let k = |list: [usize; 3]| list.iter().any(|&c| keypad[c - 0x47]);
                let (left, right, up, down) = (k([0x47, 0x4B, 0x4F]), k([0x49, 0x4D, 0x51]), k([0x47, 0x48, 0x49]), k([0x4F, 0x50, 0x51]));
                Some(Stick { x: axis(left, right, 0), y: axis(up, down, 0), buttons: [keypad[0x52 - 0x47], keypad[0x53 - 0x47]] })
            }
            Joy::Pad | Joy::Pad2 => self.pad[usize::from(mode == Joy::Pad2)].map(|(b, [x, y])| {
                let on = |bit: i16| b & bit != 0;
                Stick { x: axis(on(PAD_LEFT), on(PAD_RIGHT), x), y: axis(on(PAD_UP), on(PAD_DOWN), y), buttons: [on(PAD_A), on(PAD_B)] }
            }),
            Joy::Mouse => Some(Stick { x: self.mouse[0] as u8, y: self.mouse[1] as u8, buttons: [self.mouse_buttons & 1 != 0, self.mouse_buttons & 2 != 0] }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keypad_directions() {
        let i = Input::new();
        let mut k = [false; 13];
        assert_eq!(i.stick(Joy::None, &k), None);
        assert_eq!(i.stick(Joy::Keypad, &k), Some(Stick { x: 127, y: 127, buttons: [false; 2] }));
        k[0] = true; // 7 = 왼쪽 위
        k[12] = true; // . = 단추 1
        assert_eq!(i.stick(Joy::Keypad, &k), Some(Stick { x: 0, y: 0, buttons: [false, true] }));
        k = [false; 13];
        (k[4], k[6], k[9]) = (true, true, true); // 4 와 6 을 함께 = 가운데, 2 = 아래
        assert_eq!(i.stick(Joy::Keypad, &k), Some(Stick { x: 127, y: 255, buttons: [false; 2] }));
    }

    #[test]
    fn pad_digital_analog_and_gone() {
        let mut i = Input::new();
        let k = [false; 13];
        assert_eq!(i.stick(Joy::Pad, &k), None, "안 꽂힘");
        i.pad(PAD_LEFT | PAD_A, [0, 0]);
        assert_eq!(i.stick(Joy::Pad, &k), Some(Stick { x: 0, y: 127, buttons: [true, false] }));
        // 스틱은 중간 자리도 그대로 (비트는 켜져 있어도)
        i.pad(PAD_RIGHT | PAD_UP, [16384, -32768]);
        assert_eq!(i.stick(Joy::Pad, &k), Some(Stick { x: 192, y: 0, buttons: [false; 2] }));
        i.pad(-1, [0, 0]);
        assert_eq!(i.stick(Joy::Pad, &k).map(|s| s.x), Some(192), "못 푼 보고는 버림");
        i.pad_gone();
        assert_eq!(i.stick(Joy::Pad, &k), None);
    }

    #[test]
    fn mouse_stays_in_range() {
        let mut i = Input::new();
        i.mouse(1000, -20, 2);
        assert_eq!(i.stick(Joy::Mouse, &[false; 13]), Some(Stick { x: 255, y: 107, buttons: [false, true] }));
        i.mouse(-5, i32::MIN, 1);
        assert_eq!(i.stick(Joy::Mouse, &[false; 13]), Some(Stick { x: 250, y: 0, buttons: [true, false] }));
    }
}
