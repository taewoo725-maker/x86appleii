// made in Kim.T.W. 수정일 : 2026-12-19
//! 공통 계층 시험: WPA2 암호(표준 시험값 + C 기준 도구 출력), 802.11 프레임, 4-way 악수(가짜 공유기와 주고받기), `WifiLink` 접속 흐름(가짜 칩).

use crate::dev::*;
use crate::dot11::*;
use crate::supp::*;
use crate::wpa::{self, Aes128};
use net::Nic;
use std::string::{String, ToString};
use std::vec::Vec;

fn hex(s: &str) -> Vec<u8> {
    (0..s.len() / 2).map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap()).collect()
}

fn hexs(b: &[u8]) -> String {
    use core::fmt::Write;
    let mut s = String::new();
    for x in b {
        let _ = write!(s, "{x:02x}");
    }
    s
}

const WPA_REF: &str = include_str!("../testdata/wpa_ref_expected.txt");

fn wpa_ref(key: &str) -> String {
    WPA_REF.lines().find_map(|l| l.strip_prefix(key).map(|r| r.trim().to_string())).unwrap_or_else(|| panic!("기준값에 {key} 없음"))
}

#[test]
fn standard_vectors() {
    // FIPS-197
    let a = Aes128::new(&hex("000102030405060708090a0b0c0d0e0f").try_into().unwrap());
    let pt: [u8; 16] = hex("00112233445566778899aabbccddeeff").try_into().unwrap();
    let ct: [u8; 16] = hex("69c4e0d86a7b0430d8cdb78070b4c55a").try_into().unwrap();
    assert_eq!(a.enc(&pt), ct);
    assert_eq!(a.dec(&ct), pt);
    // RFC 2202 #1, SHA-1 abc
    assert_eq!(hexs(&wpa::hmac_sha1(&[0x0b; 20], b"Hi There")), "b617318655057264e28bc0b6fb378c8ef146be00");
    assert_eq!(hexs(&wpa::sha1(b"abc")), "a9993e364706816aba3e25717850c26c9cd0d89d");
    // 두 블록에 걸치는 입력
    assert_eq!(hexs(&wpa::sha1(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq")), "84983e441c3bd26ebaae4aa1f95129e5e54670f1");
    // 802.11i H.4
    assert_eq!(hexs(&wpa::pmk(b"password", b"IEEE")), "f42c6fc52df0ebef9ebb4b90b38a5f902e83fe1b135a70e23aed762e9710a12e");
    assert_eq!(hexs(&wpa::pmk(b"ThisIsAPassword", b"ThisIsASSID")), "0dc0d6eb90555ed6419756b9a15ec3e3209b63df707dd508d14581f8982721af");
    // 나눠 만들기도 같은 값 (한 걸음 크기와 상관없이)
    for step in [1u32, 7, 512, 100_000] {
        let mut j = wpa::PmkJob::new(b"ThisIsAPassword", b"ThisIsASSID");
        let mut k = None;
        for _ in 0..20_000 {
            k = j.run(step);
            if k.is_some() {
                break;
            }
        }
        assert_eq!(hexs(&k.unwrap()), "0dc0d6eb90555ed6419756b9a15ec3e3209b63df707dd508d14581f8982721af");
    }
    assert_eq!(wpa::PmkJob::new(b"password", b"IEEE").run(u32::MAX), Some(wpa::pmk(b"password", b"IEEE")));
    // RFC 3394 4.1
    let kek: [u8; 16] = hex("000102030405060708090A0B0C0D0E0F").try_into().unwrap();
    let mut o = [0u8; 16];
    assert_eq!(wpa::unwrap(&kek, &hex("1FA68B0A8112B447AEF34BD8FB5A7B829D3E862371D2CFE5"), &mut o), Some(16));
    assert_eq!(hexs(&o), "00112233445566778899aabbccddeeff");
    // RFC 3610 packet vector #1
    let k: [u8; 16] = hex("C0C1C2C3C4C5C6C7C8C9CACBCCCDCECF").try_into().unwrap();
    let a = Aes128::new(&k);
    let nonce = hex("00000003020100A0A1A2A3A4A5");
    let aad = hex("0001020304050607");
    let pt = hex("08090A0B0C0D0E0F101112131415161718191A1B1C1D1E");
    let exp = hex("588C979A61C663D2F066D0C2C0F989806D5F6B61DAC38417E8D12CFDF926E0");
    let mut out = [0u8; 31];
    wpa::ccm_encrypt(&a, 8, 2, &nonce, &aad, &pt, &mut out);
    assert_eq!(&out[..], &exp[..]);
    let mut back = [0u8; 23];
    assert!(wpa::ccm_decrypt(&a, 8, 2, &nonce, &aad, &exp, &mut back));
    assert_eq!(&back[..], &pt[..]);
    let mut bad = exp.clone();
    bad[3] ^= 1;
    assert!(!wpa::ccm_decrypt(&a, 8, 2, &nonce, &aad, &bad, &mut back));
}

#[test]
fn matches_c_reference_dump() {
    // wpatest.c dump: PMK("12345678", "AP-15-502"), PTK, CCMP(QoS·비QoS), 왕복
    let pmk = wpa::pmk(b"12345678", b"AP-15-502");
    assert_eq!(hexs(&pmk), wpa_ref("PMK"));
    let aa = [1, 2, 3, 4, 5, 6];
    let sp = [0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0xff];
    let (mut an, mut sn) = ([0u8; 32], [0u8; 32]);
    for i in 0..32 {
        an[i] = (i * 7 + 1) as u8;
        sn[i] = (i * 13 + 5) as u8;
    }
    assert_eq!(hexs(&wpa::ptk(&pmk, &aa, &sp, &an, &sn)), wpa_ref("PTK"));
    let pn = [1, 2, 3, 4, 5, 6];
    let mut hdr = [0u8; 26];
    for (i, h) in hdr.iter_mut().enumerate() {
        *h = (i * 3 + 0x11) as u8;
    }
    hdr[0] = 0x88;
    hdr[1] = 0x42;
    hdr[24] = 5;
    hdr[25] = 0;
    let mut key = [0u8; 16];
    for (i, k) in key.iter_mut().enumerate() {
        *k = (i * 11 + 3) as u8;
    }
    let a = Aes128::new(&key);
    let mut msg = [0u8; 60];
    for (i, m) in msg.iter_mut().enumerate() {
        *m = (i * 5) as u8;
    }
    let mut body = [0u8; 200];
    let bl = wpa::ccmp_encrypt(&a, &hdr, &pn, 0, &msg, &mut body);
    assert_eq!(hexs(&body[..bl]), wpa_ref("CCMP_QOS"));
    let mut h2 = [0u8; 24];
    for (i, h) in h2.iter_mut().enumerate() {
        *h = (i * 5 + 7) as u8;
    }
    h2[0] = 0x08;
    h2[1] = 0x41;
    let bl = wpa::ccmp_encrypt(&a, &h2, &pn, 0, &msg[..33], &mut body);
    assert_eq!(hexs(&body[..bl]), wpa_ref("CCMP_NOQOS"));
    let mut pt2 = [0u8; 60];
    let (n, pn2) = wpa::ccmp_decrypt(&a, &h2, &body[..bl], &mut pt2).unwrap();
    assert_eq!((n, pn2), (33, pn));
    assert_eq!(&pt2[..33], &msg[..33]);
    // 변조는 거부
    body[10] ^= 1;
    assert!(wpa::ccmp_decrypt(&a, &h2, &body[..bl], &mut pt2).is_none());
}

#[test]
fn tkip_rejects_bad_icv() {
    // 형식 검사만(실제 TKIP 공유기 값이 없어 복호 일치는 시험하지 못한다 — 9.0.23 도 같은 상태)
    let tk = [7u8; 16];
    let hdr = [0u8; 24];
    let mut out = [0u8; 100];
    assert_eq!(wpa::tkip_decrypt(&tk, &hdr, &[0u8; 10], &mut out), Err(-1));
    let mut body = [0u8; 40];
    body[3] = 0x20;
    assert_eq!(wpa::tkip_decrypt(&tk, &hdr, &body, &mut out), Err(-2));
}

#[test]
fn eth_native_wifi_roundtrip() {
    let bssid = [0x10, 0x20, 0x30, 0x40, 0x50, 0x60];
    let mut eth = std::vec![0x11u8, 0x22, 0x33, 0x44, 0x55, 0x66, 0x02, 0x11, 0x22, 0x33, 0x44, 0x55, 0x08, 0x00];
    eth.extend_from_slice(b"payload-data");
    let mut fr = [0u8; 200];
    let n = eth_to_data(&eth, &bssid, &mut fr);
    assert_eq!(n, 24 + 8 + 12);
    assert_eq!(&fr[..2], &[0x08, 0x01]);
    assert_eq!(&fr[4..10], &bssid);
    assert_eq!(&fr[10..16], &eth[6..12]);
    assert_eq!(&fr[16..22], &eth[..6]);
    assert_eq!(&fr[24..32], &[0xAA, 0xAA, 3, 0, 0, 0, 0x08, 0x00]);
    // 공유기가 우리에게 보낸 프레임(FromDS): A1 = 우리, A2 = BSSID, A3 = 원래 보낸 이
    let mut from = std::vec![0x08u8, 0x02, 0, 0];
    from.extend_from_slice(&eth[6..12]);
    from.extend_from_slice(&bssid);
    from.extend_from_slice(&eth[..6]);
    from.extend_from_slice(&[0, 0]);
    from.extend_from_slice(&fr[24..n]);
    let mut e2 = [0u8; 200];
    let m = data_to_eth(&from, &mut e2);
    let mut want = eth[6..12].to_vec();
    want.extend_from_slice(&eth[..6]);
    want.extend_from_slice(&eth[12..]);
    assert_eq!(&e2[..m], &want[..]);
    // QoS 데이터(머리 26): 같은 결과
    let mut q = from.clone();
    q[0] = 0x88;
    q.splice(24..24, [0u8, 0]);
    let m = data_to_eth(&q, &mut e2);
    assert_eq!(&e2[..m], &want[..]);
    // 널 자료·관리 프레임은 0
    assert_eq!(data_to_eth(&[0x48; 30], &mut e2), 0);
    assert_eq!(data_to_eth(&[0x80; 30], &mut e2), 0);
    assert_eq!(eth_to_data(&[0; 10], &bssid, &mut fr), 0);
}

#[test]
fn ap_list_merges_and_picks_strongest() {
    let mk = |bssid: [u8; 6], ssid: &[u8], rssi: i32| {
        let mut a = Ap::EMPTY;
        a.bssid = bssid;
        a.ssid[..ssid.len()].copy_from_slice(ssid);
        a.ssid_len = ssid.len() as u8;
        a.rssi = rssi;
        a.sec = SEC_WPA2;
        a
    };
    let mut l = ApList::new();
    l.add(&mk([1; 6], b"net", -70));
    l.add(&mk([2; 6], b"net", -50));
    l.add(&mk([3; 6], b"other", -30));
    l.add(&mk([1; 6], b"", -40)); // 숨김 응답은 세기만 갱신, 이름은 그대로
    assert_eq!(l.len(), 3);
    assert_eq!(l.get(0).unwrap().name(), "net");
    assert_eq!(l.get(0).unwrap().rssi, -40);
    assert_eq!(l.best_for(b"net").unwrap().bssid, [1; 6]);
    assert!(l.best_for(b"none").is_none());
    // 같은 이름이 둘이면 신호가 약해도 WPA2 쪽, 뒤에 온 프레임이 보안 종류를 바로잡음
    let mut weak = mk([4; 6], b"two", -80);
    let mut strong = mk([5; 6], b"two", -20);
    strong.sec = SEC_OPEN;
    l.add(&strong);
    l.add(&weak);
    assert_eq!(l.best_for(b"two").unwrap().bssid, [4; 6]);
    weak = strong;
    weak.sec = SEC_WPA2;
    l.add(&weak);
    assert_eq!(l.best_for(b"two").unwrap().bssid, [5; 6]);
    assert_eq!(l.best_for(b"two").unwrap().sec, SEC_WPA2);
    for i in 0..60u8 {
        l.add(&mk([100 + i, 0, 0, 0, 0, 0], b"x", -90));
    }
    assert_eq!(l.len(), MAX_AP);
}

// ---------------------------------------------------------------- 가짜 공유기: 4-way 악수

fn wrap(kek: &[u8; 16], p: &[u8]) -> Vec<u8> {
    // RFC 3394 키 감싸기
    let a = Aes128::new(kek);
    let n = p.len() / 8;
    let mut r: Vec<[u8; 8]> = (0..n).map(|i| p[8 * i..8 * i + 8].try_into().unwrap()).collect();
    let mut aa = [0xA6u8; 8];
    for j in 0..6 {
        for i in 1..=n {
            let mut b = [0u8; 16];
            b[..8].copy_from_slice(&aa);
            b[8..].copy_from_slice(&r[i - 1]);
            let e = a.enc(&b);
            let t = (n * j + i) as u32;
            aa.copy_from_slice(&e[..8]);
            for k in 0..4 {
                aa[7 - k] ^= (t >> (8 * k)) as u8;
            }
            r[i - 1].copy_from_slice(&e[8..]);
        }
    }
    let mut out = aa.to_vec();
    for x in r {
        out.extend_from_slice(&x);
    }
    out
}

pub(crate) struct FakeAp {
    pub(crate) pmk: [u8; 32],
    pub(crate) aa: [u8; 6],
    pub(crate) spa: [u8; 6],
    pub(crate) anonce: [u8; 32],
    pub(crate) ptk: Option<[u8; 48]>,
    pub(crate) replay: u64,
    pub(crate) rsn: [u8; 22],
    pub(crate) gtk: [u8; 16],
}

impl FakeAp {
    fn key_frame(&self, info: u16, replay: u64, nonce: &[u8; 32], data: &[u8], mic_key: Option<&[u8]>) -> Vec<u8> {
        let mut f = std::vec![0u8; 99];
        f[0] = 2;
        f[1] = 3;
        f[2..4].copy_from_slice(&((95 + data.len()) as u16).to_be_bytes());
        f[4] = 2;
        f[5..7].copy_from_slice(&info.to_be_bytes());
        f[7..9].copy_from_slice(&16u16.to_be_bytes());
        f[9..17].copy_from_slice(&replay.to_be_bytes());
        f[17..49].copy_from_slice(nonce);
        f[97..99].copy_from_slice(&(data.len() as u16).to_be_bytes());
        f.extend_from_slice(data);
        if let Some(k) = mic_key {
            let m = wpa::mic(k, &f);
            f[81..97].copy_from_slice(&m);
        }
        f
    }
    pub(crate) fn m1(&mut self) -> Vec<u8> {
        self.replay += 1;
        self.key_frame(0x008A, self.replay, &self.anonce.clone(), &[], None)
    }
    pub(crate) fn on_m2(&mut self, f: &[u8]) -> bool {
        let sn: [u8; 32] = f[17..49].try_into().unwrap();
        let ptk = wpa::ptk(&self.pmk, &self.aa, &self.spa, &self.anonce, &sn);
        let mut z = f.to_vec();
        z[81..97].fill(0);
        let ok = wpa::mic(&ptk[..16], &z)[..] == f[81..97] && f[5..7] == 0x010Au16.to_be_bytes() && f[99..] == self.rsn;
        self.ptk = Some(ptk);
        ok
    }
    pub(crate) fn m3(&mut self) -> Vec<u8> {
        let ptk = self.ptk.unwrap();
        let mut kd = self.rsn.to_vec();
        kd.extend_from_slice(&[0xDD, 22, 0x00, 0x0F, 0xAC, 1, 1, 0]); // GTK KDE: 키 번호 1
        kd.extend_from_slice(&self.gtk);
        kd.extend_from_slice(&[0xDD, 0]); // 채우기
        while !kd.len().is_multiple_of(8) {
            kd.push(0);
        }
        let kek: [u8; 16] = ptk[16..32].try_into().unwrap();
        let w = wrap(&kek, &kd);
        self.replay += 1;
        self.key_frame(0x13CA, self.replay, &self.anonce.clone(), &w, Some(&ptk[..16]))
    }
    pub(crate) fn on_m4(&self, f: &[u8]) -> bool {
        let ptk = self.ptk.unwrap();
        let mut z = f.to_vec();
        z[81..97].fill(0);
        wpa::mic(&ptk[..16], &z)[..] == f[81..97] && f[5..7] == 0x030Au16.to_be_bytes() && f.len() == 99
    }
}

pub(crate) fn setup(pass: &[u8], ap_pass: &[u8]) -> (Supplicant, FakeAp) {
    let ssid = b"HomeAP";
    let aa = [0x10, 0x20, 0x30, 0x40, 0x50, 0x60];
    let spa = [0x02, 0x11, 0x22, 0x33, 0x44, 0x55];
    let rsn = own_rsn_ie([0x00, 0x0F, 0xAC, 0x04]);
    let s = Supplicant::new(wpa::pmk(pass, ssid), aa, spa, rsn, [0x5A; 32]);
    let ap = FakeAp { pmk: wpa::pmk(ap_pass, ssid), aa, spa, anonce: [0xA7; 32], ptk: None, replay: 0, rsn, gtk: [0x77; 16] };
    (s, ap)
}

#[test]
fn four_way_handshake_succeeds_with_right_password() {
    let (mut s, mut ap) = setup(b"correct horse", b"correct horse");
    let mut out = [0u8; 256];
    let m1 = ap.m1();
    let st = s.on_eapol(&m1, &mut out);
    assert!(st.reply > 0 && st.error == 0 && !st.ptk_ready);
    assert!(ap.on_m2(&out[..st.reply]), "메시지 2 의 MIC·정보·RSN IE");
    let m3 = ap.m3();
    let st = s.on_eapol(&m3, &mut out);
    assert_eq!(st.error, 0);
    assert!(st.ptk_ready && s.done);
    assert!(ap.on_m4(&out[..st.reply]), "메시지 4");
    let g = st.gtk.expect("GTK");
    assert_eq!((g.idx, g.len, &g.key[..16]), (1, 16, &[0x77u8; 16][..]));
    assert_eq!(s.tk(), ap.ptk.unwrap()[32..48]);
    // 메시지 3 재전송에도 같은 답(순번이 같아도 허용 — 순번이 줄지 않으면)
    let st2 = s.on_eapol(&m3, &mut out);
    assert!(st2.ptk_ready);
    // 순번이 낮은 옛 메시지 3 은 거부
    let mut old = m3.clone();
    old[9..17].copy_from_slice(&1u64.to_be_bytes());
    let st3 = s.on_eapol(&old, &mut out);
    assert_eq!(st3.error, 3);
}

#[test]
fn four_way_with_wrong_password_fails_mic() {
    let (mut s, mut ap) = setup(b"wrong password", b"correct horse");
    let mut out = [0u8; 256];
    let m1 = ap.m1();
    let st = s.on_eapol(&m1, &mut out);
    assert!(!ap.on_m2(&out[..st.reply]), "공유기가 MIC 로 틀린 암호를 알아챔");
    let m3 = ap.m3();
    let st = s.on_eapol(&m3, &mut out);
    assert_eq!(st.error, 2, "신청자도 메시지 3 의 MIC 가 안 맞음");
    assert!(!st.ptk_ready);
}

#[test]
fn group_key_rekey() {
    let (mut s, mut ap) = setup(b"pw-12345678", b"pw-12345678");
    let mut out = [0u8; 256];
    let m1 = ap.m1();
    let st = s.on_eapol(&m1, &mut out);
    ap.on_m2(&out[..st.reply]);
    let m3 = ap.m3();
    s.on_eapol(&m3, &mut out);
    // 그룹 메시지 1: 암호화된 GTK KDE 만
    let ptk = ap.ptk.unwrap();
    let mut kd = std::vec![0xDDu8, 22, 0x00, 0x0F, 0xAC, 1, 2, 0];
    kd.extend_from_slice(&[0x99; 16]);
    kd.extend_from_slice(&[0xDD, 0, 0, 0, 0, 0, 0, 0][..2]);
    while !kd.len().is_multiple_of(8) {
        kd.push(0);
    }
    let kek: [u8; 16] = ptk[16..32].try_into().unwrap();
    let w = wrap(&kek, &kd);
    ap.replay += 1;
    let g1 = ap.key_frame(0x1382, ap.replay, &[0; 32], &w, Some(&ptk[..16]));
    let st = s.on_eapol(&g1, &mut out);
    assert_eq!(st.error, 0, "{st:?}");
    assert!(!st.ptk_ready && st.reply == 99);
    assert_eq!(st.gtk.unwrap().idx, 2);
    assert_eq!(&out[5..7], &0x0302u16.to_be_bytes());
}

// ---------------------------------------------------------------- WifiLink: 가짜 칩 + 가짜 공유기

struct MockDev {
    state: DevState,
    aps: ApList,
    scanning: u32,
    assoc: AssocState,
    ap: FakeAp,
    rx: Vec<Vec<u8>>,
    tx: Vec<Vec<u8>>,
    keys: Vec<KeyInfo>,
    port: bool,
    /// 공유기가 4-way 에 응답하나(false = 아무 답도 없음)
    ap_answers: bool,
    visible: bool,
    mac: [u8; 6],
    aps_seen: bool,
}

impl MockDev {
    fn new(pass: &[u8], visible: bool) -> Self {
        let (_, ap) = setup(pass, pass);
        Self { state: DevState::Ready, aps: ApList::new(), scanning: 0, assoc: AssocState::Idle, ap, rx: Vec::new(), tx: Vec::new(), keys: Vec::new(), port: false, ap_answers: true, visible, mac: [0x02, 0x11, 0x22, 0x33, 0x44, 0x55], aps_seen: false }
    }
}

impl WifiDev for MockDev {
    fn name(&self) -> &'static str {
        "mock"
    }
    fn mac(&self) -> [u8; 6] {
        self.mac
    }
    fn poll(&mut self, _now: u32) {
        if self.scanning > 0 {
            self.scanning -= 1;
            if self.scanning == 0 && self.visible {
                let mut a = Ap::EMPTY;
                a.bssid = self.ap.aa;
                a.ssid[..6].copy_from_slice(b"HomeAP");
                a.ssid_len = 6;
                a.sec = SEC_WPA2;
                a.chan = 6;
                a.rsn[..22].copy_from_slice(&self.ap.rsn);
                a.rsn_len = 22;
                a.rssi = -50;
                self.aps.add(&a);
                self.aps_seen = true;
            }
        }
    }
    fn state(&self) -> DevState {
        self.state
    }
    fn scan_start(&mut self) -> bool {
        self.aps.clear();
        self.scanning = 3;
        true
    }
    fn scanning(&self) -> bool {
        self.scanning > 0
    }
    fn aps(&self) -> &ApList {
        &self.aps
    }
    fn assoc_start(&mut self, _ap: &Ap, _ssid: &[u8]) -> bool {
        self.assoc = AssocState::Done;
        if self.ap_answers {
            let m1 = self.ap.m1();
            let mut f = self.mac.to_vec();
            f.extend_from_slice(&self.ap.aa);
            f.extend_from_slice(&[0x88, 0x8E]);
            f.extend_from_slice(&m1);
            self.rx.push(f);
        }
        true
    }
    fn assoc_state(&self) -> AssocState {
        self.assoc
    }
    fn install_key(&mut self, k: &KeyInfo) -> bool {
        self.keys.push(*k);
        true
    }
    fn port_open(&mut self, open: bool) {
        self.port = open;
    }
    fn disassoc(&mut self) {
        self.assoc = AssocState::Idle;
        self.port = false;
    }
    fn tx_eth(&mut self, eth: &[u8]) -> bool {
        // EAPOL 메시지 2·4 에는 공유기 흉내가 답한다
        if eth[12..14] == [0x88, 0x8E] {
            let body = &eth[14..];
            let mut reply = None;
            if self.ap.ptk.is_none() {
                if self.ap.on_m2(body) {
                    reply = Some(self.ap.m3());
                } else if self.ap_answers {
                    reply = None; // 틀린 암호: 공유기는 메시지 3 을 보내지 않는다
                    self.ap.ptk = None;
                }
            } else {
                assert!(self.ap.on_m4(body));
            }
            if let Some(m3) = reply {
                let mut f = self.mac.to_vec();
                f.extend_from_slice(&self.ap.aa);
                f.extend_from_slice(&[0x88, 0x8E]);
                f.extend_from_slice(&m3);
                self.rx.push(f);
            }
        }
        self.tx.push(eth.to_vec());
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

fn run(l: &mut WifiLink<MockDev>, until: impl Fn(&WifiLink<MockDev>) -> bool, max: u32) -> u32 {
    let mut t = 0;
    while t < max && !until(l) {
        t += 20;
        l.step(t);
    }
    t
}

#[test]
fn link_connects_end_to_end() {
    let mut l = WifiLink::new(MockDev::new(b"hunter2hunter2", true), 1234);
    assert!(l.connect(b"HomeAP", b"hunter2hunter2"));
    run(&mut l, |l| l.state() == LinkState::Connected, 20_000);
    assert_eq!(l.state(), LinkState::Connected, "{:?}", l.state());
    assert_eq!(l.state().code(), 2);
    assert!(l.dev.port);
    assert_eq!(l.dev.keys.len(), 2);
    assert!(l.dev.keys[0].pairwise && l.dev.keys[0].len == 16 && l.dev.keys[0].cipher_ccmp);
    assert!(!l.dev.keys[1].pairwise && l.dev.keys[1].idx == 1);
    assert_eq!(l.eapol_rx, 2);
    assert_eq!(l.eapol_tx, 2);
    // net::Nic 로서 데이터 통과
    assert!(l.link());
    let mut eth = std::vec![0xFFu8; 6];
    eth.extend_from_slice(&l.mac());
    eth.extend_from_slice(&[0x08, 0x06, 1, 2, 3]);
    assert!(l.tx(&eth));
    let mut data = l.dev.mac.to_vec();
    data.extend_from_slice(&[9; 6]);
    data.extend_from_slice(&[0x08, 0x00, 7, 7]);
    l.dev.rx.push(data.clone());
    let mut buf = [0u8; 100];
    let n = l.rx(&mut buf);
    assert_eq!(&buf[..n], &data[..]);
    // 끊기
    l.disconnect();
    assert_eq!(l.state(), LinkState::Idle);
    assert!(!l.link());
    assert!(!l.tx(&eth));
}

#[test]
fn link_wrong_password_times_out() {
    let mut l = WifiLink::new(MockDev::new(b"the-right-one", true), 1);
    assert!(l.connect(b"HomeAP", b"the-wrong-one"));
    run(&mut l, |l| matches!(l.state(), LinkState::Failed(_)), 30_000);
    assert_eq!(l.state(), LinkState::Failed(FAIL_HANDSHAKE));
    assert_eq!(l.state().code(), 4);
    assert!(l.dev.keys.is_empty() && !l.dev.port);
}

#[test]
fn link_ssid_not_found() {
    let mut l = WifiLink::new(MockDev::new(b"password!", false), 1);
    assert!(l.connect(b"Nowhere", b"password!"));
    run(&mut l, |l| l.state() == LinkState::NotFound, 30_000);
    assert_eq!(l.state(), LinkState::NotFound);
    assert_eq!(l.state().code(), 3);
}

#[test]
fn link_rejoins_the_last_access_point_without_scanning() {
    let mut l = WifiLink::new(MockDev::new(b"hunter2hunter2", true), 1234);
    assert!(l.connect(b"HomeAP", b"hunter2hunter2"));
    run(&mut l, |l| l.state() == LinkState::Connected, 20_000);
    l.step(20_001);
    l.disconnect();
    assert!(l.connect(b"HomeAP", b"hunter2hunter2"));
    l.step(20_002);
    assert!(!l.dev.scanning(), "주변을 다시 찾지 않음");
    assert_ne!(l.state(), LinkState::Scanning);
}

#[test]
fn link_rejects_bad_input_and_open_networks() {
    let mut l = WifiLink::new(MockDev::new(b"password!", true), 1);
    assert!(!l.connect(b"", b"password!"));
    assert!(!l.connect(b"HomeAP", b"short"));
    assert!(!l.connect(&[b'x'; 33], b"password!"));
    assert!(!l.connect(b"HomeAP", &[b'p'; 64]));
}

#[test]
fn link_chip_failure_is_reported() {
    let mut d = MockDev::new(b"password!", true);
    d.state = DevState::Failed(12);
    let mut l = WifiLink::new(d, 1);
    assert!(l.connect(b"HomeAP", b"password!"));
    l.step(10);
    assert_eq!(l.state(), LinkState::Failed(FAIL_DEV + 12));
}
