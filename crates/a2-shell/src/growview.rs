// made in Kim.T.W. 수정일 : 2026-12-27
//! USB 전체 용량 — 넓힐 수 있는 USB 인지 가리는 계산과 진행 화면. 디스크를 읽고 쓰는 일은 앱의 `growio`, 방법은 `fs::grow`
//! (첫 구역은 그대로 두고 남은 자리에 새 FAT32 를 만들어 복사·확인한 뒤, 맨 마지막에 파티션 표만 바꿈).

use crate::gfx::Canvas;
use crate::menu::{ACC, CHIP, Draw, FAINT, LED, LINE, MUTED, PANEL, Scale, TEXT};
use crate::textbuf::{self, Buf};
use crate::uifont::{Face, Fonts};

/// 부팅 USB 의 형편
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Room {
    /// 부팅 USB 를 못 읽음
    #[default]
    Unknown,
    /// 지금 쓰는 바이트, 넓힌 뒤의 바이트, 디스크 전체 바이트
    Can { now: u64, after: u64, disk: u64 },
    /// 이미 전체를 씀 (디스크 전체 바이트)
    Full(u64),
    /// 손대지 않는 USB 와 그 까닭
    Cannot(&'static str),
}

fn le32(s: &[u8], o: usize) -> u64 {
    u64::from(u32::from_le_bytes([s[o], s[o + 1], s[o + 2], s[o + 3]]))
}

/// 첫 섹터와 디스크 섹터 수로 미리 가린다. `fs::grow::run` 이 쓰기 전에 하는 검사와 같은 조건
pub fn judge(first: &[u8; 512], disk_sectors: u64) -> Room {
    if first[510..] != [0x55, 0xAA] {
        return Room::Cannot("파티션 표가 없습니다");
    }
    let fat = first[11..13] == [0, 2] && first[13].is_power_of_two() && first[14..16] != [0, 0] && matches!(first[16], 1 | 2) && first[22..24] == [0, 0] && &first[82..90] == b"FAT32   " && le32(first, 32) != 0;
    let (start, size) = if fat {
        (0, le32(first, 32)) // 파티션 표 없이 통째로 FAT32
    } else {
        if first[446 + 4] == 0xEE {
            return Room::Cannot("GPT 방식 USB 입니다 (MBR 방식의 FAT32 만 됩니다)");
        }
        if !matches!(first[446 + 4], 0x0B | 0x0C) {
            return Room::Cannot("첫 파티션이 FAT32 가 아닙니다");
        }
        if first[446 + 16..510].iter().any(|&b| b != 0) {
            return Room::Cannot("다른 파티션이 있습니다");
        }
        (le32(first, 446 + 8), le32(first, 446 + 12))
    };
    if (!fat && start < 2048) || start + size > disk_sectors {
        return Room::Cannot("파티션 자리가 예상과 다릅니다");
    }
    let at = (start + size + 2047) & !2047;
    let room = disk_sectors.min(0xFFFF_FFFF).saturating_sub(at) & !7;
    if room < size + 262_144 {
        return Room::Full(disk_sectors * 512);
    }
    Room::Can { now: size * 512, after: room * 512, disk: disk_sectors * 512 }
}

/// 다시 시작한 뒤 같은 USB 인지 알아보는 표 (첫 섹터와 크기). 진짜로 늘리기 직전에 다시 견준다.
/// FAT32 부트 섹터의 65번째 바이트는 쓰는 중 표시라 바뀔 수 있어 뺀다
pub fn ticket(first: &[u8; 512], disk_sectors: u64) -> [u8; 17] {
    let print = first.iter().enumerate().filter(|&(i, _)| i != 65).fold(0xCBF2_9CE4_8422_2325u64, |h, (_, &b)| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01B3));
    let mut t = [1; 17];
    t[1..9].copy_from_slice(&disk_sectors.to_le_bytes());
    t[9..].copy_from_slice(&print.to_le_bytes());
    t
}

/// 진행 화면이 보이는 것
#[derive(Clone, Copy)]
pub enum Phase<'a> {
    /// 백분율, 단계(`fs::grow` 의 이름), 파일 (몇 번째, 모두, 경로)
    Running(u8, &'a str, (u32, u32, &'a str)),
    Done(u64),
    /// 아무것도 바꾸지 않고 멈춤
    Failed(&'a str),
    /// 파티션 표를 쓰다가 문제가 생김
    Unsure,
}

fn stage(s: &str) -> &'static str {
    match s {
        "scan" => "1/6  USB 검사",
        "list" => "2/6  폴더와 파일 목록 읽기",
        "format" | "FAT" | "dirs" => "3/6  새 구역 만들기",
        "copy" => "4/6  파일 복사",
        "verify" => "5/6  복사한 것을 다시 읽어 견주기",
        "mbr" => "6/6  파티션 표 바꾸기",
        _ => "",
    }
}

/// `fs::grow` 의 까닭을 한국어로
fn reason(s: &str) -> &'static str {
    match s {
        "first partition is not FAT32" | "cannot mount FAT32" => "첫 파티션이 FAT32 가 아닙니다",
        "this USB has other partitions" => "다른 파티션이 있습니다",
        "unexpected partition layout" | "cannot read MBR" => "파티션 표를 읽지 못했거나 예상과 다릅니다",
        "not enough memory" | "not enough memory for names" => "PC 의 메모리가 모자랍니다",
        "files do not fit" | "disk too small for FAT32" => "빈 자리가 모자랍니다",
        "cannot read folder" | "cannot locate file data" | "read error (file)" => "USB 의 파일을 읽지 못했습니다",
        "changed" => "확인받은 USB 와 다릅니다",
        "cannot open the boot disk" => "펌웨어로 USB 를 열지 못했습니다",
        "already full" => "이미 전체 용량을 쓰고 있습니다",
        s if s.starts_with("verify") || s == "boot sector verify failed" => "복사한 내용이 원래와 달랐습니다",
        s if s.starts_with("write error") || s.starts_with("flush") || s.starts_with("MBR was not") => "USB 에 쓰지 못했습니다",
        _ => "알 수 없는 까닭입니다",
    }
}

/// 메뉴의 "USB 전체 용량" 창
pub(crate) fn ask(d: &mut Draw<'_, '_, '_>, room: Room) {
    let (w, h) = (d.p(640), d.p(if matches!(room, Room::Can { .. }) { 372 } else { 190 }));
    let r = d.center(w, h);
    d.card(r, 16, PANEL);
    d.text(Face::Bold, r.x + d.p(22), r.y + d.p(12), d.p(30), "USB 전체 용량", 17, ACC, w - d.p(44));
    let line = d.line();
    d.c.rect(r.x + d.p(16), r.y + d.p(48), w - d.p(32), line, LINE);
    let (x, max, rh) = (r.x + d.p(22), w - d.p(44), d.p(26));
    let mut y = r.y + d.p(58);
    let mut say = |d: &mut Draw<'_, '_, '_>, face: Face, s: &str, rgb: u32| {
        d.text(face, x, y, rh, s, 14, rgb, max);
        y += rh;
    };
    let foot = match room {
        Room::Can { now, after, disk } => {
            let row = |name: &str, v: u64| Buf::<80>::of(format_args!("{name}{}", textbuf::size(v).as_str()));
            say(d, Face::Regular, row("USB 전체 크기:  ", disk).as_str(), TEXT);
            say(d, Face::Regular, row("지금 쓰는 구역:  ", now).as_str(), TEXT);
            say(d, Face::Semi, row("넓힌 뒤:  ", after).as_str(), ACC);
            say(d, Face::Regular, "", TEXT);
            say(d, Face::Regular, "· 남은 자리에 새 구역(FAT32)을 만들고 모든 파일을 복사합니다.", MUTED);
            say(d, Face::Regular, "· 복사한 파일을 모두 다시 읽어 확인한 뒤에만 새 구역으로 바꿉니다.", MUTED);
            say(d, Face::Regular, "· 지금 구역은 고치지 않지만, 바꾼 뒤에는 쓰이지 않는 자리로 남습니다.", MUTED);
            say(d, Face::Regular, "· 디스크를 저장하고 PC 를 다시 시작한 다음 바로 넓힙니다.", MUTED);
            say(d, Face::Semi, "중요한 파일은 먼저 다른 곳에 복사해 두고, 하는 동안 USB 를 빼지 마세요.", LED);
            "Y 다시 시작해서 넓히기 · Esc 그만두기"
        }
        Room::Full(disk) => {
            let s = Buf::<96>::of(format_args!("이미 USB 전체({})를 쓰고 있습니다. 더 넓힐 자리가 없습니다.", textbuf::size(disk).as_str()));
            say(d, Face::Regular, s.as_str(), TEXT);
            "Esc 닫기"
        }
        Room::Cannot(why) => {
            say(d, Face::Regular, "이 USB 는 넓힐 수 없습니다. 아무것도 바꾸지 않습니다.", TEXT);
            say(d, Face::Regular, why, MUTED);
            "Esc 닫기"
        }
        Room::Unknown => {
            say(d, Face::Regular, "부팅 USB 를 읽지 못해 넓힐 수 있는지 알 수 없습니다.", TEXT);
            "Esc 닫기"
        }
    };
    d.text(Face::Regular, x, r.y + h - d.p(34), d.p(24), foot, 12, FAINT, max);
}

/// 다시 시작한 뒤의 진행·결과 화면 (화면 전체)
pub fn draw(c: &mut Canvas<'_>, f: &Fonts<'_>, phase: Phase<'_>) {
    c.rect(0, 0, c.w, c.h, 0);
    let k = Scale::of(c.w, c.h);
    let d = &mut Draw { c, f, k };
    let (w, h) = (d.p(640), d.p(260));
    let r = d.center(w, h);
    d.card(r, 16, PANEL);
    let (title, rgb) = match phase {
        Phase::Running(..) => ("USB 를 넓히는 중입니다. USB 를 빼거나 전원을 끄지 마세요", ACC),
        Phase::Done(_) => ("USB 를 넓혔습니다", ACC),
        Phase::Failed(_) => ("USB 를 넓히지 못했습니다", LED),
        Phase::Unsure => ("파티션 표를 바꾸다 문제가 생겼습니다", LED),
    };
    d.text(Face::Bold, r.x + d.p(22), r.y + d.p(12), d.p(30), title, 17, rgb, w - d.p(44));
    let line = d.line();
    d.c.rect(r.x + d.p(16), r.y + d.p(48), w - d.p(32), line, LINE);
    let (x, max, rh) = (r.x + d.p(22), w - d.p(44), d.p(28));
    let mut y = r.y + d.p(60);
    match phase {
        Phase::Running(pct, what, (done, total, path)) => {
            d.text(Face::Regular, x, y, rh, stage(what), 14, TEXT, max);
            let t = Buf::<8>::of(format_args!("{pct}%"));
            let tw = d.width(Face::Bold, t.as_str(), 16);
            d.text(Face::Bold, x + max - tw, y, rh, t.as_str(), 16, ACC, tw + 1);
            y += d.p(36);
            let bh = d.p(12);
            d.c.rrect(x, y, max, bh, bh / 2, CHIP);
            let on = max * usize::from(pct.min(100)) / 100;
            if on > 0 {
                d.c.rrect(x, y, on, bh, bh / 2, ACC);
            }
            y += d.p(26);
            if total > 0 {
                let n = Buf::<40>::of(format_args!("파일 {done} / {total}"));
                d.text(Face::Regular, x, y, rh, n.as_str(), 13, MUTED, max);
                d.text(Face::Regular, x, y + rh, rh, path, 13, MUTED, max);
            }
        }
        Phase::Done(after) => {
            let s = Buf::<96>::of(format_args!("이제 {} 를 쓸 수 있습니다. 모든 파일을 다시 읽어 확인했습니다.", textbuf::size(after).as_str()));
            d.text(Face::Regular, x, y, rh, s.as_str(), 14, TEXT, max);
        }
        Phase::Failed(why) => {
            d.text(Face::Regular, x, y, rh, reason(why), 14, TEXT, max);
            d.text(Face::Regular, x, y + rh, rh, "파티션 표는 그대로라서 USB 는 전처럼 쓸 수 있습니다.", 14, MUTED, max);
        }
        Phase::Unsure => {
            d.text(Face::Regular, x, y, rh, "USB 에 더 쓰지 않습니다. 다시 시작해서 켜지는지 확인해 주세요.", 14, TEXT, max);
        }
    }
    if !matches!(phase, Phase::Running(..)) {
        d.text(Face::Regular, x, r.y + h - d.p(34), d.p(24), "Enter 다시 시작", 12, FAINT, max);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MB: u64 = 2048;

    fn mbr(kind: u8, start: u64, size: u64) -> [u8; 512] {
        let mut s = [0; 512];
        s[446 + 4] = kind;
        s[446 + 8..446 + 12].copy_from_slice(&(start as u32).to_le_bytes());
        s[446 + 12..446 + 16].copy_from_slice(&(size as u32).to_le_bytes());
        s[510..].copy_from_slice(&[0x55, 0xAA]);
        s
    }

    #[test]
    fn judges_layouts() {
        let good = mbr(0x0C, 2048, 256 * MB);
        assert_eq!(judge(&good, 1024 * MB), Room::Can { now: 256 << 20, after: 767 << 20, disk: 1 << 30 });
        // 늘어나는 것이 128 MB 보다 적으면 할 일 없음
        assert_eq!(judge(&good, 600 * MB), Room::Full(600 << 20));
        assert_eq!(judge(&good, 257 * MB), Room::Full(257 << 20));
        let mut two = good;
        two[446 + 16 + 4] = 0x83;
        for (s, disk) in [(two, 1024 * MB), (mbr(0x07, 2048, 256 * MB), 1024 * MB), (mbr(0xEE, 1, 0xFFFF_FFFF), 1024 * MB), (mbr(0x0C, 1, 256 * MB), 1024 * MB), (good, 100 * MB), ([0; 512], 1024 * MB)] {
            assert!(matches!(judge(&s, disk), Room::Cannot(_)));
        }
    }

    /// 파티션 표 없이 통째로 FAT32 (릴리스 이미지를 그대로 구운 USB)
    #[test]
    fn whole_disk_fat32() {
        let mut s = [0; 512];
        s[11..17].copy_from_slice(&[0, 2, 8, 32, 0, 2]);
        s[32..36].copy_from_slice(&((256 * MB) as u32).to_le_bytes());
        s[82..90].copy_from_slice(b"FAT32   ");
        s[510..].copy_from_slice(&[0x55, 0xAA]);
        assert_eq!(judge(&s, 1024 * MB), Room::Can { now: 256 << 20, after: 768 << 20, disk: 1 << 30 });
        assert_eq!(judge(&s, 256 * MB), Room::Full(256 << 20));
    }

    #[test]
    fn ticket_tells_disks_apart() {
        let a = mbr(0x0C, 2048, 256 * MB);
        let mut b = a;
        b[440] = 1;
        assert_eq!(ticket(&a, 5), ticket(&a, 5));
        assert!(ticket(&a, 5) != ticket(&a, 6) && ticket(&a, 5) != ticket(&b, 5));
    }

    #[test]
    fn draws_at_all_sizes() {
        let mut store = vec![0u8; crate::uifont::need()];
        let f = Fonts::unpack(&mut store).expect("글꼴");
        for (w, h) in [(640usize, 480usize), (1280, 800), (1920, 1080)] {
            for (n, p) in [Phase::Running(47, "copy", (12, 340, "\\DISKS\\게임.dsk")), Phase::Done(14 << 30), Phase::Failed("write error (FAT)"), Phase::Unsure].into_iter().enumerate() {
                let mut px = vec![0u32; w * h];
                draw(&mut Canvas { px: &mut px, w, h }, &f, p);
                assert!(px.contains(&PANEL));
                crate::menu::tests::keep_ppm(&format!("grow{n}"), w, h, &px);
            }
        }
    }
}
