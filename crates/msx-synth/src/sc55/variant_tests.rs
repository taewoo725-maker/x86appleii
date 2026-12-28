// made in Kim.T.W. 수정일 : 2026-12-11
//! SC-55 변종(SC-155 · SC-55ST · SC-B55 · SCC-1A) 시험. 롬은 저장소에 없다 — `MIDI관련 ROM,패널\<변종>\` 폴더(또는 `X86MSX_VARIANT_ROMS`)에서
//! 읽고, 없으면 알리고 건너뛴다. 소리 크기(최대 표본)만 본다.

use super::*;
use std::path::PathBuf;

fn big_stack<F: FnOnce() + Send + 'static>(f: F) {
    std::thread::Builder::new().stack_size(256 << 20).spawn(f).unwrap().join().unwrap();
}

fn rom_root() -> PathBuf {
    match std::env::var("X86MSX_VARIANT_ROMS") {
        Ok(p) if !p.is_empty() => PathBuf::from(p),
        _ => PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../MIDI관련 ROM,패널"),
    }
}

/// `files` = (폴더, 파일) 다섯 개를 `load` 의 `idx` 순서로 읽어 켠다. 없으면 None.
fn boot_files(variant: Sc55Variant, files: [(&str, &str); SC55_NFILE]) -> Option<Box<Sc55>> {
    let mut sc = Box::new(Sc55::new());
    for (idx, (dir, name)) in files.iter().enumerate() {
        if name.is_empty() {
            continue; // 이 변종이 안 쓰는 칸
        }
        let path = rom_root().join(dir).join(name);
        let Ok(data) = std::fs::read(&path) else {
            eprintln!("SKIP: {} 없음 — SC-55 변종 시험 건너뜀", path.display());
            return None;
        };
        assert!(sc.load_variant(variant, idx, &data), "롬 크기 {}", path.display());
    }
    assert!(sc.start_variant(variant), "start {variant:?}");
    Some(sc)
}

fn files_of(v: Sc55Variant) -> [(&'static str, &'static str); SC55_NFILE] {
    match v {
        Sc55Variant::Sc155 => [
            ("sc155", "sc155_internal.bin"),
            ("sc155", "sc155_program_1.00-rev1.bin"),
            ("sc55", "sc55_wave0.bin"),
            ("sc55", "sc55_wave1.bin"),
            ("sc55", "sc55_wave2.bin"),
        ],
        Sc55Variant::Scc1a => [
            ("scc1a", "scc1a_internal.bin"),
            ("scc1a", "scc1a_program_1.30.bin"),
            ("scc1a", "scc1a_wave0.bin"),
            ("scc1a", "scc1a_wave1.bin"),
            ("scc1a", "scc1a_wave2.bin"),
        ],
        // 서브 MCU 롬(rom_sm.bin)은 SC-55mkII 와 같은 것 — 사용자 폴더 `local/MidiSound/SC55`
        Sc55Variant::Sc55St => [
            ("sc55mk2", "sc55mk2_internal.bin"),
            ("sc55st", "sc55st_program_1.00.bin"),
            ("sc55mk2", "sc55mk2_wave0.bin"),
            ("sc55mk2", "sc55mk2_wave1.bin"),
            ("../local/MidiSound/SC55", "rom_sm.bin"),
        ],
        Sc55Variant::ScB55 => [
            ("scb55", "scb55_internal.bin"),
            ("scb55", "scb55_program.bin"),
            ("sc55mk2", "sc55mk2_wave0.bin"),
            ("sc55mk2", "sc55mk2_wave1.bin"),
            ("", ""),
        ],
        _ => unreachable!(),
    }
}

const ALL: [Sc55Variant; 4] = [Sc55Variant::Sc155, Sc55Variant::Scc1a, Sc55Variant::Sc55St, Sc55Variant::ScB55];

/// 소리가 난다고 볼 최소 크기 (실제로는 1800 안팎)
const MIN_PEAK: i32 = 500;

/// 부팅 300 블록 → GS 리셋 → 130 블록 → 음 하나 → 최대 표본. `GsSynth` 얼굴로만 만진다 (48 kHz 감싸개 길).
fn peak_of(sc: &mut dyn crate::gs::GsSynth) -> i32 {
    let (mut l, mut r) = ([0i32; 512], [0i32; 512]);
    for _ in 0..300 {
        sc.render(&mut l, &mut r);
    }
    sc.reset();
    for _ in 0..130 {
        sc.render(&mut l, &mut r);
    }
    sc.midi(0x90);
    sc.midi(60);
    sc.midi(110);
    let mut peak = 0;
    for _ in 0..200 {
        sc.render(&mut l, &mut r);
        for i in 0..512 {
            peak = peak.max(l[i].abs()).max(r[i].abs());
        }
    }
    peak
}

/// 보드(`Sc55` 직접): 변종마다 켜지고 음이 나온다.
#[test]
fn variants_boot_and_sound_on_board() {
    big_stack(|| {
        for v in ALL {
            let Some(mut sc) = boot_files(v, files_of(v)) else { continue };
            assert_eq!(sc.variant(), v);
            assert!(sc.ready());
            let (mut l, mut r) = ([0i32; 512], [0i32; 512]);
            for _ in 0..300 {
                sc.render(&mut l, &mut r);
            }
            sc.reset();
            for _ in 0..130 {
                sc.render(&mut l, &mut r);
            }
            sc.midi(0x90);
            sc.midi(60);
            sc.midi(110);
            let mut peak = 0;
            for _ in 0..200 {
                sc.render(&mut l, &mut r);
                for i in 0..512 {
                    peak = peak.max(l[i].abs()).max(r[i].abs());
                }
            }
            eprintln!("{}: board peak {peak}", v.name());
            assert!(sc.ready() && peak > MIN_PEAK, "{v:?} peak {peak}");
        }
    });
}

/// 48 kHz 감싸개(`GsSynth`): 같은 순서로 음이 나온다.
#[test]
fn variants_sound_through_gs_synth() {
    big_stack(|| {
        for v in ALL {
            let Some(mut sc) = boot_files(v, files_of(v)) else { continue };
            let p = peak_of(&mut *sc);
            eprintln!("{}: GsSynth peak {p}", v.name());
            assert!(p > MIN_PEAK, "{v:?} peak {p}");
        }
    });
}

/// 속도: 다성부 2 초 렌더링 시간 (참고 출력, 단언 없음)
#[test]
fn variants_speed() {
    big_stack(|| {
        for v in ALL {
            let Some(mut sc) = boot_files(v, files_of(v)) else { continue };
            let (mut l, mut r) = ([0i32; 4800], [0i32; 4800]);
            for _ in 0..30 {
                sc.render(&mut l, &mut r);
            }
            sc.reset();
            for _ in 0..30 {
                sc.render(&mut l, &mut r);
            }
            for k in 0..16u8 {
                sc.midi(0x90 + (k & 7));
                sc.midi(40 + 3 * k);
                sc.midi(100);
            }
            let t = std::time::Instant::now();
            for _ in 0..20 {
                sc.render(&mut l, &mut r);
            }
            let dt = t.elapsed().as_secs_f64();
            eprintln!("{}: polyphonic 2 s in {:.3} s = {:.1}x real time", v.name(), dt, 2.0 / dt);
        }
    });
}

/// 롬 없이: 칸 크기·필요한 칸·기본값
#[test]
fn variant_api_without_roms() {
    big_stack(|| {
        assert_eq!(Sc55Variant::default(), Sc55Variant::Sc55Mk2);
        assert_eq!(Sc55Variant::Sc155.model(), Sc55Model::Mk1);
        assert_eq!(Sc55Variant::Scc1a.model(), Sc55Model::Mk1);
        assert_eq!(Sc55Variant::Sc55St.model(), Sc55Model::Mk2);
        assert_eq!(Sc55Variant::ScB55.model(), Sc55Model::Mk2);
        let mut sc = Box::new(Sc55::new());
        assert_eq!(sc.variant(), Sc55Variant::Sc55Mk2);
        // 칸이 모자라면 못 켠다
        assert!(!sc.start_variant(Sc55Variant::ScB55));
        assert!(!sc.load_variant(Sc55Variant::ScB55, 3, &[0u8; 0x1000]), "SC-B55 칸 3 은 1 MiB");
        assert!(sc.load_variant(Sc55Variant::ScB55, 3, &vec![0u8; 0x100000]));
        assert!(!sc.load_variant(Sc55Variant::ScB55, 4, &[0u8; 0x1000]), "SC-B55 는 칸 4 를 안 씀");
        assert!(!sc.load_variant(Sc55Variant::Scc1a, 2, &vec![0u8; 0x200000]), "원판 계열 웨이브는 1 MiB");
        sc.close();
        assert!(!sc.start_variant(Sc55Variant::Sc55St));
    });
}

/// 소리를 재서 (표본 합) 돌려준다: 음 하나를 눌렀다 뗀다.
fn note_energy(sc: &mut Sc55, ch: u8) -> i64 {
    let (mut l, mut r) = ([0i32; 512], [0i32; 512]);
    sc.midi(0x90 + ch);
    sc.midi(60);
    sc.midi(110);
    let mut e = 0i64;
    for _ in 0..100 {
        sc.render(&mut l, &mut r);
        e += l.iter().map(|&x| i64::from((x - 512).abs())).sum::<i64>();
    }
    sc.midi(0x80 + ch);
    sc.midi(60);
    sc.midi(0);
    for _ in 0..100 {
        sc.render(&mut l, &mut r);
    }
    e
}

/// SC-155: 램이 빈 채로는 프로그램 체인지가 안 먹는다 (LCD 가 "001*STANDARD" 에 머문다).
/// `factory_reset` 뒤에는 악기가 바뀌고 LCD 도 따라간다.
#[test]
fn sc155_program_change_after_factory_reset() {
    big_stack(|| {
        let v = Sc55Variant::Sc155;
        let Some(mut sc) = boot_files(v, files_of(v)) else { return };
        assert!(sc.factory_reset());
        let (mut l, mut r) = ([0i32; 512], [0i32; 512]);
        for _ in 0..300 {
            sc.render(&mut l, &mut r);
        }
        sc.reset();
        for _ in 0..130 {
            sc.render(&mut l, &mut r);
        }
        sc.midi(0xC0);
        sc.midi(0);
        for _ in 0..50 {
            sc.render(&mut l, &mut r);
        }
        let e0 = note_energy(&mut sc, 0);
        let lcd0 = sc.lcd_text();
        sc.midi(0xC0);
        sc.midi(8);
        for _ in 0..50 {
            sc.render(&mut l, &mut r);
        }
        let e8 = note_energy(&mut sc, 0);
        let lcd8 = sc.lcd_text();
        eprintln!("SC-155 pc0 {e0} {:?} / pc8 {e8} {:?}", String::from_utf8_lossy(&lcd0), String::from_utf8_lossy(&lcd8));
        assert!(e0 > 1_000_000 && e8 > 1_000_000, "소리가 나야 한다 {e0} {e8}");
        assert_ne!(lcd0, lcd8, "LCD 가 바뀌어야 한다");
        let diff = (e0 - e8).abs();
        assert!(diff * 50 > e0, "프로그램 0 과 8 의 소리가 달라야 한다: {e0} vs {e8}");
        // 다른 파트(채널 2)도 따라간다
        sc.midi(0xC1);
        sc.midi(40);
        for _ in 0..50 {
            sc.render(&mut l, &mut r);
        }
        let e40 = note_energy(&mut sc, 1);
        assert!((e40 - e0).abs() * 50 > e0, "채널 2 프로그램 40: {e40} vs {e0}");
    });
}

/// 전면 단추(`GsSynth::set_buttons`)가 변종 펌웨어에 닿는지 본다: INSTRUMENT ▶ 를 0.3 초 누르면 LCD 글이 바뀌고, 전원(0 번)은 무시한다.
/// 전면판이 있는 SC-155 만 확인한다 (SC-55ST 는 LCD 가 비어 단추가 안 먹고, SC-B55·SCC-1A 는 코어가 전면판 없는 변종으로 봄 — 전면창 단추 표에도 SC-55ST 는 뺐다).
#[test]
fn sc155_front_buttons_reach_the_lcd() {
    use crate::gs::GsSynth;
    big_stack(|| {
        let v = Sc55Variant::Sc155;
        let Some(mut sc) = boot_files(v, files_of(v)) else { return };
        let (mut l, mut r) = ([0i32; 480], [0i32; 480]);
        let mut run = |sc: &mut Sc55, n: usize| (0..n / 480).for_each(|_| GsSynth::render(sc, &mut l, &mut r));
        run(&mut sc, 48_000 * 8);
        let before = GsSynth::panel(&*sc).map(|(t, _)| t);
        assert!(before.is_some());
        GsSynth::set_buttons(&mut *sc, 1); // 전원: 무시
        run(&mut sc, 48_000 / 3);
        assert!(sc.ready());
        assert_eq!(GsSynth::panel(&*sc).map(|(t, _)| t), before);
        GsSynth::set_buttons(&mut *sc, 1 << button::INST_R);
        run(&mut sc, 48_000 / 3);
        GsSynth::set_buttons(&mut *sc, 0);
        run(&mut sc, 48_000 / 3);
        let after = GsSynth::panel(&*sc).map(|(t, _)| t);
        assert_ne!(after, before, "INSTRUMENT ▶ 를 눌러도 LCD 가 그대로: {:?}", after.map(|t| t.map(char::from)));
    });
}
