// made in Kim.T.W. 수정일 : 2026-12-27
//! 속성 창이 쓰는 X86MSX 본체의 형만 (원본에서 뽑음)

pub mod msx {
/// 설정 창 소리 탭에서 켜고 끄는 MSX 포트 음원 (9.0.23 `snd_sws` 차례)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SndDev {
    Moon,
    DualPsg,
    Joyrex,
    Makoto,
    MsxMusic,
    MsxAudio,
}

impl SndDev {
    pub const ALL: [SndDev; 6] = [SndDev::Moon, SndDev::DualPsg, SndDev::Joyrex, SndDev::Makoto, SndDev::MsxMusic, SndDev::MsxAudio];

    /// 이 음원의 믹서 채널
    pub const fn ch(self) -> Ch {
        match self {
            SndDev::Moon => Ch::Ms,
            SndDev::DualPsg => Ch::Dual,
            SndDev::Joyrex => Ch::Joyrex,
            SndDev::Makoto => Ch::Mk,
            SndDev::MsxMusic => Ch::Mm,
            SndDev::MsxAudio => Ch::Ma,
        }
    }
}

/// 공간 음향과 MT-32 소리 설정 (9.0.23 `fx_on`·`fx_rev`·`fx_cho`·`fx_len`·`mt_real`·`mt_rev` 와 `fx_apply`)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MidiFx {
    /// 공간 음향 켜기 (끄면 세기를 모두 100 = 곡 그대로로)
    pub on: bool,
    /// 리버브 세기·코러스 세기·잔향 길이 % (0~200, 100 = 곡 그대로)
    pub rev: i32,
    pub cho: i32,
    pub len: i32,
    /// MT-32 실기 DAC 소리 (구형 MT-32·BlueRidge = 1세대, 그 밖 = 2세대) — 끄면 깨끗하게
    pub real: bool,
    /// MT-32 시작 리버브 (0 롬 기본 · 1 룸 · 2 홀 · 3 플레이트 · 4 탭딜레이)
    pub mt_rev: u8,
}

impl MidiFx {
    /// 9.0.23 시작값 (`fx_on` = 1, 세기 100, 실기 소리 끔, 리버브 곡대로)
    pub const DEFAULT: MidiFx = MidiFx { on: true, rev: 100, cho: 100, len: 100, real: false, mt_rev: 0 };

    /// 값을 범위 안으로 (9.0.23 설정 표 `OPT_CLAMP` 0~200, 리버브 방식 0~4)
    pub fn clamped(mut self) -> Self {
        self.rev = self.rev.clamp(0, 200);
        self.cho = self.cho.clamp(0, 200);
        self.len = self.len.clamp(0, 200);
        self.mt_rev = self.mt_rev.min(4);
        self
    }
}

impl Default for MidiFx {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// 믹서 채널 — 9.0.23 `msx_ch_info` 중 R 에 있는 음원만(차례도 그 표대로, 키 클릭은 끝). 설정 파일 키 = [`Ch::key`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ch {
    Psg,
    Scc,
    Mm,
    Pcm,
    Ma,
    /// 둘째 MSX-AUDIO (자리 1, 슬레이브 C2h·C3h — 2026-11-28 카트리지 하나 = 채널 하나, 9.0.23 에 없음)
    Ma2,
    Ms,
    /// Makoto — YM2608 칩 하나라 FM·ADPCM·리듬·SSG 가 이 한 채널 (9.0.23 은 SSG 를 MAKSSG 로 따로 뺐음, 2026-11-28 합침)
    Mk,
    Sfg,
    /// Yamanooto 카트리지 — SCC-I 와 보조 PSG(포트 10h~12h)가 한 카트리지라 이 한 채널 (2026-11-28, 9.0.23 은 SCC·PSG2 로 나눴음)
    Yamanooto,
    /// MFR SCC+ 카트리지 — SCC-I 와 내장 PSG(포트 10h~12h)가 이 한 채널 (2026-11-28, 9.0.23 은 SCC·PSG2 로 나눴음)
    Mfr,
    Joyrex,
    Dual,
    /// X86 Multimedia 소리 (MP3, 9.0.23 `MSX_CH_MMX` — turbo R PCM 과 따로)
    Mmx,
    /// FM Towns 음원 (YM2612 + RF5C68, 9.0.23 `MSX_CH_FMT`)
    Fmt,
    /// HRA! Y8960 카트리지 — 안의 음원 모두(카트리지의 믹서가 좌우·음량을 정함)
    Y8960,
    /// 소프트웨어 MIDI 음원(GM FM 방식, 9.0.23 `MSX_CH_MIDI`)
    Midi,
    Key,
}

impl Ch {
    pub const N: usize = 18;
    pub const ALL: [Ch; Ch::N] = [Ch::Psg, Ch::Scc, Ch::Mm, Ch::Pcm, Ch::Ma, Ch::Ma2, Ch::Ms, Ch::Mk, Ch::Sfg, Ch::Yamanooto, Ch::Mfr, Ch::Joyrex, Ch::Dual, Ch::Mmx, Ch::Fmt, Ch::Y8960, Ch::Midi, Ch::Key];

    /// 믹서에서 좌우 팬을 쓸 수 있는 채널인가 (9.0.23 `msx_ch_info[].pan_ok` — 키 클릭 KBD 만 안 됨)
    pub const fn pan_ok(self) -> bool {
        !matches!(self, Ch::Key)
    }

    /// 설정 파일 키 (9.0.23 `msx_ch_info[].key` — `Mix<키>`·`Mute<키>`)
    pub const fn key(self) -> &'static str {
        match self {
            Ch::Psg => "PSG",
            Ch::Scc => "SCC",
            Ch::Mm => "M-M",
            Ch::Pcm => "PCM",
            Ch::Ma => "M-A",
            Ch::Ma2 => "M-A2",
            Ch::Ms => "M-S",
            Ch::Mk => "MAKOTO",
            Ch::Sfg => "OPP",
            Ch::Yamanooto => "YAMANOOTO", // 9.0.23 의 PSG2·MAKSSG 키는 읽지도 쓰지도 않음 (카트리지 하나 = 채널 하나)
            Ch::Mfr => "MFRSCC",
            Ch::Joyrex => "JOYREX",
            Ch::Dual => "DUALPSG",
            Ch::Mmx => "MMX",
            Ch::Fmt => "FMTOWNS",
            Ch::Y8960 => "Y8960",
            Ch::Midi => "MIDI",
            Ch::Key => "KBD",
        }
    }

    /// 긴 이름 (9.0.23 `msx_ch_info[]` 설명 줄)
    pub const fn name(self) -> &'static str {
        match self {
            Ch::Psg => "PSG (AY-3-8910)",
            Ch::Scc => "SCC (Konami)",
            Ch::Mm => "MSX-MUSIC (YM2413)",
            Ch::Pcm => "PCM (Turbo R)",
            Ch::Ma => "MSX-AUDIO (Y8950)",
            Ch::Ma2 => "MSX-AUDIO 2 (Y8950, C2h)",
            Ch::Ms => "MoonSound (YMF278B)",
            Ch::Mk => "Makoto (YM2608 FM/ADPCM/SSG)",
            Ch::Sfg => "SFG (YM2151/YM2164)",
            Ch::Yamanooto => "Yamanooto (SCC-I + PSG)",
            Ch::Mfr => "MegaFlashROM SCC+ (SCC-I + PSG)",
            Ch::Joyrex => "Joyrex PSG (SN76489)",
            Ch::Dual => "Dual MSX PSG (AY-3-8910/YM2149)",
            Ch::Mmx => "X86 Multimedia (MP3/MP4 sound)",
            Ch::Fmt => "FM Towns (YM2612 + RF5C68)",
            Ch::Y8960 => "Y8960 (SSG/OPLL/OPL2/OPM/SCC)",
            Ch::Midi => "MIDI (software GM synth)",
            Ch::Key => "KBD (Key Click)",
        }
    }
}

/// 지금 소리를 내는 소프트웨어 MIDI 음원 (`Msx::midi_engine`)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MidiEngine {
    /// 없음·끔
    None,
    /// FM 또는 SoundFont (`gmsynth` GT 인스턴스)
    Gm,
    Mt32,
    Sc55,
}
}

pub mod fx {
/// 화면 소스 가짓수 (9.0.23 `VSRC_N + 3`: 자동 + VDP·V9990 + 겹치기·나란히)
pub const VSRC_N: u8 = 5;

/// 9.0.23 `ini_long`: 숫자가 없으면 0 (앞의 공백·부호 허용, 뒤의 글자는 무시)
fn long(v: &str) -> i64 {
    let t = v.trim_start();
    let (neg, d) = match t.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, t.strip_prefix('+').unwrap_or(t)),
    };
    let n = d.bytes().take_while(u8::is_ascii_digit).count();
    let x = d[..n.min(18)].parse::<i64>().unwrap_or(0);
    if neg { -x } else { x }
}

/// 9.0.23 `OPT_RANGE`: 범위 밖이면 `bad`
fn range(v: &str, lo: i64, hi: i64, bad: i64) -> i64 {
    let x = long(v);
    if (lo..=hi).contains(&x) { x } else { bad }
}

/// 모니터 에뮬레이션 종류 수 (9.0.23 `MON_EMU_N`)
pub const MON_EMU_N: u8 = 8;

/// 화면 설정 값 (9.0.23 `monitor_kind`·`scanlines`·`mon_emu`·`fx_*`·`aspect_mode`·`vid_*`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Video {
    pub monitor: u8,
    pub scanlines: u8,
    pub mon_emu: u8,
    pub blur: u8,
    pub glow: u8,
    pub noise: u8,
    pub aspect: u8,
    pub bright: i8,
    pub contrast: u8,
    pub satur: u8,
    pub gamma: u8,
    /// 스캔라인을 껐다 켤 때 돌아갈 세기 (9.0.23 `scan_last`, 처음 40)
    pub scan_last: u8,
    /// 화면 소스 (9.0.23 `VideoSource` = `vsrc_pref + 1`): 0 자동 · 1 MSX(VDP) · 2 V9990 · 3 겹치기(V9990 을 MSX 위에 50 %) · 4 나란히 — 3·4 는 Gfx9000 이 꽂혀 있을 때만
    pub vsrc: u8,
}

impl Default for Video {
    fn default() -> Self {
        Self {
            monitor: 0,
            scanlines: 0,
            mon_emu: 0,
            blur: 0,
            glow: 0,
            noise: 0,
            aspect: 0,
            bright: 0,
            contrast: 100,
            satur: 100,
            gamma: 100,
            scan_last: 40,
            vsrc: 0,
        }
    }
}

impl Video {
    /// 설정 파일 값을 얹는다 (없는 키는 기본값).
    pub fn from_cfg(c: &VideoCfg) -> Self {
        let d = Self::default();
        let scanlines = c.scanlines.unwrap_or(d.scanlines);
        Self {
            monitor: c.monitor.unwrap_or(d.monitor),
            scanlines,
            mon_emu: c.mon_emu.unwrap_or(d.mon_emu),
            blur: c.blur.unwrap_or(d.blur),
            glow: c.glow.unwrap_or(d.glow),
            noise: c.noise.unwrap_or(d.noise),
            aspect: c.aspect.unwrap_or(d.aspect),
            bright: c.bright.unwrap_or(d.bright),
            contrast: c.contrast.unwrap_or(d.contrast),
            satur: c.satur.unwrap_or(d.satur),
            gamma: c.gamma.unwrap_or(d.gamma),
            scan_last: if scanlines != 0 {
                scanlines
            } else {
                d.scan_last
            },
            vsrc: d.vsrc, // 화면 소스는 고르는 칸이 없어 늘 자동 (2026-12-22) — 저장돼 있던 `VideoSource` 는 따르지 않음
        }
    }

    /// 지금 값을 설정 파일 모음으로 (저장용 — 모두 `Some`).
    pub fn to_cfg(&self, icons_always: bool) -> VideoCfg {
        VideoCfg {
            monitor: Some(self.monitor),
            scanlines: Some(self.scanlines),
            mon_emu: Some(self.mon_emu),
            blur: Some(self.blur),
            glow: Some(self.glow),
            noise: Some(self.noise),
            aspect: Some(self.aspect),
            bright: Some(self.bright),
            contrast: Some(self.contrast),
            satur: Some(self.satur),
            gamma: Some(self.gamma),
            icons_always: Some(icons_always),
            vsrc: Some(self.vsrc),
        }
    }

    /// 밝기·대비·채도·감마가 모두 기본인가 (9.0.23 `video_adjust` 첫 줄)
    pub fn adjust_off(&self) -> bool {
        self.bright == 0 && self.contrast == 100 && self.satur == 100 && self.gamma == 100
    }

    /// 화면 조절을 기본으로 (9.0.23 `A_VIDEO_RESET`)
    pub fn reset_adjust(&mut self) {
        self.bright = 0;
        self.contrast = 100;
        self.satur = 100;
        self.gamma = 100;
    }

    /// 스캔라인 켜기/끄기 (9.0.23 `A_SCANLINE_TOGGLE`)
    pub fn toggle_scanlines(&mut self) {
        self.scanlines = if self.scanlines != 0 {
            0
        } else {
            self.scan_last
        };
        if self.scanlines != 0 {
            self.scan_last = self.scanlines;
        }
    }

    /// 에뮬레이션 그림(번짐·잔상·잡음·모니터 흉내)을 쓰는가 (9.0.23 `emu_on`)
    pub fn emu_on(&self) -> bool {
        self.mon_emu != 0 || self.blur != 0 || self.glow != 0 || self.noise != 0
    }
}

/// 설정 파일에서 읽은 화면 설정 (없으면 `None` = 기본값을 씀).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct VideoCfg {
    pub monitor: Option<u8>,
    pub scanlines: Option<u8>,
    pub mon_emu: Option<u8>,
    pub blur: Option<u8>,
    pub glow: Option<u8>,
    pub noise: Option<u8>,
    pub aspect: Option<u8>,
    pub bright: Option<i8>,
    pub contrast: Option<u8>,
    pub satur: Option<u8>,
    pub gamma: Option<u8>,
    pub icons_always: Option<bool>,
    pub vsrc: Option<u8>,
}

impl VideoCfg {
    pub const fn new() -> Self {
        Self {
            monitor: None,
            scanlines: None,
            mon_emu: None,
            blur: None,
            glow: None,
            noise: None,
            aspect: None,
            bright: None,
            contrast: None,
            satur: None,
            gamma: None,
            icons_always: None,
            vsrc: None,
        }
    }

    /// 키 하나를 읽는다. 이 모음의 키였으면 `true`.
    pub fn parse_key(&mut self, k: &str, v: &str) -> bool {
        match k {
            "Monitor" => self.monitor = Some((long(v) & 3) as u8),
            "Scanlines" => {
                let x = long(v);
                self.scanlines = Some(if x == 1 { 100 } else { x.clamp(0, 100) as u8 }); // 3.2.9 까지 1 = 켬
            }
            "MonitorEmu2" => self.mon_emu = Some(range(v, 0, i64::from(MON_EMU_N) - 1, 0) as u8),
            "MonitorEmu" => {
                // 3.2.10 까지: 없음·LED·RGB·OLD·Scale2x·Hq2x → 지금 목록
                const OLD: [u8; 6] = [0, 1, 1, 5, 6, 7];
                let x = long(v);
                self.mon_emu = Some(if (0..=5).contains(&x) {
                    OLD[x as usize]
                } else {
                    0
                });
            }
            "FxBlur" => self.blur = Some(long(v).clamp(0, 100) as u8),
            "FxGlow" => self.glow = Some(long(v).clamp(0, 100) as u8),
            "FxNoise" => self.noise = Some(long(v).clamp(0, 100) as u8),
            "Aspect" => self.aspect = Some(range(v, 0, 2, 0) as u8),
            "Bright" => self.bright = Some(range(v, -50, 50, 0) as i8),
            "Contrast" => self.contrast = Some(range(v, 50, 150, 100) as u8),
            "Satur" => self.satur = Some(range(v, 0, 200, 100) as u8),
            "Gamma" => self.gamma = Some(range(v, 50, 200, 100) as u8),
            "IconsAlways" => self.icons_always = Some(long(v) != 0),
            // 9.0.23: 1~VSRC_N+2 밖은 자동(-1 → 저장 값 0)
            "VideoSource" => self.vsrc = Some(range(v, 0, i64::from(VSRC_N) - 1, 0) as u8),
            _ => return false,
        }
        true
    }

    /// 쓸 줄 모두를 `f(키, 값)` 으로 넘긴다 (값이 `Some` 인 것만). `f` 가 `None` 을 돌려주면 거기서 멈추고 `None`.
    pub fn lines(&self, mut f: impl FnMut(&str, &str) -> Option<()>) -> Option<()> {
        fn num(n: i32, nb: &mut [u8; 12]) -> &str {
            let mut i = nb.len();
            let mut v = n.unsigned_abs();
            loop {
                i -= 1;
                nb[i] = b'0' + (v % 10) as u8;
                v /= 10;
                if v == 0 {
                    break;
                }
            }
            if n < 0 {
                i -= 1;
                nb[i] = b'-';
            }
            core::str::from_utf8(&nb[i..]).unwrap_or("0")
        }
        macro_rules! put {
            ($key:expr, $val:expr) => {
                if let Some(x) = $val {
                    let mut nb = [0u8; 12];
                    f($key, num(i32::from(x), &mut nb))?;
                }
            };
        }
        put!("Monitor", self.monitor);
        put!("Scanlines", self.scanlines);
        put!("MonitorEmu2", self.mon_emu);
        put!("FxBlur", self.blur);
        put!("FxGlow", self.glow);
        put!("FxNoise", self.noise);
        put!("Aspect", self.aspect);
        put!("Bright", self.bright);
        put!("Contrast", self.contrast);
        put!("Satur", self.satur);
        put!("Gamma", self.gamma);
        if let Some(b) = self.icons_always {
            f("IconsAlways", if b { "1" } else { "0" })?;
        }
        put!("VideoSource", self.vsrc);
        Some(())
    }
}
}

/// 창을 여는 동작 (속성 창이 쓰는 것만)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    PropsEmu,
    PropsVideo,
    PropsEffects,
    PropsSound,
    PropsOutput,
    PropsMidi,
    MidiMix,
    PropsMix,
    PropsKb,
    NetWifi,
    NetWired,
}

/// 소리 믹서의 채널 — Apple II 의 소리 (모양은 X86MSX 그대로)
pub mod mix {
    /// 지금 기종이 IIgs 인가 (첫 채널의 이름)
    pub static GS: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Ch {
        /// 내장 스피커
        Key,
        /// Mockingboard (AY)
        Psg,
        Midi,
    }

    impl Ch {
        pub const N: usize = 3;
        pub const ALL: [Ch; Ch::N] = [Ch::Key, Ch::Psg, Ch::Midi];
        /// 좌우를 옮길 수 있는가 (스피커는 X86MSX 의 키 클릭처럼 가운데)
        pub const fn pan_ok(self) -> bool {
            !matches!(self, Ch::Key)
        }
        pub fn name(self) -> &'static str {
            match self {
                // IIgs 는 자체 사운드 칩 소리가 이 채널로 나온다
                Ch::Key if GS.load(core::sync::atomic::Ordering::Relaxed) => "IIgs 사운드",
                Ch::Key => "스피커",
                Ch::Psg => "Mockingboard",
                Ch::Midi => "MIDI",
            }
        }
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct Mixer {
        pub vol: [u8; Ch::N],
        pub mute: [bool; Ch::N],
        pub pan: [i8; Ch::N],
        pub master: u8,
        pub master_mute: bool,
        pub stereo: bool,
        pub psg2_mute: bool,
        pub spk: u8,
    }

    impl Mixer {
        pub const fn defaults() -> Self {
            Self { vol: [100; Ch::N], mute: [false; Ch::N], pan: [0; Ch::N], master: 70, master_mute: false, stereo: true, psg2_mute: false, spk: 0 }
        }
    }
}
