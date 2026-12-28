// made in Kim.T.W. 수정일 : 2026-12-27
//! CPU 상태 보기의 값을 1초마다 잰다 (X86MSX `main.rs` 의 `sys_step` 과 같은 것: 일꾼은 스케줄러 통계, 메모리는 UEFI 지도, 디스크는 IO 코어 통계).

use a2_core::cpu::Model;
use a2_core::iigs::Iigs;
use a2_core::machine::Machine;
use a2_shell::machines;
use a2_shell::sysview::{Apple, Disk, History, Info, Regs, WORKERS, Wide};
use hal::BspToken;
use io_boot::iostat::{self, Totals};
use rt_sched::stats::Snapshot;

/// UEFI 메모리 지도를 받을 자리
const MAP: usize = 64 << 10;

/// CPU 온도(℃): AMD Zen 은 SMN Tctl, Intel 은 코어 MSR (읽기만, 확인된 CPU 에서만). 설정 포트를 쓰므로 메인 코어에서만 부른다 (X86MSX 와 같음)
fn cpu_temp_c() -> Option<i32> {
    hal::uefi::read_amd_tctl_mc().map(|a| (a.tctl_mc + 500) / 1000).or_else(hal::uefi::read_core_temp_c)
}

pub struct Stats {
    tsc_hz: u64,
    /// Apple 한 프레임의 실제 길이 (TSC)
    frame: u64,
    cpus: (usize, usize),
    name: [u8; 48],
    name_len: usize,
    map: Option<&'static mut [u8]>,
    // 이번 1초
    since: u64,
    idle: u64,
    cycles: u64,
    frames: u64,
    pool: Snapshot,
    io: Totals,
    // 지난 1초의 결과
    main: Option<u16>,
    workers: Option<[u16; WORKERS]>,
    disk: Option<Disk>,
    speed: Option<(u32, u32)>,
    memory: Option<(u64, u64)>,
    temp: Option<i32>,
    /// 열 막기가 정한 클럭 상한 (배수, ×100 MHz. 0 = 없음)
    cap: u32,
    hist: History,
}

fn permille(part: u64, all: u64) -> u16 {
    (u128::from(part) * 1000 / u128::from(all.max(1))).min(1000) as u16
}

impl Stats {
    pub fn new(t: &BspToken, tsc_hz: u64, frame: u64, cpus: (usize, usize)) -> Self {
        let mut name = [0; 48];
        let name_len = hal::cpuinfo::brand_string(&mut name);
        Self {
            tsc_hz,
            frame,
            cpus,
            name,
            name_len,
            map: hal::uefi::alloc_pages(t, MAP, false),
            since: hal::time::tsc(),
            idle: 0,
            cycles: 0,
            frames: 0,
            pool: crate::POOL.snapshot(),
            io: iostat::totals(),
            main: None,
            workers: None,
            disk: None,
            speed: None,
            memory: None,
            temp: None,
            cap: 0,
            hist: History::default(),
        }
    }

    /// 다음 프레임을 기다린 시간
    pub fn idle(&mut self, ticks: u64) {
        self.idle += ticks;
    }

    /// Apple 을 한 프레임 돌림: 그동안의 CPU 사이클
    pub fn ran(&mut self, cycles: u64) {
        self.cycles += cycles;
        self.frames += 1;
    }

    /// 프레임마다. 1초가 되면 새로 셈하고 `true`. `shown` = 창이 떠 있음 (메모리는 그때만 셈)
    pub fn tick(&mut self, t: &BspToken, shown: bool, usb: bool) -> bool {
        let now = hal::time::tsc();
        let took = now - self.since;
        if took < self.tsc_hz {
            return false;
        }
        let main = 1000 - permille(self.idle, took);
        self.main = Some(main);
        self.hist.push(((main + 5) / 10) as u8);
        self.speed = Some(((u128::from(self.cycles) * u128::from(self.tsc_hz) / u128::from(took) / 1000) as u32, (u128::from(self.frames) * u128::from(self.frame) * 1000 / u128::from(took)) as u32));
        let pool = crate::POOL.snapshot();
        let used = pool.usage_since(&self.pool);
        self.workers = (used.workers > 0).then(|| core::array::from_fn(|i| used.worker_permille[i]));
        let io = iostat::totals();
        self.disk = usb.then(|| Disk {
            busy_permille: permille(io.busy_tsc.saturating_sub(self.io.busy_tsc), took),
            reads: io.reads.wrapping_sub(self.io.reads),
            writes: io.writes.wrapping_sub(self.io.writes),
        });
        // 열 막기: 1 초마다 (뜨거우면 클럭 상한을 내림. 온도를 읽을 수 있는 Intel 실기에서만)
        self.cap = hal::uefi::heat_guard();
        if shown {
            self.memory = self.map.as_mut().and_then(|m| hal::uefi::memory_totals(t, m));
            self.temp = cpu_temp_c();
        }
        (self.since, self.idle, self.cycles, self.frames, self.pool, self.io) = (now, 0, 0, 0, pool, io);
        true
    }

    /// 지금 보일 값. `gs` = IIgs 가 돌고 있으면
    pub fn info<'a>(&'a self, apple: &Machine, gs: Option<&Iigs<'_>>, paused: bool, usb: bool) -> Info<'a> {
        let (system, cpu, clock_khz, regs) = match gs {
            Some(g) => {
                let c = &g.cpu;
                let wide = Wide { k: c.pbr, b: c.dbr, d: c.d, e: c.e };
                (a2_core::machine::System::Gs, "65C816", g.clock_khz(), Regs { pc: c.pc, a: c.a, x: c.x, y: c.y, s: c.s, p: c.p, wide: Some(wide) })
            }
            None => {
                let c = &apple.cpu;
                let w = u16::from;
                let name = if c.model == Model::Cmos65C02 { "65C02" } else { "6502" };
                (apple.system(), name, apple.clock_khz(), Regs { pc: c.pc, a: w(c.a), x: w(c.x), y: w(c.y), s: w(c.s), p: c.p, wide: None })
            }
        };
        Info {
            cpu_name: core::str::from_utf8(&self.name[..self.name_len]).unwrap_or(""),
            base_hz: self.tsc_hz,
            cpus: self.cpus,
            main: self.main,
            workers: self.pool.workers,
            worker_permille: self.workers,
            usb_core: usb,
            hist: self.hist.list(),
            memory: self.memory,
            temp_c: self.temp,
            cap: self.cap,
            disk: self.disk,
            apple: Apple { name: machines::info(system).name, cpu, clock_khz, speed: self.speed, paused, regs },
        }
    }
}
