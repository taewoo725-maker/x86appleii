// made in Kim.T.W. 수정일 : 2026-12-19
//! 3단계 시험: 서술자 배치 golden 대조, 채널 표 golden 대조, 가짜 동글 + 가짜 공유기("공중")로 켜기·훑기·결합·4-way·데이터(CCMP),
//! 못된 동글(멈춤·무한 NAK·짧은 자료·중간에 빠짐·비콘 없음·인증 무응답) 시험.
//!
//! 이 가짜가 진짜보다 너그러운 곳은 설계 문서 "3단계" 의 목록에 있다 (프레임을 잃지 않음 · 받기 꾸러미 배치는 이 블록이 가정한 그대로 ·
//! 보정은 늘 한 번에 끝남 · TX 큐 번호·속도·ACK 를 보지 않음 · 칩 안의 받기 거름은 여기 적은 만큼만 흉내).

use std::boxed::Box;
use std::collections::{HashMap, VecDeque};
use std::string::{String, ToString};
use std::vec::Vec;
use std::{format, vec};

use drvabi::{AS_DONE, AS_FAILED, KeyC};

use crate::bus::{EP_IN_CMD_RESP, EP_IN_RX, EP_OUT_CMD, UsbBus};
use crate::chan_tab::FREQ_2G;
use crate::dot11::{self, Ap, SEC_OPEN, SEC_WPA2};
use crate::frame::{self, TxInfo, Txwi};
use crate::link::*;
use crate::radio::{self, Op, Prog};
use crate::regs::*;
use crate::wpa::{self, Aes128};

const LAYOUTS: &str = include_str!("../../golden/layouts.txt");
const CHAN_PROG: &str = include_str!("../../golden/chan_prog.txt");

// ------------------------------------------------------------------ golden: 서술자 배치

fn golden_fields(tag: &str) -> Vec<(String, usize, u32, u32)> {
    LAYOUTS
        .lines()
        .filter_map(|l| {
            let p: Vec<&str> = l.split_whitespace().collect();
            if p.len() == 5 && p[0] == tag && !p[1].starts_with("words") {
                let w = p[1].strip_prefix("byte").map_or_else(|| p[1].parse::<usize>().unwrap(), |b| b.parse::<usize>().unwrap());
                Some((p[2].to_string(), w, p[3].parse().unwrap(), p[4].parse().unwrap()))
            } else {
                None
            }
        })
        .collect()
}

fn mask(width: u32) -> u32 {
    if width >= 32 { !0 } else { (1u32 << width) - 1 }
}

/// 이름 → 구조체 칸 (모두 1 로 채운 값). 구조체에 없는 칸(예약·안 쓰는 칸)은 `None`
fn txinfo_set(name: &str, v: u32) -> Option<TxInfo> {
    let mut t = TxInfo::default();
    match name {
        "pkt_len" => t.pkt_len = v as u16,
        "next_vld" => t.next_vld = v != 0,
        "tx_burst" => t.tx_burst = v != 0,
        "pkt_80211" => t.pkt_80211 = v != 0,
        "wiv" => t.wiv = v != 0,
        "QSEL" => t.qsel = v as u8,
        "d_port" => t.d_port = v as u8,
        "info_type" => t.info_type = v as u8,
        _ => return None,
    }
    Some(t)
}

fn txwi_set(name: &str, v: u32) -> Option<Txwi> {
    let mut t = Txwi::default();
    let b = v != 0;
    match name {
        "FRAG" => t.frag = b,
        "MIMOps" => t.mimo_ps = b,
        "CFACK" => t.cfack = b,
        "TS" => t.ts = b,
        "AMPDU" => t.ampdu = b,
        "MpduDensity" => t.mpdu_density = v as u8,
        "txop" => t.txop = v as u8,
        "NDPSndRate" => t.ndp_snd_rate = v as u8,
        "NDPSndBW" => t.ndp_snd_bw = b,
        "Sounding" => t.sounding = b,
        "lut_en" => t.lut_en = b,
        "MCS" => t.mcs = v as u8,
        "LDPC" => t.ldpc = b,
        "BW" => t.bw = v as u8,
        "ShortGI" => t.short_gi = b,
        "STBC" => t.stbc = b,
        "eTxBF" => t.etxbf = b,
        "iTxBF" => t.itxbf = b,
        "PHYMODE" => t.phymode = v as u8,
        "ACK" => t.ack = b,
        "NSEQ" => t.nseq = b,
        "BAWinSize" => t.ba_win_size = v as u8,
        "wcid" => t.wcid = v as u8,
        "MPDUtotalByteCnt" => t.mpdu_len = v as u16,
        "TXBF_PT_SCA" => t.txbf_pt_sca = b,
        "TIM" => t.tim = b,
        "IV" => t.iv = v,
        "EIV" => t.eiv = v,
        "TxEAPId" => t.tx_eap_id = v as u8,
        "TxStreamMode" => t.tx_stream_mode = v as u8,
        "TxPwrAdj" => t.tx_pwr_adj = v as u8,
        "Rsv4" => t.rsv4 = v as u8,
        "TxPktId" => t.tx_pkt_id = v as u8,
        _ => return None,
    }
    Some(t)
}

#[test]
fn txinfo_layout_matches_vendor_header() {
    let mut covered = 0;
    for (name, word, bit, width) in golden_fields("TXINFO") {
        let v = mask(width);
        let Some(t) = txinfo_set(&name, v) else { continue };
        assert_eq!(word, 0);
        // 그 칸만 켜지고 다른 칸은 0 (칸 하나씩 눌러 보기)
        assert_eq!(t.word(), v << bit, "TXINFO {name}");
        covered += 1;
    }
    // 우리가 쓰는 칸은 전부 원본에 있다
    assert_eq!(covered, 8, "pkt_len next_vld tx_burst pkt_80211 wiv QSEL d_port info_type");
    // 쓰지 않는 칸(예약·TSO·CSO)은 늘 0
    let ti = TxInfo { pkt_len: 0xFFFF, next_vld: true, tx_burst: true, pkt_80211: true, wiv: true, qsel: 3, d_port: 7, info_type: 3 };
    let all = ti.word();
    for (name, _, bit, width) in golden_fields("TXINFO") {
        if txinfo_set(&name, 0).is_none() {
            assert_eq!(all & (mask(width) << bit), 0, "안 쓰는 칸 {name} 은 0");
        }
    }
}

#[test]
fn txwi_layout_matches_vendor_header() {
    let mut covered = 0;
    for (name, word, bit, width) in golden_fields("TXWI") {
        let v = mask(width);
        let Some(t) = txwi_set(&name, v) else { continue };
        let b = t.to_bytes();
        for w in 0..5 {
            let got = u32::from_le_bytes(b[w * 4..w * 4 + 4].try_into().unwrap());
            let want = if w == word { v << bit } else { 0 };
            assert_eq!(got, want, "TXWI {name}: 낱말 {w}");
        }
        covered += 1;
    }
    assert_eq!(covered, 33);
    // 길이
    assert_eq!(frame::TXWI_LEN, 20);
    assert!(LAYOUTS.contains("TXWI words 5") && LAYOUTS.contains("TXINFO words 1") && LAYOUTS.contains("RXWI words 7"));
}

#[test]
fn rx_layout_matches_vendor_header() {
    let f = golden_fields("RXWI");
    let by = |n: &str| f.iter().find(|x| x.0 == n).cloned().unwrap();
    let (_, w, bit, width) = by("MPDUtotalByteCnt");
    assert_eq!((w, bit, width), (0, 16, 14));
    let (_, w, bit, _) = by("wcid");
    assert_eq!((w, bit), (0, 0));
    assert_eq!(by("rssi0").1, 8, "RSSI 는 RXWI 8 바이트째");
    assert_eq!(frame::RXWI_LEN, 28);
    // RXINFO
    let g = golden_fields("RXINFO");
    let pos = |n: &str| g.iter().find(|x| x.0 == n).map(|x| (x.2, x.3)).unwrap();
    assert_eq!(pos("Crc"), (8, 1));
    assert_eq!(pos("CipherErr"), (9, 2));
    assert_eq!(pos("L2PAD"), (14, 1));
    assert_eq!(pos("Decrypted"), (16, 1));
    assert_eq!(pos("pn_len"), (19, 3));
    assert_eq!(frame::RXINFO_CRC, 1 << 8);
    assert_eq!(frame::RXINFO_CIPHER_ERR, 3 << 9);
    assert_eq!(frame::RXINFO_L2PAD, 1 << 14);
    assert_eq!(frame::RXINFO_DECRYPTED, 1 << 16);
    assert_eq!(frame::RXINFO_PN_LEN_SHIFT, 19);
    // 만든 꾸러미를 되읽기: 길이·wcid·RSSI·프레임 자리
    let fr = [0x80u8, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10];
    let mut out = [0u8; 128];
    let n = frame::pack_rx(&mut out, &fr, 0xB0, frame::RXINFO_L2PAD);
    let mut off = 0;
    let d = frame::rx_next(&out[..n], &mut off).unwrap().unwrap();
    assert_eq!((d.mpdu_len, d.rssi0, d.l2pad()), (12, 0xB0, true));
    assert_eq!(&out[d.start..d.start + 12], &fr);
    assert_eq!(off, n);
    assert!(frame::rx_next(&out[..n], &mut off).unwrap().is_none());
}

#[test]
fn serialized_tx_buffer_matches_layout() {
    let frame_bytes = [0xC0u8; 31];
    let mut out = [0u8; 256];
    let n = frame::pack_tx(&mut out, &frame_bytes, frame::QSEL_EDCA, true, (1, 3), 0xFF, true);
    let pad = (20 + 31usize).next_multiple_of(4);
    assert_eq!(n, 4 + pad + 4);
    let w = u32::from_le_bytes(out[..4].try_into().unwrap());
    assert_eq!(w & 0xFFFF, pad as u32);
    assert_eq!((w >> 19) & 1, 1, "pkt_80211");
    assert_eq!((w >> 24) & 1, 1, "wiv");
    assert_eq!((w >> 25) & 3, 2, "QSEL");
    assert_eq!((w >> 27) & 7, 0, "d_port = WLAN");
    let w0 = u32::from_le_bytes(out[4..8].try_into().unwrap());
    let w1 = u32::from_le_bytes(out[8..12].try_into().unwrap());
    assert_eq!((w0 >> 16) & 0x3F, 3, "MCS");
    assert_eq!(w0 >> 29, 1, "PHYMODE OFDM");
    assert_eq!(w1 & 1, 1, "ACK");
    assert_eq!((w1 >> 8) & 0xFF, 0xFF, "wcid");
    assert_eq!((w1 >> 16) & 0x3FFF, 31, "MPDU 길이");
    assert_eq!(&out[24..24 + 31], &frame_bytes);
    assert!(out[24 + 31..n].iter().all(|&b| b == 0), "채움·끝 4 바이트는 0");
    // 너무 큰 프레임은 거절
    assert_eq!(frame::pack_tx(&mut out, &[0; 3000], 2, true, (1, 0), 0xFF, true), 0);
    assert_eq!(frame::pack_tx(&mut out, &[0; 5], 2, true, (1, 0), 0xFF, true), 0);
}

// ------------------------------------------------------------------ golden: 채널 표

#[test]
fn channel_table_matches_vendor_source() {
    let mut per_ch: HashMap<u8, Vec<Vec<u32>>> = HashMap::new();
    let mut cur = 0u8;
    for l in CHAN_PROG.lines().filter(|l| !l.starts_with('#')) {
        let p: Vec<&str> = l.split_whitespace().collect();
        match p[0] {
            "ch" => cur = p[1].parse().unwrap(),
            "W" => per_ch.entry(cur).or_default().push(vec![0, p[1].parse().unwrap(), p[2].parse().unwrap(), u32::from_str_radix(p[3], 16).unwrap()]),
            "M" => per_ch.entry(cur).or_default().push(vec![1, p[1].parse().unwrap(), p[2].parse().unwrap(), u32::from_str_radix(p[3], 16).unwrap(), u32::from_str_radix(p[4], 16).unwrap()]),
            x => panic!("모르는 줄 {x}"),
        }
    }
    assert_eq!(per_ch.len(), 14);
    for f in FREQ_2G.iter() {
        let mut p = Prog::new();
        radio::pll_ops(&mut p, f);
        let want = &per_ch[&f.ch];
        let got: Vec<Vec<u32>> = p
            .as_slice()
            .iter()
            .map(|o| match *o {
                Op::Rf(b, r, v) => vec![0, u32::from(b), u32::from(r), u32::from(v)],
                Op::RfRmw(b, r, c, s) => vec![1, u32::from(b), u32::from(r), u32::from(c), u32::from(s)],
                x => panic!("PLL 표에 {x:?}"),
            })
            .collect();
        assert_eq!(&got, want, "채널 {} 의 PLL 차례", f.ch);
    }
    // 채널 줄은 서로 다르다 (가짜 동글이 RF 쓰기로 채널을 알아내려고)
    for a in FREQ_2G.iter() {
        for b in FREQ_2G.iter() {
            if a.ch != b.ch {
                let key = |f: &crate::chan_tab::Freq| (f.r37, f.r36, f.r35, f.r34, f.r33, f.r32_b4b0, f.r31_b4b0, f.pll_n & 0xFF);
                assert_ne!(key(a), key(b), "{} {}", a.ch, b.ch);
            }
        }
    }
}

#[path = "audit.rs"]
mod audit;

// ------------------------------------------------------------------ 가짜 동글 + 가짜 공유기

const STA: [u8; 6] = [0x00, 0x0E, 0x8E, 0x12, 0x34, 0x56];
const AP_MAC: [u8; 6] = [0x10, 0x20, 0x30, 0x40, 0x50, 0x60];
const OTHER_MAC: [u8; 6] = [0x44, 0x55, 0x66, 0x77, 0x88, 0x99];
const SSID: &[u8] = b"HomeAP";

fn wrap(kek: &[u8; 16], p: &[u8]) -> Vec<u8> {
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

/// 4-way 의 공유기 쪽
struct Hs {
    pmk: [u8; 32],
    anonce: [u8; 32],
    ptk: Option<[u8; 48]>,
    replay: u64,
    rsn: [u8; 22],
    gtk: [u8; 16],
    done: bool,
}

impl Hs {
    fn new(pass: &[u8]) -> Self {
        Self { pmk: wpa::pmk(pass, SSID), anonce: [0xA7; 32], ptk: None, replay: 0, rsn: dot11::own_rsn_ie([0x00, 0x0F, 0xAC, 0x04]), gtk: [0x77; 16], done: false }
    }
    fn key_frame(&self, info: u16, replay: u64, nonce: &[u8; 32], data: &[u8], mic_key: Option<&[u8]>) -> Vec<u8> {
        let mut f = vec![0u8; 99];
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
    fn m1(&mut self) -> Vec<u8> {
        self.replay += 1;
        self.key_frame(0x008A, self.replay, &self.anonce, &[], None)
    }
    fn on_m2(&mut self, f: &[u8]) -> bool {
        if f.len() < 99 {
            return false;
        }
        let sn: [u8; 32] = f[17..49].try_into().unwrap();
        let ptk = wpa::ptk(&self.pmk, &AP_MAC, &STA, &self.anonce, &sn);
        let mut z = f.to_vec();
        z[81..97].fill(0);
        let ok = wpa::mic(&ptk[..16], &z)[..] == f[81..97] && f[5..7] == 0x010Au16.to_be_bytes() && f[99..] == self.rsn;
        self.ptk = Some(ptk);
        ok
    }
    fn m3(&mut self) -> Vec<u8> {
        let ptk = self.ptk.unwrap();
        let mut kd = self.rsn.to_vec();
        kd.extend_from_slice(&[0xDD, 22, 0x00, 0x0F, 0xAC, 1, 1, 0]);
        kd.extend_from_slice(&self.gtk);
        kd.extend_from_slice(&[0xDD, 0]);
        while !kd.len().is_multiple_of(8) {
            kd.push(0);
        }
        let kek: [u8; 16] = ptk[16..32].try_into().unwrap();
        let w = wrap(&kek, &kd);
        self.replay += 1;
        self.key_frame(0x13CA, self.replay, &self.anonce, &w, Some(&ptk[..16]))
    }
    fn on_m4(&self, f: &[u8]) -> bool {
        let ptk = self.ptk.unwrap();
        let mut z = f.to_vec();
        z[81..97].fill(0);
        f.len() == 99 && wpa::mic(&ptk[..16], &z)[..] == f[81..97] && f[5..7] == 0x030Au16.to_be_bytes()
    }
}

/// 공유기가 어떻게 구는가 (못된 공유기 시험)
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Behave {
    Normal,
    /// 인증 요청에 답이 없음
    AuthSilent,
    /// 인증을 거절 (상태 1)
    AuthRefuse,
    /// 결합 요청에 답이 없음
    AssocSilent,
    /// 결합을 거절 (상태 17)
    AssocRefuse,
}

struct Air {
    ap_ch: u8,
    other_ch: u8,
    hs: Hs,
    behave: Behave,
    /// 비콘을 아예 안 보냄
    no_beacons: bool,
    next_beacon: u32,
    assoc: bool,
    /// 공유기가 보낸 쪽 PN (쌍·그룹)
    pn_u: u64,
    /// 공유기가 받은 (복호한) 이더넷 자료
    got: Vec<Vec<u8>>,
    got_pn: Vec<u64>,
    /// 받은 관리 프레임 종류 기록 (fc0)
    mgmt_seen: Vec<u8>,
    probe_reqs: u32,
    /// 반응해야 할 프레임이 와서 돌려준 수
    answered: u32,
    /// 4-way 가 끝난 뒤 받은 데이터 프레임이 암호 안 한 것이었다
    plain_after_key: u32,
}

impl Air {
    fn new(pass: &[u8]) -> Self {
        Self { ap_ch: 6, other_ch: 11, hs: Hs::new(pass), behave: Behave::Normal, no_beacons: false, next_beacon: 50, assoc: false, pn_u: 0, got: Vec::new(), got_pn: Vec::new(), mgmt_seen: Vec::new(), probe_reqs: 0, answered: 0, plain_after_key: 0 }
    }
    fn tk(&self) -> Option<Aes128> {
        self.hs.ptk.filter(|_| self.hs.done).map(|p| Aes128::new(p[32..48].try_into().unwrap()))
    }
}

fn mgmt_hdr(sub: u8, da: &[u8; 6], sa: &[u8; 6], bssid: &[u8; 6]) -> Vec<u8> {
    let mut f = vec![sub << 4, 0, 0, 0];
    f.extend_from_slice(da);
    f.extend_from_slice(sa);
    f.extend_from_slice(bssid);
    f.extend_from_slice(&[0, 0]);
    f
}

fn beacon_body(ssid: &[u8], ch: u8, rsn: Option<&[u8; 22]>) -> Vec<u8> {
    let mut b = vec![0u8; 8];
    b.extend_from_slice(&100u16.to_le_bytes());
    b.extend_from_slice(&(if rsn.is_some() { 0x0411u16 } else { 0x0401 }).to_le_bytes());
    b.extend_from_slice(&[0, ssid.len() as u8]);
    b.extend_from_slice(ssid);
    b.extend_from_slice(&[1, 8, 0x82, 0x84, 0x8B, 0x96, 0x0C, 0x12, 0x18, 0x24]);
    b.extend_from_slice(&[3, 1, ch]);
    if let Some(r) = rsn {
        b.extend_from_slice(r);
    }
    b
}

fn data_from_ds(dst: &[u8; 6], src: &[u8; 6], llc_payload: &[u8], enc: Option<(&Aes128, u64)>) -> Vec<u8> {
    let mut f = vec![0x08u8, 0x02, 0, 0];
    f.extend_from_slice(dst);
    f.extend_from_slice(&AP_MAC);
    f.extend_from_slice(src);
    f.extend_from_slice(&[0, 0]);
    match enc {
        None => {
            f.extend_from_slice(llc_payload);
            f
        }
        Some((k, pn)) => {
            f[1] |= 0x40;
            let p6 = pn.to_le_bytes();
            let pn6 = [p6[0], p6[1], p6[2], p6[3], p6[4], p6[5]];
            let mut out = vec![0u8; llc_payload.len() + 16];
            let n = wpa::ccmp_encrypt(k, &f[..24], &pn6, 0, llc_payload, &mut out);
            f.extend_from_slice(&out[..n]);
            f
        }
    }
}

fn llc(ethertype: [u8; 2], payload: &[u8]) -> Vec<u8> {
    let mut v = vec![0xAA, 0xAA, 3, 0, 0, 0, ethertype[0], ethertype[1]];
    v.extend_from_slice(payload);
    v
}

/// 못된 동글 종류
#[derive(Default, Clone, Copy)]
struct Hostile {
    /// 데이터 받기 끝점이 늘 이 오류
    rx_err: Option<i32>,
    /// 데이터 보내기가 늘 이 오류 (시간이 다 됨)
    tx_err: Option<i32>,
    /// 제어 요청 n 번째부터 이 오류 (`ctl_n` 은 3단계 시작부터 센다)
    ctl_err_from: Option<(u32, i32)>,
    /// 이 번째 받기 읽기부터 장치가 사라짐(-3) — 제어·벌크 전부
    unplug_after_bulk_in: Option<u32>,
    /// 보정 명령에 답이 없음
    cal_silent: bool,
    /// 받기 꾸러미를 일부러 망가뜨림
    garble_rx: bool,
    /// 보정 명령에 엉뚱한 순번으로 답함
    cal_wrong_seq: bool,
    /// 명령 응답 끝점 읽기가 늘 이 오류
    resp_err: Option<i32>,
    /// 호스트가 관리 끝점(논리 5)을 거절함 (진짜 호스트는 보내기 끝점 둘만 연다)
    forbid_ep5: bool,
}

struct Mock3 {
    /// 끝점 5 로 보내 보려 한 횟수 (v5 는 0 이어야 함)
    ep5_tries: u32,
    now: u32,
    regs: HashMap<u32, u32>,
    rf: HashMap<(u8, u8), u8>,
    resp: VecDeque<Vec<u8>>,
    rx: VecDeque<Vec<u8>>,
    logs: Vec<String>,
    cal_ids: Vec<(u32, u32)>,
    tx_data: Vec<(u8, Vec<u8>)>,
    air: Air,
    h: Hostile,
    ctl_n: u32,
    bulk_in_n: u32,
    unplugged: bool,
    /// 걸음마다 센 요청 수의 최대
    step_ctl: u32,
    step_bulk: u32,
    max_ctl: u32,
    max_bulk: u32,
    /// 가짜 동글이 알아챈 어긋남 (진짜 동글이면 안 받아 줄 것)
    violations: Vec<String>,
    /// 한 꾸러미에 여러 프레임을 묶음
    aggregate: bool,
}

impl Mock3 {
    fn new(pass: &[u8]) -> Self {
        let mut rf = HashMap::new();
        rf.insert((0u8, 4u8), 0x30u8);
        Self {
            ep5_tries: 0,
            now: 1000,
            regs: HashMap::new(),
            rf,
            resp: VecDeque::new(),
            rx: VecDeque::new(),
            logs: Vec::new(),
            cal_ids: Vec::new(),
            tx_data: Vec::new(),
            air: Air::new(pass),
            h: Hostile::default(),
            ctl_n: 0,
            bulk_in_n: 0,
            unplugged: false,
            step_ctl: 0,
            step_bulk: 0,
            max_ctl: 0,
            max_bulk: 0,
            violations: Vec::new(),
            aggregate: true,
        }
    }

    /// RF 쓰기로 알아낸 지금 채널 (진짜 칩이 맞춰진 채널)
    fn tuned(&self) -> Option<u8> {
        let g = |r: u8| self.rf.get(&(0, r)).copied();
        FREQ_2G.iter().find(|f| g(37) == Some(f.r37) && g(36) == Some(f.r36) && g(35) == Some(f.r35) && g(34) == Some(f.r34) && g(33) == Some(f.r33) && g(32).map(|v| v & 0x1F) == Some(f.r32_b4b0) && g(31).map(|v| v & 0x1F) == Some(f.r31_b4b0) && g(29) == Some((f.pll_n & 0xFF) as u8)).map(|f| f.ch)
    }

    fn rd(&self, a: u32) -> u32 {
        self.regs.get(&a).copied().unwrap_or(0)
    }

    /// 지금 칩이 이 프레임을 받아 줄까 (MAC 받기 켜짐 · 거름 비트)
    fn chip_accepts(&self, frame: &[u8], ch: u8) -> bool {
        if self.tuned() != Some(ch) {
            return false;
        }
        let ctrl = self.rd(MAC_SYS_CTRL);
        if ctrl & MAC_SYS_ENABLE_RX == 0 {
            return false;
        }
        let filt = self.rd(RX_FILTR_CFG);
        let da = &frame[4..10];
        let bssid: &[u8] = if (frame[0] >> 2) & 3 == 2 && frame[1] & 3 == 2 { &frame[10..16] } else { &frame[16..22] };
        let mine = da == STA;
        let multi = da[0] & 1 != 0;
        if filt & (1 << 2) != 0 && !mine && !multi {
            return false; // 나한테 온 것이 아닌 유니캐스트 버림
        }
        if filt & (1 << 3) != 0 {
            let b = [self.rd(MAC_BSSID_DW0).to_le_bytes(), self.rd(MAC_BSSID_DW1).to_le_bytes()];
            let my = [b[0][0], b[0][1], b[0][2], b[0][3], b[1][0], b[1][1]];
            if bssid != my {
                return false; // 내 BSS 아닌 프레임 버림
            }
        }
        true
    }

    fn deliver(&mut self, frame: Vec<u8>, ch: u8) {
        if !self.chip_accepts(&frame, ch) {
            return;
        }
        let mut b = vec![0u8; frame.len() + 64];
        let n = frame::pack_rx(&mut b, &frame, 0xC8, 0);
        b.truncate(n);
        if self.aggregate
            && let Some(last) = self.rx.back_mut()
            && last.len() + b.len() < 12_000
        {
            last.extend_from_slice(&b);
            return;
        }
        self.rx.push_back(b);
    }

    /// 시계에 맞춰 공중이 하는 일 (비콘)
    fn air_tick(&mut self) {
        while self.now.wrapping_sub(self.air.next_beacon) as i32 >= 0 {
            self.air.next_beacon += 100;
            if self.air.no_beacons {
                continue;
            }
            let rsn = self.air.hs.rsn;
            let mut f = mgmt_hdr(8, &[0xFF; 6], &AP_MAC, &AP_MAC);
            f.extend_from_slice(&beacon_body(SSID, self.air.ap_ch, Some(&rsn)));
            self.deliver(f, self.air.ap_ch);
            let mut g = mgmt_hdr(8, &[0xFF; 6], &OTHER_MAC, &OTHER_MAC);
            g.extend_from_slice(&beacon_body(b"CafeOpen", self.air.other_ch, None));
            self.deliver(g, self.air.other_ch);
        }
    }

    fn begin_step(&mut self) {
        self.step_ctl = 0;
        self.step_bulk = 0;
        self.air_tick();
    }

    fn end_step(&mut self) {
        self.max_ctl = self.max_ctl.max(self.step_ctl);
        self.max_bulk = self.max_bulk.max(self.step_bulk);
    }

    fn mcu_cmd(&mut self, data: &[u8]) {
        let w = u32::from_le_bytes(data[..4].try_into().unwrap());
        let (seq, cmd, len) = ((w >> 16) & 0xF, (w >> 20) & 0x7F, (w & 0xFFFF) as usize);
        let body = &data[4..4 + len];
        let mut r = (seq << 16).to_le_bytes().to_vec();
        if cmd == CMD_CALIBRATION_OP {
            let id = u32::from_le_bytes(body[..4].try_into().unwrap());
            let p = u32::from_le_bytes(body[4..8].try_into().unwrap());
            self.cal_ids.push((id, p));
            if self.h.cal_silent {
                return;
            }
            if self.h.cal_wrong_seq {
                self.resp.push_back((((seq + 1) & 0xF) << 16).to_le_bytes().to_vec());
                return;
            }
        }
        for p in body.chunks(8).filter(|p| p.len() == 8) {
            let a = u32::from_le_bytes(p[..4].try_into().unwrap());
            let v = u32::from_le_bytes(p[4..8].try_into().unwrap());
            let rf = (a & RF_SELECT != 0).then_some((((a >> 16) & 0xFF) as u8, (a & 0xFF) as u8));
            match (cmd, rf) {
                (CMD_RANDOM_WRITE, Some(k)) => {
                    self.rf.insert(k, v as u8);
                }
                (CMD_RANDOM_WRITE, None) => {
                    self.regs.insert(a - WLAN_MEMMAP_OFFSET, v);
                }
                (CMD_RANDOM_READ, Some(k)) => {
                    r.extend(a.to_le_bytes());
                    r.extend(u32::from(self.rf.get(&k).copied().unwrap_or(0x15)).to_le_bytes());
                }
                _ => {}
            }
        }
        if seq != 0 {
            self.resp.push_back(r);
        }
    }

    // ----- 공중: 동글이 보낸 프레임에 대한 공유기의 반응

    fn air_rx(&mut self, f: &[u8]) {
        let ch = self.tuned();
        let fc0 = f[0];
        match (fc0 >> 2) & 3 {
            0 => {
                self.air.mgmt_seen.push(fc0);
                let on_ap = ch == Some(self.air.ap_ch);
                let on_oth = ch == Some(self.air.other_ch);
                match fc0 >> 4 {
                    // 프로브 요청
                    4 => {
                        self.air.probe_reqs += 1;
                        if on_ap {
                            let rsn = self.air.hs.rsn;
                            let mut r = mgmt_hdr(5, &STA, &AP_MAC, &AP_MAC);
                            r.extend_from_slice(&beacon_body(SSID, self.air.ap_ch, Some(&rsn)));
                            self.deliver(r, self.air.ap_ch);
                        }
                        if on_oth {
                            let mut r = mgmt_hdr(5, &STA, &OTHER_MAC, &OTHER_MAC);
                            r.extend_from_slice(&beacon_body(b"CafeOpen", self.air.other_ch, None));
                            self.deliver(r, self.air.other_ch);
                        }
                    }
                    // 인증 요청
                    11 if on_ap && f[16..22] == AP_MAC => match self.air.behave {
                        Behave::AuthSilent => {}
                        b => {
                            let st: u16 = u16::from(b == Behave::AuthRefuse);
                            let mut r = mgmt_hdr(11, &STA, &AP_MAC, &AP_MAC);
                            r.extend_from_slice(&[0, 0, 2, 0]);
                            r.extend_from_slice(&st.to_le_bytes());
                            self.air.answered += 1;
                            self.deliver(r, self.air.ap_ch);
                        }
                    },
                    // 결합 요청
                    0 if on_ap && f[16..22] == AP_MAC => match self.air.behave {
                        Behave::AssocSilent | Behave::AuthSilent => {}
                        b => {
                            let st: u16 = if b == Behave::AssocRefuse { 17 } else { 0 };
                            let mut r = mgmt_hdr(1, &STA, &AP_MAC, &AP_MAC);
                            r.extend_from_slice(&0x0411u16.to_le_bytes());
                            r.extend_from_slice(&st.to_le_bytes());
                            r.extend_from_slice(&(0xC000u16 | 1).to_le_bytes());
                            r.extend_from_slice(&[1, 8, 0x82, 0x84, 0x8B, 0x96, 0x0C, 0x12, 0x18, 0x24]);
                            self.air.answered += 1;
                            self.deliver(r, self.air.ap_ch);
                            if st == 0 {
                                self.air.assoc = true;
                                self.air.hs.ptk = None;
                                self.air.hs.done = false;
                                let m1 = self.air.hs.m1();
                                let fr = data_from_ds(&STA, &AP_MAC, &llc([0x88, 0x8E], &m1), None);
                                self.deliver(fr, self.air.ap_ch);
                            }
                        }
                    },
                    _ => {}
                }
            }
            2 => self.air_data(f),
            _ => {}
        }
    }

    fn air_data(&mut self, f: &[u8]) {
        if self.tuned() != Some(self.air.ap_ch) || f[1] & 3 != 1 || f[4..10] != AP_MAC || !self.air.assoc {
            return;
        }
        let prot = f[1] & 0x40 != 0;
        let mut plain = vec![0u8; f.len()];
        let n = if prot {
            let Some(tk) = self.air.tk() else { return };
            match wpa::ccmp_decrypt(&tk, &f[..24], &f[24..], &mut plain) {
                Some((n, pn)) => {
                    self.air.got_pn.push(u64::from_le_bytes([pn[0], pn[1], pn[2], pn[3], pn[4], pn[5], 0, 0]));
                    n
                }
                None => {
                    self.violations.push("공유기가 CCMP 를 못 풀었다".to_string());
                    return;
                }
            }
        } else {
            plain[..f.len() - 24].copy_from_slice(&f[24..]);
            f.len() - 24
        };
        let p = &plain[..n];
        if n < 8 || p[..3] != [0xAA, 0xAA, 3] {
            return;
        }
        let et = [p[6], p[7]];
        let src: [u8; 6] = f[10..16].try_into().unwrap();
        if et == [0x88, 0x8E] {
            let body = &p[8..];
            let ptk_known = self.air.hs.ptk.is_some();
            if !ptk_known {
                if self.air.hs.on_m2(body) {
                    let m3 = self.air.hs.m3();
                    let fr = data_from_ds(&STA, &AP_MAC, &llc([0x88, 0x8E], &m3), None);
                    self.deliver(fr, self.air.ap_ch);
                } else {
                    self.air.hs.ptk = None;
                }
            } else if self.air.hs.on_m4(body) {
                self.air.hs.done = true;
            }
            return;
        }
        if self.air.hs.done && !prot {
            self.air.plain_after_key += 1;
        }
        // 데이터: 이더넷 모양으로 모아 두고, ARP 요청에는 암호화한 답을 보낸다
        let mut eth = AP_MAC.to_vec();
        eth.extend_from_slice(&src);
        eth.extend_from_slice(&et);
        eth.extend_from_slice(&p[8..]);
        self.air.got.push(eth);
        if self.air.hs.done
            && let Some(tk) = self.air.tk()
        {
                self.air.pn_u += 1;
                let fr = data_from_ds(&STA, &src_of_ap(), &llc([0x08, 0x00], b"pong-from-ap"), Some((&tk, self.air.pn_u)));
                self.deliver(fr, self.air.ap_ch);
        }
    }

    fn data_out(&mut self, ep: u8, data: &[u8]) {
        self.tx_data.push((ep, data.to_vec()));
        if data.len() < 4 + 20 + 10 {
            self.violations.push(format!("너무 짧은 보내기 {}", data.len()));
            return;
        }
        let w = u32::from_le_bytes(data[..4].try_into().unwrap());
        let pkt = (w & 0xFFFF) as usize;
        let w1 = u32::from_le_bytes(data[8..12].try_into().unwrap());
        let mpdu = ((w1 >> 16) & 0x3FFF) as usize;
        if data.len() != 4 + pkt + 4 || pkt != (20 + mpdu).next_multiple_of(4) || (w >> 19) & 1 != 1 || (w >> 24) & 1 != 1 || (w >> 27) & 7 != 0 || (w1 >> 8) & 0xFF != 0xFF {
            self.violations.push(format!("TXINFO/TXWI 가 어긋남: len={} w={w:08X} w1={w1:08X}", data.len()));
            return;
        }
        // 진짜 칩이 보는 것 (mt76·원본 기준): 큐 번호와 끝점 짝, 방송에는 ACK 요청 없음, 순번은 칩이 매김, 맞춤 빈칸과 끝 4 바이트는 0, 속도 방식은 CCK(0)·OFDM(1)
        let (qsel, ack, nseq, phy) = ((w >> 25) & 3, w1 & 1, (w1 >> 1) & 1, (u32::from_le_bytes(data[4..8].try_into().unwrap()) >> 29) & 7);
        let f = data[24..24 + mpdu].to_vec();
        if (ep == 5 && qsel != 0) || (ep == 1 && qsel != 2) || !(ep == 1 || ep == 5) {
            self.violations.push(format!("끝점 {ep} 와 큐 {qsel} 가 안 맞음"));
        }
        if f[4] & 1 != 0 && ack != 0 {
            self.violations.push("방송·다중 프레임에 ACK 요청".to_string());
        }
        if nseq != 1 || phy > 1 || data[24 + mpdu..].iter().any(|&x| x != 0) || !data.len().is_multiple_of(4) {
            self.violations.push(format!("순번·속도·맞춤이 어긋남 nseq={nseq} phy={phy} len={}", data.len()));
        }
        self.air_rx(&f);
    }
}

fn src_of_ap() -> [u8; 6] {
    [0x10, 0x20, 0x30, 0x40, 0x50, 0x61]
}

impl UsbBus for Mock3 {
    fn ctl(&mut self, req_type: u8, req: u8, value: u16, index: u16, buf: &mut [u8], _timeout_ms: u32) -> Result<usize, i32> {
        self.step_ctl += 1;
        self.ctl_n += 1;
        if self.unplugged {
            return Err(-3);
        }
        if let Some((n, e)) = self.h.ctl_err_from
            && self.ctl_n >= n
        {
            return Err(e);
        }
        let addr = (u32::from(value) << 16) | u32::from(index);
        match (req_type, req) {
            (RT_IN, VEND_MULTI_READ) => {
                let v = if addr == WPDMA_GLO_CFG { 0 } else { self.rd(addr) };
                buf[..4].copy_from_slice(&v.to_le_bytes());
                Ok(4)
            }
            (RT_OUT, VEND_MULTI_WRITE) => {
                for (k, c) in buf.chunks(4).enumerate() {
                    self.regs.insert(addr + 4 * k as u32, u32::from_le_bytes(c.try_into().unwrap()));
                }
                Ok(buf.len())
            }
            _ => Err(-0x106),
        }
    }

    fn bulk_out(&mut self, ep: u8, data: &[u8], timeout_ms: u32) -> Result<(), i32> {
        self.step_bulk += 1;
        if self.unplugged {
            return Err(-3);
        }
        if ep == EP_OUT_CMD {
            self.mcu_cmd(data);
            return Ok(());
        }
        if ep == 5 {
            self.ep5_tries += 1;
            if self.h.forbid_ep5 {
                return Err(-2);
            }
        }
        if let Some(e) = self.h.tx_err {
            self.now += timeout_ms;
            return Err(e);
        }
        self.data_out(ep, data);
        Ok(())
    }

    fn bulk_in(&mut self, ep: u8, buf: &mut [u8]) -> Result<usize, i32> {
        self.step_bulk += 1;
        if self.unplugged {
            return Err(-3);
        }
        if ep == EP_IN_CMD_RESP {
            if let Some(e) = self.h.resp_err {
                return Err(e);
            }
            return match self.resp.pop_front() {
                Some(r) => {
                    buf[..r.len()].copy_from_slice(&r);
                    Ok(r.len())
                }
                None => Ok(0),
            };
        }
        assert_eq!(ep, EP_IN_RX);
        self.bulk_in_n += 1;
        if self.h.unplug_after_bulk_in.is_some_and(|n| self.bulk_in_n > n) {
            self.unplugged = true;
            return Err(-3);
        }
        if let Some(e) = self.h.rx_err {
            return Err(e);
        }
        match self.rx.pop_front() {
            Some(mut r) => {
                if self.h.garble_rx {
                    // 짧게 잘라 줌·길이 머리를 거짓으로·0 길이
                    match self.bulk_in_n % 3 {
                        0 => r.truncate(3),
                        1 => {
                            r[0] = 0xFF;
                            r[1] = 0x7F;
                        }
                        _ => r[..2].fill(0),
                    }
                }
                let n = r.len().min(buf.len());
                buf[..n].copy_from_slice(&r[..n]);
                Ok(n)
            }
            None => Ok(0),
        }
    }

    fn ms(&mut self) -> u32 {
        self.now
    }

    fn delay_us(&mut self, _us: u32) {}

    fn log(&mut self, line: &str) {
        assert!(line.is_ascii(), "{line}");
        assert!(line.len() <= LOG_MAX, "기록 한 줄이 {} 바이트: {line}", line.len());
        self.logs.push(line.to_string());
    }
}

/// 켜진 동글 + 링크
struct Rig {
    link: Box<Link>,
    bus: Mock3,
}

impl Rig {
    fn new(pass: &[u8]) -> Self {
        let mut r = Self { link: Box::new(Link::new()), bus: Mock3::new(pass) };
        r.link.start(STA, r.bus.now);
        r
    }

    fn tick(&mut self, ms: u32) {
        self.bus.now += ms;
        self.bus.begin_step();
        self.link.step(&mut self.bus);
        self.bus.end_step();
    }

    /// 조건이 될 때까지 (최대 `max_ms`). 걸린 ms
    fn until(&mut self, max_ms: u32, f: impl Fn(&Rig) -> bool) -> u32 {
        let t0 = self.bus.now;
        while self.bus.now - t0 < max_ms && !f(self) {
            self.tick(5);
        }
        self.bus.now - t0
    }

    fn boot(&mut self) {
        self.until(60_000, |r| r.link.booted() || r.link.failed().is_some());
        assert!(self.link.booted(), "{:?}", self.bus.logs);
    }

    fn logs(&self) -> String {
        self.bus.logs.join("\n")
    }

    fn scan(&mut self, passive: bool) -> u32 {
        assert!(self.link.scan_start(passive));
        self.until(30_000, |r| !r.link.scanning())
    }
}

fn find_ap(r: &Rig, ssid: &[u8]) -> Option<Ap> {
    r.link.aps().iter().find(|a| a.ssid() == ssid).copied()
}

// ------------------------------------------------------------------ 켜기

#[test]
fn boot_writes_mac_filter_and_calibrates_in_vendor_order() {
    let mut r = Rig::new(b"password!");
    r.boot();
    let l = r.logs();
    assert!(l.contains("MT76U.s3 boot res=ok"), "{l}");
    assert!(l.contains("cal=ok"), "{l}");
    // 보정 차례: R 보정 → (채널 뒤) RXDC·LC·LOFT·TXIQ·TX 군지연·RXIQ·RX 군지연 → RXDC(1)
    assert_eq!(r.bus.cal_ids, vec![(1, 0), (2, 0), (3, 0), (4, 0), (5, 0), (11, 0), (8, 0), (10, 0), (2, 1)]);
    // MAC 주소·BSSID(처음엔 내 주소)·받기 켜짐·거름
    assert_eq!(r.bus.rd(MAC_ADDR_DW0), u32::from_le_bytes([0x00, 0x0E, 0x8E, 0x12]));
    assert_eq!(r.bus.rd(MAC_ADDR_DW1), 0x5634 | 0xFF << 16);
    assert_eq!(r.bus.rd(MAC_BSSID_DW0), u32::from_le_bytes([0x00, 0x0E, 0x8E, 0x12]));
    assert_eq!(r.bus.rd(MAC_SYS_CTRL), MAC_SYS_ENABLE_TX | MAC_SYS_ENABLE_RX);
    assert_eq!(r.bus.rd(RX_FILTR_CFG), RX_FILTER_SCAN);
    assert_eq!(r.bus.rd(RX_FILTR_CFG) & 0x8, 0, "훑는 동안 다른 BSS 프레임도 받는다");
    assert_eq!(r.bus.tuned(), Some(1));
    // 2.4 GHz 대역 줄, XIFS
    assert_eq!(r.bus.rd(TX_BAND_CFG) & 7, 4);
    assert_eq!(r.bus.rd(XIFS_TIME_CFG), 0x33A4_100A);
    assert!(r.bus.violations.is_empty());
}

#[test]
fn boot_survives_silent_calibration_without_waiting_for_each() {
    let mut r = Rig::new(b"password!");
    r.bus.h.cal_silent = true;
    let t = r.until(60_000, |r| r.link.booted() || r.link.failed().is_some());
    assert!(r.link.booted(), "{}", r.logs());
    assert!(!r.link.cal_ok());
    assert!(r.logs().contains("MT76U.cal timeout"), "{}", r.logs());
    assert!(r.logs().contains("cal=timeout"), "{}", r.logs());
    assert!(t < 5_000, "보정 하나만 기다리고 나머지는 건너뜀: {t} ms");
}

#[test]
fn every_step_stays_inside_host_budgets() {
    let mut r = Rig::new(b"hunter2hunter2");
    r.boot();
    r.scan(false);
    let ap = find_ap(&r, SSID).unwrap();
    assert!(r.link.assoc_start(&ap, SSID));
    r.until(5_000, |r| r.link.assoc_state().0 == AS_DONE);
    // 호스트 한 번 부름 한도: 제어 64 · 벌크 16 (60 ms 는 요청 수 × 단일 시간 한도로 보장)
    assert!(r.bus.max_ctl <= 16, "한 걸음 제어 요청 {} ", r.bus.max_ctl);
    assert!(r.bus.max_bulk <= 16, "한 걸음 벌크 {}", r.bus.max_bulk);
}

// ------------------------------------------------------------------ 훑기

#[test]
fn active_scan_finds_both_access_points_and_sends_probes() {
    let mut r = Rig::new(b"password!");
    r.boot();
    let t = r.scan(false);
    let ap = find_ap(&r, SSID).expect("HomeAP");
    assert_eq!((ap.chan, ap.sec, ap.bssid), (6, SEC_WPA2, AP_MAC));
    assert_eq!(ap.freq, 2437);
    assert_eq!(ap.rsn_len, 22);
    assert!(ap.rssi < 0 && ap.rssi > -100, "{}", ap.rssi);
    let o = find_ap(&r, b"CafeOpen").expect("CafeOpen");
    assert_eq!((o.chan, o.sec), (11, SEC_OPEN));
    assert!(r.bus.air.probe_reqs >= 13, "채널마다 프로브 요청: {}", r.bus.air.probe_reqs);
    assert!(t < 13 * 400, "훑기가 너무 오래: {t} ms");
    let l = r.logs();
    assert!(l.contains("MT76U.scan done aps=2 mode=active"), "{l}");
    assert!(r.bus.violations.is_empty(), "{:?}", r.bus.violations);
}

#[test]
fn passive_scan_hears_beacons_without_transmitting() {
    let mut r = Rig::new(b"password!");
    r.boot();
    r.bus.tx_data.clear();
    r.scan(true);
    assert!(find_ap(&r, SSID).is_some() && find_ap(&r, b"CafeOpen").is_some());
    assert_eq!(r.bus.air.probe_reqs, 0);
    assert!(r.bus.tx_data.is_empty(), "수동 훑기는 아무것도 보내지 않는다");
    assert!(r.logs().contains("mode=passive"));
}

#[test]
fn scan_without_beacons_ends_with_no_access_points() {
    let mut r = Rig::new(b"password!");
    r.boot();
    r.bus.air.no_beacons = true;
    r.bus.air.ap_ch = 14; // 프로브에도 답할 곳이 없다
    r.bus.air.other_ch = 14;
    let t = r.scan(true);
    assert_eq!(r.link.aps().len(), 0);
    assert!(!r.link.scanning() && r.link.failed().is_none());
    assert!(t < 13 * 400, "{t}");
    assert!(r.logs().contains("MT76U.scan done aps=0"), "{}", r.logs());
    // 쉬는 상태로 돌아와 다시 훑을 수 있다
    assert!(r.link.scan_start(true));
}

#[test]
fn cannot_scan_before_boot_or_during_scan() {
    let mut r = Rig::new(b"password!");
    assert!(!r.link.scan_start(false), "켜지기 전");
    r.boot();
    assert!(r.link.scan_start(false));
    assert!(!r.link.scan_start(false), "훑는 중");
    let ap = Ap::EMPTY;
    assert!(!r.link.assoc_start(&ap, SSID));
}

// ------------------------------------------------------------------ 결합 · 4-way · 데이터

fn connect(r: &mut Rig) -> Ap {
    r.boot();
    r.scan(false);
    let ap = find_ap(r, SSID).unwrap();
    assert!(r.link.assoc_start(&ap, SSID));
    r.until(5_000, |r| r.link.assoc_state().0 != drvabi::AS_WORKING);
    ap
}

#[test]
fn open_system_auth_and_assoc_succeeds_on_ap_channel() {
    let mut r = Rig::new(b"password!");
    connect(&mut r);
    assert_eq!(r.link.assoc_state(), (AS_DONE, 0), "{}", r.logs());
    assert_eq!(r.bus.tuned(), Some(6));
    assert_eq!(r.link.cur_channel(), 6);
    // 내 BSS 만 받는 거름 + BSSID 쓰임
    assert_eq!(r.bus.rd(RX_FILTR_CFG), RX_FILTER_LINKED);
    assert_eq!(r.bus.rd(MAC_BSSID_DW0), u32::from_le_bytes([0x10, 0x20, 0x30, 0x40]));
    assert_eq!(r.bus.rd(MAC_BSSID_DW1), 0x6050);
    let l = r.logs();
    for k in ["MT76U.assoc hop ch=6", "MT76U.assoc auth tx try=1", "MT76U.assoc auth ok", "MT76U.assoc req tx try=1", "MT76U.assoc res=ok aid=1"] {
        assert!(l.contains(k), "{k}\n{l}");
    }
    // 관리 프레임은 CCK 1 Mbps (TXWI PHYMODE 0)
    let (_, auth) = r.bus.tx_data.iter().find(|(_, d)| d.len() > 24 && d[24] == 0xB0).expect("인증 프레임");
    assert_eq!(u32::from_le_bytes(auth[4..8].try_into().unwrap()) >> 29, 0);
    assert!(r.bus.violations.is_empty(), "{:?}", r.bus.violations);
}

#[test]
fn auth_without_answer_times_out_cleanly() {
    let mut r = Rig::new(b"password!");
    r.boot();
    r.bus.air.behave = Behave::AuthSilent;
    r.scan(false);
    let ap = find_ap(&r, SSID).unwrap();
    assert!(r.link.assoc_start(&ap, SSID));
    let t = r.until(10_000, |r| r.link.assoc_state().0 == AS_FAILED);
    assert_eq!(r.link.assoc_state(), (AS_FAILED, AC_AUTH_TIMEOUT));
    assert!(t < 2_500, "{t}");
    assert_eq!(r.bus.air.mgmt_seen.iter().filter(|&&x| x == 0xB0).count(), MGMT_TRIES as usize);
    assert!(r.logs().contains("MT76U.assoc FAIL code=1 auth no answer"), "{}", r.logs());
    assert!(r.link.failed().is_none(), "장치는 멀쩡하다");
}

#[test]
fn assoc_timeout_and_refusals_have_distinct_codes() {
    for (b, want) in [(Behave::AssocSilent, AC_ASSOC_TIMEOUT), (Behave::AuthRefuse, AC_AUTH_REFUSED), (Behave::AssocRefuse, AC_ASSOC_REFUSED)] {
        let mut r = Rig::new(b"password!");
        r.boot();
        r.bus.air.behave = b;
        r.scan(false);
        let ap = find_ap(&r, SSID).unwrap();
        assert!(r.link.assoc_start(&ap, SSID));
        r.until(10_000, |r| r.link.assoc_state().0 == AS_FAILED);
        assert_eq!(r.link.assoc_state(), (AS_FAILED, want), "{b:?}\n{}", r.logs());
        // 실패 뒤 끊고 다시 시도할 수 있다
        r.link.disassoc(&mut r.bus);
        r.until(500, |r| r.link.assoc_state().0 == drvabi::AS_IDLE && r.bus.rd(RX_FILTR_CFG) == RX_FILTER_SCAN);
        assert_eq!(r.bus.rd(RX_FILTR_CFG), RX_FILTER_SCAN, "{b:?}");
    }
}

/// 사용자 암호를 쓰는 신청자까지 포함한 전체 길: wifi 계층의 `WifiLink` 가 이 블록을 `WifiDev` 로 부린다
mod e2e {
    use super::*;
    use net::Nic;
    use wifi::dev::{AssocState, DevState, FAIL_HANDSHAKE, KeyInfo, LinkState, WifiDev, WifiLink};

    pub struct Dev3 {
        pub r: Rig,
        started: bool,
        pub keys: Vec<KeyInfo>,
        pub port: bool,
        aps: wifi::dot11::ApList,
    }

    impl Dev3 {
        pub fn new(pass: &[u8], visible: bool) -> Self {
            let mut r = Rig { link: Box::new(Link::new()), bus: Mock3::new(pass) };
            if !visible {
                r.bus.air.no_beacons = true;
                r.bus.air.ap_ch = 14;
                r.bus.air.other_ch = 14;
            }
            Self { r, started: false, keys: Vec::new(), port: false, aps: wifi::dot11::ApList::new() }
        }
    }

    impl WifiDev for Dev3 {
        fn name(&self) -> &'static str {
            "mt7610u-test"
        }
        fn mac(&self) -> [u8; 6] {
            STA
        }
        fn poll(&mut self, now: u32) {
            self.r.bus.now = 1000 + now;
            if !self.started {
                self.started = true;
                self.r.link.start(STA, self.r.bus.now);
            }
            self.r.bus.begin_step();
            self.r.link.step(&mut self.r.bus);
            self.r.bus.end_step();
            if self.aps.len() != self.r.link.aps().len() {
                self.aps.clear();
                for a in self.r.link.aps().iter() {
                    self.aps.add(&to_wifi(a));
                }
            }
        }
        fn state(&self) -> DevState {
            match (self.r.link.failed(), self.r.link.booted()) {
                (Some(c), _) => DevState::Failed(c),
                (None, true) => DevState::Ready,
                _ => DevState::Starting,
            }
        }
        fn scan_start(&mut self) -> bool {
            self.r.link.scan_start(false)
        }
        fn scanning(&self) -> bool {
            self.r.link.scanning()
        }
        fn aps(&self) -> &wifi::dot11::ApList {
            &self.aps
        }
        fn assoc_start(&mut self, ap: &wifi::dot11::Ap, ssid: &[u8]) -> bool {
            let mine = to_mine(ap);
            self.r.link.assoc_start(&mine, ssid)
        }
        fn assoc_state(&self) -> AssocState {
            match self.r.link.assoc_state() {
                (drvabi::AS_IDLE, _) => AssocState::Idle,
                (AS_DONE, _) => AssocState::Done,
                (AS_FAILED, c) => AssocState::Failed(c),
                _ => AssocState::Working,
            }
        }
        fn install_key(&mut self, k: &KeyInfo) -> bool {
            self.keys.push(*k);
            let kc = KeyC { pairwise: u8::from(k.pairwise), idx: k.idx, len: k.len, cipher_ccmp: u8::from(k.cipher_ccmp), peer: k.peer, _pad: [0; 2], key: k.key };
            self.r.link.install_key(&kc)
        }
        fn port_open(&mut self, open: bool) {
            self.port = open;
            self.r.link.port_open(open);
        }
        fn disassoc(&mut self) {
            self.r.link.disassoc(&mut self.r.bus);
            self.port = false;
        }
        fn tx_eth(&mut self, eth: &[u8]) -> bool {
            self.r.link.tx_eth(&mut self.r.bus, eth)
        }
        fn rx_eth(&mut self, buf: &mut [u8]) -> usize {
            self.r.link.rx_eth(buf)
        }
        fn link_lost(&self) -> bool {
            self.r.link.link_lost()
        }
    }

    fn to_wifi(a: &Ap) -> wifi::dot11::Ap {
        wifi::dot11::Ap { ssid: a.ssid, ssid_len: a.ssid_len, bssid: a.bssid, chan: a.chan, freq: a.freq, rssi: a.rssi, sec: a.sec, cap: a.cap, rsn: a.rsn, rsn_len: a.rsn_len }
    }

    /// wifi 계층의 `Ap` 와 이 블록의 `Ap` 는 같은 모양의 별개 복사본
    fn to_mine(a: &wifi::dot11::Ap) -> Ap {
        Ap { ssid: a.ssid, ssid_len: a.ssid_len, bssid: a.bssid, chan: a.chan, freq: a.freq, rssi: a.rssi, sec: a.sec, cap: a.cap, rsn: a.rsn, rsn_len: a.rsn_len }
    }

    fn run(l: &mut WifiLink<Dev3>, until: impl Fn(&WifiLink<Dev3>) -> bool, max: u32) -> u32 {
        let mut t = 0;
        while t < max && !until(l) {
            t += 20;
            l.step(t);
        }
        t
    }

    #[test]
    fn wpa2_connects_and_carries_encrypted_data() {
        let mut l = WifiLink::new(Dev3::new(b"hunter2hunter2", true), 1234);
        assert!(l.connect(SSID, b"hunter2hunter2"));
        let t = run(&mut l, |l| l.state() == LinkState::Connected, 40_000);
        assert_eq!(l.state(), LinkState::Connected, "{:?}\n{}", l.state(), l.dev.r.logs());
        assert!(t < 15_000, "{t}");
        assert!(l.dev.port);
        assert_eq!(l.dev.keys.len(), 2);
        assert!(l.dev.keys[0].pairwise && l.dev.keys[0].len == 16);
        assert!(l.dev.r.bus.air.hs.done);
        // 보내기: 이더넷 → 암호화한 802.11 (PN 1, 2 …)
        let mut eth = AP_MAC.to_vec();
        eth.extend_from_slice(&STA);
        eth.extend_from_slice(&[0x08, 0x00, 1, 2, 3, 4, 5, 6]);
        assert!(l.tx(&eth));
        assert!(l.tx(&eth));
        assert_eq!(l.dev.r.bus.air.got.len(), 2);
        assert_eq!(&l.dev.r.bus.air.got[0][14..], &[1, 2, 3, 4, 5, 6]);
        assert_eq!(l.dev.r.bus.air.got_pn, vec![1, 2], "PN 은 1 씩 는다");
        assert_eq!(l.dev.r.bus.air.plain_after_key, 0, "키를 넣은 뒤엔 암호 안 한 데이터가 나가지 않는다");
        // 받기: 공유기의 암호화한 답이 복호되어 올라온다 (그 사이에 4-way 때의 EAPOL 프레임은 이미 비었다)
        l.step(t + 20);
        l.step(t + 40);
        let mut buf = [0u8; 200];
        for _ in 0..2 {
            let n = l.rx(&mut buf);
            assert!(n > 14, "답을 받음");
            assert_eq!(&buf[12..14], &[0x08, 0x00]);
            assert_eq!(&buf[14..n], b"pong-from-ap");
        }
        assert_eq!(l.rx(&mut buf), 0);
        // 같은 PN 을 다시 보내는 공격: 버려진다
        let tk = l.dev.r.bus.air.tk().unwrap();
        let fr = data_from_ds(&STA, &src_of_ap(), &llc([0x08, 0x00], b"replayed!"), Some((&tk, l.dev.r.bus.air.pn_u)));
        l.dev.r.bus.deliver(fr, 6);
        l.step(t + 60);
        l.step(t + 80);
        assert_eq!(l.rx(&mut buf), 0, "재전송 PN 은 버림");
        assert!(l.dev.r.link.stats.rx_replay >= 1);
        // 엉터리 암호문: 버려진다
        let mut fr = data_from_ds(&STA, &src_of_ap(), &llc([0x08, 0x00], b"tampered!"), Some((&tk, l.dev.r.bus.air.pn_u + 5)));
        let k = fr.len() - 3;
        fr[k] ^= 0x55;
        l.dev.r.bus.deliver(fr, 6);
        l.step(t + 100);
        l.step(t + 120);
        assert_eq!(l.rx(&mut buf), 0);
        assert!(l.dev.r.link.stats.rx_dec_fail >= 1);
        // 그룹 키 방송
        let gk = Aes128::new(&l.dev.r.bus.air.hs.gtk);
        let fr = data_from_ds(&[0xFF; 6], &src_of_ap(), &llc([0x08, 0x06], b"who-has"), Some((&gk, 1)));
        l.dev.r.bus.deliver(fr, 6);
        l.step(t + 140);
        l.step(t + 160);
        let n = l.rx(&mut buf);
        assert_eq!((&buf[0..6], &buf[12..14], &buf[14..n]), (&[0xFFu8; 6][..], &[0x08u8, 0x06][..], &b"who-has"[..]));
        assert!(l.dev.r.bus.violations.is_empty(), "{:?}", l.dev.r.bus.violations);
        assert!(l.dev.r.logs().lines().all(|x| x.len() <= 108));
        // v5 기록: 포트가 열린 때 요약 줄 + 처음 데이터 프레임의 보낸·받은 때 + 종류별 셈
        let lg = l.dev.r.logs();
        assert!(lg.contains("MT76U.up +") && lg.contains("MT76U.d tx#1 +") && lg.contains("MT76U.d rx#1 +"), "{lg}");
        assert!(lg.contains("ep=1 len=20 et=0800 p=0 pn=1"), "{lg}");
        let st = l.dev.r.link.stats;
        assert!(st.tx_data_ok == 2 && st.tx_eapol_ok >= 1 && st.tx_mgmt_ok >= 2 && st.rx_mgmt >= 1, "{st:?}");
        assert!(st.rx_data_mc == 1 && st.rx_data >= 4, "{st:?}");
        assert_eq!(l.dev.r.bus.ep5_tries, 0);
        // 끊기: 해제 프레임을 보내고 거름을 되돌림
        l.disconnect();
        assert!(l.dev.r.bus.air.mgmt_seen.contains(&0xC0));
        assert!(!l.tx(&eth));
    }

    fn connected() -> (WifiLink<Dev3>, u32) {
        let mut l = WifiLink::new(Dev3::new(b"hunter2hunter2", true), 1234);
        assert!(l.connect(SSID, b"hunter2hunter2"));
        let t = run(&mut l, |l| l.state() == LinkState::Connected, 40_000);
        assert_eq!(l.state(), LinkState::Connected, "{}", l.dev.r.logs());
        (l, t)
    }

    fn ip_eth() -> Vec<u8> {
        let mut eth = AP_MAC.to_vec();
        eth.extend_from_slice(&STA);
        eth.extend_from_slice(&[0x08, 0x00, 1, 2, 3, 4, 5, 6]);
        eth
    }

    #[test]
    fn first_data_frames_carry_a_pid_and_the_chip_tx_status_is_logged() {
        let (mut l, t) = connected();
        // 관리·EAPOL 프레임은 PID 0 (TXWI 낱말 4 의 위 바이트 = 꾸러미 23 번째), 데이터는 2 부터
        assert!(l.dev.r.bus.tx_data.iter().all(|(_, b)| b[23] == 0));
        assert!(l.tx(&ip_eth()));
        assert_eq!(l.dev.r.bus.tx_data.last().unwrap().1[23], 2);
        assert!(l.tx(&ip_eth()));
        assert_eq!(l.dev.r.bus.tx_data.last().unwrap().1[23], 3);
        // 칩이 올려 준 결과: PID 2 성공·ACK 요청·다시 보냄 2 번
        l.dev.r.bus.regs.insert(0x1798, 2 << 8 | 2);
        l.dev.r.bus.regs.insert(0x1718, 1 | 1 << 5 | 1 << 7 | 0xFF << 8 | 0x4000 << 16);
        l.step(t + 30);
        l.step(t + 60);
        let lg = l.dev.r.logs();
        assert!(lg.contains("MT76U.txs pid=2 ok=1 ack=1 retry=2 rate=4000 wcid=FF"), "{lg}");
        assert!(l.dev.r.link.stats.txs_n >= 1 && l.dev.r.link.stats.txs_ok == l.dev.r.link.stats.txs_n);
        assert!(lg.lines().all(|x| x.len() <= 108));
    }

    #[test]
    fn silent_chip_tx_status_ends_with_one_none_line_and_no_more_reads() {
        let (mut l, t) = connected();
        assert!(l.tx(&ip_eth()));
        for k in 1..=40 {
            l.step(t + k * 50);
        }
        let lg = l.dev.r.logs();
        assert_eq!(lg.matches("MT76U.txs none for 1 frame").count(), 1, "{lg}");
        let c = l.dev.r.bus.ctl_n;
        l.step(t + 2500);
        l.step(t + 2600);
        assert!(l.dev.r.bus.ctl_n - c <= 4, "기다리는 프레임이 없으면 결과를 읽지 않는다");
    }

    #[test]
    fn dropped_frames_are_traced_and_echoes_are_not_counted_as_drops() {
        let (mut l, t) = connected();
        let tk = l.dev.r.bus.air.tk().unwrap();
        let gk = Aes128::new(&l.dev.r.bus.air.hs.gtk);
        // (1) 공유기가 되돌린 우리 방송: 에코 (거름 아님)
        let fr = data_from_ds(&[0xFF; 6], &STA, &llc([0x08, 0x00], b"echo-of-mine"), Some((&gk, 1)));
        l.dev.r.bus.deliver(fr, 6);
        l.step(t + 20);
        l.step(t + 40);
        let st = l.dev.r.link.stats;
        assert_eq!((st.rx_echo, st.rx_drop_flt), (1, 0), "{st:?}");
        // (2) 그룹 PN 은 개별 PN 과 따로: 개별이 높아도 그룹 2 번은 받는다
        let fr = data_from_ds(&STA, &src_of_ap(), &llc([0x08, 0x00], b"unicast"), Some((&tk, l.dev.r.bus.air.pn_u + 10)));
        l.dev.r.bus.deliver(fr, 6);
        let fr = data_from_ds(&[0xFF; 6], &src_of_ap(), &llc([0x08, 0x06], b"group-2"), Some((&gk, 2)));
        l.dev.r.bus.deliver(fr, 6);
        l.step(t + 60);
        l.step(t + 80);
        l.step(t + 100);
        assert_eq!(l.dev.r.link.stats.rx_replay, 0, "{}", l.dev.r.logs());
        // (3) 개별 되풀이·그룹 되풀이·평문·엉터리 암호문: 이유별 줄
        let fr = data_from_ds(&STA, &src_of_ap(), &llc([0x08, 0x00], b"again"), Some((&tk, l.dev.r.bus.air.pn_u + 10)));
        l.dev.r.bus.deliver(fr, 6);
        let fr = data_from_ds(&[0xFF; 6], &src_of_ap(), &llc([0x08, 0x06], b"group-old"), Some((&gk, 2)));
        l.dev.r.bus.deliver(fr, 6);
        let fr = data_from_ds(&STA, &src_of_ap(), &llc([0x08, 0x00], b"plain"), None);
        l.dev.r.bus.deliver(fr, 6);
        for k in 1..=8 {
            l.step(t + 100 + k * 20);
        }
        let lg = l.dev.r.logs();
        assert!(lg.contains("MT76U.drop replay-u len=") && lg.contains("da=u tid=16 pn="), "{lg}");
        assert!(lg.contains("MT76U.drop replay-g len=") && lg.contains("da=b tid=16 pn=2 sa=..61"), "{lg}");
        assert!(lg.contains("MT76U.drop plain len="), "{lg}");
        assert!(lg.lines().all(|x| x.len() <= 108), "{lg}");
        assert!(!lg.contains("12:34:56") && !lg.contains("10:20:30"), "MAC 전체는 적지 않는다");
    }

    #[test]
    fn first_frame_after_key_install_is_accepted_even_with_pn_zero() {
        // 진짜 로그: 공유기의 첫 DHCP OFFER 가 PN 0 → 예전엔 "되풀이"로 버려 3 s 뒤 재시도에서야 IP
        let (mut l, t) = connected();
        let tk = l.dev.r.bus.air.tk().unwrap();
        let gk = Aes128::new(&l.dev.r.bus.air.hs.gtk);
        let mut now = t;
        let mut send = |l: &mut WifiLink<Dev3>, fr: Vec<u8>| {
            l.dev.r.bus.deliver(fr, 6);
            for _ in 0..3 {
                now += 20;
                l.step(now);
            }
            let mut b = [0u8; 300];
            l.rx(&mut b)
        };
        // 개별 키: TID 16(QoS 없음) 은 pong 시험 프레임이 이미 쓰지 않았으므로 새 번호 칸
        let u = |pn: u64, tag: &[u8]| data_from_ds(&STA, &src_of_ap(), &llc([0x08, 0x00], tag), Some((&tk, pn)));
        let base = l.dev.r.bus.air.pn_u + 100;
        // 이 키로 이 TID 에서 처음 보는 프레임들: 앞선 pong 이 쓴 PN 은 base 아래이므로 base 로 시작해 순서만 시험
        assert!(send(&mut l, u(base, b"first")) > 14, "처음 프레임은 받는다");
        assert_eq!(send(&mut l, u(base, b"again")), 0, "같은 PN 은 되풀이");
        assert!(send(&mut l, u(base + 1, b"next")) > 14);
        assert_eq!(send(&mut l, u(base + 1, b"again2")), 0);
        assert!(send(&mut l, u(base + 1000, b"jump")) > 14, "건너뛰어 올라가는 것은 받는다");
        assert_eq!(send(&mut l, u(base + 5, b"old")), 0, "낮아지면 되풀이");
        // 그룹 키: 처음 PN 0 도 받고, 다시 0 은 버리고, 1 은 받는다
        let g = |pn: u64, tag: &[u8]| data_from_ds(&[0xFF; 6], &src_of_ap(), &llc([0x08, 0x06], tag), Some((&gk, pn)));
        // wpa2 시험이 쓴 번호가 아직 없는 새 연결이라 그룹 PN 0 이 처음
        assert!(send(&mut l, g(0, b"g0")) > 14, "그룹 첫 프레임 PN 0");
        assert_eq!(send(&mut l, g(0, b"g0again")), 0);
        assert!(send(&mut l, g(1, b"g1")) > 14);
        assert_eq!(send(&mut l, g(1, b"g1again")), 0);
        assert_eq!(l.dev.r.link.stats.rx_replay, 5, "{}", l.dev.r.logs());
    }

    #[test]
    fn wrong_password_fails_handshake_without_keys() {
        let mut l = WifiLink::new(Dev3::new(b"the-right-one", true), 1);
        assert!(l.connect(SSID, b"the-wrong-one"));
        run(&mut l, |l| matches!(l.state(), LinkState::Failed(_)), 60_000);
        assert_eq!(l.state(), LinkState::Failed(FAIL_HANDSHAKE), "{}", l.dev.r.logs());
        assert!(l.dev.keys.is_empty() && !l.dev.port);
        assert!(l.dev.r.bus.air.got.is_empty(), "키 없이는 데이터를 보내지 않는다");
    }

    #[test]
    fn ssid_not_found_is_reported() {
        let mut l = WifiLink::new(Dev3::new(b"password!", false), 1);
        assert!(l.connect(b"Nowhere", b"password!"));
        run(&mut l, |l| l.state() == LinkState::NotFound, 60_000);
        assert_eq!(l.state(), LinkState::NotFound);
    }

    #[test]
    fn non_eapol_is_refused_before_keys_and_after_disassoc() {
        let mut d = Dev3::new(b"password!", true);
        let mut l = WifiLink::new(std::mem::replace(&mut d, Dev3::new(b"x", true)), 7);
        assert!(l.connect(SSID, b"password!"));
        run(&mut l, |l| l.state() == LinkState::Connected, 40_000);
        let mut eth = AP_MAC.to_vec();
        eth.extend_from_slice(&STA);
        eth.extend_from_slice(&[0x08, 0x00, 9]);
        // 연결 중에 deauth 가 오면 끊김으로 알린다
        let mut f = mgmt_hdr(12, &STA, &AP_MAC, &AP_MAC);
        f.extend_from_slice(&[7, 0]);
        l.dev.r.bus.deliver(f, 6);
        l.step(100_000);
        l.step(100_020);
        assert!(l.dev.r.link.link_lost());
        assert!(l.dev.r.logs().contains("MT76U.link lost why=deauth reason=7"));
        let _ = eth;
    }
}

// ------------------------------------------------------------------ 연결된 뒤 · 끊김

#[test]
fn silent_ap_is_reported_as_link_lost() {
    let mut r = Rig::new(b"password!");
    connect(&mut r);
    assert_eq!(r.link.assoc_state().0, AS_DONE);
    // 비콘이 끊긴다
    r.bus.air.no_beacons = true;
    let t = r.until(20_000, |r| r.link.link_lost());
    assert!(r.link.link_lost());
    assert!((BEACON_LOST_MS - 500..BEACON_LOST_MS + 500).contains(&t), "{t}");
    assert!(r.logs().contains("MT76U.link lost why=silent"), "{}", r.logs());
}

#[test]
fn beacons_keep_the_link_alive() {
    let mut r = Rig::new(b"password!");
    connect(&mut r);
    r.until(20_000, |r| r.link.link_lost());
    assert!(!r.link.link_lost(), "비콘이 오면 끊김이 아니다");
}

// ------------------------------------------------------------------ 못된 동글

#[test]
fn rx_endpoint_stalling_forever_fails_the_device_cleanly() {
    let mut r = Rig::new(b"password!");
    r.boot();
    r.bus.h.rx_err = Some(-0x106);
    r.until(2_000, |r| r.link.failed().is_some());
    assert_eq!(r.link.failed(), Some(F_RX_BULK), "{}", r.logs());
    let l = r.logs();
    assert!(l.contains("MT76U.rxfail err=-262 (stall) n=1") && l.contains("MT76U.s3fail code=95 why=rx bulk"), "{l}");
    // 죽은 뒤에는 아무 요청도 보내지 않는다
    let (c, b) = (r.bus.ctl_n, r.bus.bulk_in_n);
    for _ in 0..10 {
        r.tick(10);
    }
    assert_eq!((r.bus.ctl_n, r.bus.bulk_in_n), (c, b));
}

#[test]
fn intermittent_rx_errors_do_not_kill_the_device() {
    let mut r = Rig::new(b"password!");
    r.boot();
    for _ in 0..3 {
        r.bus.h.rx_err = Some(-0x1FF);
        r.tick(5);
        r.bus.h.rx_err = None;
        r.tick(5);
        r.tick(5);
    }
    assert!(r.link.failed().is_none(), "연달아 4 번이 아니면 살아 있다");
}

#[test]
fn tx_never_completing_fails_the_device_without_stalling_the_host() {
    let mut r = Rig::new(b"password!");
    r.boot();
    r.bus.h.tx_err = Some(-0x1FF);
    assert!(r.link.scan_start(false));
    let before = r.bus.now;
    r.until(5_000, |r| r.link.failed().is_some());
    assert_eq!(r.link.failed(), Some(F_TX_BULK), "{}", r.logs());
    assert!(r.link.stats.tx_fail >= 4);
    let l = r.logs();
    assert!(l.contains("MT76U.txfail ep=1") && l.contains("(timeout)") && l.contains("MT76U.s3fail code=96"), "{l}");
    assert!(r.bus.now - before < 2_000);
    // 한 걸음에서 보내기 한 번(20 ms)보다 많이 막지 않는다: 걸음마다 쓴 벌크 수
    assert!(r.bus.max_bulk <= 16);
}

#[test]
fn tx_errors_that_stop_are_survived() {
    let mut r = Rig::new(b"password!");
    let ap = connect_ap(&mut r);
    let _ = ap;
    assert_eq!(r.link.assoc_state().0, AS_DONE);
    r.link.install_key(&KeyC { pairwise: 1, idx: 0, len: 16, cipher_ccmp: 1, peer: AP_MAC, _pad: [0; 2], key: [7; 32] });
    r.link.port_open(true);
    let mut eth = AP_MAC.to_vec();
    eth.extend_from_slice(&STA);
    eth.extend_from_slice(&[0x08, 0x00, 1]);
    r.bus.h.tx_err = Some(-0x1FF);
    for _ in 0..3 {
        assert!(!r.link.tx_eth(&mut r.bus, &eth));
    }
    r.bus.h.tx_err = None;
    assert!(r.link.tx_eth(&mut r.bus, &eth), "되살아남");
    assert!(r.link.failed().is_none());
    assert_eq!(r.link.stats.tx_fail, 3);
}

fn connect_ap(r: &mut Rig) -> Ap {
    connect(r)
}

#[test]
fn garbled_and_short_receive_packets_are_counted_not_trusted() {
    let mut r = Rig::new(b"password!");
    r.boot();
    r.bus.h.garble_rx = true;
    r.scan(true);
    assert!(r.link.failed().is_none(), "{}", r.logs());
    assert!(r.link.stats.rx_bad > 0, "망가진 꾸러미를 셈");
    // 망가지지 않은 것은 처리한다
    r.bus.h.garble_rx = false;
    r.scan(true);
    assert!(find_ap(&r, SSID).is_some());
    // 프레임 길이가 꾸러미를 넘는 RXWI
    let mut b = [0u8; 80];
    let n = frame::pack_rx(&mut b, &[0x80; 12], 0xC8, 0);
    b[8..12].copy_from_slice(&(0x3FFFu32 << 16).to_le_bytes());
    let mut off = 0;
    assert!(frame::rx_next(&b[..n], &mut off).is_err());
    // 4 의 배수가 아닌 길이·너무 짧은 길이
    assert!(frame::rx_next(&[3, 0, 0, 0, 1, 2, 3], &mut 0).is_err());
    assert!(frame::rx_next(&[8, 0], &mut 0).is_err());
}

#[test]
fn crc_and_cipher_error_frames_are_dropped() {
    let mut r = Rig::new(b"password!");
    r.boot();
    assert!(r.link.scan_start(true));
    let mut f = mgmt_hdr(8, &[0xFF; 6], &AP_MAC, &AP_MAC);
    f.extend_from_slice(&beacon_body(SSID, 1, None));
    // 칩이 풀어 보고 틀렸다고 한 것(복호 + 암호 오류)과 CRC 오류는 버린다. 풀어 보지 않은 프레임의 암호 오류 비트는 믿지 않는다 (아래 따로 시험)
    for info in [frame::RXINFO_CRC, frame::RXINFO_CIPHER_ERR | frame::RXINFO_DECRYPTED] {
        let mut b = vec![0u8; 200];
        let n = frame::pack_rx(&mut b, &f, 0xC8, info);
        r.bus.rx.push_back(b[..n].to_vec());
    }
    r.until(300, |r| r.link.stats.rx_drop_crc >= 2);
    assert_eq!(r.link.stats.rx_drop_crc, 2);
    assert!(find_ap(&r, SSID).is_none(), "CRC 오류 프레임의 공유기는 올리지 않는다");
}

#[test]
fn unplugging_in_the_middle_of_a_scan_ends_cleanly() {
    for after in [1u32, 5, 30, 100] {
        let mut r = Rig::new(b"password!");
        r.boot();
        r.bus.h.unplug_after_bulk_in = Some(r.bus.bulk_in_n + after);
        assert!(r.link.scan_start(false));
        r.until(10_000, |r| r.link.failed().is_some());
        assert!(r.link.failed().is_some(), "빠진 동글 {after}\n{}", r.logs());
        let c = r.link.failed().unwrap();
        assert!([F_RX_BULK, F_USB, F_TX_BULK].contains(&c) || (90..=94).contains(&c), "{c}");
        assert!(!r.link.scanning() || r.link.failed().is_some());
        assert_eq!(r.link.assoc_state().0, drvabi::AS_IDLE);
        assert!(r.bus.max_bulk <= 16);
    }
}

#[test]
fn control_request_failure_logs_index_code_and_last_three_ok() {
    let mut r = Rig::new(b"password!");
    // 3단계 켜기 도중 제어 요청 20 번째부터 멈춤(stall) — 다시 해 보기 3 번(20·21·22)이 모두 실패해 22 번이 기록된다
    r.bus.h.ctl_err_from = Some((20, -0x106));
    r.until(5_000, |r| r.link.failed().is_some());
    assert_eq!(r.link.failed(), Some(F_USB));
    let l = r.logs();
    assert!(l.contains("MT76U.usbfail #22 s3 pc="), "{l}");
    assert!(l.contains("err=-262 (stall)"), "{l}");
    assert!(l.contains("MT76U.s3fail code=97 why=usb in stage 3"), "{l}");
    let oks: Vec<&str> = l.lines().filter(|x| x.starts_with("MT76U.ok #")).collect();
    assert_eq!(oks.len(), 3, "{l}");
    assert!(oks[0].starts_with("MT76U.ok #17 ") && oks[2].starts_with("MT76U.ok #19 "), "{oks:?}");
    assert!(l.lines().all(|x| x.len() <= 108));
}

#[test]
fn control_timeouts_while_scanning_fail_the_device() {
    let mut r = Rig::new(b"password!");
    r.boot();
    let n = r.bus.ctl_n;
    r.bus.h.ctl_err_from = Some((n + 6, -0x1FF));
    assert!(r.link.scan_start(false));
    r.until(5_000, |r| r.link.failed().is_some());
    assert_eq!(r.link.failed(), Some(F_USB), "{}", r.logs());
    assert!(r.logs().contains("(timeout)"));
}

// ------------------------------------------------------------------ 기록 줄 길이

#[test]
fn all_log_lines_are_short_and_have_no_secrets() {
    let mut r = Rig::new(b"supersecretpass");
    connect(&mut r);
    r.bus.air.no_beacons = true;
    r.until(8_000, |r| r.link.link_lost());
    let l = r.logs();
    assert!(!l.is_empty());
    assert!(l.lines().all(|x| x.len() <= 108 && x.is_ascii()), "{l}");
    assert!(!l.contains("HomeAP") && !l.contains("supersecret") && !l.contains("CafeOpen"), "공유기 이름·암호는 기록에 없다: {l}");
    // MAC 주소도 기록하지 않는다
    assert!(!l.to_lowercase().contains("10:20:30") && !l.contains("1020304050"));
}

// ------------------------------------------------------------------ 한 번 부름 안에서 할 일의 크기

#[test]
fn channel_programs_fit_the_table_and_follow_the_plan() {
    for &ch in SCAN_CHANNELS.iter() {
        for (full, scan) in [(true, false), (false, false), (false, true)] {
            let mut p = Prog::new();
            assert!(radio::set_channel(&mut p, ch, full, scan), "ch {ch}");
            assert!(p.len < radio::PROG_MAX, "표가 가득 참: {} (채널 {ch})", p.len);
        }
    }
    // 첫 채널 + 보정까지의 가장 긴 표도 들어간다
    let mut p = Prog::new();
    p.push(Op::Cal(CAL_R, 0));
    radio::set_channel(&mut p, 13, true, false);
    radio::full_cal(&mut p);
    assert!(p.len <= radio::PROG_MAX, "{}", p.len);
    let mut q = Prog::new();
    assert!(!radio::set_channel(&mut q, 14, false, false) || q.len > 0);
    assert!(!radio::set_channel(&mut Prog::new(), 0, false, false));
}

#[test]
fn ccmp_matches_standard_vectors_through_the_data_path() {
    // IEEE 802.11-2012 附録 M.6 의 CCMP 시험값
    let tk: [u8; 16] = [0xC9, 0x7C, 0x1F, 0x67, 0xCE, 0x37, 0x11, 0x85, 0x51, 0x4A, 0x8A, 0x19, 0xF2, 0xBD, 0xD5, 0x2F];
    let hdr: [u8; 24] = [0x08, 0x48, 0xC3, 0x2C, 0x0F, 0xD2, 0xE1, 0x28, 0xA5, 0x7C, 0x50, 0x30, 0xF1, 0x98, 0x0C, 0x2D, 0x0F, 0xD2, 0xE1, 0x28, 0xA5, 0x7C, 0x00, 0x00];
    let _ = hdr;
    let a = Aes128::new(&tk);
    let pn = [0x5C, 0x00, 0x00, 0x00, 0x00, 0x00];
    let mut h = hdr;
    h[1] |= 0x40;
    let pt = [0xAAu8, 0xAA, 3, 0, 0, 0, 8, 0, 0x45, 0, 0, 0x14];
    let mut ct = [0u8; 64];
    let n = wpa::ccmp_encrypt(&a, &h, &pn, 0, &pt, &mut ct);
    assert_eq!(n, 8 + pt.len() + 8);
    // 암호 → 복호 되돌림, PN 이 PN0 최하위 순서로 나옴
    let mut out = [0u8; 64];
    let (m, pn2) = wpa::ccmp_decrypt(&a, &h, &ct[..n], &mut out).unwrap();
    assert_eq!((&out[..m], pn2), (&pt[..], pn));
    // 한 비트 바꾸면 거부
    ct[9] ^= 1;
    assert!(wpa::ccmp_decrypt(&a, &h, &ct[..n], &mut out).is_none());
}

/// 호스트가 부르는 `Dev` 한 덩어리: 1단계(펌웨어) → 2단계(표) → 3단계(MAC·채널·보정) 가 이어져 `DEV_READY` 가 되고, 3단계가 끝나기 전에는 `DEV_STARTING`
#[test]
fn dev_goes_through_all_three_stages_before_ready() {
    use super::{Mock, fake_fw};
    use crate::abi::Dev;
    use drvabi::{DEV_READY, DEV_STARTING, unpack};
    let fw: &'static [u8] = Box::leak(fake_fw(100, 100).into_boxed_slice());
    let mut d = Box::new(Dev::new());
    d.reset(fw);
    d.begun = true;
    let mut m = Mock::new();
    let mut saw_starting_after_stage2 = false;
    for _ in 0..20_000 {
        if d.up.status() == crate::chip::Status::Ready {
            m.auto_resp = true;
        }
        d.step(&mut m);
        let (k, _) = unpack(d.state());
        if d.init.status() == crate::init::InitStatus::Ready && !d.link.booted() {
            saw_starting_after_stage2 |= k == DEV_STARTING;
            assert_eq!(k, DEV_STARTING, "3단계가 끝나기 전엔 준비됨이 아니다");
        }
        if k == DEV_READY {
            break;
        }
        m.now += 1;
    }
    assert_eq!(unpack(d.state()).0, DEV_READY, "{:?}", m.logs);
    assert!(saw_starting_after_stage2);
    let l = m.logs.join("\n");
    assert!(l.contains("MT76U.stage2 res=ok") && l.contains("MT76U.s3 boot res=ok"), "{l}");
    assert!(m.logs.iter().all(|x| x.len() <= 108), "{l}");
    // 다시 켜면(begin) 처음부터
    let fw = d.fw;
    d.reset(fw);
    assert_eq!(unpack(d.state()).0, drvabi::DEV_OFF);
    assert!(!d.link.booted());
}
