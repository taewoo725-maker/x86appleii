// made in Kim.T.W. 수정일 : 2026-12-19
//! 부팅 자동 접속·빠른 다시 접속 시험 (가짜 칩: 공유기가 기억한 채널에 있음 / 옮겨짐 / 없어짐, 칩이 켜지는 중)

use super::*;
use crate::dev::*;
use crate::dot11::*;
use crate::tests::{FakeAp, setup};
use std::string::String;
use std::vec::Vec;

const PASS: &[u8] = b"hunter2hunter2";
const SALT: [u8; 8] = [1, 2, 3, 4, 5, 6, 7, 8];

/// 가짜 칩: 공유기 하나가 `chan` 에 있다 (`present` = 켜져 있음)
struct Dev {
    state: DevState,
    ap: FakeAp,
    chan: u32,
    present: bool,
    aps: ApList,
    scanning: u32,
    scans: u32,
    assoc: AssocState,
    assoc_wait: u32,
    rx: Vec<Vec<u8>>,
    mac: [u8; 6],
}

impl Dev {
    fn new(chan: u32, present: bool) -> Self {
        let (_, ap) = setup(PASS, PASS);
        Self { state: DevState::Ready, ap, chan, present, aps: ApList::new(), scanning: 0, scans: 0, assoc: AssocState::Idle, assoc_wait: 0, rx: Vec::new(), mac: [0x02, 0x11, 0x22, 0x33, 0x44, 0x55] }
    }
    fn beacon(&self) -> Ap {
        let mut a = Ap::EMPTY;
        a.bssid = self.ap.aa;
        a.ssid[..6].copy_from_slice(b"HomeAP");
        (a.ssid_len, a.sec, a.chan, a.freq, a.rssi, a.cap) = (6, SEC_WPA2, self.chan, chan_freq(self.chan), -50, 0x0411);
        a.rsn[..22].copy_from_slice(&self.ap.rsn);
        a.rsn_len = 22;
        a
    }
}

impl WifiDev for Dev {
    fn name(&self) -> &'static str {
        "fake"
    }
    fn mac(&self) -> [u8; 6] {
        self.mac
    }
    fn poll(&mut self, _now: u32) {
        if self.scanning > 0 {
            self.scanning -= 1;
            if self.scanning == 0 && self.present {
                let b = self.beacon();
                self.aps.add(&b);
            }
        }
        // 공유기가 없거나 다른 채널이면 인증에 답이 없다 → 칩이 몇 번 해 보고 실패 (RTL: 4 번 × 0.6 초)
        if self.assoc == AssocState::Working {
            self.assoc_wait += 1;
            if self.assoc_wait > 120 {
                self.assoc = AssocState::Failed(1);
            }
        }
    }
    fn state(&self) -> DevState {
        self.state
    }
    fn scan_start(&mut self) -> bool {
        self.aps.clear();
        self.scanning = 100; // 2 초 (20 ms 걸음)
        self.scans += 1;
        true
    }
    fn scanning(&self) -> bool {
        self.scanning > 0
    }
    fn aps(&self) -> &ApList {
        &self.aps
    }
    fn assoc_start(&mut self, ap: &Ap, ssid: &[u8]) -> bool {
        self.scanning = 0;
        if self.present && ap.bssid == self.ap.aa && ap.chan == self.chan && ssid == b"HomeAP" {
            self.assoc = AssocState::Done;
            let m1 = self.ap.m1();
            let mut f = self.mac.to_vec();
            f.extend_from_slice(&self.ap.aa);
            f.extend_from_slice(&[0x88, 0x8E]);
            f.extend_from_slice(&m1);
            self.rx.push(f);
        } else {
            (self.assoc, self.assoc_wait) = (AssocState::Working, 0);
        }
        true
    }
    fn assoc_state(&self) -> AssocState {
        self.assoc
    }
    fn install_key(&mut self, _k: &KeyInfo) -> bool {
        true
    }
    fn port_open(&mut self, _open: bool) {}
    fn disassoc(&mut self) {
        self.assoc = AssocState::Idle;
    }
    fn tx_eth(&mut self, eth: &[u8]) -> bool {
        if eth[12..14] == [0x88, 0x8E] && self.ap.ptk.is_none() && self.ap.on_m2(&eth[14..]) {
            let m3 = self.ap.m3();
            let mut f = self.mac.to_vec();
            f.extend_from_slice(&self.ap.aa);
            f.extend_from_slice(&[0x88, 0x8E]);
            f.extend_from_slice(&m3);
            self.rx.push(f);
        }
        true
    }
    fn rx_eth(&mut self, buf: &mut [u8]) -> usize {
        if self.rx.is_empty() {
            return 0;
        }
        let f = self.rx.remove(0);
        buf[..f.len()].copy_from_slice(&f);
        f.len()
    }
}

fn remembered(chan: u32) -> FastAp {
    let d = Dev::new(chan, true);
    FastAp::from_ap(net_tag(&SALT, b"HomeAP"), &d.beacon())
}

fn plan(fast: Option<FastAp>) -> Plan {
    let mut p = Plan::new(SALT);
    p.auto = true;
    assert!(p.push(b"OtherNet", b"password-x"));
    assert!(p.push(b"HomeAP", PASS));
    assert!(!p.push(b"HomeAP", PASS), "같은 이름은 한 번만");
    assert!(!p.push(b"Short", b"1234567"), "8 자보다 짧은 암호");
    p.fast = fast;
    p
}

/// 접속될 때까지 (또는 `max` ms) 돌린다. 끝난 시각과 기록 줄
fn run(j: &mut BootJoin, l: &mut WifiLink<Dev>, max: u32) -> (u32, Vec<String>) {
    let mut lines = Vec::new();
    let mut t = 0;
    while t < max {
        t += 20;
        l.step(t);
        j.step(l, true, t, &mut |a| lines.push(std::format!("{a}")));
        if l.state() == LinkState::Connected && !j.busy() {
            break;
        }
    }
    (t, lines)
}

#[test]
fn fast_rejoin_on_remembered_channel_skips_the_scan() {
    let mut l = WifiLink::new(Dev::new(6, true), 7);
    let mut j = BootJoin::new(plan(Some(remembered(6))));
    let (t, lines) = run(&mut j, &mut l, 60_000);
    assert_eq!(l.state(), LinkState::Connected, "{lines:?}");
    assert_eq!(l.dev.scans, 0, "주변을 찾지 않음");
    assert!(t < 1_000, "바로 접속 ({t} ms)");
    assert!(lines.iter().any(|s| s.starts_with("wifi.auto start")));
    assert!(lines.iter().any(|s| s.contains("wifi.fast try ch=6 res=ok")), "{lines:?}");
    let got = FastAp::from_ap(net_tag(&SALT, l.ssid()), l.target());
    assert_eq!(j.fast_result(&got), FastRes::Ok);
    assert!(!lines.iter().any(|s| s.contains("HomeAP") || s.contains("hunter2")), "기록에 이름·암호 없음");
}

#[test]
fn ap_moved_channel_falls_back_to_full_scan() {
    let mut l = WifiLink::new(Dev::new(11, true), 7);
    let mut j = BootJoin::new(plan(Some(remembered(6))));
    let (_, lines) = run(&mut j, &mut l, 60_000);
    assert_eq!(l.state(), LinkState::Connected, "{lines:?}");
    assert_eq!(l.dev.scans, 1);
    assert_eq!(l.target().chan, 11);
    assert!(lines.iter().any(|s| s.contains("wifi.fast try ch=6 res=fail")), "{lines:?}");
    assert!(lines.iter().any(|s| s.starts_with("wifi.scan done")), "{lines:?}");
    // 다른 채널에서 IP 를 받음: 바로 가기 "안 됨" 표시는 그 채널 기억에 붙지 않는다
    let got = FastAp::from_ap(net_tag(&SALT, l.ssid()), l.target());
    assert_eq!(j.fast_result(&got), FastRes::None);
}

#[test]
fn ap_gone_ends_without_a_connection_and_hands_over() {
    let mut l = WifiLink::new(Dev::new(6, false), 7);
    let mut j = BootJoin::new(plan(Some(remembered(6))));
    let (_, lines) = run(&mut j, &mut l, 90_000);
    assert!(!j.busy(), "손을 뗌 (셸 자동 접속이 30 초마다 다시)");
    assert_ne!(l.state(), LinkState::Connected);
    assert_eq!(l.dev.scans, 1);
    assert!(lines.iter().any(|s| s.contains("res=none")), "{lines:?}");
}

#[test]
fn no_memory_scans_and_joins_after_chip_becomes_ready() {
    let mut d = Dev::new(6, true);
    d.state = DevState::Starting;
    let mut l = WifiLink::new(d, 7);
    let mut j = BootJoin::new(plan(None));
    for t in 1..50 {
        l.step(t * 20);
        j.step(&mut l, true, t * 20, &mut |_| {});
    }
    assert!(j.busy() && l.dev.scans == 0, "칩이 켜지기 전에는 아무것도 안 함");
    l.dev.state = DevState::Ready;
    let (_, lines) = run(&mut j, &mut l, 60_000);
    assert_eq!(l.state(), LinkState::Connected, "{lines:?}");
    assert_eq!(l.dev.scans, 1);
    assert!(j.ready_at > 0);
}

#[test]
fn switch_off_or_no_auto_does_nothing() {
    let mut l = WifiLink::new(Dev::new(6, true), 7);
    let mut j = BootJoin::new(plan(Some(remembered(6))));
    for t in 1..100 {
        l.step(t * 20);
        j.step(&mut l, false, t * 20, &mut |_| {});
    }
    assert_eq!((l.state(), l.dev.scans), (LinkState::Idle, 0));
    let mut p = plan(None);
    p.auto = false;
    let j = BootJoin::new(p);
    assert!(!j.busy());
    // 손으로 접속하면 손을 뗀다
    let mut j = BootJoin::new(plan(None));
    j.cancel();
    assert!(!j.busy());
}

#[test]
fn fast_skipped_when_it_failed_here_before() {
    let mut l = WifiLink::new(Dev::new(6, true), 7);
    let mut p = plan(Some(remembered(6)));
    p.fast_bad = true;
    let mut j = BootJoin::new(p);
    let (_, lines) = run(&mut j, &mut l, 60_000);
    assert_eq!(l.state(), LinkState::Connected);
    assert_eq!(l.dev.scans, 1);
    assert!(!lines.iter().any(|s| s.contains("wifi.fast try")));
}

#[test]
fn record_for_another_saved_name_does_not_match() {
    // 꼬리표가 후보 어느 것과도 안 맞으면(이름을 지운 곳) 바로 가기를 하지 않는다
    let mut f = remembered(6);
    f.tag = net_tag(&SALT, b"Removed");
    let mut l = WifiLink::new(Dev::new(6, true), 7);
    let mut j = BootJoin::new(plan(Some(f)));
    let (_, _) = run(&mut j, &mut l, 60_000);
    assert_eq!(l.state(), LinkState::Connected);
    assert_eq!(l.dev.scans, 1);
    // 꼬리표는 PC 마다 다르다
    assert_ne!(net_tag(&SALT, b"HomeAP"), net_tag(&[9; 8], b"HomeAP"));
}

#[test]
fn record_text_round_trip_and_privacy() {
    let a = remembered(6);
    let pc = [0xAB; 8];
    let r = RecLine { pc, ap: a, fast: FastRes::Ok, ipms: 1234 };
    let mut out = [0u8; REC_MAX_BYTES];
    let other = "pc=0102030405060708 net=01020304 bssid=0a0b0c0d0e0f ch=36 freq=5180 cap=0011 rsn= fast=- ipms=9 date=2026-12-01\r\n";
    let n = rec_update(other.as_bytes(), &r, [2026, 12, 18], &mut out).unwrap();
    let text = std::str::from_utf8(&out[..n]).unwrap();
    assert!(!text.contains("HomeAP") && !text.contains("hunter2"), "이름·암호 없음: {text}");
    assert!(text.contains("date=2026-12-18"));
    let got = rec_find(&out[..n], pc).unwrap();
    assert_eq!(got, r);
    assert!(got.ap.same_place(&a));
    // 다른 PC 줄은 그대로
    let o = rec_find(&out[..n], [1, 2, 3, 4, 5, 6, 7, 8]).unwrap();
    assert_eq!((o.ap.chan, o.ap.freq, o.ap.rsn_len, o.fast), (36, 5180, 0, FastRes::None));
    // 같은 PC 를 다시 쓰면 줄이 늘지 않음
    let r2 = RecLine { fast: FastRes::Fail, ..r };
    let mut out2 = [0u8; REC_MAX_BYTES];
    let n2 = rec_update(&out[..n], &r2, [0, 0, 0], &mut out2).unwrap();
    let t2 = std::str::from_utf8(&out2[..n2]).unwrap();
    assert_eq!(t2.lines().filter(|l| l.starts_with("pc=abab")).count(), 1);
    assert_eq!(t2.lines().filter(|l| l.starts_with(';')).count(), 1);
    assert_eq!(rec_find(&out2[..n2], pc).unwrap().fast, FastRes::Fail);
    // 기억이 없는 PC
    assert!(rec_find(&out2[..n2], [7; 8]).is_none());
    // 깨진 줄은 무시
    assert!(rec_parse("pc=zz net=1 bssid=2 ch=x").is_none());
    assert!(rec_find(b"garbage\r\n;comment\r\n", pc).is_none());
    // 줄 수 한도: 오래된 줄부터 버림
    let mut big = String::new();
    for i in 0..REC_MAX_LINES + 5 {
        big.push_str(&std::format!("pc={:016x} net=01020304 bssid=0a0b0c0d0e0f ch=1\r\n", i + 1000));
    }
    let mut out3 = [0u8; REC_MAX_BYTES];
    let n3 = rec_update(big.as_bytes(), &r, [0, 0, 0], &mut out3).unwrap();
    let t3 = std::str::from_utf8(&out3[..n3]).unwrap();
    assert_eq!(t3.lines().filter(|l| l.starts_with("pc=")).count(), REC_MAX_LINES);
    assert!(rec_find(&out3[..n3], pc).is_some());
}

#[test]
fn fast_ap_to_ap_keeps_join_fields() {
    let a = remembered(6);
    let ap = a.to_ap();
    assert_eq!((ap.bssid, ap.chan, ap.freq, ap.cap, ap.sec, ap.rsn_len), (a.bssid, 6, 2437, 0x0411, SEC_WPA2, 22));
    let mut z = a;
    z.freq = 0;
    assert_eq!(z.to_ap().freq, 2437, "주파수가 없으면 채널로");
}
