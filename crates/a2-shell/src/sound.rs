// made in Kim.T.W. 수정일 : 2026-12-27
//! 소리 장치: HDA → USB 소리 → virtio-snd 차례로 열고, 실행 중에 USB 소리 장치가 꽂히고 빠지는 것을 따른다.
//! 장치 잇는 부분은 NEWmsx `shell\src\main.rs` 에서 옮긴 것. 판단(차례·전환)은 `a2_shell::sndsel`.

use core::fmt::Write;

use a2_shell::audio::{AudioOut, Writer};
use hal::BspToken;

use crate::log::{Line, diag_note};
use crate::zeroed_slice;

/// 소리 백엔드 첫째: HDA 를 소리 출력 단계([`Writer`])에 잇는 어댑터
struct HdaDev<'a> {
    h: hal::hda::Hda,
    t: &'a BspToken,
}

impl AudioOut for HdaDev<'_> {
    fn raw_pos(&self) -> u32 {
        self.h.raw_pos()
    }
    fn running(&self) -> bool {
        self.h.running()
    }
    fn reopen(&mut self) -> bool {
        self.h.reopen(self.t)
    }
    fn digital(&self) -> bool {
        self.h.digital()
    }
    fn ring(&mut self) -> &mut [i16] {
        self.h.ring()
    }
    fn flush(&mut self, first: usize, count: usize) {
        self.h.flush(first, count);
    }
    fn poll(&mut self) {
        self.h.hp_poll(self.t);
    }
}

/// 소리 백엔드 둘째: USB 오디오. 장치는 IO 코어가 돌린다(`io_boot::AudioPort`). 링은 셸이 가지고, 쓴 프레임을 공유 링으로 옮기면
/// IO 코어가 1 ms 마다 TD 로 만들어 보낸다. 재생 위치는 IO 코어가 돌려준다.
struct UsbDev {
    port: io_boot::AudioPort,
    ring: &'static mut [i16],
}

impl AudioOut for UsbDev {
    fn raw_pos(&self) -> u32 {
        self.port.raw_pos()
    }
    fn running(&self) -> bool {
        self.port.running()
    }
    fn reopen(&mut self) -> bool {
        self.port.reopen()
    }
    fn digital(&self) -> bool {
        false
    }
    fn ring(&mut self) -> &mut [i16] {
        self.ring
    }
    fn flush(&mut self, first: usize, count: usize) {
        self.port.write(self.ring, first, count);
    }
    fn poll(&mut self) {
        self.port.beat(); // 프레임마다 "살아 있다" — 0.17 초 넘게 없으면 IO 코어가 소리를 0 으로
    }
}

/// 소리 백엔드 셋째: virtio-snd(QEMU·KVM 의 가상 소리). 쓰기·`poll` 마다 `service` 로 새 소리를 장치에 넘긴다(메인 코어, MMIO·메모리만).
/// 스트림은 열 때 멈춰 두고 첫 `poll`(= 첫 쓰기)에서 시작한다 — 쓰기 전(부팅 메뉴)에 굶은 시간을 호스트 소리 백엔드가 따라잡느라 처음에 빠르게 소비하지 않게.
struct VirtioDev {
    drv: hal::virtio_snd_pci::Driver,
    pci: hal::uefi::bus::PciDev,
    begun: bool,
}

impl AudioOut for VirtioDev {
    fn raw_pos(&self) -> u32 {
        self.drv.raw_pos()
    }
    fn running(&self) -> bool {
        self.drv.running()
    }
    fn reopen(&mut self) -> bool {
        self.begun = true;
        self.drv.reopen()
    }
    fn digital(&self) -> bool {
        false
    }
    fn ring(&mut self) -> &mut [i16] {
        self.drv.ring()
    }
    fn flush(&mut self, first: usize, count: usize) {
        self.drv.flush(first, count);
    }
    fn poll(&mut self) {
        if !self.begun {
            self.begun = true;
            let _ = self.drv.start(); // 첫 쓰기에서 스트림 시작 (VirtioDev 설명)
        }
        self.drv.poll();
    }
}

/// 열린 소리 백엔드들(부팅 때 HDA → USB audio → virtio-snd 차례로 처음 열린 것 + 뒤에 꽂힐 USB 소리 장치 자리, `a2_shell::sndsel::Switch`).
/// 하나만 소리를 내고, USB 소리 장치가 꽂히고 빠지는 것·고른 출력에 따라 실행 중에 바뀐다 ([`snd_follow`]).
type SndDev<'a> = a2_shell::sndsel::Switch<HdaDev<'a>, UsbDev, VirtioDev>;

/// 소리 장치 모음 — 구조조정 P4 5-A: 지역 변수 `snd_dev`·`snd_status`·`snd_info` 를 묶음(`sd.dev` 꼴).
/// 부팅 때 HDA → USB audio → virtio-snd 차례로 열어 본 결과(장치·한 줄 상태·코덱 글)이고, 이후 프레임 고리는 같은 `AudioOut` 으로 쓴다.
pub struct Sound<'a> {
    /// 열린 소리 장치 (없으면 소리 없이 돈다)
    dev: Option<SndDev<'a>>,
    /// 이 PC 에 지금 있는 소리 출력 (속성 창 목록, [`snd_follow`] 가 USB 꽂힘을 고침)
    present: a2_shell::sndsel::Present,
    /// USB 소리 장치: 본 꽂힘 차례 · 시작을 요청한 차례 · 시작이 실패한 차례 · 돌고 있었나 · 이름
    usb_gen: u32,
    usb_req: Option<u32>,
    usb_fail: Option<u32>,
    usb_live: bool,
    usb_name: Line,
    /// 부팅 로그·About 창에 보일 한 줄 상태
    status: &'static str,
    /// 코덱 정보 글
    info: hal::hda::Info,
}

/// USB 오디오를 연다: 부팅 USB 컨트롤러(IO 코어)에 재생 장치가 붙어 있어야 한다. 시작 협상은 IO 코어가 하고 여기서는 최대 3 초만 기다린다.
fn open_usb_audio(
    t: &BspToken,
    usbio: Option<&io_boot::Storage>,
    tsc_hz: u64,
) -> Result<UsbDev, a2_shell::sndsel::Miss> {
    use a2_shell::sndsel::Miss;
    let port = usbio
        .and_then(io_boot::Storage::audio_port)
        .ok_or(Miss::Absent)?;
    let ring = zeroed_slice::<i16>(t, a2_shell::audio::RING_FRAMES as usize * 2)
        .ok_or(Miss::Failed("no memory"))?;
    if !port.start(&io_boot::clock_from_hz(tsc_hz), 3_000_000) {
        return Err(Miss::Failed("device did not start"));
    }
    Ok(UsbDev { port, ring })
}

/// virtio-snd 를 연다: PCI 에서 1AF4:1059 를 찾아 넘겨받고 스트림을 시작한다(실패하면 펌웨어에 돌려줌).
fn open_virtio_snd(t: &BspToken, tsc_hz: u64) -> Result<VirtioDev, a2_shell::sndsel::Miss> {
    use hal::virtio_snd_pci::StartError;
    use a2_shell::sndsel::Miss;
    let mut pcis: [Option<hal::uefi::bus::PciDev>; 256] = [None; 256];
    let n = hal::uefi::bus::pci_devices(t, &mut pcis);
    let pci = hal::virtio_snd_pci::find(&pcis[..n]).ok_or(Miss::Absent)?;
    match hal::virtio_snd_pci::start(t, pci, tsc_hz / 1_000_000) {
        Ok(mut drv) => {
            let _ = drv.stop(); // 첫 쓰기 때 시작 (VirtioDev 설명)
            Ok(VirtioDev {
                drv,
                pci,
                begun: false,
            })
        }
        Err(e) => Err(Miss::Failed(match e {
            StartError::NoCaps => "no usable virtio-pci capabilities",
            StartError::TakeOver(_) => "could not take over the device",
            StartError::NoDma | StartError::NoRing => "no memory",
            StartError::Init(_) => "init failed",
        })),
    }
}

/// 끝낼 때 소리 백엔드를 정리한다 (HDA: 링 비움 → 스트림·CORB/RIRB 정지 → PCI 복원 → CRST=0 / virtio-snd: 멈춤·RELEASE·리셋·DMA 반납·펌웨어에 돌려줌 /
/// USB 오디오: 요청만 — 스트림은 IO 코어가 끝날 때 멈춘다)
fn snd_shutdown(d: SndDev<'_>, t: &BspToken) {
    if let Some(mut h) = d.hda {
        h.h.shutdown(t);
    }
    if let Some(u) = d.usb {
        u.port.stop();
    }
    if let Some(v) = d.virtio {
        let _ = hal::virtio_snd_pci::finish(v.drv, t, &v.pci);
    }
}

/// USB 소리 장치 손잡이(꽂혀 있지 않아도 — IO 코어가 뒤에 꽂힐 자리를 들고 있을 때)와 셸 링. 시작은 하지 않는다(실행 중 전환이 IO 코어에 요청).
fn usb_audio_spare(t: &BspToken, usbio: Option<&io_boot::Storage>) -> Option<UsbDev> {
    let port = usbio.and_then(io_boot::Storage::audio_port_any)?;
    let ring = zeroed_slice::<i16>(t, a2_shell::audio::RING_FRAMES as usize * 2)?;
    Some(UsbDev { port, ring })
}

/// 실행 중 소리 출력 따라가기 — 프레임마다·속성 창에서 부른다(원자 변수 몇 개만 읽음, 기다리지 않음).
/// - USB 소리 장치가 꽂히면 이름을 받아 목록에 보이게 하고, 고른 값이 "자동"·USB 면 **IO 코어에 시작만 요청**한다. 그동안은 HDA 가 계속 소리를 내고,
///   IO 코어가 협상을 끝내 돌기 시작하면 그때 넘어간다(앞 장치 링은 줄여 끄고, `Writer` 는 새 장치 위치에 맞춤).
/// - 빠지거나(IO 코어가 0.5 초마다 살핌) 다른 출력을 고르면 곧바로 HDA(없으면 virtio-snd)로 돌아가고, 필요 없는 USB 재생은 멈춤 요청.
/// - 코어가 하나인 PC(IO 코어 없음)는 USB 자리가 없어 아무 일도 안 한다.
///
/// 목록(있는 출력·소리 나는 곳)이 바뀌었으면 `true` (속성 창을 다시 그림).
fn snd_follow(sd: &mut Sound<'_>, w: &mut Writer, choice: u8) -> bool {
    use a2_shell::sndsel::Kind;
    let Some(dev) = sd.dev.as_mut() else { return false };
    let before = (sd.present, dev.kind());
    let (usb_now, agen, running, starting) = dev.usb.as_ref().map_or((false, 0, false, false), |u| {
        (u.port.present(), u.port.attach_gen(), u.port.running(), u.port.starting())
    });
    if usb_now != sd.present.usb || (usb_now && agen != sd.usb_gen) {
        sd.present.usb = usb_now;
        if usb_now {
            sd.usb_gen = agen;
            if let Some(u) = dev.usb.as_ref() {
                let mut nm = [0u8; 32];
                let n = u.port.name(&mut nm);
                let (v, pd, _, _) = u.port.info();
                sd.usb_name = Line::new();
                match core::str::from_utf8(&nm[..n]) {
                    Ok(s) if !s.is_empty() => {
                        let _ = sd.usb_name.write_str(s);
                    }
                    _ => {
                        let _ = write!(sd.usb_name, "USB {v:04X}:{pd:04X}");
                    }
                }
                crate::log::diag_note(format_args!("sound: usb attached {v:04X}:{pd:04X} \"{}\" (AudioOut={choice})", sd.usb_name.as_str()));
            }
        } else {
            sd.usb_req = None;
            crate::log::diag_note(format_args!("sound: usb removed"));
        }
    }
    let want = a2_shell::sndsel::want(choice, sd.present, dev.hda.is_some());
    // 돌던 USB 가 꺼짐(빠짐·고장): 더 기다리지 않고 바로 돌아감
    let usb_live = running && usb_now;
    match want {
        Some(Kind::Usb) if usb_live => {
            if dev.kind() != Kind::Usb {
                dev.switch_to(Kind::Usb);
                w.switched(false);
                sd.status = "snd: on (USB audio)";
                crate::log::diag_note(format_args!("sound: switch to USB audio \"{}\" (AudioOut={choice})", sd.usb_name.as_str()));
            } else if !sd.usb_live {
                w.switched(false); // 부팅 때부터 USB 만 있던 PC 에서 뒤에 꽂힌 장치가 돌기 시작
                crate::log::diag_note(format_args!("sound: USB audio started \"{}\"", sd.usb_name.as_str()));
            }
        }
        Some(Kind::Usb) => {
            // 아직 안 돎: 이 장치에 한 번만 시작 요청 (실패하면 다시 꽂을 때까지 HDA 로 계속)
            if !starting && sd.usb_req != Some(agen) {
                if let Some(u) = dev.usb.as_ref() {
                    u.port.request_start();
                }
                sd.usb_req = Some(agen);
                crate::log::diag_note(format_args!("sound: usb start requested (IO core)"));
            } else if !starting && sd.usb_fail != Some(agen) && dev.usb.as_ref().is_some_and(|u| u.port.failed()) {
                sd.usb_fail = Some(agen);
                crate::log::diag_note(format_args!("sound: usb start failed - staying on {}", dev.kind().name()));
            }
            // 쓰던 USB 가 멈췄는데 다른 장치가 있으면 그쪽으로 (다시 돌면 돌아옴)
            if dev.kind() == Kind::Usb && sd.usb_live {
                let back = if dev.hda.is_some() { Kind::Hda } else { Kind::Virtio };
                if dev.switch_to(back) {
                    w.switched(back == Kind::Hda && dev.hda.as_ref().is_some_and(|h| h.h.pos_estimated));
                    sd.status = "snd: on";
                    crate::log::diag_note(format_args!("sound: switch to {} (USB audio stopped)", back.name()));
                }
            }
        }
        Some(k) => {
            if dev.kind() != k && dev.switch_to(k) {
                w.switched(k == Kind::Hda && dev.hda.as_ref().is_some_and(|h| h.h.pos_estimated));
                sd.status = if k == Kind::Hda { "snd: on" } else { "snd: on (virtio-snd)" };
                crate::log::diag_note(format_args!(
                    "sound: switch to {} ({}, AudioOut={choice})",
                    k.name(),
                    if usb_now { "chosen" } else { "usb removed" }
                ));
            }
            if running && let Some(u) = dev.usb.as_ref() {
                u.port.stop(); // 고르지 않은 USB 는 멈춤 요청 (IO 코어가 끝점을 끔)
                sd.usb_req = None;
            }
        }
        None => {}
    }
    sd.usb_live = usb_live;
    before != (sd.present, dev.kind())
}

/// 부팅 때 소리 열기. 어느 것도 안 되면 소리 없이(USB 자리가 있으면 뒤에 꽂히는 장치를 기다림).
pub fn open<'a>(t: &'a BspToken, usbio: Option<&io_boot::Storage>, tsc_hz: u64) -> (Sound<'a>, Writer) {
    use a2_shell::sndsel::{Kind, Miss, Multi as SndOpen};
    let mut sd = Sound {
        dev: None,
        present: a2_shell::sndsel::Present::default(),
        usb_gen: 0,
        usb_req: None,
        usb_fail: None,
        usb_live: false,
        usb_name: Line::new(),
        status: "snd: none",
        info: hal::hda::Info::default(),
    };
    let picked = a2_shell::sndsel::pick(|kind| match kind {
        Kind::Hda => {
            // 4 GiB 아래 2 MiB 정렬 영역 → 부팅 전 DMA 보호(VT-d) PC 에서 HDA 에 허락받기 → 열기
            let dma = hal::hda::alloc_dma(t).ok_or(Miss::Failed("no DMA area"))?;
            let vt = hal::uefi::vtd::hda_map(t, dma.as_ptr() as usize, hal::hda::DMA_BYTES);
            diag_note(format_args!("{}", vt.vt.as_str()));
            diag_note(format_args!("{}", vt.map.as_str()));
            match hal::hda::Hda::init_ex(t, dma, 0, vt.maps) {
                Ok(h) => {
                    sd.status = "snd: on";
                    sd.info = h.info.clone();
                    Ok(SndOpen::Hda(HdaDev { h, t }))
                }
                Err((e, info)) => {
                    sd.status = e;
                    sd.info = info;
                    if e == "snd: no HDA" { Err(Miss::Absent) } else { Err(Miss::Failed(e.strip_prefix("snd: ").unwrap_or(e))) }
                }
            }
        }
        Kind::Usb => open_usb_audio(t, usbio, tsc_hz).map(SndOpen::Usb),
        Kind::Virtio => open_virtio_snd(t, tsc_hz).map(SndOpen::Virtio),
    });
    let mut summary = Line::new();
    let _ = a2_shell::sndsel::write_summary(&mut summary, &picked);
    diag_note(format_args!("{}", summary.as_str()));
    match picked.dev {
        Some((Kind::Hda, SndOpen::Hda(h))) => {
            let (spk, hdmi) = h.h.outputs();
            (sd.present.speaker, sd.present.hdmi) = (spk, hdmi);
            sd.dev = SndDev::new(Some(h), usb_audio_spare(t, usbio), None, Kind::Hda);
        }
        Some((Kind::Usb, SndOpen::Usb(u))) => {
            sd.status = "snd: on (USB audio)";
            sd.usb_live = true;
            sd.dev = SndDev::new(None, Some(u), None, Kind::Usb);
        }
        Some((Kind::Virtio, SndOpen::Virtio(v))) => {
            sd.status = "snd: on (virtio-snd)";
            sd.present.virtio = true;
            sd.dev = SndDev::new(None, usb_audio_spare(t, usbio), Some(v), Kind::Virtio);
        }
        Some(_) => {}
        None => sd.dev = SndDev::new(None, usb_audio_spare(t, usbio), None, Kind::Usb),
    }
    let mut w = Writer::new(sd.dev.as_ref().is_some_and(|d| d.kind() == Kind::Hda && d.hda.as_ref().is_some_and(|h| h.h.pos_estimated)));
    if sd.dev.as_ref().is_some_and(|d| d.kind() != Kind::Hda) {
        w.center_on_first_write();
    }
    (sd, w)
}

impl Sound<'_> {
    /// 화면에 보일 상태 한 줄
    pub fn line(&self) -> Line {
        let mut l = Line::new();
        let _ = write!(l, "{} [{}]", self.status, self.info.as_str());
        l
    }

    /// 블록 결과를 PC 기억에 남길 때 쓰는 코덱 글
    pub fn codec(&self) -> &str {
        self.info.as_str()
    }


    /// [`Self::write`] 의 좌우 따로
    pub fn write_stereo(&mut self, w: &mut Writer, left: &[i16], right: &[i16], volume: i32) {
        snd_follow(self, w, 0);
        if let Some(d) = self.dev.as_mut() {
            w.write_stereo(d, left, right, volume, false);
        }
    }

    /// 오래 걸리는 파일 일 앞에서 링을 비운다 (안 그러면 마지막 소리가 되풀이됨). 다음 [`Self::write`] 에서 이어진다
    pub fn quiet(&mut self) {
        if let Some(d) = self.dev.as_mut() {
            a2_shell::audio::fade_out_ring(d);
        }
    }

    pub fn shutdown(self, t: &BspToken) {
        if let Some(d) = self.dev {
            snd_shutdown(d, t);
        }
    }
}
