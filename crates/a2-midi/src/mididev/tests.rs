// made in Kim.T.W. 수정일 : 2026-12-12
//! 9.0.23 `mididev.c`·`midivel_feed`·`midi_flush` 와 같은지 — 기준 값은 `rust/tools/mididev_ref/make_mididev_ref.sh` 가 만든
//! `testdata/mididev_ref_expected.txt` (같은 바이트 흐름을 C 에 먹인 결과).

use super::*;
use std::format;
use std::string::String;
use std::vec::Vec;

/// 9.0.23 C 판이 낸 값. 2026-12-12 에 `soft`·`soft2` 두 줄만 바꿈: GT 기본 음원(`def_on`, 실물 GT 에 없음)으로 가던 바이트를 더는 세지 않음
/// (옛 값 `soft 022973cb n 226704`·`soft2 2394500f n 63815`). 나머지 줄(기계마다 큐·되풀이·녹음기)은 9.0.23 그대로.
const EXPECTED: &str = include_str!("../../testdata/mididev_ref_expected.txt");

fn fnv(h: &mut u32, v: u32) {
    *h = (*h ^ (v & 0xFF)).wrapping_mul(16777619);
}

const FNV0: u32 = 2166136261;

/// C 시험 도구와 같은 흐름·같은 해시
struct Gen {
    s: u32,
    tt: u32,
    h_soft: u32,
    n_soft: u32,
    h_q: [u32; MIDI_DEV_MAX],
    h_qt: [u32; MIDI_DEV_MAX],
    h_vel: u32,
    uv: MidiVel,
    rec: std::boxed::Box<MidiRec>,
    rec_now: u32,
    files: u32,
    last: Vec<u8>,
    smf_buf: Vec<u8>,
}

impl Gen {
    fn rnd(&mut self) -> u32 {
        self.s = self.s.wrapping_mul(1103515245).wrapping_add(12345);
        self.s >> 8
    }

    fn emit(&mut self, bus: &mut MidiBus, b: u8, src: u8) {
        let (h, n) = (&mut self.h_soft, &mut self.n_soft);
        bus.feed(b, self.tt, src, &mut |i, x| {
            fnv(h, i as u32);
            fnv(h, u32::from(x));
            *n += 1;
        });
    }

    fn event(&mut self, bus: &mut MidiBus) {
        let r = self.rnd() % 16;
        let src = (self.rnd() % 3) as u8;
        let ch = (self.rnd() & 15) as u8;
        const HIS: [u8; 6] = [0x80, 0x90, 0xB0, 0xC0, 0xE0, 0xD0];
        match r {
            0..=5 => {
                let hi = HIS[r as usize];
                if !self.rnd().is_multiple_of(4) {
                    self.emit(bus, hi | ch, src);
                }
                let nd = if hi == 0xC0 || hi == 0xD0 { 1 } else { 2 };
                for _ in 0..nd {
                    let b = (self.rnd() & 0x7F) as u8;
                    self.emit(bus, b, src);
                }
            }
            6..=8 => {
                let hd: [u8; 8] = match r {
                    6 => [0xF0, 0x41, 0x10, 0x16, 0x12, 0x20, 0x00, 0x00],
                    7 => [0xF0, 0x41, 0x10, 0x45, 0x12, 0x10, 0x00, 0x00],
                    _ => [0xF0, 0x41, 0x10, 0x45, 0x12, 0x10, 0x01, 0x00],
                };
                for b in hd {
                    self.emit(bus, b, src);
                }
                let (cnt, dot) = match r {
                    6 => (20, false),
                    7 => (32, false),
                    _ => (64, true),
                };
                for _ in 0..cnt {
                    let b = if dot { (self.rnd() & 0x1F) as u8 } else { (0x20 + self.rnd() % 0x60) as u8 };
                    self.emit(bus, b, src);
                }
                self.emit(bus, 0, src);
                self.emit(bus, 0xF7, src);
            }
            9 => {
                for b in [0xF0, 0x41, 0x10, 0x42, 0x12, 0x40, 0x00, 0x7F, 0x00, 0x41, 0xF7] {
                    self.emit(bus, b, src);
                }
            }
            10 => {
                for b in [0xF0, 0x7E, 0x7F, 0x09, 0x01, 0xF7] {
                    self.emit(bus, b, src);
                }
            }
            11 => self.emit(bus, 0xF8, src),
            12 => {
                self.emit(bus, 0xF1, src);
                let b = (self.rnd() & 0x7F) as u8;
                self.emit(bus, b, src);
            }
            13 => {
                self.emit(bus, 0xF0, src);
                for _ in 0..100 {
                    let b = (self.rnd() & 0x7F) as u8;
                    self.emit(bus, b, src);
                }
                self.emit(bus, 0xF7, src);
            }
            14 => {
                self.emit(bus, 0x90 | ch, src);
                let b = (self.rnd() & 0x7F) as u8;
                self.emit(bus, b, src);
                self.emit(bus, 0, src);
            }
            _ => self.emit(bus, 0xF6, src),
        }
        self.tt = self.tt.wrapping_add(self.rnd() % 200);
    }

    fn flush(&mut self) {
        let n = self.rec.smf(&mut self.smf_buf);
        if n > 0 {
            self.last = self.smf_buf[..n].to_vec();
            self.files += 1;
        }
    }

    fn drain(&mut self, bus: &mut MidiBus) {
        let mut ub = [0u8; MIDI_DEV_Q];
        let mut ut = [0u32; MIDI_DEV_Q];
        for i in 0..bus.n {
            let kind = bus.dev[i].kind;
            if kind != MDK_USB && kind != MDK_FILE {
                continue;
            }
            let n = bus.take(i, &mut ub, Some(&mut ut));
            for k in 0..n {
                fnv(&mut self.h_q[i], u32::from(ub[k]));
                fnv(&mut self.h_qt[i], ut[k]);
                fnv(&mut self.h_qt[i], ut[k] >> 8);
            }
            if kind == MDK_USB {
                for &b in &ub[..n] {
                    let v = self.uv.feed(b, 37);
                    fnv(&mut self.h_vel, u32::from(v));
                }
            }
            if kind == MDK_FILE && self.rec.frame(&ub[..n], &ut[..n], self.rec_now) {
                self.flush();
            }
        }
        self.rec_now = self.rec_now.wrapping_add(17);
        self.tt = 0;
    }

    fn dump(&self, bus: &MidiBus, tag: &str, out: &mut Vec<String>) {
        for (i, d) in bus.devs().iter().enumerate() {
            let (mut hd, mut hc) = (FNV0, FNV0);
            for r in 0..16 {
                fnv(&mut hd, u32::from(d.dot[r]));
                fnv(&mut hd, u32::from(d.dot[r] >> 8));
                fnv(&mut hc, u32::from(d.ch_on[r]));
                fnv(&mut hc, u32::from(d.ch_on[r] >> 8));
            }
            out.push(format!(
                "{tag} dev{i} kind {} active {} bytes {} lcd_seq {} dot_seq {} dot {hd:08x} chon {hc:08x} q {:08x} qt {:08x} lcd [{}]",
                d.kind,
                u8::from(d.active),
                d.bytes,
                d.lcd_seq,
                d.dot_seq,
                self.h_q[i],
                self.h_qt[i],
                d.lcd_text()
            ));
        }
    }
}

#[test]
fn bus_matches_9023_reference() {
    let mut bus = std::boxed::Box::new(MidiBus::new());
    let mut g = Gen {
        s: 12345,
        tt: 0,
        h_soft: FNV0,
        n_soft: 0,
        h_q: [FNV0; MIDI_DEV_MAX],
        h_qt: [FNV0; MIDI_DEV_MAX],
        h_vel: FNV0,
        uv: MidiVel::default(),
        rec: std::boxed::Box::new(MidiRec::new()),
        rec_now: 0,
        files: 0,
        last: Vec::new(),
        smf_buf: std::vec![0u8; 2 << 20],
    };
    let mut out = Vec::new();
    bus.clear();
    let a = bus.plug(MDK_MT32, 0).unwrap();
    let b = bus.plug(MDK_GS, 1).unwrap();
    let c = bus.plug(MDK_USB, 0).unwrap();
    let d = bus.plug(MDK_FILE, 0).unwrap();
    bus.dev[b].rx_mask = 0x00FF;
    bus.dev[c].port = MDP_SFG;
    bus.dev[d].port = MDP_MSXMIDI;
    bus.dev[a].rx_mask = 0x03FE;
    let full = bus.plug(MDK_GM, 0).map_or(-1, |x| x as i32);
    out.push(format!("plug {a} {b} {c} {d} n {} full {full}", bus.n));
    for e in 0..6000 {
        g.event(&mut bus);
        if e % 50 == 49 {
            g.drain(&mut bus);
        }
    }
    g.drain(&mut bus);
    out.push(format!("soft {:08x} n {} vel {:08x}", g.h_soft, g.n_soft, g.h_vel));
    g.dump(&bus, "A", &mut out);
    for b in [0xB1, 7, 100, 0xB1, 0, 3, 0xB1, 32, 1, 0xC1, 10, 0xE1, 5, 70, 0xB2, 10, 20, 0x92, 60, 1, 0xF0, 0x41, 0x10, 0x16, 0x12, 0x10, 0x00, 0x01, 0x05, 0xF7, 0xB1, 6, 9, 0xB1, 99, 1] {
        g.emit(&mut bus, b, 0);
    }
    g.drain(&mut bus);
    for i in 0..2 {
        let (mut h, mut n) = (FNV0, 0u32);
        bus.replay(i, &mut |k, x| {
            fnv(&mut h, k as u32);
            fnv(&mut h, u32::from(x));
            n += 1;
        });
        out.push(format!("replay{i} {h:08x} n {n}"));
    }
    bus.unplug(0);
    let k = |i: usize| bus.dev[i].kind;
    out.push(format!(
        "unplug n {} kinds {} {} {} {} soft {} find_usb {}",
        bus.n,
        k(0),
        k(1),
        k(2),
        k(3),
        bus.soft().map_or(-1, |x| x as i32),
        bus.find(MDK_USB).map_or(-1, |x| x as i32)
    ));
    g.h_soft = FNV0;
    g.n_soft = 0;
    for e in 0..3000 {
        g.event(&mut bus);
        if e % 50 == 49 {
            g.drain(&mut bus);
        }
    }
    g.drain(&mut bus);
    out.push(format!("soft2 {:08x} n {} vel {:08x}", g.h_soft, g.n_soft, g.h_vel));
    g.dump(&bus, "B", &mut out);
    g.rec_now += 6000;
    g.drain(&mut bus);
    g.flush();
    let mut lh = FNV0;
    for &x in &g.last {
        fnv(&mut lh, u32::from(x));
    }
    out.push(format!("files {} last_len {} last_hash {lh:08x}", g.files, g.last.len()));
    // 손으로 만든 작은 흐름
    let sm: [u8; 28] = [0x90, 60, 100, 62, 90, 0xF8, 0x80, 60, 0, 0xC1, 5, 0xF0, 0x41, 1, 2, 0xF7, 0xF1, 3, 0xB2, 7, 0x90, 64, 0xE3, 0, 64, 0xF6, 0xD4, 33];
    let ms: Vec<u32> = (0..sm.len() as u32).map(|i| i * 130 + if i > 10 { 70000 } else { 0 }).collect();
    let mut o = std::vec![0u8; SMF_BUF];
    let n = smf_write(&sm, &ms, &mut o);
    let mut line = format!("smf {n}");
    for x in &o[..n] {
        line.push_str(&format!(" {x:02x}"));
    }
    out.push(line);
    let exp: Vec<&str> = EXPECTED.lines().collect();
    assert_eq!(out.len(), exp.len(), "줄 수");
    for (a, e) in out.iter().zip(exp.iter()) {
        assert_eq!(a, e);
    }
}

#[test]
fn ini_line_round_trip_and_9023_rules() {
    let c = DevCfg::parse("MT32,1,1022,80,-20,1,1").unwrap();
    assert_eq!(c, DevCfg { kind: MDK_MT32, opt: 1, rx_mask: 1022, vol: 80, pan: -20, mute: true, port: MDP_SFG });
    let mut b = [0u8; 64];
    let n = c.write(&mut b);
    assert_eq!(core::str::from_utf8(&b[..n]).unwrap(), "MT32,1,1022,80,-20,1,1");
    // 빠진 칸은 기본, 범위 밖은 자름, 단자 2(Music Module)·틀린 값은 모두(255), 모르는 종류는 없음
    assert_eq!(DevCfg::parse("GM").unwrap(), DevCfg { kind: MDK_GM, opt: 0, rx_mask: 0xFFFF, vol: 100, pan: 0, mute: false, port: MDP_ANY });
    let c = DevCfg::parse("SC55,3,65535,250,-300,0,2").unwrap();
    assert_eq!((c.vol, c.pan, c.port), (100, -100, MDP_MM), "Music Module 단자도 그대로 (9.0.23 은 버렸음)");
    assert_eq!(DevCfg::parse("SC55,0,65535,100,0,0,3").unwrap().port, MDP_ANY, "없는 단자는 모든 단자");
    assert!(DevCfg::parse("gm,1").is_none());
    assert!(DevCfg::parse("").is_none());
    // 줄 모음: 모르는 종류도 seen, 다섯째는 버림, 꽂을 때 예전 SC-88(opt 3) → GS SoundFont
    let mut l = DevList::new();
    l.parse_line("XX");
    assert!(l.seen && l.items().is_empty());
    for v in ["SC55,3", "FILE,0,1,2,3,0,0", "GM,1", "MT32"] {
        l.parse_line(v);
    }
    assert_eq!(l.items().len(), MIDI_PLUG_MAX, "셋째부터는 버림 (두 대까지)");
    let mut bus = std::boxed::Box::new(MidiBus::new());
    bus.load_cfg(&l);
    assert_eq!(bus.n, 2);
    assert_eq!(bus.dev[0].opt, 1);
    assert_eq!((bus.dev[1].vol, bus.dev[1].pan, bus.dev[1].port), (2, 3, MDP_MSXMIDI));
    assert!(bus.dev[0].active && !bus.dev[1].active);
    let back = bus.to_cfg();
    assert!(back.seen);
    assert_eq!(back.items()[1], DevCfg { kind: MDK_FILE, opt: 0, rx_mask: 1, vol: 2, pan: 3, mute: false, port: 0 });
}

/// 단자 스위치: 꺼 둔 단자의 바이트는 기계(바깥 기계 큐)에 안 가고, 다른 단자는 그대로 간다
#[test]
fn jack_off_drops_only_that_jack() {
    let mut bus = std::boxed::Box::new(MidiBus::new());
    let u = bus.plug(MDK_USB, 0).unwrap();
    let mut got = [0u8; 64];
    let mut send = |bus: &mut MidiBus, src: u8| {
        for b in [0x90, 60, 100] {
            bus.feed(b, 0, src, &mut |_, _| {});
        }
        bus.take(u, &mut got, None)
    };
    assert_eq!(send(&mut bus, MDP_MSXMIDI), 3, "켜짐: 간다");
    bus.jack_off = 1 << MDP_MSXMIDI;
    assert_eq!(send(&mut bus, MDP_MSXMIDI), 0, "MSX-MIDI 끔: 안 간다");
    assert_eq!(send(&mut bus, MDP_SFG), 3, "SFG 는 그대로");
    assert_eq!(send(&mut bus, MDP_MM), 3, "Music Module 도 그대로");
    bus.jack_off = 1 << MDP_SFG;
    assert_eq!(send(&mut bus, MDP_SFG), 0, "SFG 끔");
    assert_eq!(send(&mut bus, MDP_MSXMIDI), 3, "다시 켠 MSX-MIDI 는 간다");
    bus.jack_off = 0;
    assert_eq!(send(&mut bus, MDP_SFG), 3);
}

#[test]
fn rec_names_and_idle_flush() {
    let mut b = [0u8; 32];
    let n = rec_name(12, &mut b).unwrap();
    assert_eq!(core::str::from_utf8(&b[..n]).unwrap(), "Audio/MIDI_0012.mid");
    let mut r = std::boxed::Box::new(MidiRec::new());
    assert!(!r.frame(&[], &[], 100));
    assert!(!r.frame(&[0x90, 60, 100], &[0, 3580, 7160], 1000));
    assert_eq!(r.len(), 3);
    assert!(!r.frame(&[], &[], 5999));
    assert!(r.frame(&[], &[], 6000), "5 초 조용 → 저장");
    let mut o = std::vec![0u8; SMF_BUF];
    let n = r.smf(&mut o);
    assert!(n > 22 && r.is_empty());
    assert_eq!(&o[..4], b"MThd");
    // 작은 버퍼면 만들지 않고 비우기만
    r.frame(&[0x90, 1, 2], &[0, 0, 0], 0);
    assert_eq!(r.smf(&mut [0u8; 100]), 0);
    assert!(r.is_empty());
}

#[test]
fn gm_mode_of_each_kind() {
    let mut d = MidiDev::new();
    for (k, o, m) in [(MDK_MT32, 0, GmMode::Mt32), (MDK_GM, 0, GmMode::Sf2), (MDK_GM, 1, GmMode::Fm), (MDK_GS, 0, GmMode::Sc55), (MDK_GS, 1, GmMode::Sf2), (MDK_USB, 0, GmMode::Off), (MDK_FILE, 0, GmMode::Off)] {
        d.kind = k;
        d.opt = o;
        assert_eq!(d.gm_mode(), m);
    }
}
