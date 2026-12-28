// made in Kim.T.W. 수정일 : 2026-12-28
//! 입력 장치 창(X86MSX 의 조이스틱·마우스 탭 [`a2_midiwin::inputwin`])을 우리 설정에 잇는다.

use crate::keys::{Key, Keyboard};
use a2_midiwin::font::SMALL;
use a2_midiwin::inputwin::{Env, InEvent, InputState, InputWin, Probe, TAB_JOY, TAB_MOUSE};
use a2_midiwin::joyin;
use a2_midiwin::mousein::{DevKind, MouseCfg, MouseSet};
use a2_midiwin::overlay::{Canvas, Key as WinKey};
use a2_shell::config::Config;
use a2_shell::joy::{Input, Joy, Stick};

const KINDS: [Joy; 5] = [Joy::None, Joy::Keypad, Joy::Pad, Joy::Pad2, Joy::Mouse];

fn mode_of(j: Joy) -> u8 {
    match j {
        Joy::None => joyin::MODE_NONE,
        Joy::Keypad => joyin::MODE_KEYS,
        Joy::Pad => joyin::MODE_PAD1,
        Joy::Pad2 => joyin::MODE_PAD2,
        Joy::Mouse => joyin::MODE_MOUSE,
    }
}

/// 연결 방식에 따른 조이스틱 자리
pub fn stick(pads: &Input, mode: Joy, keys: &[u8; 6], kb: &Keyboard) -> Option<Stick> {
    match mode {
        Joy::Keypad => Some(pads.keyboard(keys, &kb.keypad, &kb.down)),
        m => pads.stick(m, &kb.keypad),
    }
}

/// 감도·뒤집기 (남는 몫은 다음에)
#[derive(Default)]
pub struct Scale {
    rest: [i32; 2],
}

impl Scale {
    pub fn apply(&mut self, cfg: &Config, d: [i32; 2]) -> (i32, i32) {
        let mut out = [0; 2];
        for i in 0..2 {
            let v = d[i] * i32::from(cfg.mouse_sens) + self.rest[i];
            (out[i], self.rest[i]) = (v / 100, v % 100);
            if cfg.mouse_inv[i] {
                out[i] = -out[i];
            }
        }
        (out[0], out[1])
    }
}

pub struct InWin {
    win: InputWin,
    open: bool,
    /// 시험 칸에 보일 마우스 움직임
    seen: (i32, i32, u8),
}

/// 창이 그려야 할 때 쓰는 것
pub struct Devices {
    pub mouse: bool,
    pub pads: u8,
}

impl InWin {
    pub const fn new() -> Self {
        Self { win: InputWin::new(), open: false, seen: (0, 0, 0) }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn open(&mut self, joy_tab: bool) {
        self.win = InputWin::new();
        self.win.set_tab(if joy_tab { TAB_JOY } else { TAB_MOUSE });
        self.open = true;
    }

    pub fn close(&mut self) {
        self.open = false;
    }

    /// 마우스가 움직였다 (시험 칸)
    pub fn moved(&mut self, dx: i32, dy: i32, buttons: u8) {
        self.seen = (self.seen.0 + dx, self.seen.1 + dy, buttons);
    }

    fn state(cfg: &Config, dev: &Devices) -> InputState {
        let mut set = MouseSet::default();
        if dev.mouse {
            set.add(DevKind::UsbOwn, 0);
            if !cfg.usb_mouse {
                set.set_off(0, true);
            }
        }
        let mut joy = joyin::Joy::new();
        joy.mode = [mode_of(cfg.joystick), mode_of(cfg.joy2)];
        joy.keys = cfg.joy_keys;
        let mut mcfg = MouseCfg::new();
        (mcfg.on, mcfg.sens, mcfg.inv_x, mcfg.inv_y) = (cfg.usb_mouse, i32::from(cfg.mouse_sens), cfg.mouse_inv[0], cfg.mouse_inv[1]);
        InputState { joy, mcfg, mouse_port: if cfg.apple_mouse { 0 } else { -1 }, port_explicit: true, set, touchpad: None, off_mask: 0, driver: 0 }
    }

    fn store(cfg: &mut Config, st: &InputState) {
        let kind = |m: u8| KINDS.into_iter().find(|&k| mode_of(k) == m).unwrap_or(Joy::None);
        (cfg.joystick, cfg.joy2) = (kind(st.joy.mode[0]), kind(st.joy.mode[1]));
        cfg.joy_keys = st.joy.keys;
        // 장치 줄을 끄면 마우스 쓰기도 끈 것
        let off = st.set.get(0).is_some_and(|(_, _, off)| off);
        cfg.usb_mouse = if off == cfg.usb_mouse { !off } else { st.mcfg.on };
        cfg.mouse_sens = st.mcfg.sens.clamp(25, 400) as u16;
        cfg.mouse_inv = [st.mcfg.inv_x, st.mcfg.inv_y];
        cfg.apple_mouse = st.mouse_port >= 0;
    }

    /// 키 하나. `scan` 은 그 키의 세트 1 번호 (조이스틱 키를 잡을 때)
    pub fn key(&mut self, k: Key, scan: u8, cfg: &mut Config, dev: &Devices) {
        let mut st = Self::state(cfg, dev);
        let got = if self.win.cap.is_some() {
            self.win.capture(&mut st, scan)
        } else {
            let k = match k {
                Key::Ascii(0x0B) => WinKey::Up,
                Key::Ascii(0x0A) => WinKey::Down,
                Key::Ascii(0x08) => WinKey::Left,
                Key::Ascii(0x15) => WinKey::Right,
                Key::Ascii(b'\r' | b' ') => WinKey::Enter,
                Key::Ascii(b'\t') => WinKey::Tab,
                Key::Ascii(0x1B) => WinKey::Esc,
                _ => return,
            };
            self.win.key(k, &mut st)
        };
        match got {
            InEvent::Changed => Self::store(cfg, &st),
            InEvent::Close => self.open = false,
            InEvent::None => {}
        }
    }

    /// 시험 칸의 값을 넣고 뒷버퍼에 그린다. `sticks` 는 조이스틱 1·2 의 지금 자리
    #[allow(clippy::too_many_arguments)]
    pub fn draw(&mut self, px: &mut [u32], w: usize, h: usize, cfg: &Config, dev: &Devices, sticks: [Option<Stick>; 2], now_ms: u32) {
        let st = Self::state(cfg, dev);
        let env = Env { pad: [(dev.pads & 1 != 0).then_some("USB"), (dev.pads & 2 != 0).then_some("USB")] };
        let port = self.win.shown_port(&st).min(1);
        let bits = sticks[port].map(|s| {
            u8::from(s.y < 64) | u8::from(s.y > 192) << 1 | u8::from(s.x < 64) << 2 | u8::from(s.x > 192) << 3 | u8::from(s.buttons[0]) << 4 | u8::from(s.buttons[1]) << 5
        });
        let (dx, dy, buttons) = self.seen;
        self.seen = (0, 0, buttons);
        let probe = Probe { dx, dy, dz: 0, buttons, kind: (dx != 0 || dy != 0).then_some(DevKind::UsbOwn), pad: bits, face: 0, port: port as u8, value: bits.unwrap_or(0) };
        self.win.tick(&st, probe, now_ms);
        let mut c = Canvas { buf: px, w: w as u32, h: h as u32, bgr: true };
        self.win.draw(&mut c, &SMALL, 1, &st, &env);
    }
}
