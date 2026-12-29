// made in Kim.T.W. 수정일 : 2026-12-29
//! F9 MIDI 전면창·MIDI 믹서·곡 고르기 (X86MSX 의 창 [`a2_midiwin`]) 를 우리 음원 랙에 잇는다.

use crate::files::Files;
use crate::keys::Key;
use crate::midi::Midi;
use crate::pick_song::{Ent, Picked, SongPick};

#[path = "midiset.rs"]
mod midiset;
#[path = "front_synth.rs"]
mod front_synth;
use a2_midi::mididev::{MDK_GM, MDK_GS, MDK_MT32, MDK_USB, MidiBus};
use a2_midi::rack::{self, DEVS, Setup};
use a2_midi::smf::{self, SmfPlay};
use a2_midiwin::font::SMALL;
use a2_midiwin::midifront::{self, FrontWin, IoAct, Live};
use a2_midiwin::midimix::{DevSound, MidiMixWin, MmEnv, MmEvent};
use a2_midiwin::overlay::{Canvas, Key as WinKey};
use a2_midiwin::{pngdec, uifont};
use core::fmt::Write;
use hal::BspToken;
use io_boot::Storage;

/// 연주 목록에 담는 곡들의 자리와 연주 중인 곡 하나의 자리
const LIST_BYTES: usize = 8 << 20;
const SONG_MAX: usize = 1 << 20;
const PIC_FILE: usize = 4 << 20;
const RATE: u32 = 48_000;

/// 창이 바꾼 것 (앱이 설정에 담는다)
#[derive(Default)]
pub struct Out {
    /// 카드 없이 열었을 때 고른 음원
    pub player: Option<u8>,
    /// 카드 없이 열었을 때 CM-64 를 골랐나
    pub cm64: Option<bool>,
    pub setup: Option<Setup>,
    pub soundfont: Option<a2_shell::disklist::Name>,
    pub mt_rom: Option<[Option<a2_shell::disklist::Name>; 2]>,
    pub redraw: bool,
}

/// 연주 중인 곡
struct Playing {
    smf: SmfPlay,
    at: usize,
    len: usize,
    /// 연주 목록에서 빠진 곡
    gone: bool,
}

/// 전면창·믹서가 쓰는 자리 (처음 열 때 한 번)
struct Bufs {
    file: &'static mut [u8],
    idat: &'static mut [u8],
    raw: &'static mut [u8],
}

pub struct Front {
    /// MIDI 설정 화면
    set: Option<&'static mut midiset::SetWin>,
    setting: bool,
    note: &'static str,
    /// MIDI 카드가 슬롯에 꽂혀 있는가. 없으면 전면창에서 음원을 골라 곡만 듣는다
    pub card: bool,
    choose: front_synth::Choose,
    /// MT-32 롬 내용을 읽어 볼 자리
    rom_scan: Option<&'static mut [u8]>,
    bus: &'static mut MidiBus,
    /// 버스의 자리 → 랙의 자리
    map: [usize; DEVS],
    win: Option<FrontWin<'static>>,
    mixer: Option<&'static mut MidiMixWin>,
    mixing: bool,
    /// 곡 고르기 화면과 연주 목록
    pick: SongPick,
    data: &'static mut [u8],
    play: Option<Playing>,
    last: usize,
    io: IoAct,
    sel: usize,
    bufs: Option<Bufs>,
    fonts: bool,
    /// 전면창을 다시 만들 때 견주는 음원 구성
    kinds: [DevSound; midifront::MAX],
}

fn dev_sound(synth: &mut Midi, sound: u8) -> DevSound {
    use DevSound as D;
    const ROMS: [DevSound; 16] = [D::Sc55, D::Sc55Mk1, D::Sc88, D::Sc88Pro, D::Sc8850, D::Sc8820, D::Sc880, D::Sk88Pro, D::VeGsPro, D::Sc155, D::Sc55St, D::ScB55, D::Scc1a, D::Jv1080, D::Xv3080, D::Mv30];
    match sound {
        rack::GM_FM => D::Fm,
        rack::GM_SF => D::Sf2,
        rack::MT32 if synth.rack.has_cm() => D::Cm64,
        rack::MT32 if mt_is_cm32l(synth) => D::Cm32l,
        rack::MT32 => D::Mt32,
        rack::USB => D::UsbOut,
        s => rack::rom_set(s).and_then(|n| ROMS.get(usize::from(n) - 1)).copied().unwrap_or(D::None),
    }
}

fn mt_is_cm32l(synth: &mut Midi) -> bool {
    synth.rack.mt().is_some_and(|m| m.control_rom_name().contains("cm32l"))
}

/// 우리 키 → 창 키
pub(crate) fn win_key(k: Key) -> Option<WinKey> {
    Some(match k {
        Key::Ascii(0x0B) => WinKey::Up,
        Key::Ascii(0x0A) => WinKey::Down,
        Key::Ascii(0x08) => WinKey::Left,
        Key::Ascii(0x15) => WinKey::Right,
        Key::Ascii(b'\r') => WinKey::Enter,
        Key::Ascii(0x1B) => WinKey::Esc,
        Key::Ascii(b' ') => WinKey::Space,
        Key::Ascii(b'\t') => WinKey::Tab,
        Key::Ascii(0x7F) => WinKey::Delete,
        Key::Ascii(b'[') => WinKey::PanLeft,
        Key::Ascii(b']') => WinKey::PanRight,
        Key::Ascii(b'\\') => WinKey::PanCenter,
        Key::Ascii(c @ b'1'..=b'8') => WinKey::Num(c - b'0'),
        Key::Other(0xD2) | Key::Fn(0xD2) => WinKey::Insert,
        Key::Other(0xC9) | Key::Fn(0xC9) => WinKey::PageUp,
        Key::Other(0xD1) | Key::Fn(0xD1) => WinKey::PageDown,
        _ => return None,
    })
}

/// 우리 키 → 믹서가 받는 세트 1 번호
fn scan_code(k: Key) -> Option<u8> {
    const ROWS: [(&[u8], u8); 4] = [(b"1234567890-=", 0x02), (b"qwertyuiop[]", 0x10), (b"asdfghjkl;'`", 0x1E), (b"\\zxcvbnm,./", 0x2B)];
    let Key::Ascii(c) = k else { return None };
    Some(match c {
        0x1B => 0x01,
        b'\r' => 0x1C,
        b' ' => 0x39,
        b'\t' => 0x0F,
        0x0B => 0x48,
        0x0A => 0x50,
        0x08 => 0x4B,
        0x15 => 0x4D,
        _ => {
            let c = c.to_ascii_lowercase();
            ROWS.iter().find_map(|(row, first)| row.iter().position(|&x| x == c).map(|i| first + i as u8))?
        }
    })
}

fn pages<T: Copy>(t: &BspToken, n: usize, fill: T) -> Option<&'static mut [T]> {
    let b = hal::uefi::alloc_pages(t, n * core::mem::size_of::<T>(), false)?;
    hal::place::place_filled(b, n, fill)
}

impl Front {
    pub fn new(t: &BspToken) -> Option<Self> {
        let mem = hal::uefi::alloc_pages(t, core::mem::size_of::<MidiBus>() + 4096, false)?;
        Some(Self {
            set: None,
            setting: false,
            note: "",
            card: false,
            choose: front_synth::Choose::new(),
            rom_scan: None,
            bus: hal::place::place(mem, MidiBus::new()).ok()?,
            map: [0; DEVS],
            win: None,
            mixer: None,
            mixing: false,
            pick: SongPick::new(pages(t, LIST_BYTES, 0u8)?, pages(t, 512, Ent::EMPTY)?),
            data: pages(t, SONG_MAX, 0u8)?,
            play: None,
            last: 0,
            io: IoAct::default(),
            sel: 0,
            bufs: None,
            fonts: false,
            kinds: [DevSound::None; midifront::MAX],
        })
    }

    pub fn is_open(&self) -> bool {
        self.win.is_some() || self.setting || self.mixing
    }

    /// 연주 중인 곡이 있나
    pub fn playing(&self) -> bool {
        self.play.is_some()
    }

    /// 창이 떠 있거나 곡이 도는 동안은 음원을 돌린다
    pub fn busy(&self) -> bool {
        self.is_open() || self.play.is_some()
    }

    /// 창이 쓰는 글꼴 (처음 한 번 푼다)
    pub fn load_fonts(&mut self, t: &BspToken) {
        if self.fonts {
            return;
        }
        let Some(store) = hal::uefi::alloc_pages(t, uifont::need(), false) else { return };
        let Some(f) = uifont::unpack(store) else { return };
        let Some(mem) = hal::uefi::alloc_pages(t, 4096, false) else { return };
        if let Ok(f) = hal::place::place(mem, f) {
            uifont::install(f);
            self.fonts = true;
        }
    }

    /// 랙의 설정으로 장치 틀을 만든다 (빈 자리는 빼고)
    fn sync_bus(&mut self, synth: &mut Midi) {
        let cm32l = mt_is_cm32l(synth);
        self.bus.clear();
        self.map = [0; DEVS];
        for (d, dev) in synth.rack.setup.dev.iter().enumerate() {
            let (kind, opt) = match dev.sound {
                rack::GM_FM => (MDK_GM, 1),
                rack::GM_SF => (MDK_GM, 0),
                rack::MT32 => (MDK_MT32, u8::from(cm32l)),
                rack::USB => (MDK_USB, 0),
                s if rack::is_rom(s) => (MDK_GS, 0),
                _ => continue,
            };
            let Some(i) = self.bus.plug(kind, opt) else { continue };
            self.map[i] = d;
            let m = &mut self.bus.dev[i];
            (m.vol, m.pan, m.mute, m.rx_mask) = (dev.vol, dev.pan, dev.mute, dev.rx);
            m.lvl = synth.rack.peak[d];
        }
    }

    fn sounds(&self, synth: &mut Midi) -> [DevSound; midifront::MAX] {
        let mut s = [DevSound::None; midifront::MAX];
        for (i, x) in s.iter_mut().enumerate().take(self.bus.n) {
            let sound = synth.rack.setup.dev[self.map[i]].sound;
            *x = dev_sound(synth, sound);
        }
        s
    }

    /// 전면판 그림을 USB `Icons/MidiPanel/` 에서 읽어 창을 만든다
    fn build(&mut self, t: &BspToken, files: &mut Files, st: Option<&mut Storage>, sound: [DevSound; midifront::MAX]) {
        if self.bufs.is_none() {
            let pics = midifront::PIC_MAX_W as usize * midifront::PIC_MAX_H as usize * 4;
            self.bufs = (|| Some(Bufs { file: pages(t, PIC_FILE, 0u8)?, idat: pages(t, PIC_FILE, 0u8)?, raw: pages(t, pics * 2 + 4096, 0u8)? }))();
        }
        // 앞 창의 그림 자리를 돌려받는다
        let (mut back, cache) = match self.win.take() {
            Some(w) => {
                let (b, c, _) = w.into_bufs();
                (b, c)
            }
            None => (&mut [][..], &mut [][..]),
        };
        let one = midifront::PIC_MAX_W as usize * midifront::PIC_MAX_H as usize * 4;
        if back.is_empty() {
            back = pages(t, one * midifront::MAX, 0u8).unwrap_or(&mut []);
        }
        let mut pic = [None; midifront::MAX];
        if let (Some(b), Some(st)) = (self.bufs.as_mut(), st) {
            let (kinds, n) = midifront::plugged(sound);
            let mut off = 0;
            for (i, &k) in kinds[..n].iter().enumerate() {
                let Some(file) = midifront::panel_file(k) else { continue };
                if back.len() < off + one {
                    break;
                }
                let mut path = crate::Line::new();
                let _ = write!(path, "{}{file}", midifront::PANEL_DIR);
                let Ok(size) = files.size(st, path.as_str()) else { continue };
                let size = (size as usize).min(b.file.len());
                let Ok(len) = files.read_at(st, path.as_str(), 0, &mut b.file[..size]) else { continue };
                if let Some((w, h, _)) = pngdec::load_rgba_big(&b.file[..len], &mut back[off..], midifront::PIC_MAX_W, midifront::PIC_MAX_H, b.idat, b.raw) {
                    pic[i] = Some((off, w, h));
                    off += (w * h * 4) as usize;
                }
            }
        }
        let mut win = FrontWin::with_pics(sound, self.sel, back, pic);
        let cache = if cache.is_empty() { pages(t, (midifront::PANEL_W * 2 * midifront::PANEL_H * 2) as usize, 0u32).unwrap_or(&mut []) } else { cache };
        win.set_cache(cache, None);
        win.home();
        self.kinds = sound;
        self.win = Some(win);
    }

    /// 저절로 움직이는 것이 있는 창 (믹서의 막대, 연주 목록)
    pub fn animating(&self) -> bool {
        self.mixing || self.pick.open
    }

    /// F9 — 열려 있으면 닫는다
    pub fn toggle(&mut self, t: &BspToken, synth: &mut Midi, files: &mut Files, st: Option<&mut Storage>) {
        if self.win.is_some() {
            self.close();
            return;
        }
        self.load_fonts(t);
        if self.rom_scan.is_none() {
            self.rom_scan = pages(t, a2_midiwin::romsets::CTL_MAX, 0u8);
        }
        self.choose.open = false;
        self.sync_bus(synth);
        let sound = self.sounds(synth);
        self.build(t, files, st, sound);
    }

    /// MIDI 믹서를 연다 (전면창 위에)
    pub fn open_mixer(&mut self, t: &BspToken, synth: &mut Midi, files: &mut Files, st: Option<&mut Storage>) {
        if self.win.is_none() {
            self.toggle(t, synth, files, st);
        }
        self.alloc_mixer(t);
        if let Some(m) = self.mixer.as_mut() {
            m.open(self.bus);
            self.mixing = true;
        }
    }

    fn alloc_mixer(&mut self, t: &BspToken) {
        if self.mixer.is_none() {
            let mem = hal::uefi::alloc_pages(t, core::mem::size_of::<MidiMixWin>() + 4096, false);
            self.mixer = mem.and_then(|m| hal::place::place(m, MidiMixWin::new()).ok());
        }
    }

    pub fn close(&mut self) {
        self.setting = false;
        if let Some(w) = self.win.as_ref() {
            self.sel = w.sel();
        }
        self.win = None;
        (self.mixing, self.pick.open) = (false, false);
    }

    /// 키 하나 (`backspace` = 지금 0x08 이 Backspace 인가)
    pub fn key(&mut self, k: Key, backspace: bool, synth: &mut Midi, files: &mut Files, mut st: Option<&mut Storage>) -> Out {
        let mut out = Out { redraw: true, ..Out::default() };
        if self.pick.open {
            let mut playing = self.play.as_ref().map(|p| p.at);
            let got = self.pick.key(k, backspace, &mut playing, files, st.as_deref_mut());
            // 목록에서 곡을 빼면 번호가 당겨진다. 지금 곡을 뺀 것이면 그 곡은 끝까지 울고 멈춤
            if let Some(p) = self.play.as_mut() {
                match playing {
                    Some(at) => p.at = at,
                    None => p.gone = true,
                }
            }
            match got {
                Picked::Stay => {}
                Picked::Close => self.pick.open = false,
                Picked::Play(at) => {
                    self.pick.open = false;
                    self.start(at, synth);
                }
            }
            return out;
        }
        if self.mixing {
            let Some(m) = self.mixer.as_mut() else { return out };
            match scan_code(k).map_or(MmEvent::None, |c| m.key(c, self.bus)) {
                MmEvent::Close => self.mixing = false,
                MmEvent::Changed => {
                    let mut s = synth.rack.setup;
                    for (i, d) in self.bus.devs().iter().enumerate() {
                        let x = &mut s.dev[self.map[i]];
                        (x.vol, x.pan, x.mute, x.rx) = (d.vol, d.pan, d.mute, d.rx_mask);
                    }
                    synth.rack.setup = s;
                    out.setup = Some(s);
                }
                MmEvent::None => {}
            }
            return out;
        }
        if self.setting {
            self.settings_key(k, synth, files, st, &mut out);
            return out;
        }
        // 카드 없이 열었으면 Home = 음원 풀다운
        if !self.card && self.choose_key(k, synth, files, st.as_deref_mut(), &mut out) {
            return out;
        }
        let Some(key) = win_key(k) else { return out };
        if self.win.as_mut().is_some_and(|w| w.key(key)) {
            self.close();
        }
        out
    }

    /// 연주 목록의 `at` 번 곡을 처음부터
    fn start(&mut self, at: usize, synth: &mut Midi) {
        self.stop(synth);
        if at >= self.pick.list.len() {
            return;
        }
        let song = self.pick.list.data(at);
        let len = song.len().min(self.data.len());
        self.data[..len].copy_from_slice(&song[..len]);
        match SmfPlay::new(&self.data[..len]) {
            Ok(smf) => {
                self.play = Some(Playing { smf, at, len, gone: false });
                smf::song_reset(synth.rack.setup.dev.iter().any(|d| d.sound == rack::MT32), &mut |m| synth.push(m));
            }
            Err(_) => crate::diag_note(format_args!("midi: bad song {}", self.pick.list.name(at))),
        }
    }

    fn stop(&mut self, synth: &mut Midi) {
        if let Some(p) = self.play.take() {
            self.last = p.at;
            smf::all_off(&mut |m| synth.push(m));
            smf::reset_ctl(&mut |m| synth.push(m));
        }
    }

    /// 화면 한 장마다: 곡을 보내고, 창의 값·단추를 주고받는다. `usb_out` 은 USB MIDI 로 보낼 곡 바이트를 받는다
    pub fn tick(&mut self, t: &BspToken, synth: &mut Midi, files: &mut Files, mut st: Option<&mut Storage>, samples: usize) -> Out {
        let mut out = Out::default();
        if let Some(p) = self.play.as_mut() {
            let usb = synth.rack.setup.dev.iter().any(|d| d.sound == rack::USB && !d.mute);
            let mut st = st.as_deref_mut();
            p.smf.step(&self.data[..p.len], samples as u32, RATE, &mut |_, m| {
                synth.push(m);
                if let Some(u) = st.as_deref_mut().filter(|_| usb) {
                    u.midi_send(m);
                }
            });
            if p.smf.done() {
                let (next, gone) = ((p.at + 1) % self.pick.list.len().max(1), p.gone);
                self.play = None;
                if !gone {
                    self.start(next, synth);
                }
            }
        }
        if !self.is_open() {
            return out;
        }
        self.sync_bus(synth);
        if self.setting {
            self.fill_props(synth);
            out.redraw = true;
        }
        if self.win.is_none() {
            return out;
        }
        let sound = self.sounds(synth);
        if sound != self.kinds {
            self.build(t, files, st.as_deref_mut(), sound);
            out.redraw = true;
        }
        for (i, d) in self.bus.devs().iter().enumerate() {
            self.io.step(i, &d.ch_on, d.bytes);
        }
        let mut vols = [100u8; midifront::MAX];
        for (i, d) in self.bus.devs().iter().enumerate() {
            vols[i] = d.vol;
        }
        let loading = synth.loading();
        let mut live: [Live; midifront::MAX] = core::array::from_fn(|_| Live::NONE);
        for i in 0..self.bus.n {
            live[i] = self.live_of(synth, self.map[i], sound[i], loading);
        }
        let Some(w) = self.win.as_mut() else { return out };
        out.redraw |= w.set_vols(vols);
        out.redraw |= w.set_live(|i, _| live.get(i).cloned().unwrap_or(Live::NONE));
        let mut budget = 16;
        while budget > 0 && w.prep(8) {
            budget -= 1;
            out.redraw = true;
        }
        let mut label = crate::Line::new();
        let play = self.play.as_ref().map(|p| {
            let _ = write!(label, "{}/{} {}", p.at + 1, self.pick.list.len(), self.pick.list.name(p.at));
            (0, label.as_str(), (p.smf.played() / u64::from(RATE)) as u32)
        });
        out.redraw |= w.set_play(play);
        let (want_file, want_stop) = w.file_step();
        let skip = w.skip_step();
        let mask = w.buttons_step();
        let gain = w.gain_step();
        let dev = w.cur_dev();
        if let (Some(mask), Some(d)) = (mask, dev) {
            let d = self.map[d.min(DEVS - 1)];
            if rack::is_rom(synth.rack.setup.dev[d].sound) {
                if let Some(r) = synth.rack.rom() {
                    r.set_buttons(mask);
                }
            } else if let Some(m) = synth.rack.mt() {
                m.set_panel_buttons(mask);
            }
            out.redraw = true;
        }
        if let Some((d, v)) = gain
            && d < self.bus.n
        {
            let x = &mut synth.rack.setup.dev[self.map[d]];
            (x.vol, x.mute) = (v.min(100), false);
            out.setup = Some(synth.rack.setup);
        }
        if want_stop {
            if self.play.is_some() {
                self.stop(synth);
            } else {
                self.start(self.last, synth);
            }
        }
        let songs = self.pick.list.len();
        if skip != 0 && songs > 0 {
            let at = self.play.as_ref().map_or(self.last, |p| p.at);
            self.start((at + songs).wrapping_add_signed(isize::from(skip)) % songs, synth);
        }
        if want_file && let Some(st) = st {
            self.pick.open(files, st);
            out.redraw = true;
        }
        out
    }

    /// 음원이 내주는 전면판 값
    fn live_of(&mut self, synth: &mut Midi, d: usize, kind: DevSound, loading: Option<u8>) -> Live {
        use DevSound as D;
        let ready = synth.rack.ready(d);
        if let Some(p) = loading.filter(|_| !ready && !matches!(kind, D::UsbOut)) {
            return Live { text: Some((midifront::text20(format_args!("LOADING  {p:3}%")), [0; 16])), ..Live::NONE };
        }
        match kind {
            D::Fm | D::Sf2 => {
                let g = synth.rack.gm.as_deref().map(|g| (g.voices(d).min(255) as u8, g.chan_levels(d)));
                let name = if kind == D::Sf2 { *b"GS SoundFont        " } else { *b"GM FM  16 PART      " };
                Live { text: Some((name, [0; 16])), voices: g.map(|(v, _)| v), meter: g.map(|(v, l)| (l, 16, v > 0)), ..Live::NONE }
            }
            D::Mt32 | D::Cm64 | D::Cm32l => {
                let Some(m) = synth.rack.mt() else { return Live::NONE };
                let lcd = m.panel_lcd_led();
                let levels = m.panel_levels();
                let meter = lcd.map(|(_, led)| {
                    let mut a = [0u8; 16];
                    a[..9].copy_from_slice(&levels);
                    (a, 9, led)
                });
                Live { text: lcd.map(|(t, _)| (t, [0; 16])), voices: m.panel_voices(), meter, ..Live::NONE }
            }
            D::UsbOut => Live {
                text: Some((midifront::text20(format_args!("USB OUT")), [0; 16])),
                meter: Some((self.io.act[0], 16, self.io.led(0))),
                ..Live::NONE
            },
            D::None | D::MidRec => Live::NONE,
            _ => {
                let Some(s) = synth.rack.rom() else { return Live::NONE };
                let mut bits = [0; midifront::GFX_BYTES];
                let gfx = s.lcd_bits(&mut bits).map(|(w, h)| (w, h, bits));
                Live { text: s.panel(), voices: s.voices(), gfx, clcd: s.char_lcd(), ..Live::NONE }
            }
        }
    }

    /// 뒷버퍼에 그린다
    pub fn draw(&mut self, px: &mut [u32], w: usize, h: usize, synth: &mut Midi, machine: &str) {
        if !self.is_open() {
            return;
        }
        let mut c = Canvas { buf: px, w: w as u32, h: h as u32, bgr: true };
        let sc = if w >= 1900 && h >= 1000 { 2 } else { 1 };
        let card = self.card;
        let mut at = None;
        if let Some(win) = self.win.as_mut() {
            win.foot_pad = if card { 0 } else { front_synth::CELL_W + 8 };
            let (x, y, w, h) = win.draw(&mut c, &SMALL, sc);
            // 창 배율: 화면이 좁으면 창이 스스로 1 로 낮춘다
            let ws = (w / a2_midiwin::midifront::PANEL_W).max(1);
            at = Some((x, y, w, h, ws));
        }
        if let Some(at) = at.filter(|_| !card && !self.pick.open && !self.mixing && !self.setting) {
            self.choose_draw(&mut c, at, synth);
        }
        self.settings_draw(&mut c, sc, machine);
        if self.mixing
            && let Some(m) = self.mixer.as_mut()
        {
            let env = MmEnv { sf: synth.font_name(), usb_ok: true, recording: false, now: (hal::time::tsc() >> 22) as u32, sound: {
                let mut s = [DevSound::None; midifront::MAX];
                s.copy_from_slice(&self.kinds);
                s
            } };
            m.draw(&mut c, &SMALL, sc, self.bus, &env, "");
        }
        if self.pick.open {
            self.pick.draw(&mut c, self.play.as_ref().map(|p| p.at));
        }
    }
}
