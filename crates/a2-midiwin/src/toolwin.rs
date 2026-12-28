// made in Kim.T.W. 수정일 : 2026-12-27
//! 힙 없는 글 조각(X86MSX `toolwin::Txt`)

/// 짧은 글 만들기용 고정 크기 글 상자
#[derive(Clone, Copy)]
pub struct Txt<const N: usize> {
    b: [u8; N],
    n: usize,
}

impl<const N: usize> Txt<N> {
    pub const fn new() -> Self {
        Self { b: [0; N], n: 0 }
    }
    pub fn from(s: &str) -> Self {
        let mut t = Self::new();
        t.push(s);
        t
    }
    /// 덧붙이기 (넘치면 글자 경계에서 자름)
    pub fn push(&mut self, s: &str) -> &mut Self {
        for ch in s.chars() {
            let mut tmp = [0u8; 4];
            let e = ch.encode_utf8(&mut tmp).as_bytes();
            if self.n + e.len() > N {
                break;
            }
            self.b[self.n..self.n + e.len()].copy_from_slice(e);
            self.n += e.len();
        }
        self
    }
    pub fn num(&mut self, v: u64) -> &mut Self {
        let mut d = [0u8; 20];
        let mut k = 0;
        let mut v = v;
        loop {
            d[k] = b'0' + (v % 10) as u8;
            k += 1;
            v /= 10;
            if v == 0 {
                break;
            }
        }
        while k > 0 {
            k -= 1;
            if self.n < N {
                self.b[self.n] = d[k];
                self.n += 1;
            }
        }
        self
    }
    pub fn as_str(&self) -> &str {
        core::str::from_utf8(&self.b[..self.n]).unwrap_or("")
    }
    pub fn len(&self) -> usize {
        self.n
    }
    pub fn is_empty(&self) -> bool {
        self.n == 0
    }
    pub fn clear(&mut self) {
        self.n = 0;
    }
}

impl<const N: usize> core::fmt::Write for Txt<N> {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        self.push(s);
        Ok(())
    }
}

impl<const N: usize> Default for Txt<N> {
    fn default() -> Self {
        Self::new()
    }
}

/// 창 위 PC 포인터 한 번 (9.0.23 `mouse_frame` 의 창 쪽): 움직임·눌림·휠
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Ptr {
    /// 포인터 자리 (화면 화소)
    pub x: i32,
    pub y: i32,
    /// 이번에 움직였는가
    pub moved: bool,
    /// 이번에 새로 눌린 단추 비트 (1 왼쪽, 2 오른쪽)
    pub press: u8,
    /// 왼쪽 단추를 누르고 있는가
    pub held: bool,
    /// 휠 줄 수 (양수 = 위, 한 번에 15 까지)
    pub wheel: i32,
}
