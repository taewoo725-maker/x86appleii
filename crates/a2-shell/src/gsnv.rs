// made in Kim.T.W. 수정일 : 2026-12-29
//! IIgs 의 지워지지 않는 것: 제어판 설정(배터리 RAM 256 바이트)과 시계. 파일 `SystemROMS/Apple IIgs/BRAM.BIN`.
//! 시계는 PC 시계와의 차이(초)만 남긴다 — 꺼 둔 동안에도 시간이 간다.

pub const DIRS: [&str; 2] = ["SystemROMS", "SystemROMS/Apple IIgs"];
pub const PATH: &str = "SystemROMS/Apple IIgs/BRAM.BIN";
pub const OLD_PATH: &str = "INI/APPLE2GS/BRAM.BIN";
/// 표시 4 + 배터리 RAM 256 + 시계 차이 8
pub const SIZE: usize = 268;
const MAGIC: &[u8; 4] = b"A2GS";

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Nv {
    pub ram: [u8; 256],
    /// IIgs 시계 - PC 시계 (초)
    pub offset: i64,
}

impl Default for Nv {
    fn default() -> Self {
        Self { ram: [0; 256], offset: 0 }
    }
}

impl Nv {
    pub fn encode(&self) -> [u8; SIZE] {
        let mut out = [0; SIZE];
        out[..4].copy_from_slice(MAGIC);
        out[4..260].copy_from_slice(&self.ram);
        out[260..].copy_from_slice(&self.offset.to_le_bytes());
        out
    }

    /// 크기나 표시가 다르면 `None`
    pub fn decode(data: &[u8]) -> Option<Self> {
        if data.len() != SIZE || &data[..4] != MAGIC {
            return None;
        }
        let mut ram = [0; 256];
        ram.copy_from_slice(&data[4..260]);
        let mut offset = [0; 8];
        offset.copy_from_slice(&data[260..]);
        Some(Self { ram, offset: i64::from_le_bytes(offset) })
    }
}

/// `[연, 월, 일, 시, 분, 초]` → IIgs 시계의 값 (1904-01-01 부터의 초)
pub fn mac_seconds([y, mo, d, h, mi, s]: [i32; 6]) -> i64 {
    // 3월을 첫 달로 세면 윤일이 해 끝에 온다
    let (y, mo, d) = (i64::from(y), i64::from(mo), i64::from(d));
    let y = y - i64::from(mo <= 2);
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * ((mo + 9) % 12) + 2) / 5 + d - 1;
    let days_1970 = era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468;
    (days_1970 + 24_107) * 86_400 + i64::from(h) * 3600 + i64::from(mi) * 60 + i64::from(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_junk() {
        let mut nv = Nv { offset: -3600, ..Nv::default() };
        nv.ram[7] = 0x5A;
        assert_eq!(Nv::decode(&nv.encode()), Some(nv));
        assert_eq!(Nv::decode(&nv.encode()[1..]), None);
        assert_eq!(Nv::decode(&[0; SIZE]), None);
    }

    #[test]
    fn seconds_since_1904() {
        assert_eq!(mac_seconds([1904, 1, 1, 0, 0, 0]), 0);
        assert_eq!(mac_seconds([1970, 1, 1, 0, 0, 0]), 2_082_844_800);
        assert_eq!(mac_seconds([2000, 3, 1, 0, 0, 1]) - mac_seconds([2000, 2, 28, 0, 0, 0]), 2 * 86_400 + 1);
    }
}
