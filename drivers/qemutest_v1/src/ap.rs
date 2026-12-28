// made in Kim.T.W. 수정일 : 2026-12-19
//! 블록 안의 가짜 공유기 하나 — 본체의 `WifiLink`(찾기 → 결합 → WPA2 4-way → 연결)가 실제 길 그대로 끝까지 가게 한다.
//!
//! - 찾기: 시작 0.3 초 뒤 공유기 하나가 보인다 (`QEMUTEST-AP`, WPA2·CCMP, 채널 6).
//! - 결합: 50 ms 뒤 됨.
//! - 4-way: 본체가 받기를 물으면 메시지 1(ANonce)을 주고, 본체가 보낸 메시지 2 의 SNonce 로 PTK 를 만들어
//!   메시지 3(GTK 는 암호화하지 않은 KDE, MIC 는 진짜)을 준다. 메시지 4 를 받으면 끝. 1 초 안에 메시지 2 가 없으면 메시지 1 을 다시.
//! - 그 밖에 본체가 보내는 프레임(ARP 등)은 받아서 세기만 한다.
//!
//! 시험용 공유기 이름·암호는 시험 스크립트(`tools/qemu_drv/drv_gate.sh`)의 X86MSX.INI 와 같아야 한다.

use crate::edu::Hw;
use crate::wpa;

/// 시험 공유기 이름
pub const SSID: &[u8] = b"QEMUTEST-AP";
/// 시험 공유기 암호 (시험 전용 값)
pub const PSK_TEXT: &[u8] = b"qemutest-wpa2-0001";
pub const BSSID: [u8; 6] = [0x02, 0x51, 0x4D, 0x54, 0xA0, 0x01];
pub const MAC: [u8; 6] = [0x02, 0x51, 0x4D, 0x54, 0x00, 0x01];
/// RSN IE (머리 포함 22 바이트): 판 1, 그룹 CCMP, 쌍 CCMP 1 개, AKM PSK 1 개, 능력 0
pub const RSN: [u8; 22] = [48, 20, 1, 0, 0x00, 0x0F, 0xAC, 4, 1, 0, 0x00, 0x0F, 0xAC, 4, 1, 0, 0x00, 0x0F, 0xAC, 2, 0, 0];
const GTK: [u8; 16] = *b"QEMUTEST-GTK-016";
const ANONCE: [u8; 32] = *b"QEMUTEST-ANONCE-0123456789abcdef";
const ETH_EAPOL: [u8; 2] = [0x88, 0x8E];
const KEY_FIXED: usize = 99;
const OFF_INFO: usize = 5;
const OFF_NONCE: usize = 17;
const OFF_MIC: usize = 81;
const KI_MIC: u16 = 1 << 8;
const KI_SECURE: u16 = 1 << 9;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hs {
    Idle,
    Msg1 { at: u32 },
    Msg3,
    Done,
}

/// 가짜 공유기 상태
pub struct Fake {
    pmk: [u8; 32],
    scan_until: Option<u32>,
    pub visible: bool,
    /// 결합 상태 (`drvabi::AS_*`) 와 시작 때
    pub assoc: u32,
    assoc_at: u32,
    hs: Hs,
    q: [u8; 14 + 160],
    qn: usize,
    pub other_tx: u32,
    pub keys: u32,
}

impl Fake {
    pub const fn new() -> Self {
        Self { pmk: [0; 32], scan_until: None, visible: false, assoc: drvabi::AS_IDLE, assoc_at: 0, hs: Hs::Idle, q: [0; 14 + 160], qn: 0, other_tx: 0, keys: 0 }
    }

    /// 켜기 때: PMK 를 만든다 (PBKDF2 4096 회 × 2 — 부팅 중 메인 코어에서 한 번)
    pub fn prepare(&mut self) {
        self.pmk = wpa::pmk(PSK_TEXT, SSID);
    }

    pub fn scan_start(&mut self, now: u32) -> bool {
        self.scan_until = Some(now.wrapping_add(300));
        true
    }

    pub fn scanning(&mut self, now: u32) -> bool {
        match self.scan_until {
            Some(t) if now.wrapping_sub(t) > u32::MAX / 2 => true,
            Some(_) => {
                self.scan_until = None;
                self.visible = true;
                false
            }
            None => false,
        }
    }

    /// 공유기 칸 (`drvabi::ApC`)
    pub fn ap(&self) -> drvabi::ApC {
        let mut a = drvabi::ApC::EMPTY;
        a.ssid[..SSID.len()].copy_from_slice(SSID);
        a.ssid_len = SSID.len() as u8;
        a.bssid = BSSID;
        a.chan = 6;
        a.freq = 2437;
        a.rssi = -40;
        a.cap = 0x0411;
        a.sec = 3; // WPA2
        a.rsn[..RSN.len()].copy_from_slice(&RSN);
        a.rsn_len = RSN.len() as u8;
        a
    }

    pub fn assoc_start(&mut self, hw: &mut dyn Hw, bssid: &[u8; 6], ssid: &[u8]) -> bool {
        if *bssid != BSSID || ssid != SSID {
            hw.log(format_args!("QEMUTEST: assoc to unknown access point refused"));
            return false;
        }
        (self.assoc, self.assoc_at, self.hs, self.qn) = (drvabi::AS_WORKING, hw.ms(), Hs::Idle, 0);
        true
    }

    pub fn poll(&mut self, now: u32) {
        let _ = self.scanning(now); // 찾기가 끝났으면 공유기가 보이게 (본체는 걸음마다 poll 뒤에 목록을 옮긴다)
        if self.assoc == drvabi::AS_WORKING && now.wrapping_sub(self.assoc_at) >= 50 {
            self.assoc = drvabi::AS_DONE;
        }
    }

    pub fn disassoc(&mut self) {
        (self.assoc, self.hs, self.qn) = (drvabi::AS_IDLE, Hs::Idle, 0);
    }

    /// EAPOL-Key 한 장 (`info`, 되풀이 번호, 키 자료) 을 받을 칸에 만든다. `kck` 가 있으면 MIC 를 넣는다
    fn key_frame(&mut self, info: u16, replay: u64, data: &[u8], kck: Option<&[u8]>) {
        let n = KEY_FIXED + data.len();
        let f = &mut self.q;
        f[..14 + n].fill(0);
        f[..6].copy_from_slice(&MAC);
        f[6..12].copy_from_slice(&BSSID);
        f[12..14].copy_from_slice(&ETH_EAPOL);
        let e = &mut f[14..14 + n];
        e[0] = 2; // 802.1X-2004
        e[1] = 3; // EAPOL-Key
        e[2..4].copy_from_slice(&((n - 4) as u16).to_be_bytes());
        e[4] = 2; // RSN
        e[OFF_INFO..OFF_INFO + 2].copy_from_slice(&info.to_be_bytes());
        e[7..9].copy_from_slice(&16u16.to_be_bytes());
        e[9..17].copy_from_slice(&replay.to_be_bytes());
        e[OFF_NONCE..OFF_NONCE + 32].copy_from_slice(&ANONCE);
        e[97..99].copy_from_slice(&(data.len() as u16).to_be_bytes());
        e[KEY_FIXED..n].copy_from_slice(data);
        if let Some(k) = kck {
            let m = wpa::mic(k, e);
            e[OFF_MIC..OFF_MIC + 16].copy_from_slice(&m);
        }
        self.qn = 14 + n;
    }

    /// 본체가 받기를 묻는다: 줄 프레임이 있으면 `buf` 에 (길이)
    pub fn rx(&mut self, hw: &mut dyn Hw, buf: &mut [u8]) -> usize {
        if self.assoc == drvabi::AS_DONE && self.qn == 0 {
            let now = hw.ms();
            let resend = matches!(self.hs, Hs::Msg1 { at } if now.wrapping_sub(at) > 1000);
            if self.hs == Hs::Idle || resend {
                // 메시지 1: 판 2(HMAC-SHA1/AES) | 쌍 | ACK
                self.key_frame(0x008A, 1, &[], None);
                self.hs = Hs::Msg1 { at: now };
                hw.log(format_args!("QEMUTEST: ap -> eapol 1/4{}", if resend { " (again)" } else { "" }));
            }
        }
        if self.qn == 0 || buf.len() < self.qn {
            return 0;
        }
        let n = core::mem::take(&mut self.qn);
        buf[..n].copy_from_slice(&self.q[..n]);
        n
    }

    /// 본체가 보낸 프레임
    pub fn tx(&mut self, hw: &mut dyn Hw, f: &[u8]) -> bool {
        if f.len() < 14 + KEY_FIXED || f[12..14] != ETH_EAPOL {
            self.other_tx = self.other_tx.wrapping_add(1);
            return true;
        }
        let e = &f[14..];
        let info = u16::from_be_bytes([e[OFF_INFO], e[OFF_INFO + 1]]);
        if info & KI_MIC != 0 && info & KI_SECURE == 0 && matches!(self.hs, Hs::Msg1 { .. }) {
            // 메시지 2: SNonce → PTK, MIC 확인, 메시지 3
            let mut sn = [0u8; 32];
            sn.copy_from_slice(&e[OFF_NONCE..OFF_NONCE + 32]);
            let mut spa = [0u8; 6];
            spa.copy_from_slice(&f[6..12]);
            let ptk = wpa::ptk(&self.pmk, &BSSID, &spa, &ANONCE, &sn);
            let elen = (usize::from(u16::from_be_bytes([e[2], e[3]])) + 4).min(e.len()).min(400);
            let mut tmp = [0u8; 400];
            tmp[..elen].copy_from_slice(&e[..elen]);
            tmp[OFF_MIC..OFF_MIC + 16].fill(0);
            let mic_ok = wpa::mic(&ptk[..16], &tmp[..elen]) == e[OFF_MIC..OFF_MIC + 16];
            hw.log(format_args!("QEMUTEST: ap <- eapol 2/4 mic_ok={}", u8::from(mic_ok)));
            if !mic_ok {
                return true; // 암호가 다름 — 진짜 공유기처럼 답하지 않는다
            }
            // GTK KDE (암호화하지 않음): DD len 00-0F-AC 01 keyid(0) 0 + GTK
            let mut kd = [0u8; 8 + 16];
            kd[..8].copy_from_slice(&[0xDD, 22, 0x00, 0x0F, 0xAC, 0x01, 0x00, 0x00]);
            kd[8..].copy_from_slice(&GTK);
            // 메시지 3: 판 2 | 쌍 | 설치 | ACK | MIC | 보안
            self.key_frame(0x03CA, 2, &kd, Some(&ptk[..16]));
            self.hs = Hs::Msg3;
            hw.log(format_args!("QEMUTEST: ap -> eapol 3/4"));
        } else if info & KI_MIC != 0 && info & KI_SECURE != 0 && self.hs == Hs::Msg3 {
            self.hs = Hs::Done;
            hw.log(format_args!("QEMUTEST: ap <- eapol 4/4 - 4-way handshake done"));
        }
        true
    }
}

impl Default for Fake {
    fn default() -> Self {
        Self::new()
    }
}
