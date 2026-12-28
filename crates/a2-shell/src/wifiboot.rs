// made in Kim.T.W. 수정일 : 2026-12-28
//! 부팅 때의 무선랜 준비 — X86MSX `main.rs` 의 것을 옮겼다. USB 를 넘겨받기 전(펌웨어로 읽을 수 있을 때) 한 번.
//!
//! 설정(`NetWifiOn=1`)이 켜 달라고 할 때만: 무선 칩 찾기 → 드라이버 블록 올리기 → 칩의 펌웨어 읽기 → IO 코어에 넘길 것([`io_boot::WifiSetup`]).
//! 무선 카드가 둘 이상인 PC 의 카드 고르기와 켜자마자 접속하는 빠른 길(`WIFIMEM.INI`)은 옮기지 않았다 — 접속은 앱의 자동 접속이 한다.

use a2_midiwin::wifiwin::WifiOff;
use a2_shell::config::{self, Config};
use hal::BspToken;

use crate::bootvol::BootVol;
use crate::{drv, log};

pub struct Boot {
    pub setup: Option<io_boot::WifiSetup>,
    pub off: WifiOff,
}

impl Default for Boot {
    fn default() -> Self {
        Self { setup: None, off: WifiOff::NotEnabled }
    }
}

fn read_drv(t: &BspToken, v: &BootVol, path: &str, max: usize) -> Option<&'static mut [u8]> {
    let buf = hal::uefi::alloc_pages(t, max, false)?;
    let n = v.read(t, path, buf).ok().filter(|&n| n > 0)?;
    Some(&mut buf[..n])
}

pub fn prepare(t: &BspToken, v: &BootVol, tsc_hz: u64) -> Boot {
    let mut cfg = Config::default();
    if let Some(text) = read_drv(t, v, config::COMMON_PATH, config::MAX) {
        cfg.parse(text);
    }
    let wifi_wanted = cfg.wifi_on;
    if !wifi_wanted {
        return Boot::default();
    }
    let ms = |t0: u64| (hal::time::tsc() - t0) / (tsc_hz / 1000).max(1);
    // 무선 칩 찾기 (PCI 먼저 — 그 칩의 파일만 읽는다). PCI 목록을 못 얻으면 모든 칩 표의 파일을 읽는다
    log::diag_stage("wifi.find");
    let mut pcis = [None; 256];
    let np = hal::uefi::bus::pci_devices(t, &mut pcis);
    let present: Option<io_boot::WifiPresent> = (np > 0).then(|| io_boot::wifi_present(&pcis[..np]));
    let dev = present.and_then(|w| w.dev);
    match dev {
        Some(d) => log::diag_note(format_args!("wifi.find: {:04x}:{:04x} at {}:{}.{} (pci {} devices)", d.vendor, d.device, d.bus, d.dev, d.func, np)),
        None => log::diag_note(format_args!("wifi.find: no Wi-Fi device (pci {np} devices)")),
    }
    // 드라이버 블록 (USB `DRV\WIFI\<블록>\`) — 이 칩을 맡는 블록이 있으면 고르고 올려 둔다
    let mut block = false;
    if let Some(d) = dev {
        log::diag_stage("wifi.load");
        block = drv::wifi_block(t, v, &d, false);
    }
    // USB 무선 동글 블록 (`Ids=USB:`) — 꽂혀 있는지는 IO 쪽이 본다
    let usb_block = drv::usb_wifi_block(t, v, false);
    log::diag_note(format_args!("wifi.load: block={} usb_block={}", u8::from(block), u8::from(usb_block)));
    log::diag_stage("wifi.read");
    let wifi_read_t0 = hal::time::tsc();
    // 칩이 이 PC 에 있나 (PCI 목록이 없으면 모두 있다고 본다 — 예전과 같이 다 읽음)
    let here = |mask: fn(&io_boot::WifiPresent) -> u32, i: usize| present.as_ref().is_none_or(|p| mask(p) & (1 << i) != 0);
    // 없는 칩의 파일은 읽지 않고 있는지만 본다 (무선 창의 "파일 없음/장치 없음" 알림이 예전과 같게)
    let exists = |v: &BootVol, path: &str| v.size(t, path).is_some_and(|n| n > 0);
    // Realtek·MediaTek 칩 표(`io_boot::RTW_CHIPS`·`MT_CHIPS`)의 칩마다 파일이 둘 다 있으면 드라이버에 넘긴다 (칩이 있는 PC 에서만 쓰임). 하나도 없으면 Qualcomm 만.
    let rtw_files = if wifi_wanted {
        Some(v).and_then(|v: &BootVol| {
            let mut any = block;
            for (i, c) in io_boot::RTW_CHIPS.iter().enumerate() {
                if !here(|p| p.rtw, i) {
                    any |= exists(v, c.fw_file) && exists(v, c.phy_file);
                    continue;
                }
                let Some(fw) = read_drv(t, v, c.fw_file, 300_000) else { continue };
                let Some(phy) = read_drv(t, v, c.phy_file, 256_000) else { continue }; // 8822B 표는 조건째 담아 170 KB
                io_boot::set_rtw_files(i, &*fw, &*phy);
                any = true;
            }
            // MediaTek 칩 표(`io_boot::MT_CHIPS`)도 같은 방식: 패치·RAM 펌웨어가 둘 다 있으면 넘긴다 (MT7922 RAM 은 1.2 MB)
            for (i, c) in io_boot::MT_CHIPS.iter().enumerate() {
                if !here(|p| p.mt, i) {
                    any |= exists(v, c.patch_file) && exists(v, c.ram_file);
                    continue;
                }
                let Some(patch) = read_drv(t, v, c.patch_file, 300_000) else { continue };
                let Some(ram) = read_drv(t, v, c.ram_file, 1_500_000) else { continue };
                io_boot::set_mt_files(i, &*patch, &*ram);
                any = true;
            }
            // 인텔 칩 표(`io_boot::IWL_CHIPS`): 줄마다 펌웨어 후보 셋(cc-a0 / QuZ·Qu-b0·Qu-c0 / so·ty·ma 의 gf·hr·gf4) + 같은 칸 PNVM —
            // 있는 것만 넘기고 칩이 HW_REV·RF 번호로 고른다. 같은 이름은 한 번만 읽고, 없는 파일에 잡은 메모리는 다음 이름에 다시 쓴다
            // (펌웨어 한 개 1.4~1.8 MB, PNVM 은 수십 KB).
            let mut spare: Option<&'static mut [u8]> = None;
            let mut spare_small: Option<&'static mut [u8]> = None;
            let slots = |c: &io_boot::IwlChip| -> [(usize, &'static str); 6] {
                [(0, c.fw_files[0]), (1, c.fw_files[1]), (2, c.fw_files[2]), (3, c.pnvm_files[0]), (4, c.pnvm_files[1]), (5, c.pnvm_files[2])]
            };
            for (ci, c) in io_boot::IWL_CHIPS.iter().enumerate() {
                for (slot, name) in slots(c) {
                    if name.is_empty() {
                        continue;
                    }
                    // 이 이름을 쓰는 칩이 이 PC 에 없으면 읽지 않는다 (있는지만 봄)
                    let needed = io_boot::IWL_CHIPS.iter().enumerate().any(|(cj, cc)| here(|p| p.iwl, cj) && slots(cc).iter().any(|x| x.1 == name));
                    if !needed {
                        any |= slot < 3 && exists(v, name);
                        continue;
                    }
                    let seen = io_boot::IWL_CHIPS[..ci].iter().any(|p| slots(p).iter().any(|x| x.1 == name));
                    if seen {
                        continue;
                    }
                    let big = slot < 3;
                    let pool = if big { &mut spare } else { &mut spare_small };
                    let Some(buf) = pool.take().or_else(|| hal::uefi::alloc_pages(t, if big { 2_000_000 } else { 300_000 }, false)) else { continue };
                    match v.read(t, name, buf) {
                        Ok(n) if n > 0 => {
                            let data: &'static [u8] = &buf[..n];
                            for (cj, cc) in io_boot::IWL_CHIPS.iter().enumerate() {
                                for (fj, nn) in slots(cc) {
                                    if nn == name {
                                        io_boot::set_iwl_files(cj, fj, data);
                                    }
                                }
                            }
                            any |= big;
                        }
                        _ => *pool = Some(buf),
                    }
                }
            }
            any.then_some(())
        })
    } else {
        None
    };
    let wifi_files = if wifi_wanted {
        Some(v).and_then(|v: &BootVol| {
            // Qualcomm 칩이 없으면 900 KB 펌웨어는 읽지 않는다 (있는지만 보고 빈 것으로 — 칩이 없으면 쓰이지 않는다)
            let qca = present.as_ref().is_none_or(|p| p.qca);
            let (fw, b2) = if qca {
                // QCA6174(003E·0041)는 진짜 QCA6174 hw3.0 파일(`ATH10K_QCA6174`)을 먼저 — 릴리스에는 블록 폴더 DRV\WIFI\QCA6174\ 안에 이미 들어 있다. 없으면 옛 DRV\ATH10K\ (QCA9377 용)
                let q6174 = present.as_ref().is_some_and(|p| matches!(p.qca_dev, 0x003E | 0x0041));
                // (펌웨어, 보드) 경로 쌍 — 블록 폴더의 것을 먼저, 그다음 DRV 바로 아래, 없으면 옛 DRV\ATH10K\ (QCA9377 용)
                const NEW: [(&str, &str); 2] = [
                    ("DRV\\WIFI\\QCA6174\\ATH10K_QCA6174\\firmware-6.bin", "DRV\\WIFI\\QCA6174\\ATH10K_QCA6174\\board-2.bin"),
                    ("DRV\\ATH10K_QCA6174\\firmware-6.bin", "DRV\\ATH10K_QCA6174\\board-2.bin"),
                ];
                let pick = if q6174 { NEW.iter().copied().find(|(f, b)| exists(v, f) && exists(v, b)) } else { None };
                match pick {
                    Some((f, b)) => {
                        log::diag_note(format_args!("wifi.read: QCA6174 files from {f}"));
                        (read_drv(t, v, f, 900_000).map(|b| &*b), read_drv(t, v, b, 400_000))
                    }
                    None => (read_drv(t, v, "DRV\\ATH10K\\firmware-6.bin", 900_000).map(|b| &*b), read_drv(t, v, "DRV\\ATH10K\\board-2.bin", 400_000)),
                }
            } else {
                (exists(v, "DRV\\ATH10K\\firmware-6.bin").then_some(&[][..]), None)
            };
            match (fw, b2) {
                (Some(fw), b2) => Some(io_boot::WifiSetup {
                    fw,
                    board2: b2.map_or(&[][..], |b| &*b),
                }),
                // Qualcomm 파일이 없어도 Realtek·MediaTek 파일이 있으면 무선 서비스는 켠다 (Qualcomm 칩이 없으면 그 쪽은 알아서 꺼짐)
                (None, _) if rtw_files.is_some() => Some(io_boot::WifiSetup {
                    fw: &[],
                    board2: &[],
                }),
                _ => None,
            }
        })
    } else {
        None
    };
    if wifi_wanted {
        log::diag_note(format_args!("wifi.read: built-in files in {} ms", ms(wifi_read_t0)));
    }
    let off = if wifi_files.is_none() { WifiOff::NoFiles } else { WifiOff::NoDevice };
    Boot { setup: wifi_files, off }
}
