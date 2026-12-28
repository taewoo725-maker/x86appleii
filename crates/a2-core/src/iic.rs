// made in Kim.T.W. 수정일 : 2026-12-27
//! //c 본체에만 있는 것: ROM 둘째 뱅크, 내장 마우스(직교 신호)와 인터럽트, 직렬 포트 2개(6551).
//! X86APPLEII 2.9.11 `src/apple2.c` 의 //c 부분을 옮김. 프린터·모뎀은 아직 잇지 않아 보낸 글자는 버린다.

/// `Cpu::irq` 의 비트 (C판과 같은 값)
pub(crate) const IRQ_VBL: u8 = 8;
pub(crate) const IRQ_XY: u8 = 16;

#[derive(Clone, Copy, Default)]
pub(crate) struct Switches {
    pub romsw: bool,
    pub ioudis: bool,
    pub vblmask: bool,
    pub xymask: bool,
    pub x0edge: bool,
    pub y0edge: bool,
    pub xirq: bool,
    pub yirq: bool,
    pub mx0: bool,
    pub my0: bool,
    pub mx1: bool,
    pub my1: bool,
}

pub(crate) struct Iic {
    /// ROM 둘째 뱅크 ($C000~$FFFF). 16 KB ROM 이면 쓰지 않는다
    pub rom2: [u8; 0x4000],
    pub rom32: bool,
    pub sw: Switches,
    /// 아직 직교 신호로 내보내지 않은 마우스 움직임
    pub mcount_x: i32,
    pub mcount_y: i32,
    pub button: bool,
    pub acia_cmd: [u8; 2],
    pub acia_ctl: [u8; 2],
    /// 걸려 있는 인터럽트 (명령마다 `Cpu::irq` 로 옮긴다)
    pub irq: u8,
    /// //c+ 에만 있는 것
    pub plus: Plus,
}

/// 1 MHz 사이클로 잰 시간 (5 ms, 52 ms)
const SLOW_SHORT: u64 = 5_102;
const SLOW_SLOT: u64 = 53_065;

/// //c+: 4 MHz 가속기(Zip 호환)와 MIG (3.5 드라이브 고르기, RAM 2 KB). 동작은 MAME `apple2e.cpp` 를 참고.
/// 느려지는 시간은 MAME 의 값이며 실기와 대조하지 않았다
pub(crate) struct Plus {
    pub unlocked: bool,
    pub stage: u8,
    pub fast: bool,
    /// 비트 0 = 스피커, 비트 n = 슬롯 n 을 건드리면 잠시 1 MHz
    pub slotspk: u8,
    /// 비트 6 = 패들을 읽으면 잠시 1 MHz
    pub gameio: u8,
    pub no_delay: bool,
    /// 이 시각(1 MHz 사이클)까지 1 MHz
    pub slow_until: u64,
    /// 4 MHz 에서 아직 1 MHz 사이클이 안 된 몫
    pub frac: u8,
    pub mig_page: u16,
    pub mig_ram: [u8; 0x800],
}

impl Plus {
    fn new() -> Self {
        Self { unlocked: false, stage: 0, fast: true, slotspk: 0xE4, gameio: 0x40, no_delay: false, slow_until: 0, frac: 0, mig_page: 0, mig_ram: [0; 0x800] }
    }

    /// 리셋 선: 잠그고 4 MHz 로. MIG RAM 은 남는다
    fn reset(&mut self) {
        (self.unlocked, self.stage, self.fast, self.slotspk, self.gameio, self.no_delay, self.slow_until) = (false, 0, true, 0xE4, 0x40, false, 0);
    }

    pub(crate) fn turbo(&self, now: u64) -> bool {
        self.fast && now >= self.slow_until
    }

    /// `$C0xx` 를 건드림: 정해진 곳이면 잠시 1 MHz
    pub(crate) fn touch(&mut self, lo: u8, now: u64) {
        let (on, time) = match lo {
            0x30..0x40 => (self.slotspk & 1 != 0, SLOW_SHORT),
            0x70 => (self.gameio & 0x40 != 0, SLOW_SHORT),
            0x90.. => (self.slotspk & (1 << ((lo & 0x7F) >> 4)) != 0, SLOW_SLOT),
            _ => (false, 0),
        };
        if on && !self.no_delay {
            self.slow_until = now + time;
        }
    }

    /// `$C05A~$C05F` 에 쓰기
    pub(crate) fn write(&mut self, lo: u8, v: u8) {
        if lo == 0x5A {
            // $5A 를 잇달아 네 번 = 잠금 풀기, $A5 = 잠금, 그 밖 = 1 MHz
            match v {
                0x5A if !self.unlocked => {
                    self.stage += 1;
                    if self.stage == 4 {
                        (self.unlocked, self.stage) = (true, 0);
                    }
                }
                0x5A => {}
                0xA5 => (self.unlocked, self.stage) = (false, 0),
                _ if self.unlocked => self.fast = false,
                _ => {}
            }
        } else if self.unlocked {
            match lo {
                0x5B => self.fast = true,
                0x5C => self.slotspk = v,
                0x5E => {
                    self.no_delay = v & 0x80 != 0;
                    if self.no_delay {
                        self.slow_until = 0;
                    }
                }
                0x5F => self.gameio = v,
                _ => {}
            }
        }
    }

    /// MIG RAM 창. `at` = 주소 - $CC00. `Some(v)` 를 주면 쓰기. 되돌림: 읽은 값 (창이 아니면 `None`)
    pub(crate) fn mig_ram_io(&mut self, at: u16, v: Option<u8>) -> Option<u8> {
        if at == 0x2A0 {
            self.mig_page = 0;
            return None;
        }
        if !(0x200..0x240).contains(&at) {
            return None;
        }
        let i = usize::from(self.mig_page + (at & 0x1F));
        let value = self.mig_ram[i];
        if let Some(v) = v {
            self.mig_ram[i] = v;
        }
        // 뒤쪽 창은 건드릴 때마다 다음 32 바이트로
        if at >= 0x220 {
            self.mig_page = (self.mig_page + 0x20) & 0x7FF;
        }
        Some(value)
    }
}

impl Iic {
    pub(crate) fn new() -> Self {
        Self { rom2: [0; 0x4000], rom32: false, sw: Switches { ioudis: true, ..Switches::default() }, mcount_x: 0, mcount_y: 0, button: false, acia_cmd: [0; 2], acia_ctl: [0; 2], irq: 0, plus: Plus::new() }
    }

    /// 리셋 선: 마우스·VBL 인터럽트를 끈다. `cold` 면 ROM 뱅크 1, IOUDIS 켬
    pub(crate) fn reset(&mut self, cold: bool) {
        if cold {
            self.sw.romsw = false;
            self.sw.ioudis = true;
            (self.mcount_x, self.mcount_y) = (0, 0);
        }
        let s = &mut self.sw;
        (s.vblmask, s.xymask, s.x0edge, s.y0edge, s.xirq, s.yirq) = (false, false, false, false, false, false);
        self.acia_cmd = [0; 2];
        self.irq = 0;
        self.plus.reset();
    }

    /// 줄마다: 쌓인 마우스 움직임을 한 칸씩 직교 신호로 (X0/Y0 가 뒤집힐 때 고른 모서리면 인터럽트).
    /// 펌웨어가 앞 인터럽트를 받은 뒤에 다음 칸을 낸다
    pub(crate) fn mouse_step(&mut self) {
        let s = &mut self.sw;
        let mut irq = false;
        if self.mcount_x != 0 && !(s.xymask && s.xirq) {
            s.mx1 = self.mcount_x > 0;
            self.mcount_x -= self.mcount_x.signum();
            if s.mx0 == s.x0edge && s.xymask {
                s.xirq = true;
                irq = true;
            }
            s.mx0 = !s.mx0;
        }
        if self.mcount_y != 0 && !(s.xymask && s.yirq) {
            s.my1 = self.mcount_y < 0;
            self.mcount_y -= self.mcount_y.signum();
            if s.my0 == s.y0edge && s.xymask {
                s.yirq = true;
                irq = true;
            }
            s.my0 = !s.my0;
        }
        if irq {
            self.irq |= IRQ_XY;
        }
    }

    /// 6551: 0 = 데이터, 1 = 상태(쓰면 프로그램 리셋), 2 = 명령, 3 = 제어
    pub(crate) fn acia(&mut self, port: usize, reg: u8, write: bool, v: u8) -> u8 {
        match reg {
            0 => 0,
            1 => {
                if write {
                    self.acia_cmd[port] &= 0xE0;
                    return 0;
                }
                0x10
            }
            2 => {
                if write {
                    self.acia_cmd[port] = v;
                }
                self.acia_cmd[port]
            }
            _ => {
                if write {
                    self.acia_ctl[port] = v;
                }
                self.acia_ctl[port]
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 가속기는 $5A 네 번으로 풀리고, 디스크 자리를 건드리면 잠시 1 MHz 가 된다
    #[test]
    fn accelerator_unlocks_and_slows() {
        let mut a = Plus::new();
        assert!(a.turbo(0));
        a.write(0x5A, 0); // 잠긴 채로는 끄지 못한다
        a.write(0x5B, 0);
        assert!(a.turbo(0));
        for _ in 0..4 {
            a.write(0x5A, 0x5A);
        }
        a.write(0x5A, 0);
        assert!(a.unlocked && !a.turbo(0));
        a.write(0x5B, 0);
        a.touch(0xE0, 100);
        assert!(!a.turbo(100) && a.turbo(100 + SLOW_SLOT));
    }
}
