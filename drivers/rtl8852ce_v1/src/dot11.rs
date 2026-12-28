// made in Kim.T.W. 수정일 : 2026-12-20
//! 802.11 받은 프레임 해석 (8852BE 블록 `dot11.rs` 에서 받는 쪽만 옮김): 비콘/프로브 응답에서 공유기 정보를 뽑고 목록에 모은다. 칩과 무관하므로 호스트에서 시험한다.
//! 보내는 쪽(인증·결합 요청 만들기)은 송신 세기가 없는 동안 쓰지 않으므로 옮기지 않았다.

/// 공유기 목록의 최대 칸 수 (`ATH_MAX_AP`)
pub const MAX_AP: usize = 48;
/// 보안 종류: 열림
pub const SEC_OPEN: u8 = 0;
/// WEP/암호화(개인정보 보호 비트만 켜짐)
pub const SEC_WEP: u8 = 1;
/// WPA(옛 IE)
pub const SEC_WPA: u8 = 2;
/// WPA2(RSN)
pub const SEC_WPA2: u8 = 3;

/// 찾은 공유기 하나 (`AthAp` + 접속에 쓰는 RSN IE)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ap {
    /// SSID 바이트(UTF-8, 길이는 `ssid_len`)
    pub ssid: [u8; 33],
    pub ssid_len: u8,
    pub bssid: [u8; 6],
    /// DS 채널 번호(없으면 0)
    pub chan: u32,
    /// 받은 주파수 (MHz, 칩이 알려 준 값)
    pub freq: u32,
    /// 대략적인 dBm
    pub rssi: i32,
    /// [`SEC_OPEN`]·[`SEC_WEP`]·[`SEC_WPA`]·[`SEC_WPA2`]
    pub sec: u8,
    /// 비콘의 능력 칸
    pub cap: u16,
    /// 비콘의 RSN IE 전체(머리 포함, 없으면 `rsn_len` 0)
    pub rsn: [u8; 48],
    pub rsn_len: u8,
}

impl Ap {
    pub const EMPTY: Ap = Ap { ssid: [0; 33], ssid_len: 0, bssid: [0; 6], chan: 0, freq: 0, rssi: 0, sec: 0, cap: 0, rsn: [0; 48], rsn_len: 0 };

    pub fn ssid(&self) -> &[u8] {
        &self.ssid[..usize::from(self.ssid_len)]
    }

    /// 화면에 보일 이름 (숨김이면 `(hidden)`)
    pub fn name(&self) -> &str {
        if self.ssid_len == 0 { "(hidden)" } else { core::str::from_utf8(self.ssid()).unwrap_or("(?)") }
    }
}

/// 채널 번호 → 주파수(MHz) (`chan_freq`)
pub fn chan_freq(ch: u32) -> u32 {
    if ch == 14 {
        2484
    } else if ch <= 14 {
        2407 + 5 * ch
    } else {
        5000 + 5 * ch
    }
}

/// 비콘(0x80)·프로브 응답(0x50)에서 공유기 정보를 뽑는다 (`parse_beacon`). `freq`·`rssi` 는 칩이 알려 준 값.
pub fn parse_beacon(f: &[u8], freq: u32, rssi: i32) -> Option<Ap> {
    let n = f.len();
    if n < 36 {
        return None;
    }
    let fc0 = f[0];
    if (fc0 & 0xFC) != 0x80 && (fc0 & 0xFC) != 0x50 {
        return None;
    }
    let mut ap = Ap::EMPTY;
    ap.bssid.copy_from_slice(&f[16..22]);
    ap.cap = u16::from(f[34]) | u16::from(f[35]) << 8;
    let mut sec = if ap.cap & 0x10 != 0 { SEC_WEP } else { SEC_OPEN };
    let (mut wpa2, mut wpa) = (false, false);
    let mut o = 36;
    while o + 2 <= n {
        let (id, l) = (f[o], usize::from(f[o + 1]));
        if o + 2 + l > n {
            break;
        }
        let d = &f[o + 2..o + 2 + l];
        if id == 0 && l <= 32 {
            ap.ssid[..l].copy_from_slice(d);
            ap.ssid_len = l as u8;
        } else if id == 3 && l >= 1 {
            ap.chan = u32::from(d[0]);
        } else if id == 48 {
            wpa2 = true;
            if 2 + l <= ap.rsn.len() {
                ap.rsn[..2 + l].copy_from_slice(&f[o..o + 2 + l]);
                ap.rsn_len = (2 + l) as u8;
            }
        } else if id == 221 && l >= 4 && d[0] == 0x00 && d[1] == 0x50 && d[2] == 0xF2 && d[3] == 1 {
            wpa = true;
        }
        o += 2 + l;
    }
    if wpa2 {
        sec = SEC_WPA2;
    } else if wpa {
        sec = SEC_WPA;
    }
    ap.sec = sec;
    ap.freq = freq;
    ap.rssi = rssi;
    Some(ap)
}

/// 공유기 목록 (`g_ap[]`·`g_scan_n`): 같은 BSSID 는 합친다(더 센 세기, 비어 있지 않은 SSID, 더 높은 보안 종류)
#[derive(Clone)]
pub struct ApList {
    aps: [Ap; MAX_AP],
    n: usize,
}

impl ApList {
    pub const fn new() -> Self {
        Self { aps: [Ap::EMPTY; MAX_AP], n: 0 }
    }
    pub fn clear(&mut self) {
        self.n = 0;
    }
    pub fn len(&self) -> usize {
        self.n
    }
    pub fn is_empty(&self) -> bool {
        self.n == 0
    }
    pub fn get(&self, i: usize) -> Option<&Ap> {
        self.aps[..self.n].get(i)
    }
    pub fn iter(&self) -> impl Iterator<Item = &Ap> {
        self.aps[..self.n].iter()
    }
    /// 목록에 넣는다(합치거나 새 칸). 목록이 가득이면 새 것은 버린다.
    pub fn add(&mut self, ap: &Ap) {
        for a in &mut self.aps[..self.n] {
            if a.bssid == ap.bssid {
                if ap.rssi > a.rssi {
                    a.rssi = ap.rssi;
                }
                if ap.ssid_len != 0 {
                    a.ssid = ap.ssid;
                    a.ssid_len = ap.ssid_len;
                }
                // 먼저 받은 프레임에 보안 정보(RSN)가 빠졌어도 나중 것으로 바로잡는다
                if ap.sec > a.sec {
                    (a.sec, a.cap, a.rsn, a.rsn_len) = (ap.sec, ap.cap, ap.rsn, ap.rsn_len);
                }
                return;
            }
        }
        if self.n < MAX_AP {
            self.aps[self.n] = *ap;
            self.n += 1;
        }
    }
    /// SSID 가 같은 칸 중 접속할 수 있는(WPA2) 것을 먼저, 그중 가장 센 것
    pub fn best_for(&self, ssid: &[u8]) -> Option<&Ap> {
        self.iter().filter(|a| a.ssid() == ssid).max_by_key(|a| (a.sec == SEC_WPA2, a.rssi))
    }
}

impl Default for ApList {
    fn default() -> Self {
        Self::new()
    }
}
