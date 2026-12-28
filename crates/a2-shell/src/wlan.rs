// made in Kim.T.W. 수정일 : 2026-12-28
//! 무선랜 창(X86MSX [`a2_midiwin::wifiwin`])·자동 접속·연결 알림을 앱에 잇는다.

use a2_midiwin::font::SMALL;
use a2_midiwin::lang::tr;
use a2_midiwin::overlay::Canvas;
use a2_midiwin::toolwin::{Flow, K_RALT, ToolHost, ToolWin};
use a2_midiwin::wifiwin::{WifiAuto, WifiCtl, WifiNotice, WifiOff, WifiWin};
use a2_shell::config::Config;
use hal::BspToken;
use io_boot::NetProxy;

struct Host;
impl ToolHost for Host {}

/// `value` 를 새 메모리에 놓는다 (프로그램이 끝날 때까지)
fn keep<T>(t: &BspToken, value: T) -> Option<&'static mut T> {
    let mem = hal::uefi::alloc_pages(t, core::mem::size_of::<T>().max(1), false)?;
    hal::place::place(mem, value).ok()
}

pub struct Wlan {
    win: Option<&'static mut WifiWin<'static>>,
    /// 창이 쓸 손잡이 (처음 열 때 창으로 옮긴다)
    ctl: Option<&'static mut NetProxy>,
    /// 자동 접속·알림이 쓰는 손잡이
    bg: Option<&'static mut NetProxy>,
    auto: WifiAuto,
    notice: WifiNotice,
    off: WifiOff,
    open: bool,
    ralt: bool,
    /// 창에서 스위치를 바꿨다 (닫을 때 저장)
    switched: bool,
}

impl Wlan {
    pub fn new(t: &BspToken, net: Option<&NetProxy>, off: WifiOff, on: bool) -> Self {
        let side = || net.and_then(NetProxy::wifi_side).and_then(|p| keep(t, p));
        // 켜자마자 접속·주소 받기가 시작되게 스위치를 먼저
        if net.is_some() {
            NetProxy::set_switches(true, on);
        }
        Self { win: keep(t, WifiWin::new(None, off)), ctl: side(), bg: side(), auto: WifiAuto::new(), notice: WifiNotice::default(), off, open: false, ralt: false, switched: false }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    /// 이 시작에 무선 드라이버가 서 있는가
    fn live(&self) -> bool {
        self.bg.is_some()
    }

    pub fn open(&mut self, cfg: &Config) {
        let live = self.live();
        let Some(win) = self.win.as_mut() else { return };
        let ctl = self.ctl.take().map(|p| p as &mut dyn WifiCtl);
        // 창에 보이는 이름은 실제로 접속하는 곳만
        win.reopen(ctl, self.off, cfg.wifi, self.auto.picked());
        (win.on, win.live) = (cfg.wifi_on, live);
        self.open = true;
    }

    /// 창을 닫고 고른 것을 설정에 옮긴다. 설정이 바뀌었으면 `true`
    pub fn close(&mut self, cfg: &mut Config) -> bool {
        if !core::mem::take(&mut self.open) {
            return false;
        }
        let before = (cfg.wifi_on, cfg.wifi);
        if let Some(win) = self.win.as_mut() {
            if win.saved_changed {
                cfg.wifi = win.saved;
                if cfg.wifi.is_empty() {
                    NetProxy::set_ssid_known(false);
                }
            }
            if let Some((s, sl, p, pl)) = win.login.take() {
                let name = core::str::from_utf8(&s[..sl]).unwrap_or("");
                if cfg.wifi.add(name, core::str::from_utf8(&p[..pl]).unwrap_or("")) {
                    NetProxy::set_ssid_known(true);
                    self.auto.done(name);
                }
            }
        }
        core::mem::take(&mut self.switched) || before != (cfg.wifi_on, cfg.wifi)
    }

    /// 키 하나 (세트 1 번호). 창을 닫아야 하면 `true`
    pub fn key(&mut self, code: u8, shift: bool, cfg: &mut Config) -> bool {
        let Some(win) = self.win.as_mut() else { return true };
        win.mods(u8::from(shift));
        let flow = ToolWin::key(&mut **win, code, &mut Host);
        if let Some(on) = win.sw_req.take() {
            cfg.wifi_on = on;
            self.switched = true;
            NetProxy::set_switches(true, on);
        }
        flow == Flow::Close
    }

    /// 프레임마다. 창을 다시 그려야 하면 첫째가 `true`, 둘째는 알릴 말. `ralt` = 오른쪽 Alt 가 눌려 있음
    pub fn tick(&mut self, ralt: bool, cfg: &mut Config, now_ms: u32) -> (bool, Option<&'static str>) {
        let pressed = ralt && !self.ralt;
        self.ralt = ralt;
        if self.open {
            // 오른쪽 Alt 는 글자 키로 오지 않는다 (암호 칸의 대·소문자)
            if pressed {
                self.key(K_RALT, false, cfg);
            }
            let changed = self.win.as_mut().is_some_and(|w| w.tick_at(now_ms));
            return (changed || pressed, None);
        }
        self.auto.note_offs(NetProxy::wifi_offs());
        let Some(bg) = self.bg.as_mut().filter(|_| cfg.wifi_on) else { return (false, None) };
        let now = cfg.wifi.get(0);
        self.auto.step(&mut **bg, now.map(|e| e.ssid()), now.map(|e| e.pass()), &cfg.wifi, now_ms);
        (false, self.notice.step(&mut **bg, now_ms).map(tr))
    }

    pub fn draw(&mut self, px: &mut [u32], w: usize, h: usize) {
        if let Some(win) = self.win.as_mut() {
            let mut c = Canvas { buf: px, w: w as u32, h: h as u32, bgr: true };
            ToolWin::draw(&mut **win, &mut c, &SMALL, 1, &Host);
        }
    }
}
