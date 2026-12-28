// made in Kim.T.W. 수정일 : 2026-12-27
//! SingleStepTests/65816 (MIT) 으로 `w65816` 을 검증한다: 끝 상태와 버스 사이클(주소·값·신호)을 그대로 맞춘다.
//! 자료는 저장소에 넣지 않는다:
//!   git clone --depth 1 https://github.com/SingleStepTests/65816.git H:\Appleii\testdata\SingleStepTests-65816
//!   cargo run --release -p a2-core --example harte816 -- H:\Appleii\testdata\SingleStepTests-65816\v1 [명령(16진)...]

use a2_core::w65816::{Bus816, Cpu816, sig};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

enum Json {
    Null,
    Num(u32),
    Str(String),
    List(Vec<Json>),
    Map(Vec<(String, Json)>),
}

struct Parser<'a>(&'a [u8]);

impl Parser<'_> {
    fn skip(&mut self) {
        while let [b' ' | b'\n' | b'\r' | b'\t' | b',' | b':', rest @ ..] = self.0 {
            self.0 = rest;
        }
    }
    fn string(&mut self) -> String {
        self.0 = &self.0[1..];
        let end = self.0.iter().position(|&c| c == b'"').expect("문자열 끝");
        let s = String::from_utf8_lossy(&self.0[..end]).into_owned();
        self.0 = &self.0[end + 1..];
        s
    }
    fn value(&mut self) -> Json {
        self.skip();
        match self.0[0] {
            b'"' => Json::Str(self.string()),
            b'[' | b'{' => {
                let map = self.0[0] == b'{';
                self.0 = &self.0[1..];
                let (mut list, mut pairs) = (Vec::new(), Vec::new());
                loop {
                    self.skip();
                    if matches!(self.0[0], b']' | b'}') {
                        self.0 = &self.0[1..];
                        break;
                    }
                    if map {
                        let k = self.string();
                        pairs.push((k, self.value()));
                    } else {
                        list.push(self.value());
                    }
                }
                if map { Json::Map(pairs) } else { Json::List(list) }
            }
            b'n' => {
                self.0 = &self.0[4..];
                Json::Null
            }
            _ => {
                let n = self.0.iter().take_while(|c| c.is_ascii_digit()).count();
                let v = self.0[..n].iter().fold(0u32, |v, &c| v * 10 + u32::from(c - b'0'));
                self.0 = &self.0[n..];
                Json::Num(v)
            }
        }
    }
}

impl Json {
    fn get(&self, key: &str) -> &Json {
        let Json::Map(m) = self else { panic!("객체가 아님") };
        &m.iter().find(|(k, _)| k == key).expect("항목").1
    }
    fn list(&self) -> &[Json] {
        let Json::List(l) = self else { panic!("목록이 아님") };
        l
    }
    fn num(&self) -> u32 {
        let Json::Num(n) = self else { panic!("수가 아님") };
        *n
    }
}

/// 버스 기록: 주소, 값(빈 사이클은 없음), 신호 글자
type Cycle = (u32, Option<u8>, String);

#[derive(Default)]
struct Logged {
    mem: HashMap<u32, u8>,
    log: Vec<Cycle>,
}

fn flags(signals: u8, write: bool) -> String {
    let bit = |b: u8, c: char| if signals & b != 0 { c } else { '-' };
    [bit(sig::VDA, 'd'), bit(sig::VPA, 'p'), bit(sig::VPB, 'v'), if write { 'w' } else { 'r' }, bit(sig::E, 'e'), bit(sig::M, 'm'), bit(sig::X, 'x'), bit(sig::MLB, 'l')].iter().collect()
}

impl Bus816 for Logged {
    fn read(&mut self, a: u32, s: u8) -> u8 {
        let v = self.mem.get(&a).copied().unwrap_or(0);
        self.log.push((a, Some(v), flags(s, false)));
        v
    }
    fn write(&mut self, a: u32, v: u8, s: u8) {
        self.log.push((a, Some(v), flags(s, true)));
        self.mem.insert(a, v);
    }
    fn idle(&mut self, a: u32, s: u8) {
        self.log.push((a, None, flags(s, false)));
    }
}

fn state(j: &Json) -> (Cpu816, Vec<(u32, u8)>) {
    let n = |k| j.get(k).num();
    let c = Cpu816 {
        pc: n("pc") as u16,
        s: n("s") as u16,
        p: n("p") as u8,
        a: n("a") as u16,
        x: n("x") as u16,
        y: n("y") as u16,
        dbr: n("dbr") as u8,
        d: n("d") as u16,
        pbr: n("pbr") as u8,
        e: n("e") != 0,
        ..Cpu816::default()
    };
    let ram = j.get("ram").list().iter().map(|r| (r.list()[0].num(), r.list()[1].num() as u8)).collect();
    (c, ram)
}

struct Failure {
    file: String,
    count: usize,
    total: usize,
    first: String,
}

fn regs(c: &Cpu816) -> String {
    format!("pc={:04X} a={:04X} x={:04X} y={:04X} s={:04X} d={:04X} db={:02X} pb={:02X} p={:02X} e={}", c.pc, c.a, c.x, c.y, c.s, c.d, c.dbr, c.pbr, c.p, u8::from(c.e))
}

fn show(c: &[Cycle]) -> String {
    c.iter().map(|(a, v, f)| format!("{a:06X}:{}:{f}", v.map_or("--".into(), |v| format!("{v:02X}")))).collect::<Vec<_>>().join(" ")
}

fn run_file(path: &Path, block_move: bool, ran: &AtomicUsize, total_cycles: &AtomicUsize) -> Option<Failure> {
    let data = std::fs::read(path).expect("시험 파일");
    let tests = Parser(&data).value();
    let mut bus = Logged::default();
    let (mut count, mut first) = (0, String::new());
    ran.fetch_add(tests.list().len(), Ordering::Relaxed);
    for t in tests.list() {
        let (mut c, ram) = state(t.get("initial"));
        // 에뮬레이션 모드에서 S 의 높은 바이트는 늘 01 (자료의 처음 값은 무작위)
        if c.e {
            c.s = 0x100 | (c.s & 0xFF);
        }
        let (mut want, want_ram) = state(t.get("final"));
        let cycles: Vec<Cycle> = t
            .get("cycles")
            .list()
            .iter()
            // STP·WAI 끝의 주소 없는 사이클은 뺀다
            .filter(|c| !matches!(c.list()[0], Json::Null))
            .map(|c| {
                let c = c.list();
                let v = match c[1] {
                    Json::Null => None,
                    ref v => Some(v.num() as u8),
                };
                let Json::Str(ref f) = c[2] else { panic!("신호") };
                (c[0].num(), v, f.clone())
            })
            .collect();
        bus.mem.clear();
        bus.mem.extend(ram);
        bus.log.clear();
        // MVN·MVP 는 자료가 정한 사이클만큼 바이트를 되풀이한다 (마지막 바이트가 잘려 있을 수 있음)
        if block_move {
            while c.cycles + 7 <= cycles.len() as u64 {
                let pc = c.pc;
                c.step(&mut bus);
                if c.pc != pc {
                    break;
                }
            }
        } else {
            c.step(&mut bus);
        }
        total_cycles.fetch_add(bus.log.len(), Ordering::Relaxed);
        // 비교하지 않는 것: 사이클 수·멈춤 표시
        want.cycles = c.cycles;
        (want.stopped, want.waiting) = (c.stopped, c.waiting);
        let same_ram = want_ram.iter().all(|&(a, v)| bus.mem.get(&a).copied().unwrap_or(0) == v);
        if c != want || !same_ram || bus.log != cycles {
            if count == 0 {
                let Json::Str(ref name) = *t.get("name") else { panic!("이름") };
                let (start, _) = state(t.get("initial"));
                first = format!("{name}\n  처음 {}\n  기대 {}\n  결과 {}{}\n  기대 버스 {}\n  결과 버스 {}", regs(&start), regs(&want), regs(&c), if same_ram { "" } else { " (메모리 다름)" }, show(&cycles), show(&bus.log));
            }
            count += 1;
        }
    }
    (count > 0).then(|| Failure { file: path.file_name().unwrap().to_string_lossy().into_owned(), count, total: tests.list().len(), first })
}

fn main() {
    let mut args = std::env::args().skip(1);
    let dir = std::path::PathBuf::from(args.next().expect("시험 폴더 (v1)"));
    let only: Vec<u8> = args.map(|a| u8::from_str_radix(&a, 16).expect("16진 명령")).collect();
    let mut files = Vec::new();
    for op in 0..=255u8 {
        if only.is_empty() || only.contains(&op) {
            for mode in ["e", "n"] {
                files.push((dir.join(format!("{op:02x}.{mode}.json")), op == 0x44 || op == 0x54));
            }
        }
    }
    let (next, ran, cycles) = (AtomicUsize::new(0), AtomicUsize::new(0), AtomicUsize::new(0));
    let failures = Mutex::new(Vec::new());
    let workers = std::thread::available_parallelism().map_or(4, |n| n.get().min(12));
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                while let Some((path, block)) = files.get(next.fetch_add(1, Ordering::Relaxed)) {
                    if let Some(f) = run_file(path, *block, &ran, &cycles) {
                        failures.lock().unwrap().push(f);
                    }
                }
            });
        }
    });
    let mut failures = failures.into_inner().unwrap();
    failures.sort_by(|a, b| a.file.cmp(&b.file));
    for f in failures.iter().take(12) {
        println!("{} : {}/{} 실패\n {}", f.file, f.count, f.total, f.first);
    }
    let list: Vec<String> = failures.iter().map(|f| format!("{}({})", f.file.trim_end_matches(".json"), f.count)).collect();
    println!("시험 {} 개, 버스 사이클 {} 개. 파일 {} 개 중 실패 {} 개: {}", ran.into_inner(), cycles.into_inner(), files.len(), failures.len(), list.join(" "));
    std::process::exit(i32::from(!failures.is_empty()));
}
