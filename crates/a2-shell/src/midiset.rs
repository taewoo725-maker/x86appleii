// made in Kim.T.W. 수정일 : 2026-12-28
//! 설정 ▸ 사운드 ▸ MIDI 음원 고르기: X86MSX 의 MIDI 설정 화면([`a2_midiwin::propwin`])을 우리 음원 랙에 잇는다.
//! 음원 꽂기·빼기·순서·고르기 처리는 X86MSX `main.rs` 의 `PropEvent` 처리를 옮긴 것.

use super::{Front, Out, pages, win_key};
use a2_shell::disklist::Name;
use crate::files::Files;
use crate::keys::Key;
use crate::midi::Midi;
use a2_midi::mididev::{self, MDK_GM, MDK_GS, MDK_MT32, MDK_USB, MDP_ANY, MIDI_DEV_MAX};
use a2_midi::rack::{self, DEVS};
use a2_midiwin::font::SMALL;
use a2_midiwin::midistat::{self, Level};
use a2_midiwin::overlay::Canvas;
use a2_midiwin::propwin::{Buf, PickAct, PropEvent, PropWin, Props, Tab, Txt};
use a2_midiwin::romsets::{self, MtScan, RomIo};
use a2_midiwin::shim::Act as WinAct;
use a2_midiwin::shim::msx::{MidiEngine, MidiFx};
use a2_midiwin::sndsw;
use core::fmt::Write;
use hal::BspToken;
use io_boot::Storage;

const ROOT: &str = "MidiSound";
const NOT_YET: &str = "아직 옮기지 않은 기능입니다";

/// 설정 화면의 자리 (처음 열 때 한 번)
pub(super) struct SetWin {
    win: PropWin,
    props: Props,
    scan: MtScan,
    scan_buf: &'static mut [u8],
}

/// `MidiSound/` 를 롬 목록이 읽는 길
pub(super) struct Roms<'a> {
    pub(super) files: &'a mut Files,
    pub(super) st: &'a mut Storage,
}

impl RomIo for Roms<'_> {
    fn mt32_files(&mut self, f: &mut dyn FnMut(&str, usize)) {
        let _ = self.files.list(self.st, "MidiSound/MT32", |name, size| f(name, size as usize));
    }

    fn read_mt32(&mut self, name: &str, buf: &mut [u8]) -> Option<usize> {
        let mut path = crate::Line::new();
        let _ = write!(path, "{ROOT}/MT32/{name}");
        let size = (self.files.size(self.st, path.as_str()).ok()? as usize).min(buf.len());
        self.files.read_at(self.st, path.as_str(), 0, &mut buf[..size]).ok()
    }

    fn sc55_has(&mut self, name: &str) -> bool {
        self.has_in("SC55", name)
    }

    fn has_in(&mut self, dir: &str, name: &str) -> bool {
        let mut path = crate::Line::new();
        let _ = write!(path, "{ROOT}/{dir}/{name}");
        self.files.size(self.st, path.as_str()).is_ok()
    }

    fn sf_files(&mut self, f: &mut dyn FnMut(&str)) {
        let _ = self.files.list(self.st, "MidiSound/SoundFont", |name, _| f(name));
    }
}

fn text(n: &Option<Name>) -> &str {
    n.as_ref().map_or("", Name::as_str)
}

fn blank_props() -> Props {
    Props {
        v9990: false,
        vdp_kind: 0,
        v9968_fast: false,
        vid_sharp: false,
        vdp_own: 0,
        speed: 100,
        speed_max: false,
        slot_expand: 0,
        slot_keep: 0,
        slot_cells: [0; 2],
        slot_lock: 0,
        fw_switch: false,
        auto_ctrl: false,
        boot_ctrl: false,
        disk_accel: false,
        icons: a2_midiwin::status::IconsMode::On,
        r800: false,
        r800_pct: 100,
        vdp_timing: false,
        shot_full: false,
        spr_hide: false,
        spr_nolimit: false,
        vid: a2_midiwin::fx::Video::default(),
        snd: [sndsw::CellView { st: 1, on: false, present: false }; sndsw::N],
        engine: [0; 2],
        video_out: 0,
        video_outs: 1,
        audio_out: 0,
        volume: 70,
        stereo: true,
        midi_synth: 1,
        resume1: false,
        resume2: false,
        midi_devs: [0; MIDI_DEV_MAX],
        midi_plug: 0,
        midi_rx: [0xFFFF; MIDI_DEV_MAX],
        midi_port: [MDP_ANY; MIDI_DEV_MAX],
        midi_jacks: 0b001,
        midi_hw: false,
        midi_pack: false,
        midi_jack_on: 7,
        midi_rom: [Buf::new(); MIDI_DEV_MAX],
        midi_stat: [Txt::new(); MIDI_DEV_MAX],
        midi_bad: 0,
        midi_opt: [0; MIDI_DEV_MAX],
        midi_workers: 3,
        midi_gs_set: 0,
        midi_vol: [100; MIDI_DEV_MAX],
        midi_pan: [0; MIDI_DEV_MAX],
        midi_mute: 0,
        midi_lvl: [0; MIDI_DEV_MAX],
        midi_lv: [Level::Ok; MIDI_DEV_MAX],
        midi_sub: 0,
        fx: MidiFx::DEFAULT,
        midi_in: false,
        midi_in_port: 0,
        midi_in_dev: false,
        audio_has: 0b001,
        audio_now: 1,
        audio_usb: Txt::new(),
    }
}

impl Front {
    /// 설정 화면을 연다
    pub fn open_settings(&mut self, t: &BspToken, synth: &mut Midi) {
        self.load_fonts(t);
        if self.set.is_none() {
            self.set = (|| {
                let scan_buf = pages(t, romsets::CTL_MAX, 0u8)?;
                let mem = hal::uefi::alloc_pages(t, core::mem::size_of::<SetWin>() + 4096, false)?;
                hal::place::place(mem, SetWin { win: PropWin::new(Tab::Midi), props: blank_props(), scan: MtScan::EMPTY, scan_buf }).ok()
            })();
        }
        self.alloc_mixer(t);
        if let Some(s) = self.set.as_mut() {
            s.win = PropWin::new(Tab::Midi);
            self.setting = true;
            self.note = "";
        }
        self.sync_bus(synth);
        self.fill_props(synth);
    }

    /// 지금 음원 상태를 화면 값으로 (X86MSX `midi_props`)
    pub(super) fn fill_props(&mut self, synth: &mut Midi) {
        let loading = synth.loading().is_some();
        let font = Name::new(synth.font_name());
        let mt_rom = synth.mt_rom;
        let mt_open = synth.rack.mt().is_some_and(|m| m.is_open());
        let sc_ready = synth.rack.rom().is_some_and(|r| r.ready());
        let Some(s) = self.set.as_mut() else { return };
        let p = &mut s.props;
        p.midi_devs = [0; MIDI_DEV_MAX];
        p.midi_bad = 0;
        for (i, d) in self.bus.devs().iter().enumerate() {
            let at = self.map[i];
            let sound = synth.rack.setup.dev[at].sound;
            let ready = synth.rack.ready(at);
            p.midi_devs[i] = d.kind;
            (p.midi_rx[i], p.midi_port[i], p.midi_opt[i]) = (d.rx_mask, d.port, d.opt);
            (p.midi_vol[i], p.midi_pan[i], p.midi_lvl[i]) = (d.vol, d.pan, d.lvl);
            p.midi_mute = (p.midi_mute & !(1 << i)) | (u8::from(d.mute) << i);
            let set = rack::rom_set(sound).unwrap_or(0);
            if d.kind == MDK_GS {
                p.midi_gs_set = set;
            }
            let mut tx = a2_midiwin::propwin::Txt::<96>::new();
            romsets::rom_text(Some(&s.scan), d.kind, d.opt, (text(&font), ""), (text(&mt_rom[0]), text(&mt_rom[1])), set, &mut tx);
            p.midi_rom[i].set(tx.as_str());
            let eng = match d.kind {
                MDK_GM if ready => MidiEngine::Gm,
                MDK_MT32 if ready => MidiEngine::Mt32,
                MDK_GS if ready => MidiEngine::Sc55,
                _ => MidiEngine::None,
            };
            let st = midistat::In { kind: d.kind, opt: d.opt, mute: d.mute, eng, mt_open, sc_ready, loading, sf_ok: font.is_some(), usb_ok: true, usb_bad: false };
            p.midi_lv[i] = midistat::short(&st, &mut p.midi_stat[i]);
            p.midi_bad += u8::from(p.midi_lv[i] == Level::Bad);
        }
    }

    /// 틀에서 바꾼 것을 랙 설정으로. `sounds` = 틀 차례의 음원 번호
    fn store(&mut self, synth: &mut Midi, sounds: &[u8; MIDI_DEV_MAX], out: &mut Out) {
        let mut s = rack::Setup { dev: [rack::Dev::new(rack::NONE); DEVS] };
        for (i, d) in self.bus.devs().iter().enumerate().take(DEVS) {
            s.dev[i] = rack::Dev { sound: sounds[i], vol: d.vol, pan: d.pan, mute: d.mute, rx: d.rx_mask };
        }
        synth.rack.setup = s;
        out.setup = Some(s);
        self.sync_bus(synth);
        self.fill_props(synth);
    }

    /// 틀 차례의 음원 번호
    fn bus_sounds(&self, synth: &Midi) -> [u8; MIDI_DEV_MAX] {
        let mut s = [rack::NONE; MIDI_DEV_MAX];
        for (i, x) in s.iter_mut().enumerate().take(self.bus.n) {
            *x = synth.rack.setup.dev[self.map[i]].sound;
        }
        s
    }

    /// 새 음원을 끝에 꽂는다 (GS 기종은 `set`)
    fn plug(&mut self, synth: &mut Midi, kind: u8, set: u8, out: &mut Out) {
        let mut sounds = self.bus_sounds(synth);
        let sound = match kind {
            MDK_GM => rack::GM_SF,
            MDK_MT32 => rack::MT32,
            MDK_USB => rack::USB,
            MDK_GS => set.max(1) + 3,
            _ => {
                self.note = NOT_YET;
                return;
            }
        };
        // 롬 음원과 MT-32 는 한 대씩
        if matches!(kind, MDK_MT32 | MDK_GS) && self.bus.find(kind).is_some() {
            self.note = "같은 종류의 음원이 이미 꽂혀 있습니다";
            return;
        }
        let Some(i) = self.bus.plug(kind, 0).filter(|&i| i < DEVS) else {
            self.note = "음원을 더 꽂을 자리가 없습니다";
            return;
        };
        if kind == MDK_MT32 {
            self.bus.dev[i].rx_mask = 0x03FE; // 실기 기본 2~10
        }
        sounds[i] = sound;
        self.note = "음원을 꽂았습니다";
        self.store(synth, &sounds, out);
    }

    /// 화면이 떠 있을 때의 키 하나
    pub(super) fn settings_key(&mut self, k: Key, synth: &mut Midi, files: &mut Files, st: Option<&mut Storage>, out: &mut Out) {
        let Some(key) = win_key(k) else { return };
        // 처리하는 동안 화면 자리를 잠시 빼 둔다 (틀을 함께 고치려고)
        let Some(s) = self.set.take() else { return };
        self.on_key(s, key, synth, files, st, out);
        self.fill_props(synth);
    }

    fn on_key(&mut self, s: &'static mut SetWin, key: a2_midiwin::overlay::Key, synth: &mut Midi, files: &mut Files, mut st: Option<&mut Storage>, out: &mut Out) {
        self.note = "";
        let ev = s.win.key(key, &mut s.props);
        match ev {
            PropEvent::Close => self.setting = false,
            PropEvent::Open(WinAct::MidiMix) => {
                if let Some(m) = self.mixer.as_mut() {
                    m.open(self.bus);
                    self.mixing = true;
                }
            }
            PropEvent::MidiPlug(kind) => self.plug(synth, kind, 0, out),
            PropEvent::MidiPlugModel(set) => self.plug(synth, MDK_GS, set, out),
            PropEvent::MidiUnplug(i) => {
                let mut sounds = self.bus_sounds(synth);
                if i < self.bus.n {
                    sounds[i..].rotate_left(1);
                    sounds[MIDI_DEV_MAX - 1] = rack::NONE;
                    self.bus.unplug(i);
                    self.note = "음원을 뺐습니다";
                    self.store(synth, &sounds, out);
                }
            }
            PropEvent::MidiMove(i, d) => {
                let j = (i as i32 + i32::from(d)).max(0) as usize;
                let mut sounds = self.bus_sounds(synth);
                if i < self.bus.n && j < self.bus.n {
                    sounds.swap(i, j);
                    self.bus.swap(i, j);
                    self.store(synth, &sounds, out);
                }
            }
            PropEvent::MidiDevSet(i) => {
                let sounds = self.bus_sounds(synth);
                if i < self.bus.n {
                    let p = &s.props;
                    let d = &mut self.bus.dev[i];
                    (d.rx_mask, d.port) = (p.midi_rx[i], p.midi_port[i]);
                    (d.vol, d.pan, d.mute) = (p.midi_vol[i], p.midi_pan[i], p.midi_mute >> i & 1 != 0);
                    self.store(synth, &sounds, out);
                }
            }
            PropEvent::MidiTest(i) => {
                let Some(d) = self.bus.devs().get(i) else {
                    self.set = Some(s);
                    return;
                };
                let rx = d.rx_mask;
                // 받는 첫 채널 (리듬 채널 10 은 나중)
                let ch = (0..16u8).filter(|c| rx >> c & 1 != 0).find(|&c| c != 9).or((rx >> 9 & 1 != 0).then_some(9));
                match ch {
                    None => self.note = "받는 채널이 없습니다",
                    Some(ch) => {
                        let note = if ch == 9 { 38 } else { 60 };
                        synth.test_dev(self.map[i], ch, note);
                        if synth.rack.setup.dev[self.map[i]].sound == rack::USB
                            && let Some(u) = st
                        {
                            u.midi_send(&[0x90 | ch, note, 100]);
                            u.midi_send(&[0x80 | ch, note, 0]);
                        }
                    }
                }
            }
            PropEvent::MidiRomOpen(i) => {
                let (Some(st), Some((kind, opt))) = (st.as_deref_mut(), self.bus.devs().get(i).map(|d| (d.kind, d.opt))) else {
                    self.set = Some(s);
                    return;
                };
                let set = rack::rom_set(synth.rack.setup.dev[self.map[i]].sound).unwrap_or(0);
                let mut io = Roms { files, st };
                if kind == MDK_MT32 {
                    s.scan = MtScan::scan(&mut io, s.scan_buf);
                }
                        let pk = romsets::build_pick(&mut io, Some(&s.scan), i, kind, opt, (synth.font_name(), ""), (text(&synth.mt_rom[0]), text(&synth.mt_rom[1])), set);
                s.win.open_pick(pk);
            }
            PropEvent::MidiRomPicked(i) => {
                let (Some(it), true) = (s.win.take_chosen(), i < self.bus.n) else {
                    self.set = Some(s);
                    return;
                };
                let mut sounds = self.bus_sounds(synth);
                match it.act {
                    PickAct::Fm => (self.bus.dev[i].opt, sounds[i]) = (1, rack::GM_FM),
                    PickAct::Sf => {
                        (self.bus.dev[i].opt, sounds[i]) = (0, rack::GM_SF);
                        out.soundfont = Name::new(it.a.as_str());
                    }
                    PickAct::Sc55Set(n) => sounds[i] = n.max(1) + 3,
                    PickAct::MtAuto | PickAct::MtSet => {
                        let rom = if it.act == PickAct::MtSet { [Name::new(it.a.as_str()), Name::new(it.b.as_str())] } else { [None, None] };
                        if it.act == PickAct::MtSet {
                            self.bus.dev[i].opt = it.opt;
                        }
                        out.mt_rom = Some(rom);
                        synth.mt_rom = rom;
                    }
                    PickAct::GsSame | PickAct::GsSf => self.note = NOT_YET,
                    _ => {}
                }
                self.store(synth, &sounds, out);
            }
            PropEvent::MidiBlocked(_) => {}
            PropEvent::MidiJackSet(..) => {
                s.props.midi_jack_on ^= 1;
                synth.card_off = s.props.midi_jack_on & 1 == 0;
            }
            PropEvent::MidiFx | PropEvent::MidiIn => {
                s.props.fx = MidiFx::DEFAULT;
                self.note = NOT_YET;
            }
            _ => {}
        }
        self.set = Some(s);
    }

    pub(super) fn settings_draw(&mut self, c: &mut Canvas<'_>, sc: u32, machine: &str) {
        if !self.setting {
            return;
        }
        let note = self.note;
        if let Some(s) = self.set.as_mut() {
            s.win.draw(c, &SMALL, sc, &s.props, machine, note);
        }
    }
}

/// 꽂힌 것이 [`mididev`] 의 자리 수를 넘지 않는다
const _: () = assert!(DEVS <= mididev::MIDI_DEV_MAX);
