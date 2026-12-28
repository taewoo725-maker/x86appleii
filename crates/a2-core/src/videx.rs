// made in Kim.T.W. 수정일 : 2026-12-27
//! Videx Videoterm (][+ 의 80칸 카드, 슬롯 3). 펌웨어(1 KB)와 글자 ROM(2 KB)은 `SystemROMS` 에 있는 것을 읽는다.
//!
//! `$C300~$C3FF` = 펌웨어의 마지막 쪽, `$C800~$CBFF` = 펌웨어, `$CC00~$CDFF` = 화면 메모리 2 KB 의 한 쪽.
//! `$C0B0~$C0BF`: 건드린 주소의 비트 2·3 이 화면 메모리의 쪽, 짝수 = 6845 레지스터 번호, 홀수 = 그 값.
//! 80칸 화면은 주석기 0(`$C059` 켬)이고 글자 화면일 때 보인다.

use crate::state::{Reader, Writer};

pub(crate) struct Videx {
    rom: [u8; 1024],
    chars: [u8; 2048],
    /// 펌웨어, 글자 ROM 을 넣었는지
    loaded: [bool; 2],
    vram: [u8; 2048],
    /// 6845 의 레지스터
    reg: [u8; 18],
    addr: u8,
    page: u8,
    /// `$C800~$CFFF` 를 이 카드가 쓰고 있음
    active: bool,
}

impl Videx {
    pub const STATE: usize = 2048 + 18 + 3;

    pub const fn new() -> Self {
        Self { rom: [0; 1024], chars: [0; 2048], loaded: [false; 2], vram: [0; 2048], reg: [0; 18], addr: 0, page: 0, active: false }
    }

    pub fn load_rom(&mut self, image: &[u8]) -> bool {
        let Ok(rom) = <&[u8; 1024]>::try_from(image) else { return false };
        (self.rom, self.loaded[0]) = (*rom, true);
        true
    }

    pub fn load_chars(&mut self, image: &[u8]) -> bool {
        let Ok(rom) = <&[u8; 2048]>::try_from(image) else { return false };
        (self.chars, self.loaded[1]) = (*rom, true);
        true
    }

    /// ROM 둘이 다 있음. 없으면 빈 슬롯과 같다
    pub fn ready(&self) -> bool {
        self.loaded == [true; 2]
    }

    pub fn reset(&mut self, cold: bool) {
        self.active = false;
        if cold {
            (self.vram, self.reg, self.addr, self.page) = ([0; 2048], [0; 18], 0, 0);
        }
    }

    /// `$C0B0~$C0BF`
    pub fn io(&mut self, n: u8, write: bool, v: u8) -> Option<u8> {
        self.page = n >> 2 & 3;
        let r = usize::from(self.addr);
        match (n & 1, write) {
            (0, true) => self.addr = v & 31,
            (1, true) => {
                if let Some(x) = self.reg.get_mut(r).filter(|_| r < 16) {
                    *x = v;
                }
            }
            // 커서·광펜 주소만 읽힌다
            (1, false) => return Some(if (14..18).contains(&r) { self.reg[r] } else { 0 }),
            _ => return None,
        }
        Some(0)
    }

    /// `$C300~$C3FF`. 건드리면 `$C800` 쪽이 이 카드의 것이 된다
    pub fn slot_rom(&mut self, lo: u8) -> u8 {
        self.active = true;
        self.rom[0x300 + usize::from(lo)]
    }

    pub fn select(&mut self) {
        self.active = true;
    }

    /// `$C800~$CFFF`. 이 카드의 것이 아니면 `None`
    pub fn read(&mut self, a: u16) -> Option<u8> {
        if a == 0xCFFF {
            self.active = false;
        }
        if !self.active {
            return None;
        }
        match a {
            0xC800..0xCC00 => Some(self.rom[usize::from(a - 0xC800)]),
            0xCC00..0xCE00 => Some(self.vram[usize::from(self.page) * 512 + usize::from(a & 0x1FF)]),
            _ => None,
        }
    }

    pub fn write(&mut self, a: u16, v: u8) {
        if a == 0xCFFF {
            self.active = false;
        } else if self.active && (0xCC00..0xCE00).contains(&a) {
            self.vram[usize::from(self.page) * 512 + usize::from(a & 0x1FF)] = v;
        }
    }

    fn word(&self, hi: usize) -> usize {
        usize::from(self.reg[hi]) << 8 | usize::from(self.reg[hi + 1])
    }

    /// 80칸 화면의 글 ([`crate::video::text`] 와 같은 꼴)
    pub fn text(&self, out: &mut [u8]) -> usize {
        let start = self.word(12);
        let mut n = 0;
        for row in 0..24 {
            let mut line = [b' '; 80];
            for (col, ch) in line.iter_mut().enumerate() {
                let c = self.vram[(start + row * 80 + col) & 0x7FF] & 0x7F;
                if (0x20..0x7F).contains(&c) {
                    *ch = c;
                }
            }
            let end = line.iter().rposition(|&c| c != b' ').map_or(0, |e| e + 1);
            for &b in line[..end].iter().chain(b"\r\n") {
                if let Some(o) = out.get_mut(n) {
                    *o = b;
                    n += 1;
                }
            }
        }
        n
    }

    /// 표시 줄 `y`(0~191). 글자는 7×9 점인데 화면이 192 줄이라 8째·9째 줄을 겹쳐 24줄 × 8 로 그린다
    pub fn line(&self, y: usize, blink: bool, o: &mut [u8]) {
        let (row, cy) = (y / 8, y % 8);
        let (start, cursor) = (self.word(12), self.word(14) & 0x7FF);
        // R10 비트 6·5: 켬, 끔, 빠른 깜빡임, 느린 깜빡임
        let shows = match self.reg[10] >> 5 & 3 {
            0 => true,
            1 => false,
            _ => blink,
        };
        let lines = usize::from(self.reg[10] & 31)..=usize::from(self.reg[11] & 31);
        let under_cursor = lines.contains(&cy) || cy == 7 && lines.contains(&8);
        for (col, cell) in o.as_chunks_mut::<7>().0.iter_mut().take(80).enumerate() {
            let at = (start + row * 80 + col) & 0x7FF;
            let c = self.vram[at];
            let glyph = usize::from(c & 0x7F) * 16;
            let mut bits = self.chars[glyph + cy];
            if cy == 7 {
                bits |= self.chars[glyph + 8];
            }
            if (c & 0x80 != 0) ^ (shows && at == cursor && under_cursor) {
                bits = !bits;
            }
            for (x, p) in cell.iter_mut().enumerate() {
                *p = if bits & (0x80 >> x) != 0 { 15 } else { 0 };
            }
        }
    }

    pub fn write_state(&self, w: &mut Writer<'_>) {
        w.bytes(&self.vram);
        w.bytes(&self.reg);
        w.bytes(&[self.addr, self.page, u8::from(self.active)]);
    }

    pub fn read_state(&mut self, r: &mut Reader<'_>) {
        r.bytes(&mut self.vram);
        r.bytes(&mut self.reg);
        (self.addr, self.page, self.active) = (r.u8() & 31, r.u8() & 3, r.flag());
    }
}
