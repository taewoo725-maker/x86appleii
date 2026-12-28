// made in Kim.T.W. 수정일 : 2026-12-27
//! MIDI 카드의 소리: USB `MidiSound\` 에서 롬·SoundFont 를 읽어 음원을 켜고, 카드가 보낸 바이트를 받아 48 kHz 좌우 소리를 만든다.

use crate::files::Files;
use crate::midialloc::MidiAlloc;
use a2_midi::midiload::{Cx, MidiLoad, Src};
use a2_midi::rack::{self, CHUNK, Rack, Setup};
use a2_shell::disklist::Name;
use core::fmt::Write;
use hal::BspToken;
use io_boot::Storage;

const FONT_DIR: &str = "MidiSound/SoundFont";
/// 처음 고를 SoundFont (작고 GPL)
const FONT_FIRST: &str = "TimGM6mb.sf2";
const FONTS: usize = 32;
const PENDING: usize = 4096;
/// 시험음 길이 (프레임, 0.9 초)
const SOLO_FRAMES: u16 = 54;

/// 부팅 USB 를 `midiload` 의 읽는 길로 (경로 `\MidiSound\...`)
struct UsbSrc<'a> {
    files: &'a mut Files,
    st: &'a mut Storage,
}

fn slashed(path: &str) -> crate::Line {
    let mut p = crate::Line::new();
    for c in path.trim_start_matches('\\').chars() {
        let _ = p.write_char(if c == '\\' { '/' } else { c });
    }
    p
}

impl Src for UsbSrc<'_> {
    fn size(&mut self, path: &str) -> Option<usize> {
        let n = self.files.size(self.st, slashed(path).as_str()).ok()?;
        usize::try_from(n).ok().filter(|&n| n > 0)
    }

    fn read(&mut self, path: &str, off: usize, dst: &mut [u8]) -> Option<usize> {
        let n = self.files.read_at(self.st, slashed(path).as_str(), off as u64, dst.get_mut(off..)?).ok()?;
        (n > 0).then_some(n)
    }
}

pub struct Midi {
    /// 고른 MT-32 롬 (제어·소리 롬 파일 이름, 비면 자동)
    pub mt_rom: [Option<Name>; 2],
    /// 지금 읽어 둔 MT-32 롬
    mt_loaded: [Option<Name>; 2],
    /// MIDI 단자를 끔 (카드가 보낸 바이트를 버림)
    pub card_off: bool,
    /// 시험음: (자리, 채널, 음, 남은 프레임, 울리는 중)
    solo: Option<(usize, u8, u8, u16, bool)>,
    pub rack: Rack,
    load: MidiLoad,
    pending: &'static mut [u8],
    queued: usize,
    left: &'static mut [i32],
    right: &'static mut [i32],
    fonts: [Option<Name>; FONTS],
    nfonts: usize,
    font: Option<Name>,
    /// 읽기를 시작한 설정
    started: Option<(Setup, Option<Name>)>,
    /// 지난번에 만든 표본 수
    made: usize,
}

impl Midi {
    pub fn new(t: &BspToken) -> Option<Self> {
        let bytes = |n| hal::uefi::alloc_pages(t, n, false);
        let wide = |b: &'static mut [u8]| hal::place::place_filled(b, CHUNK, 0i32);
        Some(Self {
            rack: Rack::new(),
            load: MidiLoad::new(),
            pending: bytes(PENDING)?,
            queued: 0,
            left: wide(bytes(CHUNK * 4)?)?,
            right: wide(bytes(CHUNK * 4)?)?,
            fonts: [None; FONTS],
            nfonts: 0,
            font: None,
            started: None,
            mt_rom: [None; 2],
            mt_loaded: [None; 2],
            card_off: false,
            solo: None,
            made: 0,
        })
    }

    /// `MidiSound/SoundFont` 의 .sf2 이름들 (켤 때 한 번)
    pub fn scan(&mut self, files: &mut Files, st: &mut Storage) {
        self.nfonts = 0;
        let (fonts, n) = (&mut self.fonts, &mut self.nfonts);
        let _ = files.list(st, FONT_DIR, |name, _| {
            let is_sf2 = name.len() > 4 && name.get(name.len() - 4..).is_some_and(|e| e.eq_ignore_ascii_case(".sf2"));
            if is_sf2 && *n < FONTS {
                fonts[*n] = Name::new(name);
                *n += usize::from(fonts[*n].is_some());
            }
        });
    }

    fn name_of(&self, want: Option<&str>) -> Option<Name> {
        let all = self.fonts[..self.nfonts].iter().flatten();
        let find = |w: &str| all.clone().find(|f| f.as_str().eq_ignore_ascii_case(w)).copied();
        want.and_then(find).or_else(|| find(FONT_FIRST)).or_else(|| all.clone().next().copied())
    }


    /// 설정을 음원에 맞춘다. 읽을 것이 생기면 읽기를 시작한다 (같은 설정이면 아무 일도 없음)
    pub fn configure(&mut self, t: &BspToken, setup: Setup, font: Option<&Name>) {
        let font = self.name_of(font.map(Name::as_str));
        let same = self.started.as_ref().is_some_and(|(s, f)| *s == setup && f.as_ref().map(Name::as_str) == font.as_ref().map(Name::as_str));
        // 창이 랙만 바꾸고 설정에 담지 않은 것은 설정대로 되돌린다
        if same && self.mt_loaded == self.mt_rom && self.rack.setup == setup {
            return;
        }
        let sounds = setup.dev.map(|d| d.sound);
        let sounds_changed = self.started.as_ref().is_none_or(|(s, _)| s.dev.map(|d| d.sound) != sounds) || self.rack.setup.dev.map(|d| d.sound) != sounds;
        let font_changed = self.font.as_ref().map(Name::as_str) != font.as_ref().map(Name::as_str);
        if sounds_changed {
            self.rack.silence();
        }
        self.rack.setup = setup;
        if self.rack.gm.is_none() && setup.dev.iter().any(|d| matches!(d.sound, rack::GM_FM | rack::GM_SF)) {
            self.rack.gm = place_gm(t);
        }
        if font_changed && self.font.is_some() {
            self.load.forget_sf();
            self.rack.forget_sf();
        }
        self.font = font;
        let rom_changed = self.mt_loaded != self.mt_rom;
        self.mt_loaded = self.mt_rom;
        if rom_changed && let Some(obj) = self.rack.take_mt() {
            self.load.reuse_mt(obj);
        }
        self.rack.apply();
        self.started = Some((setup, font));
        if sounds_changed || font_changed || rom_changed {
            let (codes, n) = self.rack.wanted();
            if n > 0 {
                let rom = |i: usize| self.mt_rom[i].as_ref().map_or("", Name::as_str);
                self.load.set_choice(rom(0), rom(1), setup.set());
                self.load.start(&codes[..n]);
            } else {
                // 읽던 음원이 더는 필요 없다
                self.load.cancel();
            }
        }
    }

    /// 읽기를 `until`(TSC)까지 진행한다
    pub fn step(&mut self, t: &BspToken, files: &mut Files, st: &mut Storage, until: u64) {
        if !self.load.active() {
            return;
        }
        let mut src = UsbSrc { files, st };
        let mut al = MidiAlloc(t);
        let mut say = |a: core::fmt::Arguments<'_>| crate::diag_note(a);
        let sf = self.font.as_ref().map_or("", Name::as_str);
        let mut cx = Cx { src: &mut src, al: &mut al, say: &mut say, sf_name: sf, gs_name: "" };
        let done = self.load.step(&mut cx, &mut || hal::time::tsc() < until);
        self.rack.take(&mut self.load);
        if done {
            let ready: [bool; rack::DEVS] = core::array::from_fn(|d| self.rack.ready(d));
            crate::diag_note(format_args!("midi: loaded, ready {ready:?}"));
        }
    }

    /// Apple 을 다시 켜거나 리셋했다: 울리던 음을 끄고 쌓인 바이트를 버린다
    pub fn hush(&mut self) {
        self.queued = 0;
        self.stop_solo();
        self.rack.silence();
    }

    /// MIDI 카드가 보낸 바이트를 쌓는다
    pub fn push(&mut self, bytes: &[u8]) {
        let n = bytes.len().min(self.pending.len() - self.queued);
        self.pending[self.queued..self.queued + n].copy_from_slice(&bytes[..n]);
        self.queued += n;
    }


    /// 자리 하나에만 시험음
    pub fn test_dev(&mut self, d: usize, ch: u8, note: u8) {
        self.stop_solo();
        self.solo = Some((d, ch, note, SOLO_FRAMES, false));
    }

    fn stop_solo(&mut self) {
        if let Some((d, ch, note, _, true)) = self.solo.take() {
            for b in [0x80 | ch, note, 0] {
                self.rack.feed_dev(d, b);
            }
        }
    }

    /// 쌓인 바이트를 넣고 `n` 표본을 만든다 (일꾼 코어에서 불러도 된다)
    pub fn render(&mut self, n: usize) {
        for i in 0..self.queued {
            self.rack.feed(self.pending[i]);
        }
        self.queued = 0;
        if let Some((d, ch, note, left, on)) = self.solo {
            if !on {
                for b in [0x90 | ch, note, 100] {
                    self.rack.feed_dev(d, b);
                }
            }
            self.solo = Some((d, ch, note, left.saturating_sub(1), true));
            if left <= 1 {
                self.stop_solo();
            }
        }
        let n = n.min(CHUNK);
        self.left[..n].fill(0);
        self.right[..n].fill(0);
        self.rack.render(&mut self.left[..n], &mut self.right[..n]);
        self.made = n;
    }

    /// 마지막 [`Self::render`] 의 소리 (좌, 우)
    pub fn made(&self) -> (&[i32], &[i32]) {
        (&self.left[..self.made], &self.right[..self.made])
    }

    /// 읽는 중이면 %
    pub fn loading(&self) -> Option<u8> {
        self.load.progress().map(|(_, p)| p)
    }

    pub fn font_name(&self) -> &str {
        self.font.as_ref().map_or("", Name::as_str)
    }
}

/// 내장 FM·SoundFont 음원의 자리 (값이 스택을 한 번 지나감)
#[inline(never)]
fn place_gm(t: &BspToken) -> Option<&'static mut a2_midi::gmsynth::Gm5> {
    let mem = hal::uefi::alloc_pages(t, core::mem::size_of::<a2_midi::gmsynth::Gm5>() + 4096, false)?;
    hal::place::place(mem, a2_midi::gmsynth::Gm5::new()).ok()
}
