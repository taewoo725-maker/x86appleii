// made in Kim.T.W. 수정일 : 2026-12-28
//! 설정 ▸ 사운드 ▸ 믹서: X86MSX 의 믹서 창([`a2_midiwin::mixwin`])과 채널(스피커·Mockingboard·MIDI) 섞기.

use crate::front::win_key;
use crate::keys::Key;
use a2_midiwin::font::SMALL;
use a2_midiwin::mixwin::{MixEvent, MixerWin};
use a2_midiwin::overlay::Canvas;
use a2_midiwin::shim::mix::{self, Ch, Mixer};
use a2_shell::config::Config;
use hal::BspToken;

const CH: usize = Ch::N;

/// 설정 → 창이 쓰는 믹서 값
fn mixer(cfg: &Config) -> Mixer {
    Mixer { vol: cfg.mix_vol, mute: cfg.mix_mute, pan: cfg.mix_pan, master: cfg.volume, master_mute: cfg.muted, spk: cfg.spk_fix, ..Mixer::defaults() }
}

fn store(cfg: &mut Config, m: &Mixer) {
    (cfg.mix_vol, cfg.mix_mute, cfg.mix_pan) = (m.vol, m.mute, m.pan);
    (cfg.volume, cfg.muted, cfg.spk_fix) = (m.master, m.master_mute, m.spk);
}

/// 채널의 (왼쪽, 오른쪽) 배수 (%)
fn gains(cfg: &Config, ch: Ch) -> (i32, i32) {
    let i = ch as usize;
    let g = if cfg.mix_mute[i] { 0 } else { i32::from(cfg.mix_vol[i]) };
    let p = if ch.pan_ok() { i32::from(cfg.mix_pan[i]).clamp(-100, 100) } else { 0 };
    (g * (100 - p.max(0)) / 100, g * (100 + p.min(0)) / 100)
}

/// 한 프레임의 섞인 소리와 채널마다의 최대 진폭
pub struct Bus {
    l: [i16; 2048],
    r: [i16; 2048],
    n: usize,
    peak: [u16; CH],
    top: u32,
}

impl Bus {
    pub const fn new() -> Self {
        Self { l: [0; 2048], r: [0; 2048], n: 0, peak: [0; CH], top: 0 }
    }

    /// 스피커·Mockingboard(모노)와 MIDI 음원(좌우, 없으면 빈 조각)을 섞는다
    pub fn blend(&mut self, cfg: &Config, card: bool, spk: &[i16], mb: &[i16], midi: (&[i32], &[i32])) {
        self.n = spk.len().min(self.l.len());
        let mut g = Ch::ALL.map(|c| gains(cfg, c));
        // 카드 없는 전면창 재생기는 믹서에 MIDI 채널이 없다: 창의 GAIN 만 따른다
        if !card {
            g[Ch::Midi as usize] = (100, 100);
        }
        // 계기는 (최대 − 최소) / 2: 조용한 스피커는 0 이 아닌 값에 머물러 있다
        let mut span = [(i32::MAX, i32::MIN); CH + 1];
        let take = |s: &mut (i32, i32), v: i32| *s = (s.0.min(v), s.1.max(v));
        for i in 0..self.n {
            // 음원의 표본 수는 지난 프레임과 한둘 다를 수 있다
            let at = |s: &[i32]| s.get(i).or(s.last()).copied().unwrap_or(0);
            let mono = [i32::from(spk[i]), i32::from(mb.get(i).copied().unwrap_or(0))];
            let src = [(mono[0], mono[0]), (mono[1], mono[1]), (at(midi.0), at(midi.1))];
            let (mut l, mut r) = (0i32, 0i32);
            for (c, (&(a, b), &(gl, gr))) in src.iter().zip(&g).enumerate() {
                let (a, b) = (a.saturating_mul(gl) / 100, b.saturating_mul(gr) / 100);
                take(&mut span[c], a);
                take(&mut span[c], b);
                (l, r) = (l.saturating_add(a), r.saturating_add(b));
            }
            (self.l[i], self.r[i]) = (l.clamp(-32768, 32767) as i16, r.clamp(-32768, 32767) as i16);
            take(&mut span[CH], l);
            take(&mut span[CH], r);
        }
        let size = |(lo, hi): (i32, i32)| (i64::from(hi) - i64::from(lo)).max(0) as u64 / 2;
        self.peak = core::array::from_fn(|c| size(span[c]).min(65535) as u16);
        self.top = size(span[CH]).min(65535) as u32;
    }

    pub fn out(&self) -> (&[i16], &[i16]) {
        (&self.l[..self.n], &self.r[..self.n])
    }
}

pub struct MixCtl {
    win: Option<&'static mut MixerWin>,
    open: bool,
    note: &'static str,
}

/// 키의 결과
pub enum Done {
    Stay,
    /// "설정 저장"
    Save,
}

impl MixCtl {
    pub const fn new() -> Self {
        Self { win: None, open: false, note: "" }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    /// `present` = 지금 기기에 있는 채널 ([`Ch::ALL`] 차례), `gs` = IIgs
    pub fn open(&mut self, t: &BspToken, present: [bool; CH], gs: bool) {
        mix::GS.store(gs, core::sync::atomic::Ordering::Relaxed);
        let has = |c: Ch| present[c as usize];
        if self.win.is_none() {
            let mem = hal::uefi::alloc_pages(t, core::mem::size_of::<MixerWin>() + 4096, false);
            self.win = mem.and_then(|m| hal::place::place(m, MixerWin::new(has)).ok());
        }
        if let Some(w) = self.win.as_mut() {
            **w = MixerWin::new(has);
            (self.open, self.note) = (true, "");
        }
    }

    pub fn close(&mut self) {
        self.open = false;
    }

    pub fn saved(&mut self, ok: bool) {
        self.note = if ok { "설정을 저장했습니다" } else { "설정 저장 실패" };
    }

    pub fn key(&mut self, k: Key, cfg: &mut Config) -> Done {
        let (Some(key), Some(w)) = (win_key(k), self.win.as_mut()) else { return Done::Stay };
        let mut m = mixer(cfg);
        match w.key(key, &mut m) {
            MixEvent::Changed => store(cfg, &m),
            MixEvent::Close => self.open = false,
            MixEvent::Save => return Done::Save,
            MixEvent::None | MixEvent::Detail => {}
        }
        Done::Stay
    }

    pub fn draw(&mut self, px: &mut [u32], w: usize, h: usize, cfg: &Config, bus: &Bus) {
        let Some(win) = self.win.as_mut() else { return };
        let master = if cfg.muted { 0 } else { bus.top.saturating_mul(u32::from(cfg.volume)) / 100 };
        win.feed(&bus.peak, master);
        let mut c = Canvas { buf: px, w: w as u32, h: h as u32, bgr: true };
        win.draw(&mut c, &SMALL, 1, &mixer(cfg), self.note);
    }
}
