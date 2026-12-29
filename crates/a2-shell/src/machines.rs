// made in Kim.T.W. 수정일 : 2026-12-29
//! 기종(Apple ][+, //e, //e Enhanced, //c, //c+, IIgs, Laser 128)마다 다른 것: 이름, C 판과 같은 폴더 이름, ROM 파일 이름과 내용 확인.

use a2_core::machine::System;

/// 고를 수 있는 기종
pub const ALL: [System; 10] = [System::II, System::Plus, System::E, System::Enhanced, System::C, System::CPlus, System::Gs, System::Laser, System::LaserEx, System::LaserEx2];

pub struct Info {
    /// 설정의 `Machine=` 값
    pub id: &'static str,
    pub name: &'static str,
    pub ini_dir: &'static str,
    /// `SystemROMS` 아래 이 기종의 ROM 폴더
    pub rom_dir: &'static str,
    pub settings: &'static str,
    /// 예전 판이 설정을 두던 폴더 (`INI/<기종>`): 켤 때 새 폴더로 한 번 옮겨 적는다
    pub old_dir: &'static str,
    pub states: &'static str,
    /// 한 파일 ROM 이름 (앞의 것부터, 내용이 맞는 것)
    pub roms: &'static [&'static str],
    /// 칩 두 개 ($C000~$DFFF, $E000~$FFFF)
    pub chips: Option<(&'static str, &'static str)>,
    /// 문자 ROM 이름
    pub chars: &'static [&'static str],
}

const PLUS: Info = Info {
    id: "APPLE2P",
    name: "Apple ][+",
    ini_dir: "SystemROMS/Apple II+",
    rom_dir: "Apple II+",
    settings: "SystemROMS/Apple II+/Apple II+.ini",
    old_dir: "INI/APPLE2P",
    states: "STATES/APPLE2P",
    roms: &["APPLE2P.ROM", "APPLE2PLUS.ROM", "Apple2_Plus.rom", "APPLE2+.ROM"],
    chips: None,
    chars: &["APPLE2P_CHAR.ROM", "341-0036.bin", "CHAR.ROM"],
};
const ORIGINAL: Info = Info {
    id: "APPLE2",
    name: "Apple ][",
    ini_dir: "SystemROMS/Apple II",
    rom_dir: "Apple II",
    settings: "SystemROMS/Apple II/Apple II.ini",
    old_dir: "INI/APPLE2",
    states: "STATES/APPLE2",
    roms: &["APPLE2O.ROM", "APPLE2INT.ROM", "apple2_intbasic_autostart.rom", "APPLE2A.ROM"],
    chips: None,
    chars: &["APPLE2P_CHAR.ROM", "341-0036.bin", "CHAR.ROM"],
};
const E: Info = Info {
    id: "APPLE2E",
    name: "Apple //e",
    ini_dir: "SystemROMS/Apple IIe",
    rom_dir: "Apple IIe",
    settings: "SystemROMS/Apple IIe/Apple IIe.ini",
    old_dir: "INI/APPLE2E",
    states: "STATES/APPLE2E",
    roms: &["APPLE2EU.ROM", "APPLE2E.ROM", "Apple2e.rom"],
    chips: Some(("342-0135-A.bin", "342-0134-A.bin")),
    chars: &["342-0133-A.bin", "APPLE2E_VIDEO.ROM"],
};
const ENHANCED: Info = Info {
    id: "APPLE2EE",
    name: "Apple //e Enhanced",
    ini_dir: "SystemROMS/Apple IIe Enhanced",
    rom_dir: "Apple IIe Enhanced",
    settings: "SystemROMS/Apple IIe Enhanced/Apple IIe Enhanced.ini",
    old_dir: "INI/APPLE2EE",
    states: "STATES/APPLE2EE",
    roms: &["APPLE2E.ROM", "APPLE2EE.ROM", "Apple2e_Enhanced.rom", "APPLE2EU.ROM"],
    chips: Some(("342-0304-A.bin", "342-0303-A.bin")),
    chars: &["342-0265-A.bin", "APPLE2EE_VIDEO.ROM"],
};

const IIC: Info = Info {
    id: "APPLE2C",
    name: "Apple //c",
    ini_dir: "SystemROMS/Apple IIc",
    rom_dir: "Apple IIc",
    settings: "SystemROMS/Apple IIc/Apple IIc.ini",
    old_dir: "INI/APPLE2C",
    states: "STATES/APPLE2C",
    roms: &["APPLE2C.ROM", "APPLE2CO.ROM", "Apple2c.rom"],
    chips: None,
    chars: &["342-0265-A.bin", "341-0265-A.bin", "APPLE2C_VIDEO.ROM"],
};

const IICP: Info = Info {
    id: "APPLE2CP",
    name: "Apple //c+",
    ini_dir: "SystemROMS/Apple IIc Plus",
    rom_dir: "Apple IIc Plus",
    settings: "SystemROMS/Apple IIc Plus/Apple IIc Plus.ini",
    old_dir: "INI/APPLE2CP",
    states: "STATES/APPLE2CP",
    roms: &["APPLE2CP.ROM", "APPLE2CPLUS.ROM", "Apple2cp.rom", "342-0625-A.bin"],
    chips: None,
    chars: &["342-0265-A.bin", "APPLE2CP_VIDEO.ROM", "APPLE2C_VIDEO.ROM"],
};

const GS: Info = Info {
    id: "APPLE2GS",
    name: "Apple IIgs",
    ini_dir: "SystemROMS/Apple IIgs",
    rom_dir: "Apple IIgs",
    settings: "SystemROMS/Apple IIgs/Apple IIgs.ini",
    old_dir: "INI/APPLE2GS",
    states: "STATES/APPLE2GS",
    roms: &["APPLE2GS.ROM", "APPLEIIGS.ROM", "rom01.bin"],
    chips: None,
    chars: &[],
};

/// 8 KB 문자 ROM (VT27-0706-0), 없으면 Apple 것
const LASER_CHARS: &[&str] = &["LASER128_VIDEO.ROM", "VT27-0706-0.bin", "342-0265-A.bin"];

const LASER: Info = Info {
    id: "LASER128",
    name: "Laser 128",
    ini_dir: "SystemROMS/Laser 128",
    rom_dir: "Laser 128",
    settings: "SystemROMS/Laser 128/Laser 128.ini",
    old_dir: "INI/LASER128",
    states: "STATES/LASER128",
    roms: &["LASER128.ROM"],
    chips: None,
    chars: LASER_CHARS,
};

const LASER_EX: Info = Info {
    id: "LASER128EX",
    name: "Laser 128EX",
    ini_dir: "SystemROMS/Laser 128EX",
    rom_dir: "Laser 128EX",
    settings: "SystemROMS/Laser 128EX/Laser 128EX.ini",
    old_dir: "INI/LASER128EX",
    states: "STATES/LASER128EX",
    roms: &["LASER128EX.ROM"],
    chips: None,
    chars: LASER_CHARS,
};

const LASER_EX2: Info = Info {
    id: "LASER128EX2",
    name: "Laser 128EX/2",
    ini_dir: "SystemROMS/Laser 128EX2",
    rom_dir: "Laser 128EX2",
    settings: "SystemROMS/Laser 128EX2/Laser 128EX2.ini",
    old_dir: "INI/LASER128EX2",
    states: "STATES/LASER128EX2",
    roms: &["LASER128EX2.ROM"],
    chips: None,
    chars: LASER_CHARS,
};

pub fn info(s: System) -> &'static Info {
    match s {
        System::II => &ORIGINAL,
        System::Plus => &PLUS,
        System::E => &E,
        System::Enhanced => &ENHANCED,
        System::C => &IIC,
        System::CPlus => &IICP,
        System::Gs => &GS,
        System::Laser => &LASER,
        System::LaserEx => &LASER_EX,
        System::LaserEx2 => &LASER_EX2,
    }
}

pub fn of_id(id: &str) -> Option<System> {
    ALL.into_iter().find(|&s| info(s).id.eq_ignore_ascii_case(id.trim()))
}

/// IIgs ROM 03 파일 이름
pub const GS_ROM3: [&str; 3] = ["APPLE2GS3.ROM", "APPLE2GS_ROM03.ROM", "rom03.bin"];

/// IIgs ROM 03 (256 KB, 끝이 뱅크 FF): `$FBB3` = 06
pub fn rom3_fits(rom: &[u8]) -> bool {
    rom.len() == 0x40000 && rom[0x3FBB3] == 0x06
}

/// 그 기종에 쓸 수 있는 문자 ROM 크기인지
pub fn char_fits(s: System, len: usize) -> bool {
    (512..=4096).contains(&len) || (s.is_laser() && len == 0x2000)
}

/// ROM 파일 내용이 그 기종의 것인지. //e·//c 는 식별 바이트 `$FBB3` = 06, `$FBC0` = 원판 EA / Enhanced E0.
/// Laser 128 도 E0 이지만 뒤 16 KB 가 달라 //e 와 섞이지 않고, 세 기종은 ROM 의 판 글자로 가린다
pub fn rom_fits(s: System, rom: &[u8]) -> bool {
    // IIgs 는 ROM 01 (128 KB). 뱅크 FF 의 $FBB3 = 06. ROM 03 은 [`rom3_fits`]
    if s == System::Gs {
        return rom.len() == 0x20000 && rom[0x1FBB3] == 0x06;
    }
    if s.is_laser() {
        return a2_core::laser::identify(rom).is_some_and(|(found, _)| found == s);
    }
    if s == System::II {
        // Integer BASIC: $E000 이 JSR $F000 (][+ 의 Applesoft 는 JMP)
        return matches!(rom.len(), 0x3000 | 0x4000 | 0x5000) && rom[rom.len() - 0x2000..][..3] == [0x20, 0x00, 0xF0];
    }
    if s == System::Plus {
        return matches!(rom.len(), 0x3000 | 0x4000 | 0x5000 | 0x8000);
    }
    if !matches!(rom.len(), 0x4000 | 0x8000) {
        return false;
    }
    if s == System::CPlus {
        // //c+ 는 32 KB 뿐이고 $FBBF = 05
        return rom.len() == 0x8000 && rom[0x3BB3] == 6 && rom[0x3BC0] == 0 && rom[0x3BBF] == 5;
    }
    if s == System::C {
        // 앞 16 KB 가 뱅크 1. $FBC0 = 00 이면 //c, $FBBF = 판 (FF 만 16 KB 로 완전함, 05 = //c+ 는 따로)
        let ver = rom[0x3BBF];
        return rom[0x3BB3] == 0x06 && rom[0x3BC0] == 0 && ver != 0x05 && (rom.len() == 0x8000 || ver == 0xFF);
    }
    let last = &rom[rom.len() - 0x4000..];
    last[0x3BB3] == 0x06 && last[0x3BC0] == if s == System::E { 0xEA } else { 0xE0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_and_rom_check() {
        assert_eq!(of_id("apple2ee "), Some(System::Enhanced));
        assert_eq!(of_id("apple2c"), Some(System::C));
        let mut c = vec![0; 0x8000];
        (c[0x3BB3], c[0x3BBF]) = (6, 0);
        assert!(rom_fits(System::C, &c) && !rom_fits(System::C, &c[..0x4000]) && !rom_fits(System::Enhanced, &c));
        // $FBBF = 05 면 //c+ 로만
        c[0x3BBF] = 5;
        assert!(rom_fits(System::CPlus, &c) && !rom_fits(System::C, &c) && !rom_fits(System::CPlus, &c[..0x4000]));
        let mut rom = vec![0; 0x8000];
        (rom[0x4000 + 0x3BB3], rom[0x4000 + 0x3BC0]) = (6, 0xE0);
        assert!(rom_fits(System::Enhanced, &rom) && !rom_fits(System::E, &rom));
        assert!(!rom_fits(System::Enhanced, &rom[..0x3000]));
    }

    #[test]
    fn laser_roms_do_not_mix() {
        let mut rom = vec![0xFF; 0x8000];
        (rom[0x3BB3], rom[0x3BC0]) = (6, 0xE0);
        for (text, want) in [("LASER 128  ROM Version 4.3 ", System::Laser), ("LASER 128  ROM Version 4.5 ", System::LaserEx), ("LASER 128EX/2  ROM Version 6.1", System::LaserEx2)] {
            for (d, s) in rom[0xEE3..].iter_mut().zip(text.bytes()) {
                *d = s | 0x80;
            }
            for s in ALL.into_iter().filter(|&s| !matches!(s, System::II | System::Plus)) {
                assert_eq!(rom_fits(s, &rom), s == want, "{text}");
            }
        }
        assert_eq!(of_id("laser128ex2"), Some(System::LaserEx2));
        assert!(char_fits(System::Laser, 0x2000) && !char_fits(System::C, 0x2000));
    }
}
