// made in Kim.T.W. 수정일 : 2026-12-10
//! CM-32P 보드 시험 (CM-32P 의 PCM 부분은 MIDI 채널 11~16 에 응답 — MT-32 쪽이 2~10). 롬(저작권)은 저장소에 없다 — `X86MSX_MIDISOUND`(기본 `<저장소>/local/MidiSound`) 아래 `MT32/` 에서 읽고, 없으면 알리고 건너뛴다.

use super::board::Cm32p;
use super::wave::{SPACE_SIZE, clear_space, descramble_bank};
use std::path::PathBuf;

fn dir() -> PathBuf {
    match std::env::var_os("X86MSX_MIDISOUND") {
        Some(p) => PathBuf::from(p).join("MT32"),
        None => PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../local/MidiSound/MT32"),
    }
}

/// 롬을 읽어 (프로그램 롬, 웨이브 공간) 을 만든다. 없으면 None
fn roms() -> Option<(Vec<u8>, Vec<u8>)> {
    let d = dir();
    let prog = std::fs::read(d.join("cm-32_p__1.0.0.am27c512.7d.ic9")).ok()?;
    let mut space = vec![0u8; SPACE_SIZE];
    clear_space(&mut space);
    for b in 0..3 {
        let raw = std::fs::read(d.join(format!("cm32p_wave{b}.bin"))).ok()?;
        if !descramble_bank(&raw, b, &mut space) {
            return None;
        }
    }
    Some((prog, space))
}

fn text(b: &Cm32p) -> String {
    (0..2)
        .map(|r| String::from_utf8_lossy(&b.lcd().line(r)).into_owned())
        .collect::<Vec<_>>()
        .join("|")
}

/// 큰 스택에서 돌린다 (보드가 1.2 MiB)
fn big<F: FnOnce() + Send + 'static>(f: F) {
    std::thread::Builder::new().stack_size(32 << 20).spawn(f).unwrap().join().unwrap();
}

#[test]
fn boots_and_shows_text() {
    big(|| {
        let Some((prog, space)) = roms() else {
            eprintln!("SKIP: CM-32P 롬 없음");
            return;
        };
        let mut b = Box::new(Cm32p::new());
        assert!(b.setup(&prog));
        let mut peak = 0i32;
        for _ in 0..32_000 * 4 {
            let (l, r) = b.render_sample(&space);
            peak = peak.max(l.abs()).max(r.abs());
        }
        let t = text(&b);
        eprintln!("LCD: {t:?} peak={peak}");
        assert!(t.trim_matches(&[' ', '|'][..]).len() > 3, "LCD 에 글자가 없다: {t:?}");
    });
}

#[test]
fn midi_note_makes_sound() {
    big(|| {
        let Some((prog, space)) = roms() else {
            eprintln!("SKIP: CM-32P 롬 없음");
            return;
        };
        let mut b = Box::new(Cm32p::new());
        assert!(b.setup(&prog));
        for _ in 0..32_000 * 3 {
            b.render_sample(&space);
        }
        for &x in &[0x9Au8, 60, 100] {
            b.midi_in(x);
        }
        let mut peak = 0i32;
        for _ in 0..32_000 * 2 {
            let (l, r) = b.render_sample(&space);
            peak = peak.max(l.abs()).max(r.abs());
        }
        eprintln!("ch11 note peak={peak} LCD={:?}", text(&b));
        assert!(peak > 0, "소리가 안 난다");
    });
}
