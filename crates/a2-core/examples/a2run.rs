// made in Kim.T.W. 수정일 : 2026-12-29
//! 화면 없는 실행기 — C판 `host/a2run.c` 와 같은 순서로 돌려 같은 형식의 PPM·WAV 를 남긴다.
//!   a2run 프레임수 [--rom 파일] [--char 파일] [--type 프레임 글]... [--disk 파일] [--disk2 파일] [--save-disk 파일] [--hdd 파일 (바뀌면 덮어씀)] [--disk35 파일 (//c+, 바뀌면 덮어씀)] [--diskrom 파일] [--reset 프레임] [--mouse 프레임 dx dy 단추] [--tape 파일.wav] [--tape-key 프레임 play|record|rewind|forward|stop]... [--save-tape 파일.wav] [--slot n=카드]... [--aux 카드] [--no-drive2] [--print 파일] [--serial 파일] [--mono] [--sharp] [--ppm 파일] [--wav 파일] [--text]

use a2_core::hdd::BlockIo;
use a2_core::machine::{Machine, System};
use a2_core::nib::Order;
use a2_core::slots::{Card, Place};
use a2_core::video::{HEIGHT, WIDTH};

const PAL: [[u8; 3]; 16] = [
    [0x00, 0x00, 0x00], [0xDD, 0x00, 0x33], [0x00, 0x00, 0x99], [0xDD, 0x22, 0xDD], [0x00, 0x77, 0x22], [0x55, 0x55, 0x55], [0x22, 0x22, 0xFF], [0x66, 0xAA, 0xFF],
    [0x88, 0x55, 0x00], [0xFF, 0x66, 0x00], [0xAA, 0xAA, 0xAA], [0xFF, 0x99, 0x88], [0x11, 0xDD, 0x00], [0xFF, 0xFF, 0x00], [0x44, 0xFF, 0x99], [0xFF, 0xFF, 0xFF],
];

/// 하드 디스크 이미지 (메모리에 두고 끝에서 바뀌었으면 저장)
/// 0 = 하드 디스크, 2 = 3.5 드라이브
#[derive(Default)]
struct Hdd {
    data: [Vec<u8>; 4],
    dirty: [bool; 4],
}

impl BlockIo for Hdd {
    fn read(&mut self, unit: usize, block: u32, data: &mut [u8; 512]) -> bool {
        let at = block as usize * 512;
        self.data[unit].get(at..at + 512).map(|s| data.copy_from_slice(s)).is_some()
    }
    fn write(&mut self, unit: usize, block: u32, data: &[u8; 512]) -> bool {
        let at = block as usize * 512;
        let Some(d) = self.data[unit].get_mut(at..at + 512) else { return false };
        d.copy_from_slice(data);
        self.dirty[unit] = true;
        true
    }
}

fn wav(samples: &[i16]) -> Vec<u8> {
    let data = samples.len() as u32 * 2;
    let mut o = Vec::new();
    o.extend(b"RIFF");
    o.extend((36 + data).to_le_bytes());
    o.extend(b"WAVEfmt ");
    for (v, n) in [(16u32, 4), (1, 2), (1, 2), (48_000, 4), (96_000, 4), (2, 2), (16, 2)] {
        o.extend(&v.to_le_bytes()[..n]);
    }
    o.extend(b"data");
    o.extend(data.to_le_bytes());
    for s in samples {
        o.extend(s.to_le_bytes());
    }
    o
}

fn main() -> std::io::Result<()> {
    // Machine 이 커서 (디스크 두 장) 넉넉한 스택에서 돈다
    std::thread::Builder::new().stack_size(16 << 20).spawn(run)?.join().expect("실행 실패")
}

fn run() -> std::io::Result<()> {
    let mut args = std::env::args().skip(1);
    let frames: usize = args.next().expect("프레임수").parse().expect("프레임수");
    let mut m = Box::new(Machine::new());
    let (mut ppm, mut wav_path, mut text) = (None, None, false);
    let mut show_pc = false;
    let (mut typing, mut reset_at, mut mouse) = (Vec::new(), None, None);
    let mut saves = [None, None];
    let (mut state_at, mut clock, mut hold, mut state) = (None, 0i64, None, Vec::new());
    let (mut tape_keys, mut save_tape) = (Vec::new(), None);
    m.tape_mut().attach(vec![0u8; a2_core::tape::CAPACITY].leak());
    m.tape_mut().blank();
    let (mut prints, mut printed) = ([None, None], [Vec::new(), Vec::new()]);
    m.set_time([2026, 12, 27, 9, 5, 0]);
    let (mut hdd, mut hdd_path) = (Hdd::default(), [const { None }; 4]);
    while let Some(a) = args.next() {
        let mut val = || args.next().expect("값");
        match a.as_str() {
            // ROM 보다 먼저 와야 함
            "--model" => m.set_system(match val().as_str() {
                "e" => System::E,
                "ee" => System::Enhanced,
                "c" => System::C,
                "cp" => System::CPlus,
                "l" => System::Laser,
                "lx" => System::LaserEx,
                "l2" => System::LaserEx2,
                _ => System::Plus,
            }),
            // 기종보다 뒤에 와야 함. 예: --slot 4=Mockingboard --aux RamWorks
            "--slot" | "--aux" => {
                let v = val();
                let (at, id) = if a == "--aux" { (Place::Aux, v.as_str()) } else { v.split_once('=').map(|(n, id)| (Place::Slot(n.parse().expect("슬롯")), id)).expect("n=카드") };
                let mut slots = *m.slots();
                assert!(slots.plug(m.system(), at, Card::of_id(id).expect("카드 이름")), "못 꽂는 카드");
                m.set_slots(slots);
            }
            "--no-drive2" => {
                let mut slots = *m.slots();
                slots.drive[1] = false;
                m.set_slots(slots);
            }
            "--print" => prints[0] = Some(val()),
            "--serial" => prints[1] = Some(val()),
            "--rom" => assert!(m.load_rom(&std::fs::read(val())?), "ROM 크기"),
            "--char" => assert!(m.load_char_rom(&std::fs::read(val())?), "문자 ROM 크기"),
            "--type" => {
                let f: usize = val().parse().expect("프레임");
                typing.push((f, val().replace("\\n", "\r").into_bytes()));
            }
            "--reset" => reset_at = Some(val().parse::<usize>().expect("프레임")),
            "--mouse" => {
                let mut n = || val().parse::<i32>().expect("마우스 값");
                mouse = Some((n() as usize, n(), n(), n() != 0));
            }
            "--tape" => {
                let f = std::fs::read(val())?;
                let w = a2_core::tape::Wav::parse(&f, f.len() as u64).expect("WAV");
                m.tape_mut().begin(&w).expect("테이프");
                m.tape_mut().push(&w, &f[w.data_at as usize..][..w.data_len as usize]);
                m.tape_mut().finish();
            }
            "--tape-key" => tape_keys.push((val().parse::<usize>().expect("프레임"), val())),
            "--save-tape" => save_tape = Some(val()),
            "--mono" => m.set_mono(true),
            "--sharp" => m.set_sharp(true),
            "--diskrom" => assert!(m.load_disk_rom(&std::fs::read(val())?), "디스크 ROM 크기"),
            "--disk" | "--disk2" => {
                let drive = usize::from(a == "--disk2");
                let path = val();
                let order = if path.to_ascii_lowercase().ends_with(".po") { Order::Prodos } else { Order::Dos };
                assert!(m.insert_disk(drive, &std::fs::read(path)?, order, false), "디스크 크기");
            }
            "--hdd" => {
                let path = val();
                hdd.data[0] = std::fs::read(&path)?;
                assert!(m.insert_hdd(0, (hdd.data[0].len() / 512) as u32, false), "하드 이미지 크기");
                hdd_path[0] = Some(path);
            }
            "--disk35" => {
                let path = val();
                hdd.data[2] = std::fs::read(&path)?;
                assert!(m.insert_35(0, (hdd.data[2].len() / 512) as u32, false), "3.5 이미지 크기");
                hdd_path[2] = Some(path);
            }
            "--save-disk" => saves[0] = Some(val()),
            "--ppm" => ppm = Some(val()),
            "--wav" => wav_path = Some(val()),
            "--text" => text = true,
            // 프레임 (여러 번): 그때의 상태를 저장했다가 끝에서 되돌려 같은지 본다
            "--state" => state_at = Some(val().parse::<usize>().expect("프레임")),
            // 128EX/2 의 시계 (1904 부터의 초)
            "--clock" => clock = val().parse().expect("초"),
            // 리셋하면서 누르고 있는 글자
            "--hold" => hold = val().bytes().next(),
            "--pc" => show_pc = true,
            _ => panic!("모르는 인자 {a}"),
        }
    }
    m.power_on();
    let mut samples = Vec::new();
    // C판처럼: 첫 --type 부터 차례로, 앞 글이 끝난 뒤에 다음 글 (3 프레임에 한 글자)
    let mut queue = typing.into_iter();
    let mut cur = queue.next();
    let mut next = queue.next();
    let mut pos = 0;
    for f in 0..frames {
        if next.as_ref().is_some_and(|n| n.0 == f) && cur.as_ref().is_none_or(|c| pos >= c.1.len()) {
            (cur, pos) = (next.take(), 0);
            next = queue.next();
        }
        if let Some((start, s)) = &cur
            && pos < s.len()
            && f >= *start
            && (f - start) % 3 == 0
        {
            m.key(s[pos]);
            pos += 1;
        }
        for (_, k) in tape_keys.iter().filter(|k| k.0 == f) {
            let t = m.tape_mut();
            match k.as_str() {
                "play" => assert!(t.play(), "재생할 수 없음"),
                "record" => assert!(t.record(), "녹음할 수 없음"),
                "rewind" => t.rewind(),
                "forward" => t.forward(),
                _ => t.stop(),
            }
        }
        if reset_at == Some(f) {
            m.reset();
            if let Some(c) = hold {
                m.key(c);
            }
        }
        if hold.is_some() && reset_at.is_some_and(|r| f == r + 60) {
            m.key_up();
        }
        if state_at == Some(f) {
            state = vec![0; m.state_size()];
            assert!(m.save_state(&mut state).is_some() && m.load_state(&state).is_ok(), "상태");
        }
        m.set_clock(clock + f as i64 / 60);
        if let Some((at, dx, dy, button)) = mouse
            && at == f
        {
            m.mouse(dx, dy, button);
        }
        m.run_frame_with(&mut hdd);
        // 멈춘 곳 찾기: 처음 몇 프레임과 100 프레임마다 다음 실행 주소
        if show_pc && (f < 12 || f % 100 == 0) {
            let (pc, bank2) = m.pc();
            println!("프레임 {f}: pc={pc:04X} 뱅크{}", 1 + u8::from(bank2));
        }
        let mut buf = [0i16; 2048];
        let n = m.audio(&mut buf);
        samples.extend_from_slice(&buf[..n]);
        for (port, text) in printed.iter_mut().enumerate() {
            let mut b = [0; 4096];
            let n = m.take_printed(port, &mut b);
            text.extend_from_slice(&b[..n]);
        }
    }
    for (drive, path) in saves.iter().enumerate() {
        if let Some(path) = path
            && m.disk_dirty(drive)
        {
            let mut img = vec![0; a2_core::nib::NIB_SIZE];
            let n = m.disk_image(drive, &mut img).expect("저장 실패");
            std::fs::write(path, &img[..n])?;
        }
    }
    // 저장해 둔 상태로 되돌려 같은 만큼 다시 돌리면 같은 화면이어야 한다 (그 뒤에 키를 넣지 않은 경우)
    if let Some(at) = state_at {
        let end = *m.frame();
        m.load_state(&state).expect("상태 불러오기");
        for _ in at..frames {
            m.run_frame_with(&mut hdd);
        }
        println!("상태 되돌리기: {}", if end == *m.frame() { "같음" } else { "다름" });
    }
    if let Some(p) = save_tape {
        std::fs::write(p, m.tape_mut().file())?;
    }
    assert!(m.flush_35(&mut hdd), "3.5 저장 실패");
    for (u, p) in hdd_path.iter().enumerate() {
        if let Some(p) = p.as_ref().filter(|_| hdd.dirty[u]) {
            std::fs::write(p, &hdd.data[u])?;
        }
    for (path, text) in prints.iter().zip(&printed) {
        if let Some(path) = path {
            std::fs::write(path, text)?;
        }
    }
    }
    if let Some(p) = ppm {
        let mut o = format!("P6\n{WIDTH} {}\n255\n", HEIGHT * 2).into_bytes();
        for y in 0..HEIGHT * 2 {
            for c in &m.frame()[(y / 2) * WIDTH..][..WIDTH] {
                o.extend(PAL[usize::from(c & 15)]);
            }
        }
        std::fs::write(p, o)?;
    }
    if let Some(p) = wav_path {
        std::fs::write(p, wav(&samples))?;
    }
    if text {
        for r in 0..24 {
            println!("|{}|", (0..40).map(|c| m.text_char(r, c)).collect::<String>());
        }
    }
    Ok(())
}
