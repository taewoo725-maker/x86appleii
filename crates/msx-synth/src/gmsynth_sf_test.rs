// made in Kim.T.W. 수정일 : 2026-11-28
// SoundFont(SF2) 방식 시험 — gmsynth.rs 의 `mod tests` 끝에 `include!` 된다 (FM 기준 시험의 `Scene`·`Rng`·`big_stack` 을 같이 씀).
//
// - `same_as_c_sf2_reference`: tools/gmsynth_ref/gmsynth_sf2_ref.c (원본 gmsynth.c 를 그대로 링크) 의 해시와 같다. 글꼴 파일은 저장소에 없다 —
//   환경 변수 X86MSX_MIDISOUND (기본 `<rust 폴더>/../local/MidiSound`) 의 SoundFont 폴더에서 읽고, 없거나 기준 파일을 만들 때 쓴 파일과 다르면 메시지만 찍고 통과한다.
// - 손으로 만든 작은 SF2 로 파싱·발생기·루프·엔벌로프·거르개·큰 파일 방식·망가진 파일 시험 (글꼴 파일 없이 항상 돈다).

use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

// ---------------------------------------------------------------- 글꼴 파일 찾기

fn midisound_dir() -> PathBuf {
    match std::env::var_os("X86MSX_MIDISOUND") {
        Some(v) if !v.is_empty() => PathBuf::from(v),
        _ => PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../local/MidiSound"),
    }
}

const SF_NAMES: [&str; 3] = ["TimGM6mb.sf2", "MT32.sf2", "Phoenix_MT-32.sf2"];

/// 글꼴 0·1·2 를 통째로 (한 번만 읽음). 없으면 None.
fn sf_file(f: usize) -> Option<&'static [u8]> {
    static FILES: [OnceLock<Option<&'static [u8]>>; 3] = [OnceLock::new(), OnceLock::new(), OnceLock::new()];
    *FILES[f].get_or_init(|| {
        let p = midisound_dir().join("SoundFont").join(SF_NAMES[f]);
        std::fs::read(p).ok().map(|v| &*Box::leak(v.into_boxed_slice()))
    })
}

/// 아주 큰 글꼴 (ColomboMT32.sf2) 의 위치: X86MSX_MIDISOUND_BIG, SoundFont 폴더, F:\MidiSound
fn big_path() -> Option<PathBuf> {
    let mut c: Vec<PathBuf> = Vec::new();
    if let Some(v) = std::env::var_os("X86MSX_MIDISOUND_BIG")
        && !v.is_empty()
    {
        c.push(PathBuf::from(v));
    }
    c.push(midisound_dir().join("SoundFont").join("ColomboMT32.sf2"));
    c.push(PathBuf::from("F:/MidiSound/SoundFont/ColomboMT32.sf2"));
    c.push(PathBuf::from("/mnt/f/MidiSound/SoundFont/ColomboMT32.sf2"));
    c.into_iter().find(|p| p.is_file())
}

static BIG_FILE: Mutex<Option<std::fs::File>> = Mutex::new(None);
static BIG_LEN: OnceLock<u32> = OnceLock::new();

fn big_open() -> bool {
    let mut g = BIG_FILE.lock().unwrap();
    if g.is_none() {
        let Some(p) = big_path() else { return false };
        let Ok(f) = std::fs::File::open(p) else { return false };
        let _ = BIG_LEN.set(f.metadata().map(|m| m.len() as u32).unwrap_or(0));
        *g = Some(f);
    }
    true
}

fn file_len(f: usize) -> u32 {
    if f < 3 { sf_file(f).map_or(0, |d| d.len() as u32) } else { *BIG_LEN.get().unwrap_or(&0) }
}

/// 큰 파일 방식 읽기 함수 (`ctx` = 글꼴 번호). 범위 밖은 -1.
fn rd_font(ctx: usize, off: u32, buf: &mut [u8]) -> i32 {
    if u64::from(off) + buf.len() as u64 > u64::from(file_len(ctx)) {
        return -1;
    }
    if ctx < 3 {
        buf.copy_from_slice(&sf_file(ctx).unwrap()[off as usize..off as usize + buf.len()]);
        return 0;
    }
    let mut g = BIG_FILE.lock().unwrap();
    let Some(f) = g.as_mut() else { return -1 };
    if f.seek(SeekFrom::Start(u64::from(off))).is_err() || f.read_exact(buf).is_err() {
        return -1;
    }
    0
}

fn pdta_size(f: usize) -> u32 {
    let mut h = [0u8; 12];
    let mut o = 12u64;
    while o + 12 <= u64::from(file_len(f)) {
        if rd_font(f, o as u32, &mut h) != 0 {
            return 0;
        }
        let sz = u32::from_le_bytes([h[4], h[5], h[6], h[7]]);
        if &h[0..4] == b"LIST" && &h[8..12] == b"pdta" {
            return sz;
        }
        o += 8 + u64::from(sz) + u64::from(sz & 1);
    }
    0
}

/// 파일 해시 (C `file_hash`): 작은 글꼴은 통째로, 큰 것은 고르게 256 곳 (4096 바이트씩)
fn font_hash(f: usize) -> u32 {
    let mut h = 2166136261u32;
    if f < 3 {
        for &b in sf_file(f).unwrap() {
            h = fnv(h, b);
        }
        return h;
    }
    let n = file_len(f);
    let mut b = [0u8; 4096];
    for k in 0..256u64 {
        let off = ((u64::from(n) - 4096) * k / 255) as u32;
        if rd_font(f, off, &mut b) != 0 {
            return 0;
        }
        for &x in b.iter() {
            h = fnv(h, x);
        }
    }
    h
}

// ---------------------------------------------------------------- 기준(C) 장면: gmsynth_sf2_ref.c 와 같은 순서

const MIB: u32 = 1 << 20;

struct SfScene {
    sc: Scene,
    f: [usize; 2],
    cap: [u32; 2],
    reload: bool,
}

impl SfScene {
    /// 칸 올리기: mode 0 = 메모리에 통째로, 1 = 큰 파일 방식 (풀 cap 바이트), 2 = 내리기
    fn load_slot(&mut self, slot: usize, f: usize, mode: i32, cap: u32) -> i32 {
        let rc = match mode {
            0 => self.sc.g.load_sf2(slot, sf_file(f).unwrap()),
            1 => {
                let pool: &'static mut [u8] = Box::leak(vec![0u8; cap as usize].into_boxed_slice());
                self.sc.g.load_sf2_stream(slot, rd_font, f, file_len(f), pool)
            }
            _ => {
                self.sc.g.unload_sf2(slot);
                100
            }
        };
        self.sc.st = fnv32(self.sc.st, rc as u32);
        self.sc.st = fnv32(self.sc.st, self.sc.g.sf2_presets(slot) as u32);
        rc
    }

    fn sf_action(&mut self, i: usize) {
        let k = self.sc.rn.next() % 14;
        if k == 0 {
            let t = self.sc.rn.next();
            self.sc.g.set_sf(i, ((t >> 3) & 1) as usize, t & 1 != 0);
        } else if k == 1 {
            self.sc.g.set_mode(i, GmMode::Sf2);
        } else if k == 2 && self.reload {
            let t = self.sc.rn.next();
            let s = (t & 1) as usize;
            if (t >> 1).is_multiple_of(3) {
                self.load_slot(s, self.f[s], 2, 0);
            } else {
                self.load_slot(s, self.f[s], if s == 1 { 1 } else { 0 }, self.cap[s]);
            }
        } else {
            self.sc.action(i);
        }
    }

    /// SoundFont 전용 훑기: GS NRPN 차단·공명·어택·디케이·릴리스, 긴 음(루프·끝·릴리스), 서스테인, 휨·높낮이 끝, 세기 끝
    fn sf_sweeps(&mut self) {
        const NL: [i32; 7] = [0x20, 0x21, 0x63, 0x64, 0x66, 0x08, 0x09];
        const VALS: [i32; 8] = [0, 20, 50, 64, 64, 90, 110, 127];
        let sc = &mut self.sc;
        for n in 0..28i32 {
            let i = (n % 5) as usize;
            let ch = n & 3;
            let l = NL[(n % 7) as usize];
            let v = VALS[((n * 3 + n / 7) % 8) as usize];
            let key = 48 + (n * 5) % 30;
            sc.cc(i, ch, 99, 1);
            sc.cc(i, ch, 98, l);
            sc.cc(i, ch, 6, v);
            sc.mb(i, 0xC0 | ch);
            sc.mb(i, (n * 13) % 128);
            sc.m3(i, 0x90 | ch, key, 100);
            sc.render_hash(i, 1500);
            sc.cc(i, ch, 99, 1);
            sc.cc(i, ch, 98, l);
            sc.cc(i, ch, 6, VALS[((n + 5) % 8) as usize]);
            sc.render_hash(i, 1500);
            sc.m3(i, 0x80 | ch, key, 0);
            sc.render_hash(i, 3000);
            sc.cc(i, ch, 99, 1);
            sc.cc(i, ch, 98, l);
            sc.cc(i, ch, 6, 64);
        }
        for n in 0..10i32 {
            let i = (n % 5) as usize;
            let part = if n & 3 != 0 { n & 3 } else { 1 };
            let ch = part - 1;
            sc.g.set_sf(i, (n & 1) as usize, true);
            sc.g.set_mode(i, GmMode::Sf2);
            sc.gs_dt1(i, 0x10 | part, 0x32 + (n % 5), 30 + n * 9);
            sc.mb(i, 0xC0 | ch);
            sc.mb(i, 40 + n * 4);
            sc.note_render(i, ch, 55 + n, 90, 2500);
        }
        const LP: [i32; 8] = [0, 19, 40, 48, 52, 80, 94, 118];
        for n in 0..8i32 {
            let i = (n % 5) as usize;
            sc.g.set_mode(i, GmMode::Sf2);
            sc.mb(i, 0xC0);
            sc.mb(i, LP[n as usize]);
            sc.m3(i, 0x90, 60, 100);
            for _ in 0..14 {
                sc.render_hash(i, 4000);
            }
            sc.m3(i, 0x80, 60, 0);
            for _ in 0..5 {
                sc.render_hash(i, 4000);
            }
        }
        for n in 0..4i32 {
            let i = (n % 5) as usize;
            sc.mb(i, 0xC0);
            sc.mb(i, 4 + n * 20);
            sc.cc(i, 0, 64, 127);
            sc.m3(i, 0x90, 62, 90);
            sc.render_hash(i, 800);
            sc.m3(i, 0x80, 62, 0);
            sc.render_hash(i, 4000);
            sc.cc(i, 0, 64, 0);
            sc.render_hash(i, 4000);
        }
        const KEYS: [i32; 8] = [0, 8, 24, 96, 108, 120, 127, 60];
        for n in 0..8i32 {
            let i = (n % 5) as usize;
            let vel = if n & 1 != 0 { 127 } else { 1 };
            sc.mb(i, 0xC0);
            sc.mb(i, (n * 17) % 128);
            if n & 2 != 0 {
                sc.m3(i, 0xE0, 127, 127);
            }
            if n & 4 != 0 {
                sc.cc(i, 0, 101, 0);
                sc.cc(i, 0, 100, 0);
                sc.cc(i, 0, 6, 24);
            }
            sc.m3(i, 0x90, KEYS[n as usize], vel);
            sc.render_hash(i, 600);
            sc.render_hash(i, 2400);
            sc.m3(i, 0xE0, 0, 0);
            sc.render_hash(i, 600);
            sc.m3(i, 0x80, KEYS[n as usize], 0);
            sc.render_hash(i, 1500);
            sc.m3(i, 0xE0, 0, 64);
            sc.cc(i, 0, 101, 0);
            sc.cc(i, 0, 100, 0);
            sc.cc(i, 0, 6, 2);
        }
        for n in 0..3i32 {
            let i = n as usize;
            sc.mb(i, 0xC0);
            sc.mb(i, 24 + n * 40);
            for q in 0..70i32 {
                sc.m3(i, 0x90, 40 + (q * 3) % 40, 60 + q % 60);
            }
            sc.render_hash(i, 1200);
            for _ in 0..10 {
                sc.m3(i, 0x90, 60, 100);
            }
            sc.render_hash(i, 1200);
            sc.cc(i, 0, 123, 0);
            sc.render_hash(i, 3000);
        }
    }
}

/// 장면 하나. (글꼴 번호, 방식, 풀 크기) 가 칸 0·1 의 설정, `reload` 는 무작위로 칸을 다시 올림·내림, `junk` 는 잘린·망가진 파일 시험을 앞에 붙임.
fn sf_scenario(seed: u32, f0: usize, m0: i32, c0: u32, f1: usize, m1: i32, c1: u32, reload: bool, junk: bool) -> String {
    let mut s = SfScene {
        sc: Scene { g: Box::new(Gm5::new()), rn: Rng(seed), bl: vec![0; 4096], br: vec![0; 4096], h: [2166136261; 5], peak: 0, st: 2166136261 },
        f: [f0, f1],
        cap: [c0, c1],
        reload,
    };
    if junk {
        let mut jb = [0u8; 64];
        for q in 0..64 {
            jb[q] = s.sc.rn.next() as u8;
        }
        let jb: &'static [u8] = Box::leak(jb.to_vec().into_boxed_slice());
        let d = sf_file(f0).unwrap();
        s.sc.st = fnv32(s.sc.st, s.sc.g.load_sf2(1, jb) as u32);
        s.sc.st = fnv32(s.sc.st, s.sc.g.load_sf2(1, &[]) as u32);
        const LENS: [usize; 9] = [0, 11, 12, 100, 5_000_000, 5_700_000, 5_800_000, 5_950_000, 5_969_000];
        for l in LENS {
            let l = l.min(d.len());
            s.sc.st = fnv32(s.sc.st, s.sc.g.load_sf2(1, &d[..l]) as u32);
        }
        s.sc.st = fnv32(s.sc.st, s.sc.g.sf2_presets(1) as u32);
        let pd = pdta_size(f0);
        let pool: &'static mut [u8] = Box::leak(vec![0u8; (pd + MIB - 16) as usize].into_boxed_slice());
        s.sc.st = fnv32(s.sc.st, s.sc.g.load_sf2_stream(0, rd_font, f0, file_len(f0), pool) as u32); // 풀 모자람
        let pool: &'static mut [u8] = Box::leak(vec![0u8; 8 << 20].into_boxed_slice());
        s.sc.st = fnv32(s.sc.st, s.sc.g.load_sf2_stream(0, rd_font, f0, 8, pool) as u32); // 파일 크기 모자람
        s.sc.st = fnv32(s.sc.st, (-1i32) as u32); // 읽기 함수 없음 (C 는 NULL, 여기선 못 만듦)
        s.sc.st = fnv32(s.sc.st, s.sc.g.sf2_presets(0) as u32);
        s.sc.g.unload_sf2(1);
    }
    s.load_slot(0, f0, m0, c0);
    s.load_slot(1, f1, m1, c1);
    let t = s.sc.rn.next();
    if t.is_multiple_of(4) {
        let rv = (s.sc.rn.next() % 201) as i32;
        let ch = (s.sc.rn.next() % 201) as i32;
        let ln = (s.sc.rn.next() % 201) as i32;
        s.sc.g.fx_set(rv, ch, ln);
    }
    for i in 0..5 {
        let t = s.sc.rn.next();
        s.sc.g.set_sf(i, ((t >> 2) & 1) as usize, t & 1 != 0);
        if !(t >> 3).is_multiple_of(6) {
            s.sc.g.set_mode(i, GmMode::Sf2);
        }
    }
    let steps = 60 + s.sc.rn.next() % 60;
    for _ in 0..steps {
        let i = (s.sc.rn.next() % 5) as usize;
        s.sf_action(i);
        let t = s.sc.rn.next();
        let j = if t & 1 != 0 { i } else { ((t >> 1) % 5) as usize };
        let n = BLOCKS[((t >> 4) % 10) as usize];
        s.sc.render_hash(j, n);
    }
    for i in 0..5 {
        s.sc.g.set_mode(i, GmMode::Sf2);
    }
    for p in 0..128i32 {
        let i = (p % 5) as usize;
        let ch = if p & 1 != 0 { 3 } else { 0 };
        let key = 36 + (p * 7) % 48;
        let vel = 40 + (p * 5) % 88;
        if p % 5 == 3 {
            s.sc.cc(i, ch, 0, 1 + (p >> 3) % 20);
        }
        s.sc.mb(i, 0xC0 | ch);
        s.sc.mb(i, p);
        s.sc.m3(i, 0x90 | ch, key, vel);
        s.sc.render_hash(i, 150 + (p % 4) as usize * 100);
        s.sc.m3(i, 0x80 | ch, key, 0);
        s.sc.render_hash(i, 100);
        if p % 5 == 3 {
            s.sc.cc(i, ch, 0, 0);
        }
    }
    const DPROG: [i32; 12] = [0, 8, 16, 24, 25, 26, 32, 40, 48, 56, 127, 5];
    for key in 27..=87i32 {
        let i = (key % 5) as usize;
        if key % 5 == 0 {
            s.sc.mb(i, 0xC9);
            s.sc.mb(i, DPROG[((key / 5) % 12) as usize]);
        }
        s.sc.m3(i, 0x99, key, 20 + (key * 3) % 108);
        s.sc.render_hash(i, 200);
    }
    s.sf_sweeps();
    s.sc.sweeps();
    for i in 0..5 {
        s.sc.cc(i, 0, 123, 0);
        s.sc.cc(i, 9, 123, 0);
        s.sc.render_hash(i, 2048);
    }
    s.sc.line(seed)
}

/// 장면 목록 (gmsynth_sf2_ref.c `main` 과 같음): (seed, 큰 글꼴 장면인가, 장면)
fn sf_scenario_by_seed(seed: u32) -> String {
    let pd0 = pdta_size(0);
    let pd1 = pdta_size(1);
    let pd2 = pdta_size(2);
    if seed <= 40 {
        match seed % 8 {
            5 | 6 => sf_scenario(seed, 0, 0, 0, 0, 1, pd0 + MIB + 300_000, false, false),
            7 => sf_scenario(seed, 0, 1, pd0 + MIB + 150_000, 0, 1, pd0 + 2 * MIB, false, false),
            _ => sf_scenario(seed, 0, 0, 0, 0, 0, 0, false, false),
        }
    } else {
        match seed {
            41 => sf_scenario(seed, 1, 0, 0, 2, 1, pd2 + MIB + 300_000, false, false),
            42 => sf_scenario(seed, 2, 1, pd2 + MIB + 100_000, 0, 0, 0, false, false),
            43 => sf_scenario(seed, 0, 0, 0, 0, 1, pd0 + MIB + 200_000, true, false),
            44 => sf_scenario(seed, 0, 0, 0, 1, 1, pd1 + MIB + 250_000, true, true),
            45 => sf_scenario(seed, 0, 1, pd0 + MIB, 1, 1, pd1 + MIB + 16, false, false),
            101 => format!("big {}", sf_scenario(seed, 3, 1, 10 * MIB, 3, 1, 12 * MIB, false, false)),
            _ => format!("big {}", sf_scenario(seed, 3, 1, 9 * MIB, 3, 2, 0, false, false)),
        }
    }
}

/// 장면들을 여러 스레드에 나눠 돌림 (디버그 빌드에서 느려서)
fn run_scenarios(seeds: &[u32], want: &[&str]) -> Vec<(u32, String)> {
    let next = std::sync::atomic::AtomicUsize::new(0);
    let stop = std::sync::atomic::AtomicBool::new(false);
    let want_for = |seed: u32| want.iter().find(|l| l.strip_prefix("big ").unwrap_or(l).split(' ').next() == Some(&seed.to_string())).copied();
    let out: Mutex<Vec<(usize, u32, String)>> = Mutex::new(Vec::new());
    let nt = std::thread::available_parallelism().map_or(4, |n| n.get()).clamp(1, 12);
    std::thread::scope(|s| {
        for _ in 0..nt {
            std::thread::Builder::new()
                .stack_size(64 << 20)
                .spawn_scoped(s, || {
                    loop {
                        let k = next.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                        if k >= seeds.len() || stop.load(std::sync::atomic::Ordering::SeqCst) {
                            break;
                        }
                        let line = sf_scenario_by_seed(seeds[k]);
                        if want_for(seeds[k]) != Some(line.as_str()) {
                            stop.store(true, std::sync::atomic::Ordering::SeqCst); // 하나라도 다르면 나머지는 돌리지 않음 (변이 시험 속도)
                        }
                        out.lock().unwrap().push((k, seeds[k], line));
                    }
                })
                .unwrap();
        }
    });
    let mut v = out.into_inner().unwrap();
    v.sort_by_key(|x| x.0);
    v.into_iter().map(|x| (x.1, x.2)).collect()
}

/// 9.0.23 gmsynth.c 의 SoundFont 방식으로 만든 기준(`tools/gmsynth_ref/gmsynth_sf2_ref.c`)과 무작위 장면 45가지(+ 큰 글꼴 장면)의 표본·상태 해시가 같다.
/// 글꼴 파일이 없거나 기준을 만들 때 쓴 것과 다르면 건너뜀.
#[test]
fn same_as_c_sf2_reference() {
    let expected = include_str!("../testdata/gmsynth_sf2_ref_expected.txt");
    let mut heads: Vec<(String, u32, u32)> = Vec::new();
    let mut lines: Vec<&str> = Vec::new();
    for l in expected.lines() {
        if let Some(h) = l.strip_prefix("# ") {
            let p: Vec<&str> = h.split(' ').collect();
            heads.push((p[0].to_string(), p[1].parse().unwrap(), u32::from_str_radix(p[2], 16).unwrap()));
        } else if !l.is_empty() {
            lines.push(l);
        }
    }
    for (f, name) in SF_NAMES.iter().enumerate() {
        let Some(h) = heads.iter().find(|h| h.0 == *name) else {
            eprintln!("same_as_c_sf2_reference: skipped (no baseline for {name})");
            return;
        };
        let Some(d) = sf_file(f) else {
            eprintln!("same_as_c_sf2_reference: skipped ({} not found under {})", name, midisound_dir().display());
            return;
        };
        if d.len() as u32 != h.1 || font_hash(f) != h.2 {
            eprintln!("same_as_c_sf2_reference: skipped ({name} differs from the file the baseline was made with)");
            return;
        }
    }
    // 경계 칸(큰 파일 방식·칸 1·다시 올리기)이 있는 장면을 먼저
    let mut seeds: Vec<u32> = vec![5, 7, 41, 42, 43, 44, 45, 1, 2, 3, 4, 6];
    seeds.extend(8..=40);
    let big = heads.iter().find(|h| h.0 == "ColomboMT32.sf2").is_some_and(|h| big_open() && file_len(3) == h.1 && font_hash(3) == h.2);
    if big {
        seeds.extend([101, 102]);
    } else {
        eprintln!("same_as_c_sf2_reference: big-SoundFont scenes skipped (ColomboMT32.sf2 not found or differs)");
    }
    let want: Vec<&str> = lines.iter().copied().filter(|l| big || !l.starts_with("big ")).collect();
    assert_eq!(want.len(), seeds.len());
    let got = run_scenarios(&seeds, &want);
    for (seed, g) in &got {
        let w = want.iter().find(|l| l.strip_prefix("big ").unwrap_or(l).split(' ').next() == Some(&seed.to_string())).unwrap();
        assert_eq!(g, w, "scene seed {seed}");
    }
    assert_eq!(got.len(), seeds.len());
}

include!("gmsynth_sf_unit_test.rs");
