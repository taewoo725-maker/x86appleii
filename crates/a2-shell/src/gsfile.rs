// made in Kim.T.W. 수정일 : 2026-12-27
//! Apple IIgs 의 상태 파일: 머리(속도, 5.25·하드 디스크의 파일 이름과 쓰기 금지) + 코어 상태. `STATES/APPLE2GS/` 에 둔다.
//! 머리에 자기 길이가 있어, 뒤에 칸을 더해도 예전 파일이 읽힌다.

use crate::disklist::Name;

const MAGIC: &[u8; 8] = b"X86A2G01";
/// 이름 칸 = 길이 1 + 이름 120
const NAME: usize = 121;
/// 표시 8, 머리 길이 2, 속도 1, 쓰기 금지 4, 빈칸 1, 이름 넷
pub const HEAD: usize = 16 + 4 * NAME;

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Head {
    /// 1·2·4 배, 0 = 최대
    pub speed: u8,
    /// 5.25 드라이브 1·2, 하드 디스크 1·2
    pub protect: [bool; 4],
    pub disk: [Option<Name>; 4],
}

impl Head {
    pub fn write(&self, out: &mut [u8]) {
        let out = &mut out[..HEAD];
        out.fill(0);
        out[..8].copy_from_slice(MAGIC);
        out[8..10].copy_from_slice(&(HEAD as u16).to_le_bytes());
        out[10] = self.speed;
        for (to, &p) in out[11..15].iter_mut().zip(&self.protect) {
            *to = u8::from(p);
        }
        for (to, name) in out[16..].as_chunks_mut::<NAME>().0.iter_mut().zip(&self.disk) {
            if let Some(n) = name {
                let n = n.as_str().as_bytes();
                to[0] = n.len() as u8;
                to[1..1 + n.len()].copy_from_slice(n);
            }
        }
    }

    /// 머리와 코어 상태로 나눈다. 상태 파일이 아니면 `None`
    pub fn read(data: &[u8]) -> Option<(Self, &[u8])> {
        if data.len() < HEAD || &data[..8] != MAGIC {
            return None;
        }
        let len = usize::from(u16::from_le_bytes([data[8], data[9]]));
        let body = data.get(len..).filter(|_| len >= HEAD)?;
        let mut h = Self { speed: match data[10] { s @ (0 | 1 | 2 | 4) => s, _ => 1 }, protect: [11, 12, 13, 14].map(|i| data[i] != 0), disk: [None; 4] };
        for (from, name) in data[16..HEAD].as_chunks::<NAME>().0.iter().zip(&mut h.disk) {
            let n = usize::from(from[0]);
            if n > 0 {
                *name = Some(Name::new(core::str::from_utf8(from.get(1..1 + n)?).ok()?)?);
            }
        }
        Some((h, body))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_longer_head_and_junk() {
        let h = Head { speed: 2, protect: [true, false, false, true], disk: [None, Name::new("긴 이름.dsk"), Name::new("GSOS.po"), None] };
        let mut f = vec![0xEE; HEAD];
        h.write(&mut f);
        f.extend_from_slice(b"core");
        assert_eq!(Head::read(&f), Some((h, &b"core"[..])));
        // 나중 판의 긴 머리
        let mut long = f.clone();
        long.splice(HEAD..HEAD, [7; 10]);
        long[8..10].copy_from_slice(&(HEAD as u16 + 10).to_le_bytes());
        assert_eq!(Head::read(&long), Some((h, &b"core"[..])));
        assert_eq!(Head::read(&f[1..]), None);
        assert_eq!(Head::read(&f[..100]), None);
        f[16] = 200;
        assert_eq!(Head::read(&f), None);
    }
}
