// made in Kim.T.W. 수정일 : 2026-12-27
//! 카드의 바깥쪽: 프린터·직렬로 나온 글자를 글 파일 모양으로, PC 시각을 시계 카드의 모양으로.

/// 나온 글을 두는 폴더
pub const DIR: &str = "PRINTER";
/// 파일 이름의 머리 (프린터, 직렬)
pub const STEM: [&str; 2] = ["PRINT", "SERIAL"];
/// 파일 하나의 한도
pub const MAX: usize = 256 << 10;

/// 모인 글
pub struct Page {
    pub text: &'static mut [u8],
    pub n: usize,
    after_cr: bool,
}

impl Page {
    pub fn new(text: &'static mut [u8]) -> Self {
        Self { text, n: 0, after_cr: false }
    }

    /// Apple 의 글자를 더한다: 비트 7 을 떼고 CR 은 CR+LF 로 (뒤따르는 LF 는 버림), 그 밖의 제어 글자는 버림
    pub fn feed(&mut self, data: &[u8]) {
        for c in data.iter().map(|c| c & 0x7F) {
            let bytes: &[u8] = match c {
                b'\r' => b"\r\n",
                b'\n' if !self.after_cr => b"\r\n",
                b'\t' | 0x0C | 0x20..0x7F => &[c],
                _ => b"",
            };
            self.after_cr = c == b'\r';
            if let Some(to) = self.text.get_mut(self.n..self.n + bytes.len()) {
                to.copy_from_slice(bytes);
                self.n += bytes.len();
            }
        }
    }

    /// 거의 찼는지 (다음 파일로 넘어갈 때)
    pub fn full(&self) -> bool {
        self.n + 0x3000 > self.text.len()
    }

    pub fn clear(&mut self) {
        self.n = 0;
    }
}

/// `PRINT0001.TXT` 의 번호. 다른 이름이면 0
pub fn number(stem: &str, name: &str) -> u32 {
    let Some((head, tail)) = name.split_at_checked(stem.len()) else { return 0 };
    let Some((digits, ext)) = tail.split_at_checked(4) else { return 0 };
    if head.eq_ignore_ascii_case(stem) && ext.eq_ignore_ascii_case(".TXT") && digits.bytes().all(|c| c.is_ascii_digit()) { digits.parse().unwrap_or(0) } else { 0 }
}

/// 1904-01-01 부터의 초 → `[연, 월, 일, 시, 분, 초]` ([`crate::gsnv::mac_seconds`] 의 거꾸로)
pub fn civil(seconds: i64) -> [i32; 6] {
    let (day, s) = (seconds.div_euclid(86_400), seconds.rem_euclid(86_400));
    // 0000-03-01 부터의 날수
    let z = day - 24_107 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    [year, month, doy - (153 * mp + 2) / 5 + 1, s / 3600, s / 60 % 60, s % 60].map(|v| v as i32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gsnv::mac_seconds;

    #[test]
    fn text_becomes_a_pc_file() {
        let mut p = Page::new(Box::leak(vec![0; 32].into_boxed_slice()));
        p.feed(b"\x89N\xC8\xC9\x8D\x8Ab\x8Ac\x07\x1B");
        assert_eq!(&p.text[..p.n], b"\tNHI\r\nb\r\nc");
        p.feed(&[b'x'; 100]);
        assert_eq!(p.n, 32);
    }

    #[test]
    fn file_numbers() {
        assert_eq!((number("PRINT", "print0012.txt"), number("SERIAL", "SERIAL0003.TXT")), (12, 3));
        assert_eq!((number("PRINT", "PRINT12.TXT"), number("PRINT", "프린트0001.TXT"), number("PRINT", "")), (0, 0, 0));
    }

    #[test]
    fn civil_undoes_mac_seconds() {
        for t in [[1904, 1, 1, 0, 0, 0], [2000, 2, 29, 23, 59, 59], [2026, 12, 27, 9, 5, 7], [2100, 3, 1, 0, 0, 1], [2027, 1, 1, 12, 0, 0]] {
            assert_eq!(civil(mac_seconds(t)), t);
        }
    }
}
