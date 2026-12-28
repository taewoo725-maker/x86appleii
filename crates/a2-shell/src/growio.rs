// made in Kim.T.W. 수정일 : 2026-12-27
//! USB 전체 용량의 디스크 쪽 — 부팅 USB 를 펌웨어 BlockIo 로 읽고 쓴다 (X86MSX `growio.rs` 를 옮김). 방법은 `fs::grow`.
//!
//! 평소에는 USB 를 넘겨받아 쓰므로 펌웨어로 쓸 수 없다. 메뉴에서 확인을 받으면 UEFI 변수에 표를 남기고 다시 시작하고,
//! 다음에 켤 때 USB 를 넘겨받기 **전에** 표와 USB 가 같은지 견준 뒤 바로 넓힌다. 표는 읽자마자 지워 한 번만 쓰인다.

use crate::diag_note;
use a2_shell::gfx::Canvas;
use a2_shell::growview::{self, Phase, Room};
use a2_shell::keys::{Key, Keyboard, UsbKbd};
use a2_shell::uifont::Fonts;
use fs::grow::{self, GrowObserver, GrowResult};
use fs::{BlockRead, BlockWrite, IoError};
use hal::BspToken;
use hal::uefi::{SUCCESS, blk::BlockDev, gop::Gop, nv};

/// UEFI 변수 이름 (X86MSX 의 것과 다르다)
const MARK: &str = "X86AppleGrow";
/// 작업 메모리. 앞 [`BOUNCE`] 는 BlockIo 에 넘기는 정렬된 버퍼
const MEM: usize = 64 << 20;
const BOUNCE: usize = 64 * 512;

struct Disk<'a> {
    dev: BlockDev,
    t: &'a BspToken,
    bounce: &'a mut [u8],
}

impl Disk<'_> {
    fn sectors(&self) -> u64 {
        self.dev.info.last_block + 1
    }

    /// 한 번에 옮길 수 있는 크기인가
    fn fits(&self, n: usize) -> bool {
        n > 0 && n.is_multiple_of(512) && n <= self.bounce.len()
    }
}

impl BlockRead for Disk<'_> {
    fn read(&mut self, lba: u64, buf: &mut [u8]) -> Result<(), IoError> {
        if !self.fits(buf.len()) {
            return Err(IoError);
        }
        let tmp = &mut self.bounce[..buf.len()];
        if self.dev.read_sync(self.t, lba, tmp) != SUCCESS {
            return Err(IoError);
        }
        buf.copy_from_slice(tmp);
        Ok(())
    }
}

impl BlockWrite for Disk<'_> {
    fn write(&mut self, lba: u64, buf: &[u8]) -> Result<(), IoError> {
        if !self.fits(buf.len()) {
            return Err(IoError);
        }
        let tmp = &mut self.bounce[..buf.len()];
        tmp.copy_from_slice(buf);
        if self.dev.write_sync(self.t, lba, tmp) == SUCCESS { Ok(()) } else { Err(IoError) }
    }

    fn flush(&mut self) -> Result<(), IoError> {
        if self.dev.flush_sync(self.t) == SUCCESS { Ok(()) } else { Err(IoError) }
    }
}

/// 부팅 USB 의 형편과 알아보는 표
#[derive(Clone, Copy, Default)]
pub struct Found {
    pub room: Room,
    ticket: [u8; 17],
}

fn look(d: &mut Disk<'_>) -> Found {
    let mut first = [0; 512];
    if d.dev.info.read_only {
        return Found { room: Room::Cannot("쓰기 금지된 USB 입니다"), ..Found::default() };
    }
    if d.read(0, &mut first).is_err() {
        return Found::default();
    }
    Found { room: growview::judge(&first, d.sectors()), ticket: growview::ticket(&first, d.sectors()) }
}

/// USB 를 넘겨받기 전에 한 번: 읽기만 한다
pub fn peek(t: &BspToken) -> Found {
    let (Some(dev), Some(bounce)) = (hal::uefi::blk::boot_disk(t), hal::uefi::alloc_pages(t, 4096, false)) else { return Found::default() };
    let f = look(&mut Disk { dev, t, bounce });
    diag_note(format_args!("usb size: {:?}", f.room));
    f
}

/// 다시 시작하면 넓히라는 표를 남긴다
pub fn request(t: &BspToken, f: &Found) -> bool {
    let ok = matches!(f.room, Room::Can { .. }) && nv::var_set(t, MARK, &f.ticket);
    diag_note(format_args!("usb grow: restart mark {}", if ok { "written" } else { "FAILED" }));
    ok
}

/// 남긴 표를 지우면서 꺼낸다. 지우지 못하면 쓰지 않는다 (켤 때마다 되풀이되지 않게)
fn take(t: &BspToken) -> Option<[u8; 17]> {
    let mut b = [0; 32];
    let n = nv::var_get(t, MARK, &mut b)?;
    if !nv::var_set(t, MARK, &[]) {
        diag_note(format_args!("usb grow: cannot clear the restart mark - not growing"));
        return None;
    }
    b[..n].try_into().ok()
}

struct Screen<'a, 'c, 'f> {
    t: &'a BspToken,
    c: &'a mut Canvas<'c>,
    f: &'a Fonts<'f>,
    gop: &'a Gop,
}

impl Screen<'_, '_, '_> {
    fn show(&mut self, p: Phase<'_>) {
        growview::draw(self.c, self.f, p);
        let (w, h) = (self.c.w as u32, self.c.h as u32);
        self.gop.blt(self.t, self.c.px, w, (0, 0, w, h));
    }
}

/// 진행을 1/8 초에 한 번까지만 그린다
struct Watch<'s, 'a, 'c, 'f> {
    screen: &'s mut Screen<'a, 'c, 'f>,
    gap: u64,
    last: u64,
    pct: u8,
    stage: &'static str,
}

impl GrowObserver for Watch<'_, '_, '_, '_> {
    fn progress(&mut self, pct: u8, what: &'static str) {
        let force = what != self.stage;
        (self.pct, self.stage) = (pct, what);
        let now = hal::time::tsc();
        if force || now.wrapping_sub(self.last) >= self.gap {
            self.last = now;
            self.screen.show(Phase::Running(pct, what, (0, 0, "")));
        }
    }

    fn detail(&mut self, done: u32, total: u32, path: &str) {
        let now = hal::time::tsc();
        if total > 0 && now.wrapping_sub(self.last) >= self.gap {
            self.last = now;
            self.screen.show(Phase::Running(self.pct, self.stage, (done, total, path)));
        }
    }
}

fn grow(t: &BspToken, ticket: &[u8; 17], screen: &mut Screen<'_, '_, '_>, tsc_hz: u64) -> (GrowResult, u64) {
    let Some(dev) = hal::uefi::blk::boot_disk(t) else { return (GrowResult::Failed("cannot open the boot disk"), 0) };
    let Some((bounce, work)) = hal::uefi::alloc_pages(t, MEM, false).and_then(|m| m.split_at_mut_checked(BOUNCE)) else {
        return (GrowResult::Failed("not enough memory"), 0);
    };
    let mut d = Disk { dev, t, bounce };
    // 확인받은 바로 그 USB 이고 형편도 그대로일 때만
    let now = look(&mut d);
    let Room::Can { after, .. } = now.room else { return (GrowResult::Failed("changed"), 0) };
    if now.ticket != *ticket {
        return (GrowResult::Failed("changed"), 0);
    }
    let sectors = d.sectors();
    let r = grow::run(&mut d, sectors, work, &mut Watch { screen, gap: tsc_hz / 8, last: 0, pct: 0, stage: "" });
    let _ = d.flush();
    (r, after)
}

/// 표가 있으면 넓히고 결과를 보인 뒤 다시 시작한다 (돌아오지 않음). 없으면 그냥 돌아온다. USB 를 넘겨받기 전에만 부른다
pub fn run_if_asked(t: &BspToken, c: &mut Canvas<'_>, f: &Fonts<'_>, gop: &Gop, tsc_hz: u64) {
    let Some(ticket) = take(t) else { return };
    let mut screen = Screen { t, c, f, gop };
    let (r, after) = grow(t, &ticket, &mut screen, tsc_hz);
    screen.show(match r {
        GrowResult::Done => Phase::Done(after),
        GrowResult::AlreadyFull => Phase::Failed("already full"),
        GrowResult::Failed(why) => Phase::Failed(why),
        GrowResult::Unsure(_) => Phase::Unsure,
    });
    // 파티션 표가 바뀌었으면 펌웨어가 아는 옛 파일 시스템으로 더 읽고 쓰면 안 되므로, 여기서 다시 시작만 한다
    let (mut kb, mut usb) = (Keyboard::new(), [UsbKbd::default(); 8]);
    hal::uefi::ps2::start(t);
    let mut scan_at = 0u64;
    loop {
        let now = hal::time::tsc();
        if now >= scan_at {
            hal::uefi::usbkbd::scan(t);
            scan_at = now + tsc_hz;
        }
        let mut enter = false;
        hal::uefi::ps2::poll(t, |b| enter |= kb.ps2(b) == Some(Key::Ascii(b'\r')));
        hal::uefi::usbkbd::poll(t, |i, r| usb[i & 7].report(r, &mut kb, &mut |k| enter |= k == Key::Ascii(b'\r')));
        kb.presses_done();
        if enter {
            hal::uefi::reset_cold(t);
        }
        core::hint::spin_loop();
    }
}
