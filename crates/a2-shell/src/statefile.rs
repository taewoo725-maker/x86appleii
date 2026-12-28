// made in Kim.T.W. 수정일 : 2026-12-28
//! 상태 파일: 머리(속도, 드라이브의 파일 이름과 쓰기 금지) + 코어 상태. `STATES/<기종>/` 에 둔다.
//! C 판의 상태 파일과는 형식이 달라 서로 읽지 못한다.

use crate::disklist::Name;
use a2_core::state::{STATE_MAX, STATE_SIZE};

pub const DIR: &str = "STATES";
pub const QUICK: &str = "QUICK.STA";
/// "상태 저장"을 켠 기종이 끌 때 남기는 파일
pub const AUTO: &str = "AUTO.STA";
const MAGIC: &[u8; 8] = b"X86A2R01";
/// 이름 칸 = 길이 1 + 이름 120
const NAME: usize = 121;
const HEAD: usize = 8 + 4 + 2 * NAME;
/// 가장 큰 상태 파일 (꽂은 카드에 따라 다름)
pub const SIZE: usize = HEAD + STATE_MAX;

/// 코어 상태가 `body` 바이트일 때의 파일 크기
pub const fn file_size(body: usize) -> usize {
    HEAD + body
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Head {
    /// 1·2·4 배, 0 = 최대
    pub speed: u8,
    pub protect: [bool; 2],
    pub disk: [Option<Name>; 2],
}

/// `out`(길이 [`SIZE`]) 앞부분에 머리를 쓰고, 코어 상태를 쓸 나머지를 돌려준다
pub fn write_head<'a>(h: &Head, out: &'a mut [u8]) -> Option<&'a mut [u8]> {
    let (head, body) = out.get_mut(..SIZE)?.split_at_mut(HEAD);
    head.fill(0);
    head[..8].copy_from_slice(MAGIC);
    head[8] = h.speed;
    head[9] = u8::from(h.protect[0]);
    head[10] = u8::from(h.protect[1]);
    for (d, name) in h.disk.iter().enumerate() {
        if let Some(n) = name {
            let at = 12 + d * NAME;
            head[at] = n.as_str().len() as u8;
            head[at + 1..at + 1 + n.as_str().len()].copy_from_slice(n.as_str().as_bytes());
        }
    }
    Some(body)
}

/// 상태 파일일 수 있는 크기인지 (꼭 맞는지는 코어가 구성을 보고 안다)
pub fn fits(len: usize) -> bool {
    (file_size(STATE_SIZE)..=SIZE).contains(&len)
}

/// 머리와 코어 상태로 나눈다. 상태 파일이 아니거나 크기가 다르면 `None`
pub fn read(data: &[u8]) -> Option<(Head, &[u8])> {
    if !fits(data.len()) || &data[..8] != MAGIC {
        return None;
    }
    let mut h = Head { speed: match data[8] { s @ (0 | 1 | 2 | 4) => s, _ => 1 }, protect: [data[9] != 0, data[10] != 0], disk: [None; 2] };
    for (d, name) in h.disk.iter_mut().enumerate() {
        let at = 12 + d * NAME;
        let len = usize::from(data[at]);
        if len >= NAME {
            return None;
        }
        if len > 0 {
            *name = Some(Name::new(core::str::from_utf8(&data[at + 1..at + 1 + len]).ok()?)?);
        }
    }
    Some((h, &data[HEAD..]))
}

/// `STATE0001.STA` 꼴의 다음 번호: 있는 이름 중 가장 큰 번호 + 1
pub fn next_number<'a>(names: impl Iterator<Item = &'a str>) -> u32 {
    let number = |n: &str| {
        let b = n.as_bytes();
        (b.len() == 13 && b[..5].eq_ignore_ascii_case(b"STATE") && b[9..].eq_ignore_ascii_case(b".STA") && b[5..9].iter().all(u8::is_ascii_digit)).then(|| b[5..9].iter().fold(0, |v, &c| v * 10 + u32::from(c - b'0')))
    };
    names.filter_map(number).max().unwrap_or(0) + 1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn head_round_trip_and_bad_files() {
        let h = Head { speed: 4, protect: [true, false], disk: [Name::new("a.po"), Name::new("긴 이름.dsk")] };
        let mut f = vec![0xEE; SIZE];
        write_head(&h, &mut f).unwrap().fill(7);
        let (got, body) = read(&f).unwrap();
        assert_eq!(got, h);
        assert!(body.len() == STATE_MAX && body.iter().all(|&b| b == 7));
        assert!(read(&f[1..]).is_none());
        assert!(read(&f[..file_size(STATE_SIZE)]).is_some());
        assert!(read(&f[..file_size(STATE_SIZE) - 1]).is_none());
        f[12] = 200;
        assert!(read(&f).is_none());
    }

    #[test]
    fn numbering() {
        assert_eq!(next_number([].into_iter()), 1);
        assert_eq!(next_number(["QUICK.STA", "state0007.sta", "STATE0002.STA", "STATEABCD.STA"].into_iter()), 8);
    }
}
