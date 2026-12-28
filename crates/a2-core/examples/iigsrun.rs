// made in Kim.T.W. 수정일 : 2026-12-27
//! 화면 없이 IIgs 를 돌리고 텍스트 화면과 진단을 찍는다.
//!   cargo run --release -p a2-core --example iigsrun -- ROM01파일 [화면 수] [옵션]...
//! 켜기 전에 넣기: `--slot n=카드` (맨 먼저), `--memory KB` (빠른 RAM), `--d1 파일` (5.25 .dsk/.po/.nib), `--hdd 파일` (3.5·하드 블록 이미지, 두 번까지), `--d35 파일` (진짜 3.5 드라이브, 두 번까지; `--d35-out 파일` 로 저장). 쓰기는 메모리에만.
//! 차례로 하는 일: `--reset`(Ctrl-Reset), `--type 글`, `--mouse dx dy 버튼` (뒤에 4화면), `--run 화면수`,
//!   `--selftest`(자가진단), `--shr 파일.ppm`(Super Hi-Res 화면 저장), `--brk 화면수`(첫 BRK 직전의 기록),
//!   `--until 주소(16진)` (그 주소에 처음 닿기 직전의 기록),
//!   `--hot 화면수`(자주 지난 곳, 화면에 내보낸 글자, 읽은 블록),
//!   `--rec`(여기서부터 녹음), `--wav 파일 화면수`(더 돌리고 녹음한 것을 48 kHz 모노로), `--mhz 화면수`(그동안의 CPU 속도),
//!   `--keys 0A,0D,…`(16진 글자를 하나씩),
//!   `--save 파일`·`--load 파일`(상태),
//!   `--follow 주소(16진)` (그 주소부터 실행한 명령 400개)

use a2_core::hdd::BlockIo;
use a2_core::iigs::{Iigs, SHR_LINES, SLOW_SIZE};
use a2_core::nib::Order;
use a2_core::slots::{Card, Place};

#[derive(Default)]
struct Blocks {
    images: Vec<Vec<u8>>,
    /// 3.5 드라이브 1·2
    disks: Vec<Vec<u8>>,
    reads: u64,
    log: Vec<(usize, u32)>,
    writes: u64,
    /// 소리 (`--wav`)
    sound: Vec<i16>,
}

impl Blocks {
    fn image(&mut self, unit: usize) -> Option<&mut Vec<u8>> {
        match unit.checked_sub(a2_core::sony::UNIT) {
            Some(d) => self.disks.get_mut(d),
            None => self.images.get_mut(unit),
        }
    }
}

impl BlockIo for Blocks {
    fn read(&mut self, unit: usize, block: u32, data: &mut [u8; 512]) -> bool {
        let at = block as usize * 512;
        self.reads += 1;
        self.log.push((unit, block));
        self.image(unit).and_then(|i| i.get(at..at + 512)).map(|s| data.copy_from_slice(s)).is_some()
    }
    fn write(&mut self, unit: usize, block: u32, data: &[u8; 512]) -> bool {
        let at = block as usize * 512;
        self.writes += 1;
        self.image(unit).and_then(|i| i.get_mut(at..at + 512)).map(|s| s.copy_from_slice(data)).is_some()
    }
}

fn frames(iigs: &mut Iigs<'_>, io: &mut Blocks, n: u32) {
    for _ in 0..n {
        iigs.run_frame_with(io);
        let mut some = [0; 1024];
        let k = iigs.audio(&mut some);
        io.sound.extend_from_slice(&some[..k]);
    }
}

fn save_wav(sound: &[i16], path: &str) {
    let bytes = sound.len() as u32 * 2;
    let mut out = b"RIFF".to_vec();
    out.extend_from_slice(&(36 + bytes).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    out.extend_from_slice(&48_000u32.to_le_bytes());
    out.extend_from_slice(&96_000u32.to_le_bytes());
    out.extend_from_slice(b"\x02\0\x10\0data");
    out.extend_from_slice(&bytes.to_le_bytes());
    out.extend(sound.iter().flat_map(|s| s.to_le_bytes()));
    std::fs::write(path, out).expect("소리 저장");
}

/// Super Hi-Res 화면을 640x400 PPM 으로
fn save_shr(iigs: &Iigs<'_>, path: &str) {
    let mut out = b"P6\n640 400\n255\n".to_vec();
    let mut line = [0u32; 640];
    for y in 0..SHR_LINES {
        iigs.board.shr_line(y, &mut line);
        let row: Vec<u8> = line.iter().flat_map(|c| [(c >> 16) as u8, (c >> 8) as u8, *c as u8]).collect();
        out.extend_from_slice(&row);
        out.extend_from_slice(&row);
    }
    std::fs::write(path, out).expect("화면 저장");
}

/// IIgs 는 드라이브 버퍼까지 품어 커서, 큰 스택의 스레드에서 돌린다
fn main() {
    let big = std::thread::Builder::new().stack_size(16 << 20).spawn(run).expect("스레드");
    if big.join().is_err() {
        std::process::exit(1);
    }
}

fn run() {
    let mut args = std::env::args().skip(1);
    let rom = std::fs::read(args.next().expect("ROM 01 파일")).expect("ROM 읽기");
    let boot: u32 = args.next().map_or(600, |s| s.parse().expect("화면 수"));
    let mut fast = vec![0u8; 0x800000];
    let mut slow = vec![0u8; SLOW_SIZE];
    let mut io = Blocks::default();
    let mut iigs = Iigs::new(&mut fast, &mut slow, &rom);
    iigs.set_memory(0x400000);
    let mut actions = Vec::new();
    while let Some(a) = args.next() {
        let mut next = || args.next().expect("옵션의 값");
        match a.as_str() {
            "--memory" => {
                iigs.set_memory(next().parse::<usize>().expect("KB") * 1024);
                iigs.power_on();
            }
            "--d1" => {
                let path = next();
                let order = if path.to_ascii_lowercase().ends_with(".po") { Order::Prodos } else { Order::Dos };
                assert!(iigs.insert_disk(0, &std::fs::read(&path).expect("디스크 읽기"), order, false), "5.25 이미지 크기가 아님");
            }
            "--d35" => {
                let path = next();
                let data = std::fs::read(&path).expect("디스크 읽기");
                let drive = io.disks.len();
                assert!(iigs.insert_35(drive, (data.len() / 512) as u32, false), "3.5 이미지 크기가 아님");
                io.disks.push(data);
            }
            // 디스크보다 먼저. 예: --slot 7=Builtin
            "--slot" => {
                let v = next();
                let (n, id) = v.split_once('=').expect("n=카드");
                let mut slots = *iigs.slots();
                assert!(slots.plug(a2_core::machine::System::Gs, Place::Slot(n.parse().expect("슬롯")), Card::of_id(id).expect("카드 이름")), "못 꽂는 카드");
                iigs.set_slots(slots);
            }
            "--hdd" => {
                let data = std::fs::read(next()).expect("디스크 읽기");
                assert!(iigs.insert_hdd(io.images.len(), (data.len() / 512) as u32, false), "블록 디스크를 넣을 수 없음");
                io.images.push(data);
            }
            _ => {
                let values = match a.as_str() {
                    "--type" | "--keys" | "--run" | "--shr" | "--brk" | "--until" | "--hot" | "--follow" | "--d1-out" | "--d35-out" | "--mhz" | "--save" | "--load" => vec![next()],
                    "--wav" => vec![next(), next()],
                    "--mouse" => vec![next(), next(), next()],
                    _ => Vec::new(),
                };
                actions.push((a, values));
            }
        }
    }
    let started = std::time::Instant::now();
    frames(&mut iigs, &mut io, boot);
    for (action, v) in &actions {
        let number = |s: &String| s.parse::<i32>().expect("수");
        match action.as_str() {
            "--reset" => iigs.reset(),
            "--cda" => {
                iigs.board.adb.modifiers = 0x82;
                iigs.board.adb.desk_manager();
                frames(&mut iigs, &mut io, 30);
                iigs.board.adb.modifiers = 0;
            }
            "--type" => {
                for key in v[0].bytes().chain([13]) {
                    iigs.board.adb.press(key);
                    frames(&mut iigs, &mut io, 6);
                }
                frames(&mut iigs, &mut io, 120);
            }
            "--keys" => {
                for key in v[0].split(',') {
                    iigs.board.adb.press(u8::from_str_radix(key, 16).expect("16진 글자"));
                    frames(&mut iigs, &mut io, 20);
                }
            }
            "--mouse" => {
                iigs.board.adb.move_mouse(number(&v[0]), number(&v[1]), number(&v[2]) != 0);
                frames(&mut iigs, &mut io, 4);
            }
            "--run" => frames(&mut iigs, &mut io, number(&v[0]) as u32),
            "--rec" => io.sound.clear(),
            "--wav" => {
                frames(&mut iigs, &mut io, number(&v[1]) as u32);
                save_wav(&io.sound, &v[0]);
            }
            "--mhz" => {
                let (from, n) = (iigs.cpu.cycles, number(&v[0]) as u32);
                frames(&mut iigs, &mut io, n);
                println!("CPU {:.3} MHz ($C036 = {:02X})", (iigs.cpu.cycles - from) as f64 / (f64::from(n) * 238_944.0 / 14.318_181_8), iigs.board.speed());
            }
            "--save" => {
                let mut out = vec![0; a2_core::iigs::state::max_size(0x800000)];
                let t = std::time::Instant::now();
                let n = iigs.save_state(&mut out).expect("상태 저장");
                println!("상태 {n} 바이트, {:.1} ms", t.elapsed().as_secs_f64() * 1000.0);
                std::fs::write(&v[0], &out[..n]).expect("상태 쓰기");
            }
            "--load" => println!("상태 불러오기: {:?}", iigs.load_state(&std::fs::read(&v[0]).expect("상태 읽기"))),
            "--shr" => save_shr(&iigs, &v[0]),
            "--d35-out" => {
                assert!(iigs.flush_35(&mut io), "3.5 저장 실패");
                std::fs::write(&v[0], &io.disks[0]).expect("3.5 저장");
            }
            "--d1-out" => {
                let mut image = vec![0; a2_core::nib::NIB_SIZE];
                match iigs.disk_image(0, &mut image) {
                    Some(n) => {
                        std::fs::write(&v[0], &image[..n]).expect("디스크 저장");
                        println!("드라이브 1 저장: 바뀜 = {}", iigs.disk_dirty(0));
                    }
                    None => println!("드라이브 1 을 읽지 못함"),
                }
            }
            "--hot" => {
                let mut pcs = std::collections::BTreeMap::new();
                let mut chars = String::new();
                let mut causes = std::collections::BTreeMap::new();
                let end = iigs.cpu.cycles + 46_000 * number(&v[0]) as u64;
                while iigs.cpu.cycles < end {
                    let at = u32::from(iigs.cpu.pbr) << 16 | u32::from(iigs.cpu.pc);
                    if at == 0x00C074 {
                        *causes.entry((iigs.board.irq_sources(), iigs.peek(0xE1_0000 | 0x0FFF))).or_insert(0u32) += 1;
                    }
                    if at == 0x00FDED && chars.len() < 2000 {
                        let c = (iigs.cpu.a & 0x7F) as u8;
                        chars.push_str(&if c < 0x20 { format!("^{}", (c + 0x40) as char) } else { (c as char).to_string() });
                    }
                    *pcs.entry(at).or_insert(0u32) += 1;
                    iigs.step_with(&mut io);
                }
                let mut hot: Vec<_> = pcs.into_iter().collect();
                hot.sort_by_key(|p| std::cmp::Reverse(p.1));
                println!("자주 지난 곳: {}", hot.iter().take(24).map(|(pc, n)| format!("{pc:06X}×{n}")).collect::<Vec<_>>().join(" "));
                println!("내보낸 글자: {chars:?}");
                println!("읽은 블록: {:?}", io.log);
                println!("인터럽트 원인: {:?}", causes.keys().map(|k| (k.0, causes[k])).collect::<Vec<_>>());
            }
            "--follow" => {
                let from = u32::from_str_radix(&v[0], 16).expect("16진 주소");
                while u32::from(iigs.cpu.pbr) << 16 | u32::from(iigs.cpu.pc) != from {
                    iigs.step_with(&mut io);
                }
                for _ in 0..400 {
                    let c = iigs.cpu.clone();
                    let at = u32::from(c.pbr) << 16 | u32::from(c.pc);
                    let code = [0, 1, 2, 3].map(|n| iigs.peek(at + n));
                    println!("{:02X}:{:04X} {:02X} {:02X} {:02X} {:02X}  a={:04X} x={:04X} y={:04X} p={:02X} e={} db={:02X} d={:04X}", c.pbr, c.pc, code[0], code[1], code[2], code[3], c.a, c.x, c.y, c.p, u8::from(c.e), c.dbr, c.d);
                    iigs.step_with(&mut io);
                }
            }
            "--brk" | "--until" => {
                let stop = (action == "--until").then(|| u32::from_str_radix(&v[0], 16).expect("16진 주소"));
                let mut trail = std::collections::VecDeque::new();
                let end = iigs.cpu.cycles + 46_000 * if stop.is_some() { 20_000 } else { number(&v[0]) as u64 };
                while iigs.cpu.cycles < end {
                    let c = iigs.cpu.clone();
                    let at = u32::from(c.pbr) << 16 | u32::from(c.pc);
                    let code = [0, 1, 2, 3].map(|n| iigs.peek(at + n));
                    trail.push_back(format!("{:02X}:{:04X} {:02X} {:02X} {:02X} {:02X}  a={:04X} x={:04X} y={:04X} s={:04X} d={:04X} db={:02X} p={:02X} e={}", c.pbr, c.pc, code[0], code[1], code[2], code[3], c.a, c.x, c.y, c.s, c.d, c.dbr, c.p, u8::from(c.e)));
                    if trail.len() > 6000 {
                        trail.pop_front();
                    }
                    if stop.map_or(code[0] == 0, |s| s == at) {
                        break;
                    }
                    iigs.step_with(&mut io);
                }
                trail.iter().for_each(|l| println!("{l}"));
            }
            "--selftest" => {
                iigs.board.adb.modifiers = 0xC2;
                iigs.reset();
                frames(&mut iigs, &mut io, 60);
                iigs.board.adb.modifiers = 0;
                let mut skipped = false;
                let start = iigs.cpu.cycles;
                while iigs.cpu.cycles - start < 46_000 * 7200 {
                    // 09번은 ADB 마이크로컨트롤러 ROM 의 합계를 본다. 그 파일이 없어 비교만 건너뛴다 (실행기에서만)
                    if !iigs.board.rom3() && iigs.cpu.pbr == 0xFF && iigs.cpu.pc == 0x7C31 {
                        (iigs.cpu.pc, skipped) = (0x7C3B, true);
                    }
                    iigs.step_with(&mut io);
                }
                if skipped {
                    println!("주의: 자가진단 09번의 컨트롤러 ROM 합계 비교를 건너뜀");
                }
            }
            other => panic!("모르는 옵션 {other}"),
        }
    }
    let elapsed = started.elapsed().as_secs_f64();
    let mut line = [0u8; 80];
    println!("텍스트 {} 80칸 {}", iigs.board.text_mode(), iigs.board.col80());
    for row in 0..24 {
        let n = iigs.text_row(row, &mut line);
        println!("|{}|", String::from_utf8_lossy(&line[..n]));
    }
    println!("cpu {:02X}:{:04X} e={} 사이클 {} ({elapsed:.2} 초), 블록 읽기 {} 쓰기 {}", iigs.cpu.pbr, iigs.cpu.pc, u8::from(iigs.cpu.e), iigs.cpu.cycles, io.reads, io.writes);
    if let Some(c) = iigs.board.adb.unknown {
        println!("모르는 ADB 명령 {c:02X}");
    }
    let unknown: Vec<String> = iigs.board.unknown.iter().enumerate().filter(|(_, v)| **v != 0).map(|(a, v)| format!("C0{a:02X}({v})")).collect();
    println!("처리 안 한 I/O: {}", unknown.join(" "));
    println!("ADB 로 보낸 바이트: {:02X?}", iigs.board.adb.history);
}
