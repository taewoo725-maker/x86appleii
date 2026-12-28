// made in Kim.T.W. 수정일 : 2026-12-12
//! 원본 mt32emu(tools/mt32_ref 가 만든 `testdata/mt32_ref_expected.txt`) 와의 비트 단위 비교.
//!
//! ROM 은 저작권 때문에 저장소에 없다. `X86MSX_MIDISOUND`(기본 `<저장소>/local/MidiSound`) 아래 `MT32/` 에서 찾고, 없으면
//! 알리고 건너뛴다. 시나리오는 `testdata/mt32_scenarios.txt` (C 쪽과 같은 파일), 기준 해시는 `testdata/mt32_ref_expected.txt`.

use super::*;
use std::fmt::Write as _;

struct RomSet {
    name: &'static str,
    ctrl: &'static str,
    pcm: &'static str,
}

const ROMSETS: [RomSet; 11] = [
    RomSet { name: "mt32_1_07", ctrl: "MT32_CONTROL.1987-10-07.v1.07.ROM", pcm: "MT32_PCM.ROM" },
    RomSet { name: "mt32_bluer", ctrl: "MT32_CONTROL.1988-09-30.vX.XX-patched.ROM", pcm: "MT32_PCM.ROM" },
    RomSet { name: "cm32l_1_02", ctrl: "CM32L_CONTROL.1989-12-05.v1.02.ROM", pcm: "CM32L_PCM.ROM" },
    RomSet { name: "mt32_1_04", ctrl: "mt32_ctrl_1_04.rom", pcm: "MT32_PCM.ROM" },
    RomSet { name: "mt32_1_05", ctrl: "mt32_ctrl_1_05.rom", pcm: "MT32_PCM.ROM" },
    RomSet { name: "mt32_1_06", ctrl: "mt32_ctrl_1_06.rom", pcm: "MT32_PCM.ROM" },
    RomSet { name: "mt32_2_04", ctrl: "mt32_ctrl_2_04.rom", pcm: "MT32_PCM.ROM" },
    RomSet { name: "mt32_2_06", ctrl: "mt32_ctrl_2_06.rom", pcm: "MT32_PCM.ROM" },
    RomSet { name: "mt32_2_07", ctrl: "mt32_ctrl_2_07.rom", pcm: "MT32_PCM.ROM" },
    RomSet { name: "cm32l_1_00", ctrl: "cm32l_ctrl_1_00.rom", pcm: "CM32L_PCM.ROM" },
    RomSet { name: "cm32ln_1_00", ctrl: "cm32ln_ctrl_1_00.rom", pcm: "CM32L_PCM.ROM" },
];

fn midisound_dir() -> std::path::PathBuf {
    match std::env::var("X86MSX_MIDISOUND") {
        Ok(p) if !p.is_empty() => std::path::PathBuf::from(p),
        _ => std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../local/MidiSound"),
    }
}

fn testdata(name: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata").join(name)
}

// ---- FNV-1a 64 (C 쪽과 같은 바이트 순서) ----
const FNV_INIT: u64 = 0xcbf29ce484222325;

fn fnv_bytes(mut h: u64, p: &[u8]) -> u64 {
    for &b in p {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

fn fnv_u32(h: u64, v: u32) -> u64 {
    fnv_bytes(h, &v.to_le_bytes())
}

fn fnv_s16(mut h: u64, p: &[i16]) -> u64 {
    for &v in p {
        h = fnv_bytes(h, &(v as u16).to_le_bytes());
    }
    h
}

fn hex_bytes(t: &[&str], from: usize) -> Vec<u8> {
    t[from..].iter().map(|x| u8::from_str_radix(x, 16).unwrap()).collect()
}

fn sysex_msg(dev: u8, addr: u32, data: &[u8]) -> Vec<u8> {
    let mut m = vec![0xF0, 0x41, dev, 0x16, 0x12];
    let h = m.len();
    m.push(((addr >> 16) & 0x7F) as u8);
    m.push(((addr >> 8) & 0x7F) as u8);
    m.push((addr & 0x7F) as u8);
    m.extend_from_slice(data);
    let c = synth::calc_sysex_checksum(&m[h..], 0);
    m.push(c);
    m.push(0xF7);
    m
}

fn random_timbre(seed: u32) -> Vec<u8> {
    let mut st = seed.wrapping_mul(2654435761).wrapping_add(1);
    if st == 0 {
        st = 1;
    }
    let mut next = move || {
        let mut x = st;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        st = x;
        x
    };
    let mut t = vec![0u8; 246];
    for v in t.iter_mut() {
        *v = ((next() >> 8) % 128) as u8;
    }
    for v in t[..10].iter_mut() {
        *v = (0x41 + (next() >> 8) % 26) as u8;
    }
    t[12] = (1 + (next() >> 8) % 15) as u8;
    for p in 0..4 {
        let q = 14 + 58 * p;
        t[q + 41] = (70 + (next() >> 8) % 30) as u8;
        for e in 0..4 {
            t[q + 54 + e] = (60 + (next() >> 8) % 40) as u8;
        }
        t[q] = (24 + (next() >> 8) % 24) as u8;
        t[q + 1] = (40 + (next() >> 8) % 20) as u8;
        t[q + 23] = (50 + (next() >> 8) % 50) as u8;
    }
    t
}

struct Scenario {
    name: String,
    ops: Vec<Vec<String>>,
}

fn load_scenarios() -> Vec<Scenario> {
    let text = std::fs::read_to_string(testdata("mt32_scenarios.txt")).unwrap();
    let mut sc: Vec<Scenario> = Vec::new();
    for line in text.lines() {
        let line = line.split('#').next().unwrap();
        let t: Vec<String> = line.split_whitespace().map(|s| s.to_string()).collect();
        if t.is_empty() {
            continue;
        }
        if t[0] == "scenario" {
            sc.push(Scenario { name: t[1].clone(), ops: Vec::new() });
            continue;
        }
        if t[0] == "end" {
            continue;
        }
        sc.last_mut().unwrap().ops.push(t);
    }
    sc
}

fn open_line(rs: &RomSet, ctrl: &[u8], pcm: &[u8]) -> String {
    let mut s = Box::new(Synth::new());
    let r = s.open(ctrl, pcm);
    let cid = rom::identify_control(ctrl).map(|i| rom::CONTROL_ROM_MAPS[i].short_name).unwrap_or("-");
    let pid = rom::identify_pcm(pcm).unwrap_or("-");
    let mut out = format!("{} open ok={} id={} pcm={}", rs.name, if r.is_ok() { 1 } else { 0 }, cid, pid);
    if r.is_ok() {
        let h = fnv_bytes(FNV_INIT, s.control_rom_image());
        write!(out, " ctrl={:016x}", h).unwrap();
        let h = fnv_s16(FNV_INIT, s.pcm_rom_decoded());
        write!(out, " pcmdata={:016x}", h).unwrap();
        let mut h = FNV_INIT;
        for i in 0..s.pcm_wave_count() {
            let (a, l, lp, co) = s.pcm_wave_entry(i);
            h = fnv_u32(h, a);
            h = fnv_u32(h, l);
            h = fnv_u32(h, u32::from(lp));
            h = fnv_u32(h, co as u32);
        }
        write!(out, " pcmwaves={:016x}", h).unwrap();
        write!(out, " ram={:016x}", fnv_bytes(FNV_INIT, s.ram_image())).unwrap();
        let mut h = FNV_INIT;
        h = fnv_bytes(h, &tables::T_LEVEL);
        h = fnv_bytes(h, &tables::T_ENV);
        h = fnv_bytes(h, &tables::T_MVOL);
        h = fnv_bytes(h, &tables::T_PW);
        for v in tables::T_EXP9.iter() {
            h = fnv_bytes(h, &v.to_le_bytes());
        }
        for v in tables::T_LOGSIN9.iter() {
            h = fnv_bytes(h, &v.to_le_bytes());
        }
        write!(out, " tbl={:016x}", h).unwrap();
        write!(out, " feat={:04x}", s.feature_bits()).unwrap();
    }
    out
}

fn state_line(pre: &str, idx: usize, s: &mut Synth) -> String {
    let mut o = format!("{} st#{}: tick={} act={} ", pre, idx, s.rendered_sample_count(), u32::from(s.is_activated()));
    let mut ps = [0u8; 8];
    s.packed_partial_states(&mut ps);
    o.push_str("ps=");
    for b in ps {
        write!(o, "{:02x}", b).unwrap();
    }
    write!(o, " parts={:03x} free={} hasact={}", s.part_states(), s.free_partial_count(), u32::from(s.has_active_partials())).unwrap();
    o.push_str(" notes=");
    for p in 0..9 {
        let mut keys = [0u8; 64];
        let mut vel = [0u8; 64];
        let n = s.playing_notes(p, &mut keys, &mut vel);
        write!(o, "{}{}", n, if p < 8 { "," } else { "" }).unwrap();
    }
    let rev: i32 = match s.reverb_mode() {
        Some(m) => i32::from(m),
        None => -1,
    };
    write!(o, " rev={}", rev).unwrap();
    write!(o, " ram={:016x}", fnv_bytes(FNV_INIT, s.ram_image())).unwrap();
    let mut h = FNV_INIT;
    for p in 0..9 {
        let n = s.patch_name(p).unwrap();
        h = fnv_bytes(h, &n[..10]);
    }
    write!(o, " names={:016x}", h).unwrap();
    let mut h = FNV_INIT;
    for i in 0..MAX_PARTIALS {
        h = fnv_u32(h, s.partial_owner_part(i) as u32);
        h = fnv_u32(h, s.partial_tva_phase(i).map(|p| p as u32).unwrap_or(99));
    }
    write!(o, " pint={:016x}", h).unwrap();
    if std::env::var("MT32_DUMP").map(|d| pre.starts_with(&d)).unwrap_or(false) {
        for i in 0..MAX_PARTIALS {
            println!("P{} {} {}", i, s.partial_owner_part(i), s.partial_tva_phase(i).unwrap_or(99));
        }
    }
    o
}

fn run_scenario(rs: &RomSet, ctrl: &[u8], pcm: &[u8], sc: &Scenario, out: &mut Vec<String>) {
    let pre = format!("{}/{}", rs.name, sc.name);
    let mut am = ANALOG_ACCURATE;
    let mut dacs = "nice".to_string();
    let mut revpct: f32 = -1.0;
    let mut outgain: f32 = -1.0;
    for o in &sc.ops {
        match o[0].as_str() {
            "analog" => {
                am = match o[1].as_str() {
                    "coarse" => ANALOG_COARSE,
                    "oversampled" => ANALOG_OVERSAMPLED,
                    "digital" => ANALOG_DIGITAL_ONLY,
                    _ => ANALOG_ACCURATE,
                }
            }
            "dac" => dacs = o[1].clone(),
            "revpct" => revpct = o[1].parse::<i32>().unwrap() as f32 / 100.0f32,
            "outgain" => outgain = o[1].parse::<f64>().unwrap() as f32,
            _ => {}
        }
    }
    let mut s = Box::new(Synth::new());
    if s.open_with(ctrl, pcm, am).is_err() {
        out.push(format!("{} open-failed", pre));
        return;
    }
    match dacs.as_str() {
        "pure" => s.set_dac_input_mode(DAC_PURE),
        "gen1" => s.set_dac_input_mode(DAC_GENERATION1),
        "gen2" => s.set_dac_input_mode(DAC_GENERATION2),
        "real" => s.set_dac_real_for_loaded_rom(),
        _ => s.set_dac_input_mode(DAC_NICE),
    }
    if revpct >= 0.0 {
        s.set_reverb_output_gain(revpct);
    }
    if outgain >= 0.0 {
        s.set_output_gain(outgain);
    }
    let (mut hpcm, mut hstr) = (FNV_INIT, FNV_INIT);
    let (mut total, mut totalx, mut peak) = (0usize, 0usize, 0i32);
    let (mut stn, mut lcdn) = (0usize, 0usize);
    for o in &sc.ops {
        let t: Vec<&str> = o.iter().map(|x| x.as_str()).collect();
        match t[0] {
            "analog" | "dac" | "revpct" | "outgain" => {}
            "m" => s.parse_stream(&hex_bytes(&t, 1)),
            "b" => {
                for b in hex_bytes(&t, 1) {
                    s.parse_stream(&[b]);
                }
            }
            "s" | "sd" => {
                let (a, dev) = if t[0] == "s" { (1, 0x10u8) } else { (2, u8::from_str_radix(t[1], 16).unwrap()) };
                let v = hex_bytes(&t, a);
                let addr = (u32::from(v[0]) << 16) | (u32::from(v[1]) << 8) | u32::from(v[2]);
                let m = sysex_msg(dev, addr, &v[3..]);
                s.parse_stream(&m);
            }
            "rt" | "rtm" | "rtb" => {
                let n: u32 = t[1].parse().unwrap();
                let seed: u32 = t[2].parse().unwrap();
                let addr = if t[0] == "rtm" { 0x080000 + n * 0x200 } else { 0x040000 + synth::sysex_memaddr(n * 246) };
                let m = sysex_msg(0x10, addr, &random_timbre(seed));
                if t[0] == "rtb" {
                    for b in m {
                        s.parse_stream(&[b]);
                    }
                } else {
                    s.parse_stream(&m);
                }
            }
            "mastervol" => s.set_master_volume_override(t[1].parse().unwrap()),
            "partvol" => s.set_part_volume_override(t[1].parse().unwrap(), t[2].parse().unwrap()),
            "reversed" => s.set_reversed_stereo_enabled(t[1] != "0"),
            "nicepan" => s.set_nice_panning_enabled(t[1] != "0"),
            "nicepartial" => s.set_nice_partial_mixing_enabled(t[1] != "0"),
            "niceramp" => s.set_nice_amp_ramp_enabled(t[1] != "0"),
            "delay" => s.set_midi_delay_mode(match t[1] {
                "immediate" => MIDI_DELAY_IMMEDIATE,
                "all" => MIDI_DELAY_ALL,
                _ => MIDI_DELAY_SHORT_MESSAGES_ONLY,
            }),
            "isactive" => {
                let a = s.is_active();
                out.push(format!("{} isact: {} act={}", pre, u32::from(a), u32::from(s.is_activated())));
            }
            "flush" => s.flush_midi_queue(),
            "r" | "rc" => {
                let n: usize = t[1].parse().unwrap();
                let ch: usize = if t[0] == "rc" { t[2].parse().unwrap() } else { n };
                let mut buf = vec![0i16; 2 * ch];
                let mut done = 0;
                while done < n {
                    let c2 = (n - done).min(ch);
                    s.render(&mut buf[..2 * c2]);
                    hpcm = fnv_s16(hpcm, &buf[..2 * c2]);
                    if std::env::var("MT32_DUMP").map(|d| d == pre).unwrap_or(false) {
                        for q in 0..c2 {
                            println!("R {} {} {}", total + done + q, buf[2 * q], buf[2 * q + 1]);
                        }
                    }
                    for &v in &buf[..2 * c2] {
                        let a = i32::from(v).abs();
                        if a > peak {
                            peak = a;
                        }
                    }
                    done += c2;
                }
                total += n;
            }
            "x" if std::env::var("MT32_TRACE").map(|d| d == pre).unwrap_or(false) => {
                let n: usize = t[1].parse().unwrap();
                let mut b: Vec<Vec<i16>> = (0..6).map(|_| vec![0i16; 1]).collect();
                for q in 0..n.min(600) {
                    {
                        let mut it = b.iter_mut();
                        let (a0, a1, a2, a3, a4, a5) = (it.next().unwrap(), it.next().unwrap(), it.next().unwrap(), it.next().unwrap(), it.next().unwrap(), it.next().unwrap());
                        s.render_streams(a0, a1, a2, a3, a4, a5, 1);
                    }
                    for pi in 0..6 {
                        let p = &s.core.partials[pi];
                        if !s.core.p_is_active(pi) {
                            continue;
                        }
                        println!(
                            "T {} p{} pitch={} wp={}/{} amp={} tp={}/{} off={} te={} sh={} rb={} ch={} cnt={} inc={}",
                            q, pi, p.tvp.pitch, p.la32.master.wave_position, p.la32.slave.wave_position, p.amp_ramp.current, p.tva.phase, p.tvp.phase, p.tvp.current_pitch_offset,
                            p.tvp.time_elapsed, p.tvp.shifts, p.tvp.target_pitch_offset_reached_big_tick, p.tvp.pitch_offset_change_per_big_tick, p.tvp.counter, p.tvp.process_timer_increment
                        );
                    }
                }
                totalx += n;
            }
            "x" => {
                let n: usize = t[1].parse().unwrap();
                let mut b: Vec<Vec<i16>> = (0..6).map(|_| vec![0i16; n]).collect();
                {
                    let mut it = b.iter_mut();
                    let (a0, a1, a2, a3, a4, a5) = (it.next().unwrap(), it.next().unwrap(), it.next().unwrap(), it.next().unwrap(), it.next().unwrap(), it.next().unwrap());
                    s.render_streams(a0, a1, a2, a3, a4, a5, n);
                }
                for j in 0..6 {
                    hstr = fnv_s16(hstr, &b[j]);
                }
                if std::env::var("MT32_DUMP").map(|d| d == pre).unwrap_or(false) {
                    for q in 0..n {
                        println!("D {} {} {} {} {} {} {}", q, b[0][q], b[1][q], b[2][q], b[3][q], b[4][q], b[5][q]);
                    }
                }
                totalx += n;
            }
            "st" => {
                out.push(state_line(&pre, stn, &mut s));
                stn += 1;
            }
            "lcd" => {
                let narrow = t.len() > 1 && t[1] == "narrow";
                let mut buf = [0u8; 21];
                let led = s.display_state(&mut buf, narrow);
                let mut l = format!("{} lcd#{}: led={} ", pre, lcdn, u32::from(led));
                lcdn += 1;
                for b in &buf[..20] {
                    write!(l, "{:02x}", b).unwrap();
                }
                out.push(l);
            }
            other => out.push(format!("{} unknown op {}", pre, other)),
        }
    }
    out.push(format!("{} end: n={} nx={} peak={} pcm={:016x} str={:016x}", pre, total, totalx, peak, hpcm, hstr));
}

fn run_all(only_open: bool) {
    let dir = midisound_dir().join("MT32");
    let expected = match std::fs::read_to_string(testdata("mt32_ref_expected.txt")) {
        Ok(t) => t,
        Err(_) => {
            eprintln!("mt32: testdata/mt32_ref_expected.txt 없음 — 건너뜀 (rust/tools/mt32_ref/make_mt32_ref.sh)");
            return;
        }
    };
    let scenarios = load_scenarios();
    let mut ran = 0;
    for rs in ROMSETS.iter() {
        let c = std::fs::read(dir.join(rs.ctrl));
        let p = std::fs::read(dir.join(rs.pcm));
        let (c, p) = match (c, p) {
            (Ok(c), Ok(p)) => (c, p),
            _ => {
                eprintln!("mt32: ROM 없음({}) — 건너뜀. X86MSX_MIDISOUND 로 MidiSound 폴더를 알려 주세요.", rs.name);
                continue;
            }
        };
        let mut got: Vec<String> = vec![open_line(rs, &c, &p)];
        if !only_open {
            for sc in &scenarios {
                run_scenario(rs, &c, &p, sc, &mut got);
            }
        }
        let want: Vec<&str> = expected.lines().filter(|l| l.starts_with(&format!("{} ", rs.name)) || l.starts_with(&format!("{}/", rs.name))).collect();
        let upto = if only_open { 1 } else { want.len() };
        let mut bad = Vec::new();
        for i in 0..got.len().min(upto).min(want.len()) {
            if got[i] != want[i] {
                bad.push(format!("  줄 {}
    기대: {}
    결과: {}", i, want[i], got[i]));
            }
        }
        if !only_open && got.len() != want.len() {
            bad.push(format!("  줄 수 기대 {} 결과 {}", want.len(), got.len()));
        }
        if !bad.is_empty() {
            let n = bad.len();
            bad.truncate(12);
            panic!("mt32[{}] 다른 줄 {} 개 (앞 12개):
{}", rs.name, n, bad.join("
"));
        }
        ran += 1;
    }
    if ran == 0 {
        eprintln!("mt32: ROM 이 하나도 없어 건너뜀");
    }
}

fn big_stack<F: FnOnce() + Send + 'static>(f: F) {
    std::thread::Builder::new().stack_size(256 * 1024 * 1024).spawn(f).unwrap().join().unwrap();
}

#[test]
fn sha1_known_answers() {
    let hex = |d: [u8; 20]| d.iter().map(|b| format!("{:02x}", b)).collect::<String>();
    assert_eq!(hex(rom::sha1(b"")), "da39a3ee5e6b4b0d3255bfef95601890afd80709");
    assert_eq!(hex(rom::sha1(b"abc")), "a9993e364706816aba3e25717850c26c9cd0d89d");
    let m = vec![b'a'; 1000];
    assert_eq!(hex(rom::sha1(&m)), "291e9a6c66994949b57ba5e650361e98fc36b1ba");
    let s56 = b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq";
    assert_eq!(hex(rom::sha1(s56)), "84983e441c3bd26ebaae4aa1f95129e5e54670f1");
}

#[test]
fn stage_a_rom_identification_and_init() {
    big_stack(|| run_all(true));
}

#[test]
fn full_against_original() {
    big_stack(|| run_all(false));
}

/// 성능 측정 (`cargo test -p msx-core --release mt32_bench -- --ignored --nocapture`): 부분음 가득 찬 연주를 48 kHz 로 렌더링
#[test]
#[ignore]
fn mt32_bench() {
    big_stack(|| {
        let dir = midisound_dir().join("MT32");
        for rs in ROMSETS.iter() {
            let (c, p) = match (std::fs::read(dir.join(rs.ctrl)), std::fs::read(dir.join(rs.pcm))) {
                (Ok(c), Ok(p)) => (c, p),
                _ => {
                    eprintln!("mt32_bench: ROM 없음({}) — 건너뜀", rs.name);
                    continue;
                }
            };
            let mut s = Box::new(Synth::new());
            let am = match std::env::var("MT32_BENCH_ANALOG").as_deref() {
                Ok("digital") => ANALOG_DIGITAL_ONLY,
                Ok("coarse") => ANALOG_COARSE,
                Ok("oversampled") => ANALOG_OVERSAMPLED,
                _ => ANALOG_ACCURATE,
            };
            s.open_with(&c, &p, am).unwrap();
            // 파트 1~8 에 화음, 리듬 파트에 북 -> 부분음 32개를 거의 다 쓴다 (리버브 켜짐: 방식 1)
            s.parse_stream(&sysex_msg(0x10, 0x100001, &[1, 5, 7]));
            for ch in 1..=8u8 {
                for k in [48u8, 55, 60, 64] {
                    s.parse_stream(&[0x90 | ch, k, 100]);
                }
            }
            for k in [36u8, 38, 42, 46, 49] {
                s.parse_stream(&[0x99, k, 120]);
            }
            let mut buf = vec![0i16; 512];
            let n_total = 48000 * 10;
            let t0 = std::time::Instant::now();
            let mut done = 0;
            let mut act = 0u64;
            while done < n_total {
                if (done / 256) % 16 == 0 {
                    // 4096 표본(약 85 ms)마다 다시 쳐서 부분음을 계속 채운다
                    for ch in 1..=8u8 {
                        for k in [48u8, 55, 60, 64] {
                            s.parse_stream(&[0x90 | ch, k, 100]);
                        }
                    }
                    s.parse_stream(&[0x99, 38, 120]);
                }
                s.render(&mut buf);
                done += 256;
                act += (0..MAX_PARTIALS).filter(|&i| s.core.p_is_active(i)).count() as u64;
            }
            let dt = t0.elapsed().as_secs_f64();
            eprintln!(
                "mt32_bench[{}]: {} 표본 {:.3}s -> {:.0} 표본/s (실시간 48000 의 {:.1} 배), 평균 활성 부분음 {:.1}",
                rs.name,
                done,
                dt,
                done as f64 / dt,
                done as f64 / dt / 48000.0,
                act as f64 / (done / 256) as f64
            );
            // P0 벤치 도구(`rust\tools\bench`)가 읽는 줄: 롬 묶음별 10 초 연주 렌더링 시간
            println!("BENCH mt32_{} {:.4} ms/10s", rs.name.replace(|c: char| !c.is_ascii_alphanumeric(), "_"), dt * 1000.0);
            // 조용할 때 (모든 음 끄고 꼬리 지난 뒤)
            for ch in 1..=9u8 {
                s.parse_stream(&[0xB0 | ch, 0x7B, 0]);
            }
            s.render(&mut vec![0i16; 2 * 48000 * 6]);
            s.is_active();
            let t0 = std::time::Instant::now();
            let mut d2 = 0;
            while d2 < 48000 * 4 {
                s.render(&mut buf);
                d2 += 256;
            }
            eprintln!("mt32_bench[{}]: 한가할 때 {:.0} 배 (activated={})", rs.name, d2 as f64 / t0.elapsed().as_secs_f64() / 48000.0, s.is_activated());
        }
    });
}

#[test]
fn state_sizes() {
    let total = std::mem::size_of::<Synth>();
    eprintln!(
        "mt32 상태 크기: Synth {} B (Core {}, MidiQueue {}, StreamParser {}, RenderTmp {}, Analog {}), Core 안: Reverb {}, Partial {} x32, 캐시 {}",
        total,
        std::mem::size_of::<core::Core>(),
        std::mem::size_of::<midi::MidiQueue>(),
        std::mem::size_of::<midi::StreamParser>(),
        std::mem::size_of::<RenderTmp>(),
        std::mem::size_of::<analog::Analog>(),
        std::mem::size_of::<reverb::Reverb>(),
        std::mem::size_of::<core::Partial>(),
        std::mem::size_of::<[[core::PatchCache; 4]; core::CACHE_SETS]>()
    );
    assert!(total < 2 * 1024 * 1024);
}

#[test]
fn closed_synth_is_silent_and_rejects_garbage_roms() {
    big_stack(|| {
        let mut s = Box::new(Synth::new());
        assert!(!s.is_open());
        s.parse_stream(&[0x91, 0x3C, 0x64]);
        let mut buf = vec![1i16; 64];
        s.render(&mut buf);
        assert!(buf.iter().all(|&v| v == 0));
        let ctrl = vec![0u8; 65536];
        let pcm = vec![0u8; 524288];
        assert_eq!(s.open(&ctrl, &pcm), Err(OpenError::UnknownControlRom));
        assert!(!s.is_open());
    });
}

/// 마구잡이 MIDI·SysEx 를 넣어도 (오버플로·범위 밖 접근으로) 죽지 않는지 — 원본과 비교하지는 않는다 (원본은 이런 입력에서 미정의 동작).
#[test]
fn fuzz_no_panic() {
    big_stack(|| {
        let dir = midisound_dir().join("MT32");
        for rs in ROMSETS.iter() {
            let (c, p) = match (std::fs::read(dir.join(rs.ctrl)), std::fs::read(dir.join(rs.pcm))) {
                (Ok(c), Ok(p)) => (c, p),
                _ => continue,
            };
            let mut s = Box::new(Synth::new());
            s.open(&c, &p).unwrap();
            let mut x: u32 = 0x1234_5678 ^ rs.name.len() as u32 ^ std::env::var("MT32_FUZZ_SEED").ok().and_then(|v| v.parse::<u32>().ok()).unwrap_or(0);
            let mut rnd = move || {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                x
            };
            let mut buf = vec![0i16; 2 * 700];
            let iters: usize = std::env::var("MT32_FUZZ_ITERS").ok().and_then(|v| v.parse().ok()).unwrap_or(400);
            for it in 0..iters {
                let mut m: Vec<u8> = Vec::new();
                for _ in 0..(rnd() % 40) {
                    match rnd() % 8 {
                        0..=2 => {
                            m.push(0x80 + (rnd() % 0x70) as u8);
                            m.push((rnd() % 128) as u8);
                            m.push((rnd() % 128) as u8);
                        }
                        3 => {
                            // 거의 올바른 SysEx: 주소·자료 무작위, 검사합 맞춤
                            let addr_hi = [0x03u32, 0x04, 0x05, 0x08, 0x10, 0x20, 0x7F][(rnd() % 7) as usize];
                            let addr = (addr_hi << 16) | ((rnd() % 128) << 8) | (rnd() % 128);
                            let n = (rnd() % 300) as usize;
                            let data: Vec<u8> = (0..n).map(|_| (rnd() % 128) as u8).collect();
                            let dev = [0x10u8, 0x10, 0x00, 0x01, 0x09, 0x0F][(rnd() % 6) as usize];
                            m.extend_from_slice(&sysex_msg(dev, addr, &data));
                        }
                        4 => m.push((rnd() % 256) as u8),
                        5 => {
                            m.push(0xB0 | (rnd() % 16) as u8);
                            m.push([1u8, 6, 7, 10, 11, 64, 98, 99, 100, 101, 121, 123, 124][(rnd() % 13) as usize]);
                            m.push((rnd() % 128) as u8);
                        }
                        6 => {
                            m.push(0xC0 | (rnd() % 16) as u8);
                            m.push((rnd() % 128) as u8);
                        }
                        _ => {
                            m.push(0xE0 | (rnd() % 16) as u8);
                            m.push((rnd() % 128) as u8);
                            m.push((rnd() % 128) as u8);
                        }
                    }
                }
                if it % 2 == 0 {
                    s.parse_stream(&m);
                } else {
                    for b in m {
                        s.parse_stream(&[b]);
                    }
                }
                let n = 100 + (rnd() % 600) as usize;
                s.render(&mut buf[..2 * n]);
                let mut st = [0u8; 21];
                s.display_state(&mut st, it % 3 == 0);
            }
        }
    });
}

/// 참고용(평소엔 안 돎): MT-32 가 받는 일마다 걸리는 시간 — 실기에서 60~250 ms 멈춤이 어느 일인지 찾으려고
#[test]
#[ignore]
fn cost_report() {
    use std::time::Instant;
    let dir = midisound_dir().join("MT32");
    for rs in [&ROMSETS[0], &ROMSETS[2]] {
        let (Ok(c), Ok(p)) = (std::fs::read(dir.join(rs.ctrl)), std::fs::read(dir.join(rs.pcm))) else {
            eprintln!("ROM 없음");
            return;
        };
        let mut s = Box::new(Synth::new());
        let t = Instant::now();
        s.open_with(&c, &p, ANALOG_ACCURATE).unwrap();
        s.set_dac_real_for_loaded_rom();
        eprintln!("{} open {:?}", rs.name, t.elapsed());
        let mut buf = vec![0i16; 1600];
        let mut time = |name: &str, s: &mut Synth, msg: &[u8]| {
            let t = Instant::now();
            s.parse_stream(msg);
            let a = t.elapsed();
            let t = Instant::now();
            s.render(&mut buf);
            eprintln!("{} {name}: parse {:?}, next frame render {:?}", rs.name, a, t.elapsed());
        };
        time("reset all", &mut s, &[0xF0, 0x41, 0x10, 0x16, 0x12, 0x7F, 0x00, 0x00, 0x00, 0x01, 0xF7]);
        for mode in 0..4u8 {
            time(&format!("reverb mode {mode}"), &mut s, &sysex_msg(0x10, 0x100001, &[mode, 5, 4]));
        }
        time("system area", &mut s, &sysex_msg(0x10, 0x100000, &[0x40, 1, 5, 4, 4, 3, 3, 3, 3, 3, 3, 3, 1, 2, 3, 4, 5, 6, 7, 8, 9, 100]));
        let mut all = Vec::new();
        for n in 0..64 {
            all.extend(sysex_msg(0x10, 0x080000 + n * 0x200, &random_timbre(n + 1)));
        }
        time("64 timbres", &mut s, &all);
        let mut pat = Vec::new();
        for n in 0..128u32 {
            pat.extend(sysex_msg(0x10, 0x050000 + synth::sysex_memaddr(n * 8), &[0, (n % 64) as u8, 24, 50, 12, 0, 1, 0]));
        }
        time("128 patches", &mut s, &pat);
        let mut notes = Vec::new();
        for ch in 1..9u8 {
            notes.extend([0xC0 | ch, ch * 7]);
            for k in 0..4u8 {
                notes.extend([0x90 | ch, 40 + ch * 3 + k * 5, 100]);
            }
        }
        time("32 notes on", &mut s, &notes);
        let t = Instant::now();
        for _ in 0..60 {
            s.render(&mut buf);
        }
        eprintln!("{} render 60 frames busy {:?}", rs.name, t.elapsed());
    }
}

/// MSX 가 프레임 안에서 보낸 시각을 살린다: `parse_stream_at` 로 300 표본(32 kHz) 뒤에 건반을 누르면 소리도 그만큼(48 kHz 로 약 450 표본) 뒤에 난다
#[test]
fn parse_stream_at_delays_the_note() {
    let dir = midisound_dir().join("MT32");
    let (Ok(c), Ok(p)) = (std::fs::read(dir.join(ROMSETS[0].ctrl)), std::fs::read(dir.join(ROMSETS[0].pcm))) else {
        eprintln!("mt32: ROM 없음 — 건너뜀");
        return;
    };
    let first_sound = |ahead: Option<u32>| -> usize {
        let mut s = Box::new(Synth::new());
        s.open_with(&c, &p, ANALOG_ACCURATE).unwrap();
        s.set_midi_delay_mode(MIDI_DELAY_IMMEDIATE);
        let mut buf = vec![0i16; 4800];
        s.render(&mut buf); // 열린 직후의 조용한 앞부분을 넘김
        let note = [0x91u8, 60, 127];
        match ahead {
            Some(a) => s.parse_stream_at(&note, a),
            None => s.parse_stream(&note),
        }
        let mut out = vec![0i16; 4800];
        s.render(&mut out);
        out.chunks(2).position(|lr| lr[0].unsigned_abs() > 64 || lr[1].unsigned_abs() > 64).unwrap_or(usize::MAX)
    };
    let now = first_sound(None);
    let later = first_sound(Some(300));
    assert!(now < 200, "바로: {now}");
    assert!((420..=520).contains(&(later - now)), "300 표본 뒤: {now} → {later}");
}

/// 앞면 단추 흉내 (2026-12-12): PART·SOUND GROUP·SOUND·VOLUME·MASTER VOLUME 이 음색·음량·LCD 를 실물처럼 바꾼다 (진짜 롬, 없으면 건너뜀)
#[test]
fn panel_buttons_change_tone_volume_and_lcd() {
    use super::panel::bit as k;
    big_stack(|| {
        let dir = midisound_dir().join("MT32");
        for rs in ROMSETS.iter().filter(|r| r.name == "mt32_1_07" || r.name == "mt32_2_04") {
            let (c, p) = match (std::fs::read(dir.join(rs.ctrl)), std::fs::read(dir.join(rs.pcm))) {
                (Ok(c), Ok(p)) => (c, p),
                _ => continue,
            };
            let mut s = Box::new(Synth::new());
            s.open(&c, &p).unwrap();
            let mut buf = vec![0i16; 2 * 4800];
            s.render(&mut buf);
            let lcd = |s: &mut Synth| std::string::String::from_utf8_lossy(&s.panel_lcd().unwrap()).into_owned();
            let tap = |s: &mut Synth, b: u8, buf: &mut Vec<i16>| {
                s.set_panel_buttons(1 << b);
                s.set_panel_buttons(0);
                s.render(buf);
            };
            // PART 2 → "2|" 와 그 파트 음색
            tap(&mut s, k::PART2, &mut buf);
            let t = lcd(&mut s);
            std::println!("{}: PART2 → [{t}]", rs.name);
            assert!(t.starts_with('2'), "{}: [{t}]", rs.name);
            assert_eq!(s.panel_part(), 1);
            // SOUND + → 다른 음색 이름
            let before = t.clone();
            tap(&mut s, k::SOUND_UP, &mut buf);
            let t = lcd(&mut s);
            std::println!("{}: SOUND+ → [{t}]", rs.name);
            assert_ne!(t, before, "{}: 음색이 안 바뀜", rs.name);
            // SOUND − 로 되돌아옴
            tap(&mut s, k::SOUND_DOWN, &mut buf);
            assert_eq!(lcd(&mut s), before, "{}: SOUND − 로 원래 음색", rs.name);
            // SOUND GROUP + → 64 칸 뒤 (A → B)
            tap(&mut s, k::GROUP_UP, &mut buf);
            let t = lcd(&mut s);
            std::println!("{}: GROUP+ → [{t}]", rs.name);
            assert_ne!(t, before);
            tap(&mut s, k::GROUP_DOWN, &mut buf);
            // VOLUME − → "2|Volume  95" 처럼
            tap(&mut s, k::VOL_DOWN, &mut buf);
            let t = lcd(&mut s);
            std::println!("{}: VOL- → [{t}]", rs.name);
            assert!(t.starts_with("2|Volume"), "{}: [{t}]", rs.name);
            // MASTER VOLUME − → 전체 음량 100 → 95 (원래 화면 "Vol: 95" 쪽)
            tap(&mut s, k::MASTER_DOWN, &mut buf);
            let t = lcd(&mut s);
            std::println!("{}: MASTER- → [{t}]", rs.name);
            assert!(t.contains("95"), "{}: [{t}]", rs.name);
            // RHYTHM → "R|Rhythm"
            tap(&mut s, k::RHYTHM, &mut buf);
            assert!(lcd(&mut s).starts_with("R|Rhythm"));
            // 같은 판을 거듭 넣어도 한 번만 (누르고 있는 동안)
            s.set_panel_buttons(1 << k::MASTER_UP);
            s.set_panel_buttons(1 << k::MASTER_UP);
            s.set_panel_buttons(0);
            s.render(&mut buf);
            assert!(lcd(&mut s).contains("100"), "한 번 눌러 95 → 100");
            // VOICES: 조용하면 0, 건반을 누르면 부분음을 씀
            assert_eq!(s.panel_voices(), Some(0));
            s.parse_stream(&[0x91, 0x3C, 0x40]);
            s.render(&mut buf);
            let v = s.panel_voices().unwrap();
            std::println!("{}: 음 하나 → VOICES {v}", rs.name);
            assert!((1..=32).contains(&v), "{}: {v}", rs.name);
            // 파트 막대: MT-32 기본 배치는 MIDI 채널 2 = 파트 1 → 파트 1 에 세기 0x40, 다른 파트는 0. MIDI 표시등은 켜짐
            let (_, led) = s.panel_lcd_led().unwrap();
            assert_eq!(s.panel_levels(), [0x40, 0, 0, 0, 0, 0, 0, 0, 0]);
            assert!(led, "{}: MIDI 를 받았는데 표시등이 꺼짐", rs.name);
        }
    });
}
