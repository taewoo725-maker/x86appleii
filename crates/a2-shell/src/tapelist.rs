// made in Kim.T.W. 수정일 : 2026-12-29
//! 테이프 창이 기억하는 것(최근 테이프, 소리, 빠르게)과 파일 이름 규칙. `SystemROMS/Common/TAPES.INI` 에 따로 둔다 (기종과 상관없음).

use crate::disklist::Name;
use core::fmt::Write;

pub const PATH: &str = "SystemROMS/Common/TAPES.INI";
pub const OLD_PATH: &str = "INI/TAPES.INI";
/// 꽂이에 보이는 최근 테이프 수
pub const RECENT: usize = 8;
/// [`PATH`] 크기 한도
pub const MAX: usize = 2048;

/// 넣을 수 있는 파일인가. `._` 로 시작하는 것은 맥의 곁파일
pub fn usable(name: &str) -> bool {
    let ext = name.len().checked_sub(4).and_then(|i| name.get(i..));
    name.len() > 4 && !name.starts_with("._") && ext.is_some_and(|e| e.eq_ignore_ascii_case(".wav"))
}

/// `TAPEnnnn.WAV` 의 다음 번호. 다른 이름이면 1
pub fn next_number(name: &str) -> u32 {
    let digits = name.get(..4).filter(|h| h.eq_ignore_ascii_case("TAPE")).and_then(|_| name.get(4..8)).filter(|d| d.bytes().all(|b| b.is_ascii_digit()));
    digits.filter(|_| usable(name)).and_then(|d| d.parse::<u32>().ok()).map_or(1, |n| n + 1)
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Prefs {
    /// 최근 테이프 (맨 앞이 가장 최근)
    pub recent: [Name; RECENT],
    pub n: usize,
    /// 테이프 소리를 스피커로 듣기
    pub sound: bool,
    /// 읽고 쓰는 동안 최대 속도
    pub fast: bool,
}

impl Default for Prefs {
    fn default() -> Self {
        Self { recent: [Name::EMPTY; RECENT], n: 0, sound: true, fast: false }
    }
}

impl Prefs {
    /// 최근 목록의 맨 앞으로
    pub fn push(&mut self, name: Name) {
        self.remove(name);
        self.recent.copy_within(..RECENT - 1, 1);
        self.recent[0] = name;
        self.n = (self.n + 1).min(RECENT);
    }

    /// 목록에서 뺀다 (파일이 없어졌을 때)
    pub fn remove(&mut self, name: Name) {
        if let Some(i) = self.recent[..self.n].iter().position(|x| x.as_str().eq_ignore_ascii_case(name.as_str())) {
            self.recent.copy_within(i + 1..self.n, i);
            self.n -= 1;
            self.recent[self.n] = Name::EMPTY;
        }
    }

    pub fn parse(data: &[u8]) -> Self {
        let mut p = Self::default();
        for line in data.split(|&b| b == b'\n' || b == b'\r').filter_map(|l| core::str::from_utf8(l).ok()) {
            match line.split_once('=') {
                Some(("Sound", v)) => p.sound = v != "0",
                Some(("Fast", v)) => p.fast = v == "1",
                Some(("Recent", v)) if p.n < RECENT && usable(v) && !v.contains(['/', '\\']) => {
                    if let Some(name) = Name::new(v) {
                        p.recent[p.n] = name;
                        p.n += 1;
                    }
                }
                _ => {}
            }
        }
        p
    }

    /// 파일 내용을 `out` 에 쓰고 길이를 돌려준다
    pub fn write(&self, out: &mut [u8]) -> usize {
        let mut t = Out(out, 0);
        let _ = write!(t, "; X86APPLEII tapes (written automatically)\r\nSound={}\r\nFast={}\r\n", u8::from(self.sound), u8::from(self.fast));
        for name in &self.recent[..self.n] {
            let _ = write!(t, "Recent={}\r\n", name.as_str());
        }
        t.1
    }
}

struct Out<'a>(&'a mut [u8], usize);

impl Write for Out<'_> {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        let end = self.1 + s.len();
        self.0.get_mut(self.1..end).ok_or(core::fmt::Error)?.copy_from_slice(s.as_bytes());
        self.1 = end;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert!(usable("a.wav") && usable("게임.WAV") && !usable(".wav") && !usable("._a.wav") && !usable("a.mp3"));
        for (s, n) in [("TAPE0001.WAV", 2), ("tape0123.wav", 124), ("TAPE12.WAV", 1), ("GAME.WAV", 1), ("테이프.wav", 1)] {
            assert_eq!(next_number(s), n, "{s}");
        }
    }

    #[test]
    fn recent_goes_first_without_repeats_and_survives_a_file() {
        let name = |i: usize| Name::new(&format!("T{i}.WAV")).unwrap();
        let mut p = Prefs { sound: false, fast: true, ..Prefs::default() };
        (0..10).for_each(|i| p.push(name(i)));
        assert_eq!((p.n, p.recent[0], p.recent[7]), (8, name(9), name(2)));
        p.push(name(5));
        assert_eq!((p.n, p.recent[0], p.recent[1]), (8, name(5), name(9)));
        p.remove(name(9));
        assert_eq!((p.n, p.recent[1]), (7, name(8)));
        let mut b = [0; MAX];
        let n = p.write(&mut b);
        assert_eq!(Prefs::parse(&b[..n]), p);
        assert_eq!(Prefs::parse(b"\xFF\xFE\nRecent=../a.wav\nRecent=x.dsk\nnoise"), Prefs::default());
        // 이름이 아주 길어도 넘치지 않는다
        (0..8).for_each(|i| p.push(Name::new(&format!("{}{i}.wav", "가".repeat(38))).unwrap()));
        let n = p.write(&mut b);
        assert_eq!(Prefs::parse(&b[..n]), p);
    }
}
