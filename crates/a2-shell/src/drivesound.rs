// made in Kim.T.W. 수정일 : 2026-12-29
//! 5.25 드라이브 소리: 모터 도는 잔잔한 잡음과 머리가 움직일 때의 딸깍. 녹음 없이 만들어 낸다.

/// 딸깍 하나의 길이 (48 kHz 표본, 4 ms)
const CLICK: u32 = 192;
/// 한 화면에 내는 딸깍의 한도
const MOST: u32 = 4;

#[derive(Default)]
pub struct DriveSound {
    rng: u32,
    low: i32,
    click: u32,
    seen: u32,
}

impl DriveSound {
    pub const fn new() -> Self {
        Self { rng: 0x2545_F491, low: 0, click: 0, seen: 0 }
    }

    /// 이번 화면의 소리를 `buf` 에 더한다. `steps` 는 머리가 지금까지 움직인 횟수
    pub fn add(&mut self, motor: bool, steps: u32, buf: &mut [i16]) {
        let moved = steps.wrapping_sub(self.seen).min(MOST);
        self.seen = steps;
        let every = (buf.len() / moved.max(1) as usize).max(1);
        for (i, s) in buf.iter_mut().enumerate() {
            if moved > 0 && i % every == 0 && i / every < moved as usize {
                self.click = CLICK;
            }
            if !motor && self.click == 0 {
                continue;
            }
            self.rng ^= self.rng << 13;
            self.rng ^= self.rng >> 17;
            self.rng ^= self.rng << 5;
            let noise = (self.rng >> 16) as i32 - 32768;
            // 낮은 소리만 남긴 잡음이 모터
            self.low += (noise - self.low) / 24;
            let mut v = if motor { self.low / 8 } else { 0 };
            if self.click > 0 {
                v += noise / 6 * self.click as i32 / CLICK as i32;
                self.click -= 1;
            }
            *s = (i32::from(*s) + v).clamp(-32768, 32767) as i16;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn silent_until_the_drive_moves() {
        let mut d = DriveSound::new();
        let mut buf = [0i16; 800];
        d.add(false, 0, &mut buf);
        assert!(buf.iter().all(|&s| s == 0));
        d.add(true, 0, &mut buf);
        let hum = buf.iter().map(|s| s.unsigned_abs()).max().unwrap();
        assert!(hum > 0 && hum < 2000, "{hum}");
        buf = [0; 800];
        d.add(false, 1, &mut buf);
        assert!(buf[..192].iter().any(|s| s.unsigned_abs() > 2000));
        assert!(buf[200..].iter().all(|&s| s == 0));
    }
}
