// made in Kim.T.W. 수정일 : 2026-12-27
//! 텍스트 붙여넣기: 파일 내용을 키 입력으로 (CR LF → CR, 탭 → 빈칸, 7비트 밖의 글자는 버림).
//! X86APPLEII 2.9.11 `paste_feed` 를 옮김.

pub const DIR: &str = "TEXT";

/// `SCREENnnnn.TXT` 다음 번호. 다른 이름이면 1
pub fn next_screen(name: &str) -> u16 {
    name.get(..6).filter(|p| p.eq_ignore_ascii_case("SCREEN")).and_then(|_| name.get(6..10)).and_then(|d| d.parse::<u16>().ok()).map_or(1, |n| n + 1)
}
/// 읽는 파일의 한도 (C 판과 같음. 긴 것은 앞부분만)
pub const MAX: usize = 32768;

pub fn usable(name: &str) -> bool {
    let ext = name.len().checked_sub(4).and_then(|i| name.get(i..));
    !name.starts_with("._") && ext.is_some_and(|e| e.eq_ignore_ascii_case(".txt") || e.eq_ignore_ascii_case(".bas"))
}

/// 어디까지 넣었는지
#[derive(Default, Clone, Copy)]
pub struct Paste {
    len: usize,
    pos: usize,
}

impl Paste {
    /// 앞 `len` 바이트를 처음부터
    pub fn start(&mut self, len: usize) {
        *self = Self { len, pos: 0 };
    }

    pub fn stop(&mut self) {
        *self = Self::default();
    }

    pub fn active(&self) -> bool {
        self.pos < self.len
    }

    /// 글자를 `room` 개까지 `key` 로
    pub fn feed(&mut self, text: &[u8], mut room: usize, mut key: impl FnMut(u8)) {
        while room > 0 && self.pos < self.len.min(text.len()) {
            let mut c = text[self.pos];
            self.pos += 1;
            if c == b'\n' {
                if self.pos >= 2 && text[self.pos - 2] == b'\r' {
                    continue;
                }
                c = b'\r';
            }
            if c == b'\t' {
                c = b' ';
            }
            if c.is_ascii() && (c >= 0x20 || c == b'\r') {
                key(c);
                room -= 1;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_ends_tabs_and_bom() {
        let text = b"\xEF\xBB\xBF10\tA\r\nB\nC\x01\xEC\x9D";
        let (mut p, mut got) = (Paste::default(), Vec::new());
        p.start(text.len());
        while p.active() {
            p.feed(text, 2, |c| got.push(c));
        }
        assert_eq!(got, b"10 A\rB\rC");
        p.start(text.len());
        p.stop();
        assert!(!p.active());
    }

    #[test]
    fn names() {
        assert!(usable("a.txt") && usable("긴 이름.BAS"));
        assert!(!usable("a.dsk") && !usable("._a.txt") && !usable("txt"));
    }
}
