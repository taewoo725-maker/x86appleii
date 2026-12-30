// made in Kim.T.W. 수정일 : 2026-12-29
//! 대체 Disk II 슬롯 ROM (진짜 P5 ROM 이 없을 때). X86APPLEII 2.9.11 `src/bootrom.c` 를 옮김.
//!
//! 정해진 자리에 CPU 가 오면 에뮬레이터가 그 일을 대신하는 "덫" 방식:
//!   $Cn00 부팅(섹터 0 을 $0800 에), $Cn5C 섹터 읽기(P5 약속), $CnF0 ProDOS 블록 장치 (280 블록).
//! 덫 안의 메모리 접근은 C판과 같이 사이클을 1씩 빼서 센다 (C판과 시간이 같아야 대조가 된다).

use crate::cpu::{Bus, C, Cpu, Z};
use crate::disk2::{Disk2, Drive};
use crate::nib::{self, PRODOS_SKEW, WRITE_TABLE};

/// 덫 자리 (`$Cn00` 기준, n = 카드가 꽂힌 슬롯)
const BOOT: u16 = 0;
const READ: u16 = 0x5C;
const BLOCK: u16 = 0xF0;

pub(crate) fn make() -> [u8; 256] {
    let mut rom = [0xEA; 256];
    rom[..8].copy_from_slice(&[0xA2, 0x20, 0xA0, 0x00, 0xA2, 0x03, 0x86, 0x3C]); // 식별 바이트
    rom[0x5C] = 0x60;
    rom[0xF0] = 0x60;
    rom[0xFC..].copy_from_slice(&[0x18, 0x01, 0x97, 0xF0]); // 280 블록, 특성, 드라이버 자리
    rom
}

/// 덫이 보는 기계
pub(crate) trait Board: Bus {
    fn disk(&mut self) -> &mut Disk2;
    fn cycles(&mut self) -> &mut u64;
    /// 본 메모리 48 KB (보조 메모리 스위치와 상관없음, 사이클 변화 없음)
    fn main_ram(&mut self) -> &mut [u8];
    /// 디스크 카드가 꽂힌 슬롯 (0 = 없음)
    fn disk_slot(&self) -> u8;
    /// $Cn00 에 디스크 카드 ROM 이 보이는지 (//e 내장 ROM 이 덮으면 아님)
    fn slot_visible(&self) -> bool;
}

struct Trap<'a, B: Board> {
    cpu: &'a mut Cpu,
    m: &'a mut B,
}

impl<B: Board> Trap<'_, B> {
    fn rd(&mut self, a: u16) -> u8 {
        let v = self.m.read(a);
        *self.m.cycles() -= 2;
        v
    }

    fn wr(&mut self, a: u16, v: u8) {
        self.m.write(a, v);
        *self.m.cycles() -= 2;
    }

    /// 지금 트랙에서 섹터를 찾아 읽기. 못 찾으면 P5 처럼 계속 찾는다
    fn read_sector(&mut self) {
        loop {
            let sec = self.rd_zp(0x3D);
            *self.m.cycles() += 4000; // 섹터 하나 ≈ 1/8 바퀴
            let disk = self.m.disk();
            let d = &disk.d[disk.cur];
            let mut buf = [0; nib::TRACK_LEN];
            let got = if d.loaded { nib::read_phys(d.nibbles(d.track(), &mut buf), None, sec & 15) } else { None };
            let Some((buf, _)) = got else {
                self.cpu.pc = 0xC000 + (u16::from(self.m.disk_slot()) << 8) + READ; // 다음 걸음에 다시
                return;
            };
            let dst = u16::from_le_bytes([self.rd_zp(0x26), self.rd_zp(0x27)]);
            for (i, b) in buf.into_iter().enumerate() {
                self.wr(dst.wrapping_add(i as u16), b);
            }
            let (page, next) = (self.rd_zp(0x27).wrapping_add(1), sec.wrapping_add(1));
            self.wr_zp(0x27, page);
            self.wr_zp(0x3D, next);
            if next < self.rd(0x0800) {
                continue;
            }
            self.cpu.a = next;
            self.cpu.x = self.rd_zp(0x2B);
            self.cpu.pc = 0x0801;
            return;
        }
    }

    /// 영 페이지를 직접 (C판의 `ram[]` 접근: 사이클 변화 없음)
    fn rd_zp(&mut self, a: u16) -> u8 {
        self.m.main_ram()[usize::from(a)]
    }

    fn wr_zp(&mut self, a: u16, v: u8) {
        self.m.main_ram()[usize::from(a)] = v;
    }

    /// $Cn00: P5 와 같은 영 페이지·표를 만들고 섹터 0 읽기
    fn boot(&mut self) {
        let slot16 = self.m.disk_slot() << 4;
        self.wr_zp(0x2B, slot16);
        self.wr_zp(0x3C, 0x03);
        let now = *self.m.cycles();
        let disk = self.m.disk();
        (disk.motor, disk.motor_off_at, disk.cur) = (true, 0, 0);
        (disk.d[0].ht, disk.d[0].spin_cycle) = (0, now);
        for (i, n) in WRITE_TABLE.into_iter().enumerate() {
            self.wr_zp(0x0356 + u16::from(n - 0x96), i as u8); // P5 의 니블 표 자리
        }
        // 블록 0 의 뒷반(물리 섹터 2)도 $0900 에 (ProDOS 부트 코드가 바로 씀)
        let d: &Drive = &self.m.disk().d[0];
        let mut buf = [0; nib::TRACK_LEN];
        let half = if d.loaded { nib::read_phys(d.nibbles(0, &mut buf), None, 2) } else { None };
        if let Some((half, _)) = half {
            for (i, b) in half.into_iter().enumerate() {
                self.wr(0x0900 + i as u16, b);
            }
        }
        self.wr_zp(0x26, 0);
        self.wr_zp(0x27, 0x08);
        self.wr_zp(0x3D, 0);
        self.cpu.x = slot16;
        self.read_sector();
    }

    /// 블록 b = 트랙 b/8, ProDOS 섹터 (b%8)*2 와 그 다음. 오류 번호를 돌려준다 (0 = 성공)
    fn block_rw(&mut self, drive: usize, write: bool, block: u16, buf: u16) -> u8 {
        if block >= 280 {
            return 0x27;
        }
        let t = usize::from(block / 8);
        let s0 = (block % 8) as u8 * 2;
        let phys = |s: u8| PRODOS_SKEW.iter().position(|&k| k == s).unwrap_or(0);
        if !write {
            for k in 0..2u16 {
                let mut nibs = [0; nib::TRACK_LEN];
                let Some((sec, _)) = nib::read_phys(self.m.disk().d[drive].nibbles(t, &mut nibs), Some(t as u8), phys(s0 + k as u8) as u8) else { return 0x27 };
                for (i, b) in sec.into_iter().enumerate() {
                    self.wr(buf.wrapping_add(k * 256 + i as u16), b);
                }
            }
            return 0;
        }
        // `.woz` 는 이 대체 ROM 으로 쓰지 않는다 (트랙이 니블이 아니라 비트 줄)
        if self.m.disk().d[drive].wp || self.m.disk().d[drive].is_woz {
            return 0x2B;
        }
        let mut track = [[0u8; 256]; 16];
        let mut vol = 254;
        for (p, s) in track.iter_mut().enumerate() {
            let Some((data, v)) = nib::read_phys(&self.m.disk().d[drive].nib[t], Some(t as u8), p as u8) else { return 0x27 };
            (*s, vol) = (data, v);
        }
        for k in 0..2u16 {
            let p = phys(s0 + k as u8);
            for i in 0..256u16 {
                track[p][usize::from(i)] = self.rd(buf.wrapping_add(k * 256 + i));
            }
        }
        let d = &mut self.m.disk().d[drive];
        nib::encode_track(|p| &track[p][..], t as u8, vol, &mut d.nib[t]);
        d.dirty = true;
        0
    }

    fn block(&mut self) {
        let (cmd, unit) = (self.rd_zp(0x42), self.rd_zp(0x43));
        let buf = u16::from_le_bytes([self.rd_zp(0x44), self.rd_zp(0x45)]);
        let block = u16::from_le_bytes([self.rd_zp(0x46), self.rd_zp(0x47)]);
        let drive = usize::from(unit >> 7);
        let d = &self.m.disk().d[drive];
        let (loaded, wp) = (d.loaded, d.wp || d.is_woz);
        let err = if !loaded {
            0x2F
        } else {
            match cmd {
                0 => {
                    (self.cpu.x, self.cpu.y) = (0x18, 0x01); // 280 블록
                    if wp { 0x2B } else { 0 }
                }
                1 => self.block_rw(drive, false, block, buf),
                2 => self.block_rw(drive, true, block, buf),
                3 => {
                    if wp {
                        0x2B
                    } else {
                        0
                    }
                }
                _ => 0x27,
            }
        };
        let now = *self.m.cycles();
        let disk = self.m.disk();
        (disk.motor, disk.motor_off_at, disk.cur) = (true, now + 1_020_484 / 4, drive);
        *self.m.cycles() += 4000;
        self.cpu.a = err;
        if err != 0 {
            self.cpu.p = (self.cpu.p | C) & !Z;
        } else {
            self.cpu.p = (self.cpu.p & !C) | Z;
        }
        // RTS
        let mut ret = [0; 2];
        for b in &mut ret {
            self.cpu.s = self.cpu.s.wrapping_add(1);
            *b = self.rd(0x0100 | u16::from(self.cpu.s));
        }
        self.cpu.pc = u16::from_le_bytes(ret).wrapping_add(1);
        *self.m.cycles() += 6;
    }
}

/// CPU 가 덫 자리에 있으면 처리하고 `true`. 드라이브 1 이 비었으면 ROM 이 안 보이므로 아무것도 안 한다
pub(crate) fn hook<B: Board>(cpu: &mut Cpu, m: &mut B) -> bool {
    let (slot, pc) = (m.disk_slot(), cpu.pc & 0xFF);
    if slot == 0 || cpu.pc >> 8 != 0xC0 + u16::from(slot) || !matches!(pc, BOOT | READ | BLOCK) || !m.slot_visible() || !m.disk().d[0].loaded {
        return false;
    }
    let before = *m.cycles();
    let mut t = Trap { cpu, m };
    match pc {
        BOOT => t.boot(),
        READ => t.read_sector(),
        _ => t.block(),
    }
    let after = *t.m.cycles();
    t.cpu.cycles = t.cpu.cycles.wrapping_add(after.wrapping_sub(before));
    true
}
