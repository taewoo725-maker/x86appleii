// made in Kim.T.W. 수정일 : 2026-12-29
//! 드라이브마다 최근에 넣은 파일 8개 (X86MSX `recent.rs` 처럼 새 것이 맨 위, 같은 것은 맨 위로).
//! USB 의 `SystemROMS/Common/RECENT.INI` 에 `Drive1_0=0:\DISKS\폴더\이름` 꼴로 남긴다. 모든 기종이 함께 쓴다.

use crate::config;
use crate::disklist::Name;
use crate::folders;
use core::fmt::Write;

pub const PATH: &str = "SystemROMS/Common/RECENT.INI";
pub const OLD_PATH: &str = "INI/RECENT.INI";
/// 자리마다 개수
pub const N: usize = 8;
/// 자리: 드라이브 1·2, 하드 디스크 1·2
pub const PLACES: usize = 4;
/// 파일 크기 한도 (32줄 × 가장 긴 줄보다 큼)
pub const MAX: usize = 8192;
const KEYS: [&str; PLACES] = ["Drive1", "Drive2", "Hard1", "Hard2"];
fn dirs() -> [&'static str; PLACES] {
    [folders::disk(), folders::disk(), folders::hard(), folders::hard()]
}

#[derive(Clone, PartialEq, Debug)]
pub struct Recent {
    list: [[Option<Name>; N]; PLACES],
}

impl Default for Recent {
    fn default() -> Self {
        Self::new()
    }
}

impl Recent {
    pub const fn new() -> Self {
        Self { list: [[None; N]; PLACES] }
    }

    /// 맨 위에 넣는다. 이미 있으면 그것을 맨 위로. 달라졌으면 `true`
    pub fn add(&mut self, place: usize, name: Name) -> bool {
        let l = &mut self.list[place];
        let at = l.iter().position(|x| *x == Some(name)).unwrap_or(N - 1);
        if at == 0 {
            return false;
        }
        l.copy_within(..at, 1);
        l[0] = Some(name);
        true
    }

    /// 없어진 파일을 목록에서 뺀다
    pub fn remove(&mut self, place: usize, name: Name) {
        let l = &mut self.list[place];
        if let Some(at) = l.iter().position(|x| *x == Some(name)) {
            l.copy_within(at + 1.., at);
            l[N - 1] = None;
        }
    }

    pub fn get(&self, place: usize, i: usize) -> Option<Name> {
        *self.list.get(place)?.get(i)?
    }

    pub fn parse(&mut self, data: &[u8]) {
        *self = Self::new();
        for line in config::lines(data) {
            let Some((k, v)) = line.split_once('=') else { continue };
            let Some((place, i)) = k.split_once('_') else { continue };
            let Some(p) = KEYS.iter().position(|x| x.eq_ignore_ascii_case(place)) else { continue };
            if let ([d @ b'0'..=b'9'], Some(name)) = (i.as_bytes(), config::file_name(v, dirs()[p]).or_else(|| config::file_name(v, [folders::OLD_DISK, folders::OLD_DISK, folders::OLD_HARD, folders::OLD_HARD][p])))
                && let Some(slot) = self.list[p].get_mut(usize::from(d - b'0'))
            {
                *slot = Some(name);
            }
        }
        // 빠진 번호를 앞으로 당긴다
        for l in &mut self.list {
            let mut n = 0;
            for i in 0..N {
                if l[i].is_some() {
                    l.swap(n, i);
                    n += 1;
                }
            }
        }
    }

    /// 파일 내용을 `out` 에 쓰고 길이를 돌려준다
    pub fn write(&self, out: &mut [u8]) -> usize {
        let mut t = config::Text { out, n: 0 };
        let _ = write!(t, "; X86APPLEII recent files (written automatically)\r\n; 만든이: KimTaeWoo\r\n; 도와준이: Lee.J.H\r\n");
        for ((l, key), dir) in self.list.iter().zip(KEYS).zip(dirs()) {
            for (i, name) in l.iter().flatten().enumerate() {
                let _ = write!(t, "{key}_{i}=0:\\{}\\{}\r\n", config::Back(dir), config::Back(name.as_str()));
            }
        }
        t.n
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn n(s: &str) -> Name {
        Name::new(s).unwrap()
    }

    #[test]
    fn newest_on_top_and_moves_up() {
        let mut r = Recent::new();
        for i in 0..10 {
            assert!(r.add(0, n(&format!("g{i}.dsk"))));
        }
        assert_eq!((r.get(0, 0), r.get(0, 7), r.get(1, 0)), (Some(n("g9.dsk")), Some(n("g2.dsk")), None));
        assert!(r.add(0, n("g5.dsk")) && !r.add(0, n("g5.dsk")));
        assert_eq!((r.get(0, 0), r.get(0, 1), r.get(0, 5)), (Some(n("g5.dsk")), Some(n("g9.dsk")), Some(n("g4.dsk"))));
        r.remove(0, n("g9.dsk"));
        assert_eq!((r.get(0, 1), r.get(0, 7)), (Some(n("g8.dsk")), None));
    }

    #[test]
    fn file_round_trip() {
        let mut r = Recent::new();
        r.add(0, n("게임/모험 1.dsk"));
        r.add(0, n("b.po"));
        r.add(3, n("big.hdv"));
        let mut out = [0; MAX];
        let len = r.write(&mut out);
        let text = core::str::from_utf8(&out[..len]).unwrap();
        assert!(text.contains("Drive1_1=0:\\Storage Device\\DISK\\게임\\모험 1.dsk\r\n"), "{text}");
        let mut got = Recent::new();
        got.parse(&out[..len]);
        assert_eq!(got, r);
        // 다른 폴더·깨진 번호는 버리고 앞으로 당긴다
        got.parse(b"Drive1_3=0:\\DISKS\\a.dsk\r\nDrive1_9=0:\\DISKS\\b.dsk\r\nDrive1_0=0:\\GAMES\\c.dsk\r\nDrive1_=x\r\nDrive1_1=0:\\DISKS\\..\\x.dsk\r\n");
        assert_eq!((got.get(0, 0), got.get(0, 1)), (Some(n("a.dsk")), None));
    }

    /// 가장 긴 이름으로 가득 차도 들어간다
    #[test]
    fn fits() {
        let mut r = Recent::new();
        for p in 0..PLACES {
            for i in 0..N {
                r.add(p, n(&format!("{i}{}", "x".repeat(119))));
            }
        }
        let mut out = [0; MAX];
        let len = r.write(&mut out);
        let mut got = Recent::new();
        got.parse(&out[..len]);
        assert_eq!(got, r);
    }
}
