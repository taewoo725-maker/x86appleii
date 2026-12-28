// made in Kim.T.W. 수정일 : 2026-12-13
//! Roland CM-64 — MT-32 (LA 음원, Munt 이식 [`crate::mt32`]) 과 CM-32P (PCM 음원, [`crate::cm32p`]) 를 한 상자에 담은 것.
//!
//! 실기처럼 MIDI IN 한 줄을 두 보드에 똑같이 보낸다: MT-32 는 채널 2~10, CM-32P 는 채널 11~16 에만 응답하고 나머지는 알아서 무시한다.
//! 두 보드 모두 32 kHz 라 출력은 표본마다 더하면 된다 (CM-32P 의 24비트 값은 `>> 8` 로 16비트에 맞춤).
//! 이 상자는 이미 만들어 둔 두 보드와 웨이브 공간을 **빌려** 묶을 뿐이다 (보드는 합쳐 수 MiB 라 호출 쪽이 따로 펌웨어 페이지에 놓고 읽는다).

use crate::cm32p::board::Cm32p;
use crate::mt32::Synth;

/// CM-64 한 대 (빌려 묶은 모습)
pub struct Cm64<'a> {
    /// LA 음원 (MT-32) — 롬을 이미 열어 둔 것
    pub mt: &'a mut Synth,
    /// PCM 음원 (CM-32P) — `setup` 을 이미 한 것
    pub pcm: &'a mut Cm32p,
    /// 풀어 둔 CM-32P 웨이브 공간 ([`crate::cm32p::wave`])
    pub waves: &'a [u8],
}

impl<'a> Cm64<'a> {
    /// 두 보드와 웨이브 공간을 묶는다
    pub fn new(mt: &'a mut Synth, pcm: &'a mut Cm32p, waves: &'a [u8]) -> Self {
        Self { mt, pcm, waves }
    }

    /// MIDI 바이트를 두 보드에 모두 보낸다. CM-32P 쪽은 3125 B/s 로 들어가므로 줄이 넘치면 뒤쪽이 버려진다
    pub fn midi(&mut self, bytes: &[u8]) {
        self.mt.parse_stream(bytes);
        for &b in bytes {
            let _ = self.pcm.midi_in(b);
        }
    }

    /// 스테레오 인터리브(L,R) 표본을 `out.len() / 2` 개 만든다
    pub fn render(&mut self, out: &mut [i16]) {
        self.mt.render(out);
        for f in out.as_chunks_mut::<2>().0.iter_mut() {
            // MT-32 은 48 kHz 로 나오므로 CM-32P(32 kHz)도 48 kHz 로 바꿔 더한다
            let (l, r) = self.pcm.render_48k(self.waves);
            f[0] = f[0].saturating_add(l.clamp(-32768, 32767) as i16);
            f[1] = f[1].saturating_add(r.clamp(-32768, 32767) as i16);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cm32p::wave::{SPACE_SIZE, clear_space, descramble_bank};
    use std::path::PathBuf;

    fn dir() -> PathBuf {
        match std::env::var_os("X86MSX_MIDISOUND") {
            Some(p) => PathBuf::from(p).join("MT32"),
            None => PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../local/MidiSound/MT32"),
        }
    }

    /// 두 보드가 각자의 채널에서만 소리를 내는지 (롬 없으면 건너뜀)
    #[test]
    fn each_board_answers_its_own_channels() {
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(|| {
                let d = dir();
                let (Ok(mc), Ok(mp), Ok(cp)) = (
                    std::fs::read(d.join("MT32_CONTROL.ROM")),
                    std::fs::read(d.join("MT32_PCM.ROM")),
                    std::fs::read(d.join("cm-32_p__1.0.0.am27c512.7d.ic9")),
                ) else {
                    eprintln!("SKIP: 롬 없음");
                    return;
                };
                let mut space = vec![0u8; SPACE_SIZE];
                clear_space(&mut space);
                for b in 0..3 {
                    let Ok(raw) = std::fs::read(d.join(format!("cm32p_wave{b}.bin"))) else {
                        eprintln!("SKIP: 웨이브 롬 없음");
                        return;
                    };
                    assert!(descramble_bank(&raw, b, &mut space));
                }
                let peak_of = |ch: u8| {
                    let mut mt = Box::new(Synth::new());
                    let mut pcm = Box::new(Cm32p::new());
                    assert!(mt.open(&mc, &mp).is_ok() && pcm.setup(&cp));
                    let mut c = Cm64::new(&mut mt, &mut pcm, &space);
                    let mut buf = vec![0i16; 2 * 1024];
                    for _ in 0..32 * 6 {
                        c.render(&mut buf);
                    }
                    c.midi(&[0x90 | ch, 60, 100]);
                    let mut peak = 0i32;
                    for _ in 0..32 * 2 {
                        c.render(&mut buf);
                        peak = peak.max(buf.iter().map(|&v| i32::from(v).abs()).max().unwrap_or(0));
                    }
                    peak
                };
                let (mt, pcm, none) = (peak_of(2), peak_of(10), peak_of(0));
                eprintln!("ch3(MT-32)={mt} ch11(CM-32P)={pcm} ch1={none}");
                assert!(mt > 0 && pcm > 0 && none == 0);
            })
            .unwrap()
            .join()
            .unwrap();
    }
}
