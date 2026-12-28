// made in Kim.T.W. 수정일 : 2026-12-27
//! IIgs 의 상태 저장·불러오기. 메모리가 4 MB 를 넘으므로 256 바이트 쪽마다 "한 값뿐" 이면 줄여 쓴다.
//! 디스크 **내용** 은 넣지 않는다 (8비트 기종의 `state.rs` 와 같은 규칙: 그때의 디스크를 먼저 넣고 [`Iigs::load_state`]).
//!
//! 모양: 머리 32 바이트 (표시 8, ROM 8, 검사값 8, 빠른 RAM 크기 4, 덩어리 길이 4) + 덩어리들 (이름 4, 길이 4, 내용).
//! 모르는 덩어리는 건너뛰고, 작은 덩어리가 짧으면 모자란 뒤쪽은 0 으로 읽는다 → 뒤에 필드를 더해도 예전 것이 읽힌다.

use super::{Board, Iigs, LINE_TICKS, LINES, SLOW_SIZE};
use crate::ensoniq::RAM_SIZE;
use crate::disk2::Disk2;
use crate::state::{Fields, StateError};

const MAGIC: &[u8; 8] = b"A2GSST01";
const HEAD: usize = 32;
const PAGE: usize = 256;
/// 작은 덩어리 하나의 가장 큰 크기
const PART: usize = 1024;
const DISK2: usize = 17 + 2 * 24;

const MEMORY: [&[u8; 4]; 3] = [b"FAST", b"SLOW", b"SRAM"];
const PARTS: [&[u8; 4]; 7] = [b"CPU ", b"BORD", b"ADB ", b"RTC ", b"SCC ", b"DSK2", b"SND "];

/// 빠른 RAM 이 `fast` 바이트일 때 상태가 가장 클 때의 크기
pub const fn max_size(fast: usize) -> usize {
    let memory = fast + SLOW_SIZE + RAM_SIZE;
    HEAD + memory + memory / PAGE + 10 * (8 + PART)
}

fn print(data: &[u8]) -> u64 {
    let mix = |h: u64, v: u64| (h ^ v).wrapping_mul(0x100_0000_01B3).rotate_left(29);
    let (words, rest) = data.as_chunks::<8>();
    let h = words.iter().fold(0xCBF2_9CE4_8422_2325, |h, w| mix(h, u64::from_le_bytes(*w)));
    rest.iter().fold(h, |h, &b| mix(h, b.into()))
}

/// 쪽마다 `0 값` 또는 `1 내용 256`. 쓴 길이
fn pack(data: &[u8], out: &mut [u8]) -> Option<usize> {
    let mut n = 0;
    for page in data.as_chunks::<PAGE>().0 {
        if page.iter().all(|&b| b == page[0]) {
            out.get_mut(n..n + 2)?.copy_from_slice(&[0, page[0]]);
            n += 2;
        } else {
            let to = out.get_mut(n..n + 1 + PAGE)?;
            to[0] = 1;
            to[1..].copy_from_slice(page);
            n += 1 + PAGE;
        }
    }
    Some(n)
}

/// 쪽마다 `each(번호, 값 또는 내용)`. 모양이 틀리면 `None`, 아니면 쪽 수
fn unpack(mut data: &[u8], mut each: impl FnMut(usize, Result<u8, &[u8]>)) -> Option<usize> {
    let mut page = 0;
    while let Some((&kind, rest)) = data.split_first() {
        let take = match kind {
            0 => 1,
            1 => PAGE,
            _ => return None,
        };
        let (body, rest) = rest.split_at_checked(take)?;
        each(page, if kind == 0 { Ok(body[0]) } else { Err(body) });
        (data, page) = (rest, page + 1);
    }
    Some(page)
}

/// 덩어리 하나를 떼어 낸다: 이름, 내용, 나머지
fn chunk(data: &[u8]) -> Option<(&[u8], &[u8], &[u8])> {
    let (name, rest) = data.split_at_checked(4)?;
    let (len, rest) = rest.split_first_chunk::<4>()?;
    let (body, rest) = rest.split_at_checked(u32::from_le_bytes(*len) as usize)?;
    Some((name, body, rest))
}

fn word(data: &[u8], at: usize) -> u32 {
    data[at..].first_chunk().map_or(0, |b| u32::from_le_bytes(*b))
}

impl Board<'_> {
    fn fields(&mut self, f: &mut Fields<'_>) {
        for v in [
            &mut self.store80, &mut self.ramrd, &mut self.ramwrt, &mut self.intcxrom, &mut self.altzp, &mut self.slotc3rom, &mut self.col80, &mut self.altchar, &mut self.text, &mut self.mixed,
            &mut self.page2, &mut self.hires, &mut self.intc8rom, &mut self.lcram, &mut self.lcram2, &mut self.lcprewrite, &mut self.lcwrite, &mut self.rombank, &mut self.an3,
        ] {
            f.flag(v);
        }
        for v in [
            &mut self.motors, &mut self.shadow, &mut self.speed, &mut self.newvideo, &mut self.slotsel, &mut self.textcolor, &mut self.border, &mut self.lang, &mut self.mono, &mut self.diskreg,
            &mut self.clkdata, &mut self.clkctl, &mut self.vgcint, &mut self.inten, &mut self.intflag, &mut self.hdd.err, &mut self.hdd.x, &mut self.hdd.y,
        ] {
            f.u8(v);
        }
        f.u32(&mut self.ticks);
        f.u32(&mut self.frame);
        f.u64(&mut self.time);
        // 뒤에 더한 칸: 옛 상태 파일에는 없어 0 이 들어온다
        f.u64(&mut self.paddle_start);
        self.ticks %= LINE_TICKS * LINES;
    }
}

impl Iigs<'_> {
    /// 상태가 어느 ROM 에서 만들어졌는지
    fn rom_print(&self) -> u64 {
        print(self.board.rom)
    }

    fn part(&mut self, name: &[u8], f: &mut Fields<'_>) {
        let (c, b) = (&mut self.cpu, &mut self.board);
        match name {
            b"CPU " => {
                for v in [&mut c.pc, &mut c.a, &mut c.x, &mut c.y, &mut c.s, &mut c.d] {
                    f.u16(v);
                }
                for v in [&mut c.dbr, &mut c.pbr, &mut c.p, &mut c.irq] {
                    f.u8(v);
                }
                for v in [&mut c.e, &mut c.stopped, &mut c.waiting, &mut c.nmi] {
                    f.flag(v);
                }
                f.u64(&mut c.cycles);
            }
            b"BORD" => b.fields(f),
            b"ADB " => b.adb.fields(f),
            b"RTC " => b.rtc.fields(f),
            b"SCC " => b.scc.iter_mut().for_each(|s| s.fields(f)),
            b"DSK2" => {
                f.part(&mut b.disk, DISK2, Disk2::write_state, Disk2::read_state);
                f.u8(&mut b.disk.iwm_mode);
                f.u8(&mut b.disk.phases);
                f.flag(&mut b.disk.sel35);
                f.flag(&mut b.disk.hdsel);
                for d in &mut b.disk.d35 {
                    f.u8(&mut d.cyl);
                    f.flag(&mut d.outward);
                    f.flag(&mut d.motor);
                    d.cyl = d.cyl.min(79);
                }
            }
            b"SND " => b.sound.fields(f),
            _ => {}
        }
    }

    /// 지금 상태를 `out` 에 쓰고 길이를 돌려준다. `out` 이 [`max_size`] 만 하면 언제나 된다
    pub fn save_state(&mut self, out: &mut [u8]) -> Option<usize> {
        let mut n = HEAD;
        let head = |out: &mut [u8], at: usize, name: &[u8; 4], len: usize| {
            out[at..at + 4].copy_from_slice(name);
            out[at + 4..at + 8].copy_from_slice(&(len as u32).to_le_bytes());
        };
        for name in PARTS {
            let body = out.get_mut(n + 8..n + 8 + PART)?;
            let mut f = Fields { data: body, n: 0, load: false };
            self.part(name, &mut f);
            let len = f.n;
            head(out, n, name, len);
            n += 8 + len;
        }
        let b = &self.board;
        for (name, memory) in MEMORY.into_iter().zip([&b.fast[..b.size], &*b.slow, &b.sound.doc.ram]) {
            let len = pack(memory, out.get_mut(n + 8..)?)?;
            head(out, n, name, len);
            n += 8 + len;
        }
        let check = print(&out[HEAD..n]);
        out[..8].copy_from_slice(MAGIC);
        out[8..16].copy_from_slice(&self.rom_print().to_le_bytes());
        out[16..24].copy_from_slice(&check.to_le_bytes());
        out[24..28].copy_from_slice(&(self.board.size as u32).to_le_bytes());
        out[28..32].copy_from_slice(&((n - HEAD) as u32).to_le_bytes());
        Some(n)
    }

    /// 넣을 수 있는 상태인지 (디스크를 바꾸기 전에 확인). 내용이 온전한지까지 본다
    pub fn check_state(&self, data: &[u8]) -> Result<(), StateError> {
        if data.len() < HEAD || &data[..8] != MAGIC || word(data, 28) as usize != data.len() - HEAD || data[16..24] != print(&data[HEAD..]).to_le_bytes() {
            return Err(StateError::Bad);
        }
        if data[8..16] != self.rom_print().to_le_bytes() {
            return Err(StateError::OtherRom);
        }
        if word(data, 24) as usize != self.board.size {
            return Err(StateError::OtherMemory);
        }
        let sizes = [self.board.size, SLOW_SIZE, RAM_SIZE];
        let (mut rest, mut seen, mut parts) = (&data[HEAD..], [false; 3], 0);
        let mut bad = false;
        while !rest.is_empty() {
            let (name, body, next) = chunk(rest).ok_or(StateError::Bad)?;
            if let Some(i) = MEMORY.iter().position(|m| m[..] == *name) {
                // 같은 덩어리가 두 번 오거나 하나라도 크기가 틀리면 버린다
                bad |= seen[i] || unpack(body, |_, _| {}) != Some(sizes[i] / PAGE);
                seen[i] = true;
            } else if PARTS.iter().any(|p| p[..] == *name) {
                parts += usize::from(body.len() <= PART);
            }
            rest = next;
        }
        if !bad && seen == [true; 3] && parts == PARTS.len() { Ok(()) } else { Err(StateError::Bad) }
    }

    /// 상태를 넣는다. 실패하면 기계는 그대로다
    pub fn load_state(&mut self, data: &[u8]) -> Result<(), StateError> {
        self.check_state(data)?;
        let mut rest = &data[HEAD..];
        while let Some((name, body, next)) = chunk(rest) {
            let b = &mut self.board;
            let memory: Option<&mut [u8]> = match MEMORY.iter().position(|m| m[..] == *name) {
                Some(0) => Some(b.fast),
                Some(1) => Some(b.slow),
                Some(_) => Some(&mut b.sound.doc.ram),
                None => None,
            };
            if let Some(memory) = memory {
                unpack(body, |page, what| {
                    let to = &mut memory[page * PAGE..][..PAGE];
                    match what {
                        Ok(v) => to.fill(v),
                        Err(all) => to.copy_from_slice(all),
                    }
                });
            } else if body.len() <= PART {
                let mut all = [0; PART];
                all[..body.len()].copy_from_slice(body);
                self.part(name, &mut Fields { data: &mut all, n: 0, load: true });
            }
            rest = next;
        }
        let b = &mut self.board;
        (b.hdd.pending, b.hdd.busy_until) = (false, [0; 2]);
        b.sound.begin();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::super::ROM_SIZE;
    use super::*;
    use std::vec;

    /// 뱅크 0 의 $300 에서 스피커를 울리며 메모리를 채우는 프로그램. ROM 은 시험용
    fn machine_rom() -> std::vec::Vec<u8> {
        let mut rom = vec![0u8; ROM_SIZE];
        #[rustfmt::skip]
        let code = [
            0xA9, 0x0F, 0x8D, 0x3C, 0xC0,       // LDA #$0F, STA $C03C (음량)
            0xAD, 0x30, 0xC0,                   // LDA $C030
            0xE6, 0x10, 0xD0, 0xF9,             // INC $10, BNE (스피커)
            0xE6, 0x11, 0xA5, 0x11, 0x92, 0x12, // INC $11, LDA $11, STA ($12)
            0xE6, 0x12, 0x80, 0xEF,             // INC $12, BRA (스피커)
        ];
        rom[0x1F000..0x1F000 + code.len()].copy_from_slice(&code);
        (rom[0x1FFFC], rom[0x1FFFD]) = (0x00, 0xF0);
        rom
    }

    #[test]
    fn replay_is_the_same_and_junk_is_refused() {
        let rom = machine_rom();
        let (mut fast, mut slow) = (vec![0; 0x40000], vec![0; SLOW_SIZE]);
        let mut g = Iigs::new(&mut fast, &mut slow, &rom);
        g.board.sound.doc.ram[5] = 9;
        g.board.adb.press(b'A');
        g.board.rtc.ram[3] = 0x5A;
        let run = |g: &mut Iigs<'_>| {
            let (mut all, mut some) = (vec![], [0; 1024]);
            for _ in 0..20 {
                g.run_frame();
                let n = g.audio(&mut some);
                all.extend_from_slice(&some[..n]);
            }
            all
        };
        run(&mut g);
        let mut saved = vec![0; max_size(0x40000)];
        let n = g.save_state(&mut saved).unwrap();
        saved.truncate(n);
        assert!(n < 0x20000, "빈 메모리는 줄어든다: {n}");
        let sound = run(&mut g);
        assert!(sound.iter().any(|&s| s > 1000));
        let mut after = vec![0; max_size(0x40000)];
        let m = g.save_state(&mut after).unwrap();

        // 새로 켠 기계에 넣고 같은 시간을 돌리면 상태가 똑같다
        let (mut fast2, mut slow2) = (vec![0xEE; 0x40000], vec![0xEE; SLOW_SIZE]);
        let mut h = Iigs::new(&mut fast2, &mut slow2, &rom);
        assert_eq!(h.load_state(&saved), Ok(()));
        assert_eq!((h.board.sound.doc.ram[5], h.board.adb.key(), h.board.rtc.ram[3]), (9, 0xC1, 0x5A));
        // 만들다 만 표본 하나는 상태에 없어 앞의 몇 개만 다를 수 있다
        let again = run(&mut h);
        assert!(again.len().abs_diff(sound.len()) <= 1);
        let mut second = vec![0; max_size(0x40000)];
        let k = h.save_state(&mut second).unwrap();
        assert!(after[..m] == second[..k]);

        // 깨졌거나 다른 ROM·메모리
        let mut bad = saved.clone();
        bad[1000] ^= 1;
        assert_eq!(h.load_state(&bad), Err(StateError::Bad));
        assert_eq!(h.load_state(&saved[..n - 1]), Err(StateError::Bad));
        assert_eq!(h.load_state(&[]), Err(StateError::Bad));
        let mut rom2 = rom.clone();
        rom2[0] = 1;
        let (mut f3, mut s3) = (vec![0; 0x40000], vec![0; SLOW_SIZE]);
        assert_eq!(Iigs::new(&mut f3, &mut s3, &rom2).load_state(&saved), Err(StateError::OtherRom));
        let (mut f4, mut s4) = (vec![0; 0x80000], vec![0; SLOW_SIZE]);
        assert_eq!(Iigs::new(&mut f4, &mut s4, &rom).load_state(&saved), Err(StateError::OtherMemory));
    }

    /// 뒤에 필드를 더한 판이 예전 상태를 읽는 길: 짧은 덩어리와 모르는 덩어리
    #[test]
    fn short_and_unknown_chunks() {
        let rom = machine_rom();
        let (mut fast, mut slow) = (vec![0; 0x40000], vec![0; SLOW_SIZE]);
        let mut g = Iigs::new(&mut fast, &mut slow, &rom);
        let mut s = vec![0; max_size(0x40000)];
        let n = g.save_state(&mut s).unwrap();
        s.truncate(n);
        s.extend_from_slice(b"NEW!\x02\0\0\0ab");
        let len = ((s.len() - HEAD) as u32).to_le_bytes();
        s[28..32].copy_from_slice(&len);
        let check = print(&s[HEAD..]).to_le_bytes();
        s[16..24].copy_from_slice(&check);
        assert_eq!(g.load_state(&s), Ok(()));
    }
}
