// made in Kim.T.W. 수정일 : 2026-12-27
//! MIDI 카드에 꽂는 음원 네 대와 믹서(음량·좌우·끄기). 음원 읽기는 [`crate::midiload`] 가 하고 여기서는 받아 꽂는다.

use crate::cm32p::board::Cm32p;
use crate::gmsynth::{Gm5, GmMode};
use crate::gs::GsSynth;
use crate::level::{self, LevelKind};
use crate::midiload::MidiLoad;
use crate::mt32::Synth;

pub const DEVS: usize = 4;
/// 한 번에 만드는 가장 긴 표본 수 (48 kHz 한 프레임은 800)
pub const CHUNK: usize = 1024;

/// 고를 수 있는 음원. 번호(차례)를 설정에 저장하므로 뒤에만 덧붙인다
pub const SOUNDS: [&str; 21] = [
    "없음",
    "GM (내장 FM)",
    "GM (SoundFont)",
    "MT-32 / CM-32L",
    "SC-55mkII",
    "SC-55",
    "SC-88",
    "SC-88Pro",
    "SC-8850",
    "SC-8820",
    "SC-880",
    "SK-88Pro",
    "SC-88VL",
    "SC-155",
    "SC-55ST",
    "SC-B55",
    "SCC-1A",
    "JV-1080",
    "XV-3080",
    "MV-30",
    "USB MIDI 장치",
];
pub const NONE: u8 = 0;
pub const GM_FM: u8 = 1;
pub const GM_SF: u8 = 2;
pub const MT32: u8 = 3;
pub const USB: u8 = 20;
const FIRST_ROM: u8 = 4;

/// 롬 음원이면 [`MidiLoad::set_choice`] 의 묶음 번호
pub fn rom_set(sound: u8) -> Option<u8> {
    // SOUNDS 의 4~19 번 차례대로
    const SETS: [u8; 16] = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16];
    SETS.get(usize::from(sound.checked_sub(FIRST_ROM)?)).copied()
}

pub fn is_rom(sound: u8) -> bool {
    rom_set(sound).is_some()
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Dev {
    pub sound: u8,
    /// 0~200 %
    pub vol: u8,
    /// -100(왼쪽)~100(오른쪽)
    pub pan: i8,
    pub mute: bool,
    /// 받는 채널 (비트 n = 채널 n+1)
    pub rx: u16,
}

impl Dev {
    pub const fn new(sound: u8) -> Self {
        Self { sound, vol: 100, pan: 0, mute: false, rx: 0xFFFF }
    }

    /// (왼쪽, 오른쪽) 배수 (%)
    fn gains(&self) -> (i32, i32) {
        let g = if self.mute { 0 } else { i32::from(self.vol) };
        let p = i32::from(self.pan).clamp(-100, 100);
        (g * (100 - p.max(0)) / 100, g * (100 + p.min(0)) / 100)
    }
}

/// 설정: 처음에는 1 번에 내장 FM GM (파일이 없어도 소리가 남)
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Setup {
    pub dev: [Dev; DEVS],
}

impl Default for Setup {
    fn default() -> Self {
        Self { dev: [Dev::new(GM_FM), Dev::new(NONE), Dev::new(NONE), Dev::new(NONE)] }
    }
}

impl Setup {
    /// 음원을 바꾼다. 롬 음원과 MT-32 는 한 대씩이라, 다른 자리에 같은 종류가 있으면 비운다
    pub fn choose(&mut self, d: usize, sound: u8) {
        if d >= DEVS || usize::from(sound) >= SOUNDS.len() {
            return;
        }
        for (i, o) in self.dev.iter_mut().enumerate() {
            if i != d && sound != NONE && (o.sound == sound || is_rom(o.sound) && is_rom(sound)) {
                o.sound = NONE;
            }
        }
        self.dev[d].sound = sound;
    }

    fn has(&self, f: impl Fn(u8) -> bool) -> bool {
        self.dev.iter().any(|d| f(d.sound))
    }

    /// [`MidiLoad::start`] 에 줄 읽을 것 (2 SoundFont · 3 MT-32 · 4 롬 음원 · 6 CM-32P)
    pub fn codes(&self) -> ([u8; 4], usize) {
        let (mut c, mut n) = ([0; 4], 0);
        let mut add = |k| {
            c[n] = k;
            n += 1;
        };
        if self.has(|s| s == GM_SF) {
            add(2);
        }
        if self.has(|s| s == MT32) {
            add(3);
            add(6);
        }
        if self.has(is_rom) {
            add(4);
        }
        (c, n)
    }

    /// 고른 롬 음원의 묶음 번호 (없으면 0)
    pub fn set(&self) -> u8 {
        self.dev.iter().find_map(|d| rom_set(d.sound)).unwrap_or(0)
    }
}

/// 읽어서 꽂아 둔 음원들
pub struct Rack {
    pub setup: Setup,
    /// 내장 FM·SoundFont (약 수백 KiB, 앱이 자리를 잡아 넣는다)
    pub gm: Option<&'static mut Gm5>,
    rom: Option<&'static mut dyn GsSynth>,
    rom_set: u8,
    mt: Option<&'static mut Synth>,
    cm: Option<(&'static mut Cm32p, &'static [u8])>,
    /// CM-64 를 골랐나: 아니면 CM-32P 를 읽어 두었어도 MT-32·CM-32L 만 울린다
    cm_on: bool,
    sf: bool,
    /// 자리마다 마지막 소리 크기 (0~32767, 믹서 막대)
    pub peak: [u16; DEVS],
    /// 실행 상태 (채널 거르기)
    run: u8,
}

impl Rack {
    pub const fn new() -> Self {
        Self { setup: Setup { dev: [Dev::new(GM_FM), Dev::new(NONE), Dev::new(NONE), Dev::new(NONE)] }, gm: None, rom: None, rom_set: 0, mt: None, cm: None, cm_on: false, sf: false, peak: [0; DEVS], run: 0 }
    }

    /// 읽기가 끝난 것을 꽂는다
    pub fn take(&mut self, load: &mut MidiLoad) {
        if let Some(s) = load.mt32.take() {
            self.mt = Some(s);
        }
        if let (Some(c), Some(w)) = (load.cm32p.take(), load.cm_waves) {
            c.reset();
            self.cm = Some((c, w));
        }
        let rom: Option<&'static mut dyn GsSynth> = if let Some(s) = load.sc55.take() {
            Some(s)
        } else if let Some(s) = load.sc88.take() {
            Some(s)
        } else if let Some(s) = load.sc88pro.take() {
            Some(s)
        } else if let Some(s) = load.sc8820.take() {
            Some(s)
        } else if let Some(s) = load.sc8850.take() {
            Some(s)
        } else if let Some(s) = load.jv1080.take() {
            Some(s)
        } else if let Some(s) = load.xv3080.take() {
            Some(s)
        } else if let Some(s) = load.mv30.take() {
            Some(s)
        } else {
            None
        };
        if let Some(r) = rom {
            self.rom = Some(r);
            self.rom_set = self.setup.set();
        }
        if let (Some(sf), Some(gm)) = (load.sf, self.gm.as_deref_mut())
            && !self.sf
        {
            self.sf = gm.load_sf2(0, sf) == 0;
        }
        self.apply();
    }

    /// 설정이 바뀐 뒤: FM·SoundFont 인스턴스의 방식을 맞춘다
    pub fn apply(&mut self) {
        let Some(gm) = self.gm.as_deref_mut() else { return };
        for (d, dev) in self.setup.dev.iter().enumerate() {
            let want = match dev.sound {
                GM_FM => GmMode::Fm,
                GM_SF if self.sf => GmMode::Sf2,
                // 아직 못 읽은 동안과 SoundFont 가 없을 때는 FM 으로
                GM_SF => GmMode::Fm,
                _ => GmMode::Off,
            };
            if gm.mode(d) != want {
                gm.set_mode(d, want);
            }
        }
    }

    /// 아직 없는 것만 [`MidiLoad::start`] 에 줄 번호로
    pub fn wanted(&self) -> ([u8; 4], usize) {
        let (all, n) = self.setup.codes();
        let (mut c, mut m) = ([0; 4], 0);
        for &k in &all[..n] {
            let have = match k {
                2 => self.sf,
                3 => self.mt.is_some(),
                6 => self.cm.is_some(),
                _ => self.rom_fits(),
            };
            if !have {
                c[m] = k;
                m += 1;
            }
        }
        (c, m)
    }

    /// 다른 SoundFont 를 골랐다: 다시 읽을 때까지 FM
    pub fn forget_sf(&mut self) {
        self.sf = false;
        self.apply();
    }

    /// 읽어 둔 롬 음원이 지금 고른 것인가
    fn rom_fits(&self) -> bool {
        self.rom.is_some() && self.rom_set == self.setup.set()
    }

    /// 롬·SoundFont 를 더 읽어야 하나
    pub fn missing(&self) -> bool {
        self.setup.dev.iter().any(|d| match d.sound {
            GM_SF => !self.sf,
            MT32 => self.mt.is_none(),
            s if is_rom(s) => !self.rom_fits(),
            _ => false,
        })
    }

    /// 읽어 둔 롬 음원 (전면창이 화면 값을 읽고 단추를 누른다)
    pub fn rom(&mut self) -> Option<&mut dyn GsSynth> {
        if !self.rom_fits() {
            return None;
        }
        match self.rom.as_mut() {
            Some(r) => Some(&mut **r),
            None => None,
        }
    }

    /// 읽어 둔 MT-32 를 뗀다 (다른 롬으로 다시 열 때)
    pub fn take_mt(&mut self) -> Option<&'static mut Synth> {
        self.mt.take()
    }

    pub fn mt(&mut self) -> Option<&mut Synth> {
        self.mt.as_deref_mut()
    }

    /// CM-32P 도 함께 울리나 (CM-64)
    pub fn has_cm(&self) -> bool {
        self.cm_on && self.cm.is_some()
    }

    /// CM-64 로 쓸지 정한다 (바뀌면 CM-32P 를 처음 상태로)
    pub fn set_cm(&mut self, on: bool) {
        if self.cm_on != on {
            self.cm_on = on;
            if let Some((c, _)) = self.cm.as_mut() {
                c.reset();
            }
        }
    }

    /// 그 자리가 지금 소리를 낼 수 있나
    pub fn ready(&self, d: usize) -> bool {
        match self.setup.dev[d].sound {
            GM_FM => self.gm.is_some(),
            GM_SF => self.sf,
            MT32 => self.mt.as_deref().is_some_and(Synth::is_open),
            USB => true,
            s if is_rom(s) => self.rom_fits() && self.rom.as_deref().is_some_and(|r| r.ready()),
            _ => false,
        }
    }

    /// MIDI 바이트 하나를 `d` 자리 음원에만 (시험음)
    pub fn feed_dev(&mut self, d: usize, b: u8) {
        let fits = self.rom_fits();
        match self.setup.dev.get(d).map_or(NONE, |x| x.sound) {
            GM_FM | GM_SF => {
                if let Some(g) = self.gm.as_deref_mut() {
                    g.midi(d, b);
                }
            }
            MT32 => {
                if let Some(s) = self.mt.as_deref_mut() {
                    s.parse_stream_at(&[b], 0);
                }
                if let Some((c, _)) = self.cm.as_mut().filter(|_| self.cm_on) {
                    let _ = c.midi_in(b);
                }
            }
            s if is_rom(s) && fits => {
                if let Some(r) = self.rom.as_deref_mut() {
                    r.midi(b);
                }
            }
            _ => {}
        }
    }

    /// MIDI 바이트 하나 (USB 로 보내는 것은 앱이 따로)
    pub fn feed(&mut self, b: u8) {
        let fits = self.rom_fits();
        if (0x80..0xF0).contains(&b) {
            self.run = b;
        } else if (0xF0..0xF8).contains(&b) {
            self.run = 0;
        }
        let ch = (b < 0xF0 && self.run != 0).then(|| self.run & 0x0F);
        for (d, dev) in self.setup.dev.iter().enumerate() {
            if ch.is_some_and(|c| dev.rx >> c & 1 == 0) {
                continue;
            }
            match dev.sound {
                GM_FM | GM_SF => {
                    if let Some(g) = self.gm.as_deref_mut() {
                        g.midi(d, b);
                    }
                }
                MT32 => {
                    if let Some(s) = self.mt.as_deref_mut() {
                        s.parse_stream_at(&[b], 0);
                    }
                    if let Some((c, _)) = self.cm.as_mut().filter(|_| self.cm_on) {
                        let _ = c.midi_in(b);
                    }
                }
                s if is_rom(s) && fits => {
                    if let Some(r) = self.rom.as_deref_mut() {
                        r.midi(b);
                    }
                }
                _ => {}
            }
        }
    }

    /// 48 kHz 한 토막을 만들어 `left`·`right` 에 더한다
    pub fn render(&mut self, left: &mut [i32], right: &mut [i32]) {
        let n = left.len().min(right.len()).min(CHUNK);
        let (mut l, mut r) = ([0i32; CHUNK], [0i32; CHUNK]);
        let fits = self.rom_fits();
        for d in 0..DEVS {
            let dev = self.setup.dev[d];
            self.peak[d] = 0;
            l[..n].fill(0);
            r[..n].fill(0);
            let kind = match dev.sound {
                GM_FM | GM_SF => {
                    let Some(g) = self.gm.as_deref_mut() else { continue };
                    g.render(d, &mut l[..n], &mut r[..n]);
                    if g.mode(d) == GmMode::Sf2 { LevelKind::GmSf } else { LevelKind::GmFm }
                }
                MT32 => {
                    let Some(s) = self.mt.as_deref_mut().filter(|s| s.is_open()) else { continue };
                    let mut buf = [0i16; CHUNK * 2];
                    s.render(&mut buf[..n * 2]);
                    let mut kind = if s.control_rom_name().contains("cm32l") { LevelKind::Cm32l } else { LevelKind::Mt32 };
                    for (i, (a, b)) in l[..n].iter_mut().zip(r[..n].iter_mut()).enumerate() {
                        (*a, *b) = (i32::from(buf[2 * i]), i32::from(buf[2 * i + 1]));
                        if let Some((c, w)) = self.cm.as_mut().filter(|_| self.cm_on) {
                            let (cl, cr) = c.render_48k(w);
                            (*a, *b) = (*a + cl, *b + cr);
                            kind = LevelKind::Cm64;
                        }
                    }
                    kind
                }
                s if is_rom(s) && fits => {
                    let Some(g) = self.rom.as_deref_mut().filter(|g| g.ready()) else { continue };
                    g.render(&mut l[..n], &mut r[..n]);
                    g.level_kind()
                }
                _ => continue,
            };
            let q = level::level_q12(kind);
            let (gl, gr) = dev.gains();
            let mut top = 0u32;
            for i in 0..n {
                let a = level::apply(l[i], q).saturating_mul(gl) / 100;
                let b = level::apply(r[i], q).saturating_mul(gr) / 100;
                left[i] = left[i].saturating_add(a);
                right[i] = right[i].saturating_add(b);
                top = top.max(a.unsigned_abs()).max(b.unsigned_abs());
            }
            self.peak[d] = top.min(32767) as u16;
        }
    }

    /// 울리던 소리를 끈다 (전원 다시 켜기·음원 바꾸기)
    pub fn silence(&mut self) {
        for ch in 0..16 {
            for b in [0xB0 | ch, 123, 0, 0xB0 | ch, 120, 0, 0xB0 | ch, 121, 0] {
                self.feed(b);
            }
        }
    }
}

impl Default for Rack {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_rom_synth_at_a_time() {
        let mut s = Setup::default();
        s.choose(1, 4);
        s.choose(0, 8);
        assert_eq!((s.dev[0].sound, s.dev[1].sound, s.set()), (8, NONE, 5));
        s.choose(1, MT32);
        assert_eq!(s.codes(), ([3, 6, 4, 0], 3));
        assert_eq!((rom_set(3), rom_set(4), rom_set(19), rom_set(USB)), (None, Some(1), Some(16), None));
    }

    #[test]
    fn built_in_fm_makes_sound_and_mixer_pans() {
        std::thread::Builder::new()
            .stack_size(32 << 20)
            .spawn(|| {
                let mut r = Rack::new();
                r.gm = Some(Box::leak(Box::new(Gm5::new())));
                r.apply();
                r.setup.dev[0].pan = -100;
                for b in [0x90, 60, 110] {
                    r.feed(b);
                }
                let (mut l, mut rr) = ([0i32; 800], [0i32; 800]);
                for _ in 0..10 {
                    r.render(&mut l, &mut rr);
                }
                assert!(l.iter().any(|&x| x != 0) && rr.iter().all(|&x| x == 0));
                assert!(r.ready(0) && !r.ready(1) && r.peak[0] > 0);
            })
            .unwrap()
            .join()
            .unwrap();
    }
}
