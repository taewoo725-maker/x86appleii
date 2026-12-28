// made in Kim.T.W. 수정일 : 2026-12-27
//! 할당 없이 숫자·글을 한 줄로 만드는 작은 버퍼. 넘치면 그 조각을 버린다.

use core::fmt::Write;

#[derive(Clone, Copy)]
pub struct Buf<const N: usize> {
    b: [u8; N],
    n: usize,
}

impl<const N: usize> Default for Buf<N> {
    fn default() -> Self {
        Self { b: [0; N], n: 0 }
    }
}

impl<const N: usize> Buf<N> {
    pub fn of(args: core::fmt::Arguments<'_>) -> Self {
        let mut t = Self::default();
        let _ = t.write_fmt(args);
        t
    }

    pub fn as_str(&self) -> &str {
        core::str::from_utf8(&self.b[..self.n]).unwrap_or("")
    }
}

impl<const N: usize> Write for Buf<N> {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        let end = self.n + s.len();
        self.b.get_mut(self.n..end).ok_or(core::fmt::Error)?.copy_from_slice(s.as_bytes());
        self.n = end;
        Ok(())
    }
}

/// "14.9 GB" 꼴 (1024 단위)
pub fn size(bytes: u64) -> Buf<16> {
    const UNITS: [&str; 4] = ["KB", "MB", "GB", "TB"];
    let (mut tenths, mut u) = (bytes.saturating_mul(10) / 1024, 0);
    while tenths >= 10240 && u + 1 < UNITS.len() {
        tenths /= 1024;
        u += 1;
    }
    Buf::of(format_args!("{}.{} {}", tenths / 10, tenths % 10, UNITS[u]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_and_overflow() {
        assert_eq!(size(512 << 20).as_str(), "512.0 MB");
        assert_eq!(size(15_931_539_456).as_str(), "14.8 GB");
        assert_eq!(size(0).as_str(), "0.0 KB");
        assert_eq!(Buf::<4>::of(format_args!("ab{}", core::hint::black_box("cde"))).as_str(), "ab");
    }
}
