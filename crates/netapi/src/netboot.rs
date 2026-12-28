// made in Kim.T.W. 수정일 : 2026-12-26
//! 네트워크 카트리지 롬(INIT)의 부팅 중 기다리기 — 9.0.23 `kernel\fe_net.inc` `net_bootwait`·`net_boottext`·`net_bootsetup` 의 차례를 그대로 옮긴 것.
//!
//! 롬(`assets\net\unapi.asm` `BW_ASK`)은 부팅 중에 "계속 기다릴까?"(`CMD_BOOT_WAIT`)를 거듭 묻는다. 답의 비트 0 = 더 기다림, 비트 1 = 무선(x86wifi)
//! 카트리지(롬이 안내 화면을 열고 F2·ESC 를 봄 — 화면 내용은 셸이 `netcard::SetupTerm` 으로 보냄), 비트 2 = 알림 줄이 있음
//! (`CMD_BOOT_TEXT` 로 가져감). F2 를 누르면 `CMD_BOOT_SETUP` — 호스트가 네트워크(무선) 설정 창을 연다.
//! 이 모듈은 시각·연결 상태를 받아 답만 낸다(호스트 없이 시험할 수 있게). 시간 단위는 ms.
//!
//! 9.0.23 과 다른 점: 유선 카트리지는 기다리지 않고, 무선은 주소를 받는 즉시 부팅한다(연결 줄·인터넷 시간을 기다리지 않음).
//! ESC 로 건너뛰기(`M->kbd[7]`)는 호스트가 주지 않으면 없다.

/// 무선 카트리지: 이 PC 에서 무선랜이 되는지 판단이 날 때까지 기다리는 최대 시간 (9.0.23 `BW_DECIDE_MS`, 8.0.207)
pub const BW_DECIDE_MS: u64 = 8000;
/// 무선 카트리지: 안내 화면에서 F2 를 기다려 주는 시간 (9.0.23 `BW_GRACE_MS`, 8.0.46)
pub const BW_GRACE_MS: u64 = 3000;
/// 안내 화면의 줄을 읽을 시간 (9.0.23 `BW_TEXT_MS`)
pub const BW_TEXT_MS: u64 = 1800;
/// 무선 안내 화면을 최소한 보여 주는 시간 — 주소를 이보다 빨리 받아도 이만큼은 보이고, 늦게 받으면 받는 즉시 부팅
/// (마스터님 2026-12-18: "최소한 1초... 무선이 1초 후에 잡히면 바로 넘어가야" → 2026-12-19: 2초로 늘림)
pub const BW_MIN_SHOW_MS: u64 = 2000;

/// 합친 네트워크 카트리지("X86 네트워크")가 이 PC·스위치 상태에서 하는 일 (`docs/네트워크_카트리지_통합_설계_20261220.md` 3-2)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NetBootMode {
    /// 꺼짐: 슬롯에서 숨김 (유선·무선 칩이 모두 없거나, 쓸 수 있는 쪽의 스위치가 꺼져 있음)
    Off,
    /// 유선: 켜짐, 안내 화면 없음, 부팅 때 기다리지 않음
    Wired,
    /// 무선 안내: 켜짐, 부팅 안내 화면 + F2 3 초 + 주소 받을 때까지 기다림
    WifiGuide,
    /// 꺼진 무선 안내: 통신 없이 안내 화면 + F2 만 (무선 칩은 있으나 스위치가 꺼졌고 유선은 없음)
    OfflineGuide,
}

/// 합친 카트리지의 동작을 **칩 있음·스위치**만으로 정하는 순수 함수 (기다림·잠금 없음 — 프레임마다·물음마다 불러도 됨).
/// 유선 링크가 올라왔는지는 쓰지 않는다(첫 물음 때는 모름). `chip_*` = 이 PC 에 그 랜카드 드라이버가 섰음, `*_on` = 사용자 스위치
pub const fn net_boot_mode(chip_wired: bool, chip_wifi: bool, wired_on: bool, wifi_on: bool) -> NetBootMode {
    if !chip_wired && !chip_wifi {
        NetBootMode::Off // 설계 결정 5: 열 수 있는 설정이 없으니 숨김
    } else if chip_wifi && wifi_on {
        NetBootMode::WifiGuide // 무선만, 또는 둘 다 + 무선 켬
    } else if chip_wifi && !(chip_wired && wired_on) {
        NetBootMode::OfflineGuide // 무선 꺼짐 + 쓸 유선도 없음(칩이 없거나 유선 스위치도 꺼짐): F2 로 켤 수 있게 안내 (점검 2026-12-20)
    } else if chip_wired && wired_on {
        NetBootMode::Wired // 설계 결정 4: 무선이 꺼졌어도 유선이 있으면 안내 없이 유선만
    } else {
        NetBootMode::Off
    }
}

/// 롬에 무선 안내 화면을 그리게 답하는가 (`BwIn::wifi_cart` 로 가는 값) — `WifiGuide` 일 때만
pub const fn mode_guides(m: NetBootMode) -> bool {
    matches!(m, NetBootMode::WifiGuide)
}

/// 이 PC 에서 무선랜을 쓸 수 없는가 (`BwIn::wifi_unusable`): 안내 중인데 칩이 아직 준비 안 됐으면 "모름"(−1, 롬이 최대 `BW_DECIDE_MS` 기다림), 아니면 0
pub const fn wifi_unusable_of(guide: bool, has_wifi: bool) -> i8 {
    if guide && !has_wifi { -1 } else { 0 }
}

/// 한 번 물을 때 호스트가 주는 것
#[derive(Clone, Copy, Debug, Default)]
pub struct BwIn {
    /// 지금 시각 (ms, 늘기만 함)
    pub now: u64,
    /// 무선 안내 화면을 그려야 함 (합친 카트리지의 `NetBootMode::WifiGuide`·`OfflineGuide` — 예전에는 무선 x86wifi 카트리지가 꽂힘, 9.0.23 `net_kind_slot(1) >= 0`)
    pub wifi_cart: bool,
    /// 유선·무선 스위치 (9.0.23 `net_wired_on`·`net_wifi_on`)
    pub wired_on: bool,
    pub wifi_on: bool,
    /// 부팅 때 주소를 기다리는 최대 시간 (9.0.23 `NetBootWait` 초 × 1000, 0 = 안 기다림)
    pub wait_ms: u64,
    /// 주소를 받음 (9.0.23 `uefi_net_online`)
    pub online: bool,
    /// 무선 어댑터가 있음 (9.0.23 `net_has_wifi`)
    pub has_wifi: bool,
    /// 이 PC 에서 무선랜을 쓸 수 없음: −1 아직 모름, 0 됨, 1 안 됨 (9.0.23 `uefi_wifi_unusable`)
    pub wifi_unusable: i8,
    /// 붙을 공유기가 정해져 있음 (9.0.23 `net_ssid[0] || net_sv_n`)
    pub ssid_set: bool,
    /// F2 로 연 설정 창이 아직 열려 있음 (9.0.23 `dialog == 18`)
    pub setup_open: bool,
}

/// 부팅 중 기다리기 상태 (9.0.23 `bw_*` 전역)
#[derive(Clone, Debug)]
pub struct BootWait {
    show: bool,
    done: bool,
    setup: bool,
    fin: bool,
    t0: u64,
    grace: u64,
    hold: u64,
    line: [u8; 48],
    line_n: usize,
    pend: bool,
}

impl Default for BootWait {
    fn default() -> Self {
        Self::new()
    }
}

impl BootWait {
    pub const fn new() -> Self {
        Self { show: false, done: false, setup: false, fin: false, t0: 0, grace: 0, hold: 0, line: [0; 48], line_n: 0, pend: false }
    }

    /// 롬 화면에 찍을 줄을 둔다 (9.0.23 `bw_say`)
    fn say(&mut self, t: &[u8]) {
        let n = t.len().min(self.line.len() - 1);
        self.line[..n].copy_from_slice(&t[..n]);
        self.line_n = n;
        self.pend = true;
    }

    /// 기다림을 끝낸다. 롬 화면이 있으면 마지막 줄을 읽을 시간을 준다 (9.0.23 `bw_end`)
    fn end(&mut self, now: u64, fl: i32, msg: &[u8]) -> i32 {
        if !self.show {
            self.done = true;
            return 0;
        }
        self.say(msg);
        self.hold = now.max(1);
        self.fin = true;
        1 | fl | 4
    }

    /// 롬의 "계속 기다릴까?" (9.0.23 `net_bootwait`). `start` = 이번 부팅의 첫 물음. 반환 비트는 모듈 머리말
    pub fn ask(&mut self, start: bool, i: &BwIn) -> i32 {
        let now = i.now;
        let wifi = !i.wired_on && i.wifi_cart; // 8.0.51: 안내 화면은 무선 카트리지가 꽂혀 있으면 (PC 에 무선 어댑터가 없거나 꺼져 있어도) 나온다
        if start {
            self.show = wifi;
            self.pend = false;
            self.fin = false;
            self.done = false;
            self.setup = false;
            self.hold = 0;
            self.t0 = now;
            self.grace = if self.show { now + BW_GRACE_MS } else { 0 };
        }
        // 유선 카트리지는 부팅 때 기다리지 않는다 (마스터님 2026-12-08)
        if !i.wifi_cart {
            self.done = true;
            return 0;
        }
        let fl = if self.show { 2 } else { 0 };
        let pend4 = |s: &Self| if s.pend { 4 } else { 0 };
        if self.done {
            return 0;
        }
        if self.fin {
            // 마지막 줄을 읽을 시간
            if self.pend || now.saturating_sub(self.hold) < BW_TEXT_MS {
                return 1 | fl | pend4(self);
            }
            self.done = true;
            return 0;
        }
        if self.setup {
            // F2 로 연 설정 창이 열려 있는 동안은 붙잡는다. 닫았으면 이제부터 IP 기다리기
            if i.setup_open {
                return 1 | fl;
            }
            self.setup = false;
            self.t0 = now;
            self.grace = 0;
        }
        // 주소를 받았으면 남은 시간·F2 기다림·인터넷 시간과 상관없이 바로 부팅 (마스터님 2026-12-08).
        // 다만 안내 화면은 처음 뜬 뒤 최소 2 초는 보인다 (마스터님 2026-12-18 1초, 12-19 2초)
        if i.online && (i.wired_on || i.wifi_on) {
            if self.show && now.saturating_sub(self.t0) < BW_MIN_SHOW_MS {
                return 1 | fl;
            }
            self.done = true;
            return 0;
        }
        if !(i.wired_on || i.wifi_on) && !self.show {
            self.done = true;
            return 0;
        }
        if self.grace != 0 && now < self.grace {
            return 1 | fl; // F2 를 기다리는 짧은 시간 (무선 카트리지)
        }
        if self.show && !i.wired_on {
            // 8.0.207: 무선 카트리지가 꽂혀 있는데 이 PC 에서 무선랜이 안 되면, 기다리지 말고 알리고 통과
            if i.wifi_unusable < 0 && now.saturating_sub(self.t0) < BW_DECIDE_MS {
                return 1 | fl;
            }
            if i.wifi_unusable != 0 {
                return self.end(now, fl, b"Wi-Fi: not working on this PC");
            }
        }
        if !(i.wired_on || i.wifi_on) {
            return self.end(now, fl, if i.has_wifi { b"Wi-Fi: off" } else { b"Wi-Fi: no adapter found" });
        }
        if i.wait_ms == 0 {
            self.done = true;
            return 0;
        }
        if i.wifi_on && !i.wired_on && !i.ssid_set {
            return self.end(now, fl, b"Wi-Fi: no network set (F2)"); // 붙을 공유기가 없는데 기다릴 이유가 없다
        }
        if now.saturating_sub(self.t0) >= i.wait_ms {
            return self.end(now, fl, b"Wi-Fi: not connected");
        }
        1 | fl
    }

    /// 롬이 가져가는 줄 (한 번 가져가면 비움, 9.0.23 `net_boottext`). 글자 수
    pub fn text(&mut self, buf: &mut [u8]) -> i32 {
        let mut n = if self.pend { self.line_n } else { 0 };
        if n >= buf.len() {
            n = buf.len().saturating_sub(1);
        }
        buf[..n].copy_from_slice(&self.line[..n]);
        if let Some(z) = buf.get_mut(n) {
            *z = 0;
        }
        self.pend = false;
        n as i32
    }

    /// 롬(INIT)에서 부팅 중 F2 (9.0.23 `net_bootsetup`): 무선 카트리지가 꽂혀 있으면 `true` — 호스트가 무선 네트워크 설정 창을 연다
    pub fn setup(&mut self, wifi_cart: bool) -> bool {
        if !wifi_cart {
            return false;
        }
        self.setup = true;
        true
    }
}

/// 꽂혀 있지만 **꺼진** 무선 카트리지 (스위치가 꺼졌거나 이 PC 에서 무선랜이 안 됨): 통신은 없고 부팅 안내 화면과 F2 만 한다
/// (마스터님 2026-12-08: 켜짐·꺼짐과 상관없이 무선 부팅 화면이 나와야 함). 시간은 MSX 프레임으로 잰다
#[derive(Clone, Debug, Default)]
pub struct OfflineWifi {
    bw: BootWait,
    /// 사용자의 무선 스위치 (켰는데 꺼진 채면 "이 PC 에서 안 됨")
    pub wifi_on: bool,
    /// F2 로 설정 창을 부탁함 (창을 닫으면 셸이 지움)
    pub setup: bool,
    /// 지난 시간 (ms)
    pub now: u64,
}

impl crate::netcard::NetHost for OfflineWifi {
    fn has(&self, _f: crate::netcard::HostFn) -> bool {
        false
    }
    fn boot_wait(&mut self, start: bool) -> i32 {
        let i = BwIn { now: self.now, wifi_cart: true, wifi_on: self.wifi_on, wait_ms: 1, has_wifi: true, wifi_unusable: i8::from(self.wifi_on), setup_open: self.setup, ..BwIn::default() };
        self.bw.ask(start, &i)
    }
    fn boot_text(&mut self, buf: &mut [u8]) -> i32 {
        self.bw.text(buf)
    }
    fn boot_setup(&mut self) {
        self.setup = self.bw.setup(true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 합친 카트리지 상태표 (설계 3-2) 전부: 칩 2 × 스위치 2 = 16 가지
    #[test]
    fn net_boot_mode_table() {
        use NetBootMode::*;
        // (유선 칩, 무선 칩, 유선 켬, 무선 켬) → 결과
        let t = [
            // 둘 다 없음: 스위치와 상관없이 숨김
            (false, false, false, false, Off),
            (false, false, true, false, Off),
            (false, false, false, true, Off),
            (false, false, true, true, Off),
            // 유선만(무선 칩 없음): 유선 켬이면 안내 없이 유선, 꺼졌으면 숨김. 무선 스위치는 상관없음
            (true, false, false, false, Off),
            (true, false, true, false, Wired),
            (true, false, false, true, Off),
            (true, false, true, true, Wired),
            // 무선만(유선 없음): 무선 켬 = 안내, 꺼짐 = 꺼진 안내만. 유선 스위치는 상관없음
            (false, true, false, true, WifiGuide),
            (false, true, true, true, WifiGuide),
            (false, true, false, false, OfflineGuide),
            (false, true, true, false, OfflineGuide),
            // 둘 다: 무선 켬 = 안내, 무선 꺼짐 + 유선 켬 = 안내 없이 유선(결정 4), 둘 다 꺼짐 = 꺼진 안내(F2 로 켬)
            (true, true, false, true, WifiGuide),
            (true, true, true, true, WifiGuide),
            (true, true, true, false, Wired),
            (true, true, false, false, OfflineGuide), // 점검 2026-12-20: 쓸 네트워크가 없으니 F2 로 켤 수 있게 안내
        ];
        for (cw, cf, w, f, want) in t {
            assert_eq!(net_boot_mode(cw, cf, w, f), want, "유선칩={cw} 무선칩={cf} 유선켬={w} 무선켬={f}");
        }
    }

    /// 상태표(`net_boot_mode`)의 16칸 결과가 호스트가 롬에 주는 `BwIn`(`mode_guides`·`wifi_unusable_of`, `io-boot` 의 `boot_wait` 와 같은 만들기)을 거쳐
    /// `BootWait::ask` 의 안내 비트(비트 1)와 맞는지: 무선 안내일 때만 안내가 서고, 나머지는 안내 없이 바로 0
    #[test]
    fn net_boot_mode_matches_ask_bits() {
        for bits in 0..16u8 {
            let (cw, cf, w, f) = (bits & 1 != 0, bits & 2 != 0, bits & 4 != 0, bits & 8 != 0);
            let mode = net_boot_mode(cw, cf, w, f);
            let guide = mode_guides(mode);
            let i = BwIn {
                now: 0,
                wifi_cart: guide,
                wired_on: !guide,
                wifi_on: guide,
                wait_ms: 15_000,
                has_wifi: true,
                wifi_unusable: wifi_unusable_of(guide, true),
                ssid_set: true,
                ..BwIn::default()
            };
            let r = BootWait::new().ask(true, &i);
            if guide {
                assert_eq!(r & 3, 3, "무선 안내: 안내 비트 + 더 기다림 ({bits:#06b})");
            } else {
                assert_eq!(r, 0, "안내 없음·기다림 없음 ({bits:#06b} {mode:?})");
            }
        }
        // 칩 준비 중이면 "모름"(−1) 으로 롬이 최대 8 초 기다리고, 준비됐거나 안내가 아니면 0
        assert_eq!(wifi_unusable_of(true, false), -1);
        assert_eq!(wifi_unusable_of(true, true), 0);
        assert_eq!(wifi_unusable_of(false, false), 0);
        let mut c = BootWait::new();
        let pending = BwIn { wifi_unusable: -1, has_wifi: false, ..wifi(0) };
        assert_eq!(c.ask(true, &pending) & 2, 2);
        assert_eq!(c.ask(false, &BwIn { now: BW_DECIDE_MS - 1, ..pending }), 3, "8 초 안에는 계속 기다림");
        assert_eq!(c.ask(false, &BwIn { now: BW_DECIDE_MS + 1, ..pending }) & 4, 4, "8 초 뒤 알림 줄로 끝남");
    }

    fn wifi(now: u64) -> BwIn {
        BwIn { now, wifi_cart: true, wifi_on: true, wait_ms: 15_000, has_wifi: true, ssid_set: true, ..BwIn::default() }
    }

    /// 무선 카트리지: 주소를 받는 즉시 부팅 — 남은 시간도 F2 를 기다리는 3 초도 채우지 않는다 (안내 화면 최소 2 초만 지킴)
    #[test]
    fn wifi_boots_as_soon_as_it_has_an_address() {
        let mut b = BootWait::new();
        assert_eq!(b.ask(true, &wifi(100)), 3);
        assert_eq!(b.ask(false, &wifi(2_900)), 3);
        assert_eq!(b.ask(false, &BwIn { online: true, ..wifi(3_100) }), 0);
        assert_eq!(b.ask(false, &wifi(3_200)), 0, "끝나면 다시 묻지 않음");
        // 처음부터 연결돼 있어도 안내 화면은 2 초 (마스터님 2026-12-18 1초 → 12-19 2초), 그 뒤 바로
        let mut c = BootWait::new();
        assert_eq!(c.ask(true, &BwIn { online: true, ..wifi(0) }), 3, "처음부터 연결돼 있어도 2 초는 보임");
        assert_eq!(c.ask(false, &BwIn { online: true, ..wifi(1_000) }), 3, "1 초에는 아직 붙잡음");
        assert_eq!(c.ask(false, &BwIn { online: true, ..wifi(2_000) }), 0, "2 초 뒤 바로");
    }

    /// F2 → 설정 창이 열린 동안 붙잡고, 닫으면 처음부터 기다림 (grace 없음). 시간이 다 되면 "Wi-Fi: not connected"
    #[test]
    fn wifi_setup_then_timeout() {
        let mut b = BootWait::new();
        assert_eq!(b.ask(true, &wifi(0)), 3);
        assert!(b.setup(true));
        assert_eq!(b.ask(false, &BwIn { setup_open: true, ..wifi(60_000) }), 3);
        assert_eq!(b.ask(false, &wifi(60_100)), 3, "닫은 뒤부터 기다림");
        assert_eq!(b.ask(false, &wifi(75_099)), 3);
        assert_eq!(b.ask(false, &wifi(75_100)), 7);
        let mut t = [0u8; 41];
        let n = b.text(&mut t) as usize;
        assert_eq!(&t[..n], b"Wi-Fi: not connected");
        assert!(!BootWait::new().setup(false), "유선 카트리지는 F2 창 없음");
    }

    /// 무선 카트리지 + 공유기 없음·스위치 꺼짐·어댑터 없음·이 PC 에서 안 됨
    #[test]
    fn wifi_end_messages() {
        let cases: [(BwIn, &[u8]); 4] = [
            (BwIn { ssid_set: false, ..wifi(3000) }, b"Wi-Fi: no network set (F2)"),
            (BwIn { wifi_on: false, ..wifi(3000) }, b"Wi-Fi: off"),
            (BwIn { wifi_on: false, has_wifi: false, ..wifi(3000) }, b"Wi-Fi: no adapter found"),
            (BwIn { wifi_unusable: 1, ..wifi(3000) }, b"Wi-Fi: not working on this PC"),
        ];
        for (i, want) in cases {
            let mut b = BootWait::new();
            assert_eq!(b.ask(true, &BwIn { now: 0, ..i }), 3);
            assert_eq!(b.ask(false, &i), 7);
            let mut t = [0u8; 41];
            let n = b.text(&mut t) as usize;
            assert_eq!(&t[..n], want);
        }
        // 판단이 아직이면 BW_DECIDE_MS 까지 기다림
        let mut b = BootWait::new();
        b.ask(true, &BwIn { wifi_unusable: -1, ..wifi(0) });
        assert_eq!(b.ask(false, &BwIn { wifi_unusable: -1, ..wifi(7_999) }), 3);
        assert_eq!(b.ask(false, &BwIn { wifi_unusable: -1, ..wifi(8_000) }), 7);
    }

    /// 꺼진 무선 카트리지: 스위치가 꺼져 있어도 안내 화면(비트 1)·F2 3 초 → "Wi-Fi: off", 켰는데 안 되면 "not working"
    #[test]
    fn offline_wifi_still_shows_banner() {
        use crate::netcard::NetHost;
        for (on, want) in [(false, &b"Wi-Fi: off"[..]), (true, b"Wi-Fi: not working on this PC")] {
            let mut h = OfflineWifi { wifi_on: on, ..OfflineWifi::default() };
            assert_eq!(h.boot_wait(true), 3);
            h.now = 3000;
            assert_eq!(h.boot_wait(false), 7);
            let mut t = [0u8; 41];
            let n = h.boot_text(&mut t) as usize;
            assert_eq!(&t[..n], want);
            h.now = 6000;
            assert_eq!(h.boot_wait(false), 0, "그 뒤에는 부팅");
        }
        let mut h = OfflineWifi::default();
        h.boot_wait(true);
        h.boot_setup();
        h.now = 60_000;
        assert_eq!(h.boot_wait(false), 3, "F2 창이 열린 동안 붙잡음");
        assert!(h.setup);
    }

    /// 유선 카트리지: 기다리지 않는다
    #[test]
    fn online_shows_screen_at_least_two_seconds() {
        // 0.3 초 만에 주소를 받아도 2 초까지는 안내 화면, 2 초가 되면 부팅
        let mut b = BootWait::new();
        assert_eq!(b.ask(true, &wifi(0)) & 1, 1);
        let on = |now| BwIn { online: true, ..wifi(now) };
        assert_eq!(b.ask(false, &on(300)) & 1, 1, "2 초 전에는 붙잡음");
        assert_eq!(b.ask(false, &on(1000)) & 1, 1);
        assert_eq!(b.ask(false, &on(1999)) & 1, 1);
        assert_eq!(b.ask(false, &on(2000)), 0, "2 초가 되면 부팅");
        // 2.4 초에 받으면 받는 즉시 (더 기다리지 않음)
        let mut b = BootWait::new();
        b.ask(true, &wifi(0));
        assert_eq!(b.ask(false, &wifi(2300)) & 1, 1);
        assert_eq!(b.ask(false, &on(2400)), 0, "2 초 뒤에 잡히면 바로");
    }

    #[test]
    fn wired_never_waits() {
        let w = BwIn { now: 0, wired_on: true, wait_ms: 15_000, ..BwIn::default() };
        assert_eq!(BootWait::new().ask(true, &w), 0);
    }
}
