// made in Kim.T.W. 수정일 : 2026-12-29
//! 카세트 녹음기 — USB 의 `TAPES` 폴더의 `.wav` 를 넣고, 녹음한 것을 파일에 되돌려 쓴다. 창은 라이브러리의 `tapewin`.
//! 저장은 디스크처럼: 멈추면 바로, 멈추지 않아도 신호가 그치면, 그리고 끄기·꺼내기·기종 바꾸기 전에. 파일은 통째로 한 번에 바꾼다 (끊겨도 옛것 또는 새것).

use crate::disks::Note;
use crate::files::Files;
use crate::{Line, diag_note};
use a2_core::machine::Machine;
use a2_core::tape::{CAPACITY, Motion, Tape, Wav, WavError};
use a2_shell::disklist::{List, Name, Path};
use a2_shell::gfx::Canvas;
use a2_shell::keys::Key;
use a2_shell::menu::{Act, TAPES};
use a2_shell::folders;
use a2_shell::tapelist::{self, Prefs};
use a2_shell::tapewin::{self, Event, State, TapeWin};
use a2_shell::uifont::Fonts;
use core::fmt::Write;
use hal::BspToken;
use io_boot::{CH, Storage};
use io_svc::status;

/// 스피커에 섞는 크기 (스피커의 1/6 쯤)
const VOLUME: u8 = 10;

pub struct Tapes {
    win: Option<TapeWin>,
    /// 창에서 파일 고르기로 넘어감 (끝나면 창으로 돌아옴)
    picking: bool,
    /// 창을 Esc 로 닫았다 (앱이 연 메뉴로 돌아간다)
    back: bool,
    prefs: Prefs,
    saved_prefs: Prefs,
    name: Name,
    /// 저장에 실패했으면 다시 돌릴 때까지 다시 하지 않음
    failed: bool,
    /// 지난 프레임에 작은 녹음기가 보였는지와 그 릴의 칸
    small: Option<u64>,
    now_ms: u64,
    buf: &'static mut [u8],
}

fn path(name: &Name) -> Path {
    Path::new(folders::cas(), name.as_str())
}

/// `TAPES` 의 파일 목록을 `list` 에
pub fn scan(files: &mut Files, st: &mut Storage, list: &mut List) {
    list.clear();
    // 폴더가 없으면 빈 목록
    let _ = files.list(st, folders::cas(), |n, _| {
        if tapelist::usable(n)
            && let Some(n) = Name::new(n)
        {
            list.add(n);
        }
    });
}

impl Tapes {
    pub fn new(t: &BspToken) -> Option<Self> {
        let buf = hal::uefi::alloc_pages(t, CH, false)?;
        Some(Self { win: None, picking: false, back: false, prefs: Prefs::default(), saved_prefs: Prefs::default(), name: Name::EMPTY, failed: false, small: None, now_ms: 0, buf })
    }

    /// 최근 테이프와 소리·빠르게를 읽는다
    pub fn load(&mut self, files: &mut Files, st: &mut Storage) {
        match files.read(st, tapelist::PATH, &mut self.buf[..tapelist::MAX]) {
            Ok(n) => self.prefs = Prefs::parse(&self.buf[..n]),
            Err(status::NOT_FOUND) => {}
            Err(s) => diag_note(format_args!("tape: {} not read (status {s})", tapelist::PATH)),
        }
        self.saved_prefs = self.prefs;
    }

    fn save_prefs(&mut self, files: &mut Files, st: &mut Storage) {
        if self.prefs != self.saved_prefs {
            // 실패해도 같은 내용을 되풀이해 쓰지 않는다
            self.saved_prefs = self.prefs;
            let n = self.prefs.write(self.buf);
            if !files.mkdirs(st, &["SystemROMS", "SystemROMS/Common"]) || !files.write(st, tapelist::PATH, &self.buf[..n]) {
                diag_note(format_args!("tape: {} save FAILED", tapelist::PATH));
            }
        }
    }

    fn state(&self, tape: &Tape) -> State {
        let (pos, len, room) = tape.tenths();
        State { present: tape.loaded(), name: self.name, pos, len, room, motion: tape.motion(), locked: tape.locked(), sound: self.prefs.sound, fast: self.prefs.fast, recent: self.prefs.recent, recent_n: self.prefs.n }
    }

    /// 창을 연다. 테이프 메모리는 처음 열 때 잡는다
    pub fn open(&mut self, t: &BspToken, apple: &mut Machine) -> Note {
        if !apple.tape().attached() {
            let Some(m) = hal::uefi::alloc_pages(t, CAPACITY, false) else { return "테이프에 쓸 메모리가 모자랍니다" };
            apple.tape_mut().attach(m);
        }
        self.show(apple.tape());
        ""
    }

    /// Esc 로 닫았는지 (한 번만 참)
    pub fn take_back(&mut self) -> bool {
        core::mem::take(&mut self.back)
    }

    fn show(&mut self, tape: &Tape) {
        self.picking = false;
        self.win = Some(TapeWin::new(&self.state(tape)));
    }

    pub fn is_open(&self) -> bool {
        self.win.is_some()
    }

    /// 창이나 작은 녹음기가 화면에 있는지
    pub fn visible(&self) -> bool {
        self.win.is_some() || self.small.is_some()
    }

    /// 읽고 쓰는 동안 최대 속도로 돌릴지
    pub fn hurry(&self, apple: &Machine) -> bool {
        self.prefs.fast && apple.tape().busy()
    }

    /// 창이 열려 있을 때의 키. 앱이 할 일(파일 고르기 열기)과 알릴 말
    pub fn key(&mut self, k: Key, files: &mut Files, mut st: Option<&mut Storage>, apple: &mut Machine) -> (Option<Act>, Note) {
        let Some(w) = self.win.as_mut() else { return (None, "") };
        // 되감거나 꺼내는 중이었으면 그 일부터
        let first = w.hasten(k);
        let mut before = "";
        if first != Event::None {
            before = self.event(first, files, st.as_deref_mut(), apple).1;
            let s = self.state(apple.tape());
            if let Some(w) = self.win.as_mut() {
                w.update(&s);
            }
        }
        let ev = self.win.as_mut().map_or(Event::None, |w| w.key(k));
        let (act, note) = self.event(ev, files, st, apple);
        (act, if note.is_empty() { before } else { note })
    }

    fn event(&mut self, ev: Event, files: &mut Files, st: Option<&mut Storage>, apple: &mut Machine) -> (Option<Act>, Note) {
        let tape = apple.tape_mut();
        let mut note = "";
        match ev {
            Event::None => {}
            Event::Close | Event::Loaded => {
                self.win = None;
                self.back = ev == Event::Close;
                if let Some(st) = st {
                    self.save_prefs(files, st);
                }
            }
            Event::Insert => {
                (self.win, self.picking) = (None, true);
                return (Some(Act::Browse(TAPES)), "");
            }
            Event::Pick(i) => {
                let name = self.prefs.recent[usize::from(i)];
                note = self.insert(files, st, apple, name);
            }
            Event::New => note = self.blank(files, st, apple),
            Event::Play => {
                self.failed = false;
                if tape.motion() == Motion::Record {
                    tape.stop();
                }
                if !tape.play() {
                    note = if tape.tenths().1 == 0 { "빈 테이프입니다 - 녹음을 누르고 SAVE 하세요" } else { "테이프 끝입니다 - 되감아 주세요 (F3)" };
                }
            }
            Event::Record => {
                self.failed = false;
                if tape.locked() {
                    note = "녹음 방지 테이프입니다 - 새 테이프에 녹음하세요 (N)";
                } else if !tape.record() {
                    note = "테이프 끝이라 녹음할 자리가 없습니다";
                }
            }
            Event::Stop => tape.stop(),
            Event::Rewind => tape.rewind(),
            Event::Forward => tape.forward(),
            Event::Eject => {
                if self.save(files, st, apple) {
                    apple.tape_mut().eject();
                    self.name = Name::EMPTY;
                } else {
                    note = "저장하지 못한 녹음이 있어 꺼내지 않았습니다";
                }
            }
            Event::Sound => self.prefs.sound = !self.prefs.sound,
            Event::Fast => self.prefs.fast = !self.prefs.fast,
        }
        (None, note)
    }

    /// 파일을 넣고 넣는 움직임을 보인다. 먼저 있던 테이프의 녹음은 저장한다
    pub fn insert(&mut self, files: &mut Files, mut st: Option<&mut Storage>, apple: &mut Machine, name: Name) -> Note {
        let note = if !self.save(files, st.as_deref_mut(), apple) {
            "저장하지 못한 녹음이 있어 바꾸지 않았습니다"
        } else {
            match st.map(|st| self.read(files, st, apple.tape_mut(), &name)) {
                Some(Ok(())) => {
                    self.put(apple, name);
                    self.prefs.push(name);
                    return "";
                }
                None => crate::NO_USB,
                Some(Err(why)) => {
                    diag_note(format_args!("tape: {} not inserted", name.as_str()));
                    why
                }
            }
        };
        if !apple.tape().loaded() {
            self.name = Name::EMPTY;
        }
        self.show(apple.tape());
        note
    }

    /// 테이프가 들어갔다: 이름을 붙이고 창에서 넣는 움직임을 보인다
    fn put(&mut self, apple: &Machine, name: Name) {
        (self.name, self.failed) = (name, false);
        self.show(apple.tape());
        if let Some(w) = self.win.as_mut() {
            w.inserted();
        }
        diag_note(format_args!("tape: {} in", name.as_str()));
    }

    fn read(&mut self, files: &mut Files, st: &mut Storage, tape: &mut Tape, name: &Name) -> Result<(), Note> {
        const READ: Note = "테이프 파일을 읽지 못했습니다";
        let mut size = None;
        let _ = files.list(st, folders::cas(), |n, s| {
            if n.eq_ignore_ascii_case(name.as_str()) {
                size = Some(s);
            }
        });
        let Some(size) = size else {
            self.prefs.remove(*name);
            return Err("테이프 폴더에 그 테이프가 없습니다");
        };
        let path = path(name);
        let n = files.read_at(st, path.as_str(), 0, self.buf).map_err(|_| READ)?;
        let w = Wav::parse(&self.buf[..n], size).and_then(|w| tape.begin(&w).map(|()| w)).map_err(|e| match e {
            WavError::NotWav => "WAV 파일이 아닙니다",
            WavError::Format => "PCM 8·16비트 WAV 만 읽을 수 있습니다",
            WavError::TooLong => "테이프가 너무 깁니다",
            WavError::NoMemory => "테이프에 쓸 메모리가 모자랍니다",
        })?;
        let mut done = 0;
        while done < w.data_len {
            let want = (w.data_len - done).min(CH as u64) as usize;
            match files.read_at(st, path.as_str(), w.data_at + done, &mut self.buf[..want]) {
                Ok(n) if n == want => tape.push(&w, &self.buf[..n]),
                _ => {
                    tape.eject();
                    return Err(READ);
                }
            }
            done += want as u64;
        }
        tape.finish();
        Ok(())
    }

    /// 빈 새 테이프 `TAPEnnnn.WAV`. 파일은 처음 녹음할 때 생긴다
    fn blank(&mut self, files: &mut Files, mut st: Option<&mut Storage>, apple: &mut Machine) -> Note {
        if !self.save(files, st.as_deref_mut(), apple) {
            return "저장하지 못한 녹음이 있어 바꾸지 않았습니다";
        }
        let Some(st) = st else { return crate::NO_USB };
        let mut next = 1;
        match files.list(st, folders::cas(), |n, _| next = next.max(tapelist::next_number(n))) {
            Ok(()) | Err(status::NOT_FOUND) if next <= 9999 => {}
            _ => return "테이프 폴더를 읽지 못했습니다",
        }
        let mut file = Line::new();
        let _ = write!(file, "TAPE{next:04}.WAV");
        if let Some(name) = Name::new(file.as_str())
            && apple.tape_mut().blank()
        {
            self.put(apple, name);
        }
        ""
    }

    /// 멈추고, 저장하지 않은 녹음을 파일에 쓴다. 성공(또는 쓸 것 없음)이면 `true`
    pub fn save(&mut self, files: &mut Files, st: Option<&mut Storage>, apple: &mut Machine) -> bool {
        apple.tape_mut().stop();
        !apple.tape().dirty() || st.is_some_and(|st| self.store(files, st, apple.tape_mut()))
    }

    fn store(&mut self, files: &mut Files, st: &mut Storage, tape: &mut Tape) -> bool {
        let ok = files.mkdirs(st, folders::chain(folders::cas())) && files.write(st, path(&self.name).as_str(), tape.file());
        if ok {
            tape.saved();
            self.prefs.push(self.name);
        }
        self.failed = !ok;
        diag_note(format_args!("tape: save {} {}", self.name.as_str(), if ok { "OK" } else { "FAILED" }));
        ok
    }

    /// 끄기 전에 (녹음은 [`Self::save`] 로 이미 저장됨)
    pub fn close(&mut self, files: &mut Files, st: &mut Storage) {
        self.save_prefs(files, st);
    }

    /// 프레임마다: 창의 움직임과 저장. 다시 그려야 하면 `true`, 그리고 알릴 말.
    /// `clear` = 메뉴나 진단 화면이 없어 작은 녹음기를 보여도 됨
    pub fn tick(&mut self, files: &mut Files, mut st: Option<&mut Storage>, apple: &mut Machine, menu_open: bool, clear: bool, frame: u32) -> (bool, Note) {
        self.now_ms = u64::from(frame) * 1000 / 60;
        let mut redraw = false;
        let mut note = "";
        if self.picking && !menu_open {
            self.show(apple.tape());
            redraw = true;
        }
        if let Some(w) = self.win.as_mut() {
            let (moved, ev) = w.step(self.now_ms);
            redraw |= moved;
            if ev != Event::None {
                note = self.event(ev, files, st.as_deref_mut(), apple).1;
            }
        }
        // 멈췄거나, 돌고 있어도 신호가 그쳤으면 저장
        let tape = apple.tape_mut();
        if tape.dirty()
            && !self.failed
            && (tape.motion() == Motion::Stop || tape.settled())
            && let Some(st) = st
        {
            note = if self.store(files, st, tape) { "테이프를 저장했습니다" } else { "테이프 저장 실패" };
        }
        tape.volume = if self.prefs.sound { VOLUME } else { 0 };
        let s = self.state(apple.tape());
        if let Some(w) = self.win.as_mut() {
            redraw |= w.update(&s);
        }
        let small = (self.win.is_none() && clear && s.motion != Motion::Stop).then_some(self.now_ms / 60);
        redraw |= small != self.small;
        self.small = small;
        (redraw, note)
    }

    pub fn draw(&self, c: &mut Canvas<'_>, f: &Fonts<'_>, apple: &Machine) {
        if let Some(w) = &self.win {
            w.draw(c, f);
        } else if self.small.is_some() {
            tapewin::draw_running(c, f, &self.state(apple.tape()), self.now_ms);
        }
    }
}
