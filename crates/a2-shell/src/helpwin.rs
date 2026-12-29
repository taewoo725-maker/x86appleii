// made in Kim.T.W. 수정일 : 2026-12-29
//! Win+H: 지금 열린 화면이 무엇이고 어떻게 쓰는지. Esc 나 Win+H 로 닫는다.

use crate::gfx::Canvas;
use crate::menu::{ACC, Draw, FAINT, LINE, PANEL, Scale, TEXT};
use crate::uifont::{Face, Fonts};

/// 어느 화면의 도움말인가
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Topic {
    Apple,
    Menu,
    Slots,
    Files,
    Roms,
    MySet,
    NewDisk,
    Keys,
    Info,
    DiskPick,
    HardPick,
    DiskWin,
    HardWin,
    Tape,
    Debugger,
    Wifi,
    Input,
    Mixer,
    Midi,
}

impl Topic {
    pub const ALL: [Self; 19] = [Self::Apple, Self::Menu, Self::Slots, Self::Files, Self::Roms, Self::MySet, Self::NewDisk, Self::Keys, Self::Info, Self::DiskPick, Self::HardPick, Self::DiskWin, Self::HardWin, Self::Tape, Self::Debugger, Self::Wifi, Self::Input, Self::Mixer, Self::Midi];

    pub fn title(self) -> &'static str {
        match self {
            Self::Apple => "Apple 화면",
            Self::Menu => "메뉴",
            Self::Slots => "슬롯 구성",
            Self::Files => "파일 고르기",
            Self::Roms => "ROM 고르기 창",
            Self::MySet => "내 구성",
            Self::NewDisk => "새 디스크 만들기",
            Self::Keys => "단축키 바꾸기",
            Self::Info => "정보 창",
            Self::DiskPick => "디스크 고르기",
            Self::HardPick => "하드 고르기",
            Self::DiskWin => "디스크 창",
            Self::HardWin => "하드 디스크 창",
            Self::Tape => "카세트 테이프",
            Self::Debugger => "디버거",
            Self::Wifi => "무선랜",
            Self::Input => "입력 장치",
            Self::Mixer => "믹서",
            Self::Midi => "MIDI 전면창",
        }
    }

    /// (머리말, 설명 줄). 머리말이 비면 윗줄에 이어지는 설명
    pub fn rows(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Self::Apple => &[("이 화면", "지금 도는 Apple 컴퓨터입니다. ] 표시가"), ("", "나오면 BASIC 을 바로 칠 수 있습니다."), ("프로그램", "F10 메뉴의 파일에서 디스크·하드·"), ("", "테이프를 넣고 부팅해 씁니다."), ("저장", "부팅 메뉴의 빠른 저장은 지금 상태를"), ("", "통째로 남겨 그 자리부터 다시 합니다."), ("기종·카드", "기종 메뉴에서 컴퓨터와 슬롯 카드를 고릅니다."), ("Apple ][", "처음 * 가 나오면 Ctrl+B 로 BASIC,"), ("", "6 Ctrl+P 로 디스크 부팅합니다.")],
            Self::Menu => &[("파일", "디스크·하드·테이프 넣기, 새 디스크와"), ("", "새 하드 만들기, 화면 저장·녹화"), ("기종", "Apple ][ 부터 IIgs 까지 고르고 카드를"), ("", "꽂습니다. 내 구성을 남길 수 있습니다."), ("부팅", "멈춤, 리셋, 전원 다시 켜기, 상태 저장"), ("설정", "화면, 소리, 입력 장치, 네트워크, 단축키"), ("도움말", "정보, 키 안내, CPU 상태, 디버거")],
            Self::Slots => &[("슬롯", "Apple 본체의 확장 자리입니다. 자리마다"), ("", "카드를 꽂아야 그 기능이 생깁니다."), ("대표 카드", "Disk II(플로피), 하드 디스크,"), ("", "Mockingboard(음악), Z80(CP/M),"), ("", "프린터·시리얼, 마우스, MIDI, 랜"), ("권장", "목록 맨 위의 \"권장\"이 그 자리의 표준입니다."), ("적용", "확인하면 전원을 다시 켭니다. 하던 일은"), ("", "먼저 저장하십시오.")],
            Self::Files => &[("이 창", "USB 의 정해진 폴더에서 파일을 고릅니다."), ("", "테이프, 3.5 디스크, 붙여넣을 글,"), ("", "저장한 상태, 드라이브 3·4 에 씁니다."), ("폴더", "파일은 Storage Device 의 CAS(테이프),"), ("", "DISK(디스크), TEXT(글)에 넣어 둡니다."), ("고른 뒤", "넣기만 합니다. 실행은 Apple 의 명령이나"), ("", "부팅 메뉴로 합니다.")],
            Self::DiskPick => &[("DOS", "DOS 3.3 디스크. 옛 게임과 BASIC 프로그램,"), ("", "CATALOG 로 내용을 봅니다."), ("ProDOS", "DOS 다음의 운영체제. 폴더를 쓰며 //e·//c"), ("", "프로그램이 많습니다. CAT 으로 봅니다."), ("Pascal", "UCSD Pascal 용 디스크"), ("CP/M", "Z80 카드를 꽂아야 부팅합니다."), ("그 밖", "자체 부팅하는 게임 등 (목록에는 -)"), ("파일 형식", ".dsk .do .po .nib, 복사 방지 .woz,"), ("", "압축 .gz (읽기 전용)"), ("쓰는 법", "넣고 부팅을 고르면 그 디스크로 켜집니다."), ("", "실행 중 바꿔 넣을 때는 넣기만 합니다."), ("", "바뀐 내용은 그 파일에 저장됩니다.")],
            Self::HardPick => &[("이미지 하드", "HARDDISK 폴더의 .hdv .po .2mg 파일."), ("", "파일 하나가 하드 한 대입니다."), ("가상 하드", "VMFolder 안의 폴더를 하드로 씁니다."), ("", "PC 에서 파일을 넣어 주고받기 편합니다."), ("부팅", "ProDOS 와 BASIC.SYSTEM 이 있어야 켜집니다."), ("주의", "GS/OS 는 가상 하드에서 돌지 않습니다."), ("", "이미지 하드를 쓰십시오.")],
            Self::DiskWin => &[("드라이브", "Apple 의 5.25 플로피 두 대입니다."), ("", "보통 1번에서 부팅합니다."), ("넣기", "디스크 보관함에서 골라 끼웁니다."), ("디스크 교체", "프로그램이 다음 장을 달라고 하면"), ("", "같은 드라이브에 넣거나 다음 디스크를 씁니다."), ("쓰기 보호", "켜면 디스크 내용이 바뀌지 않습니다."), ("실행", "리셋하고 실행은 넣은 디스크로 켭니다.")],
            Self::Roms => &[("ROM", "컴퓨터에 처음부터 들어 있는 프로그램입니다."), ("", "같은 기종도 판마다 조금씩 다릅니다."), ("목록", "SystemROMS 의 기종 폴더와 Common 에서"), ("", "이 기종에 맞는 파일만 보입니다."), ("자동", "정해진 파일 이름을 차례로 찾아 씁니다."), ("저장", "고른 것은 기종마다 따로 남습니다.")],
            Self::MySet => &[("내 구성", "컴퓨터를 켜기 전의 준비 상태를"), ("", "이름 붙여 남겨 두는 것입니다."), ("담는 것", "기종, 슬롯 카드, 넣은 디스크와 하드,"), ("", "고른 ROM."), ("불러오기", "고르면 그 기종으로 바꾸고 부팅합니다."), ("상태 저장", "실행 중인 순간을 남기는 것은 부팅 메뉴의"), ("", "상태 저장입니다.")],
            Self::HardWin => &[("하드 디스크", "플로피보다 크고 빠른 저장 장치 두 대."), ("", "하드 디스크 카드(//c 는 SmartPort)가 필요합니다."), ("이미지·가상", "이미지 파일을 넣거나, USB 폴더를"), ("", "하드처럼 연결할 수 있습니다."), ("새 하드", "파일 메뉴의 새 하드 만들기로 10 MB 빈 하드를"), ("", "만듭니다. 운영체제는 따로 복사합니다.")],
            Self::Tape => &[("카세트", "디스크가 나오기 전의 저장 장치입니다."), ("", "소리(.wav) 파일이 테이프입니다."), ("읽기", "재생을 누르고 BASIC 에서 LOAD 를 칩니다."), ("쓰기", "녹음을 누르고 BASIC 에서 SAVE 를 칩니다."), ("빠르게", "읽고 쓸 때 최대 속도를 켜면 금방 끝납니다.")],
            Self::NewDisk => &[("새 디스크", "빈 140 KB 플로피 파일을 만듭니다."), ("DOS 3.3", "저장용 디스크. 부팅은 안 됩니다."), ("ProDOS", "빈 ProDOS 볼륨. 부팅은 안 됩니다."), ("빈 디스크", "포맷하지 않은 상태. INIT 등으로 씁니다."), ("어디에", "Storage Device 의 DISK 폴더에 생깁니다.")],
            Self::Keys => &[("단축키", "자주 쓰는 일에 원하는 키를 붙입니다."), ("", "같은 키를 두 곳에 쓸 수는 없습니다."), ("저장", "바꾼 키는 설정 파일에 남습니다.")],
            Self::Info => &[("이 창", "에뮬레이터의 상태나 설정을 보여 줍니다."), ("바꾸기", "바꿀 수 있는 줄은 고른 뒤 바로 바뀝니다."), ("저장", "설정은 저절로 USB 에 남습니다.")],
            Self::Debugger => &[("디버거", "Apple 을 멈춰 놓고 프로그램 속을 봅니다."), ("레지스터", "PC 는 다음 명령 자리, A·X·Y 는 계산 값,"), ("", "S 는 스택, P 는 상태 표시입니다."), ("명령", "왼쪽은 메모리를 6502 명령으로 푼 것입니다."), ("쓰는 법", "한 명령씩 실행하거나 정한 주소까지 가며"), ("", "값이 어떻게 바뀌는지 봅니다."), ("대상", "6502·65C02 기종 (IIgs 는 아직 안 됨)")],
            Self::Wifi => &[("무선랜", "PC 의 무선랜을 공유기에 연결합니다."), ("쓰임", "Uthernet II 랜 카드를 꽂으면 Apple 의"), ("", "통신 프로그램이 이 연결을 씁니다."), ("쓰는 법", "공유기를 고르고 암호를 넣습니다."), ("", "저장한 곳은 다음에 다시 연결합니다.")],
            Self::Input => &[("조이스틱", "Apple 게임의 조이스틱·패들을 키보드,"), ("", "USB 게임패드, 마우스로 대신합니다."), ("키 바꾸기", "원하는 키(방향키 등)를 지정할 수 있습니다."), ("시험", "시험 칸에서 움직임과 단추를 확인합니다."), ("마우스", "USB 마우스를 Apple 마우스로 씁니다.")],
            Self::Mixer => &[("믹서", "소리 장치마다 음량을 따로 맞춥니다."), ("채널", "Apple 스피커, Mockingboard, MIDI"), ("", "(꽂은 카드의 것만 나옵니다)"), ("저장", "맞춘 값은 설정에 남습니다.")],
            Self::Midi => &[("전면창", "MIDI 음원의 앞판입니다. 카드 없이도"), ("", "곡 파일을 골라 들을 수 있습니다."), ("음원", "GM, MT-32, CM 계열 등에서 고릅니다."), ("", "롬이 없는 음원은 흐리게 보입니다."), ("Apple 에서", "Apple 프로그램의 소리는 MIDI 카드를"), ("", "꽂아야 이 음원으로 나옵니다."), ("F9", "Apple 이 MIDI 를 보내는 중에 열면 계속"), ("", "돌고, 아니면 창을 닫을 때까지 멈춥니다.")],
        }
    }
}

pub fn draw(c: &mut Canvas<'_>, f: &Fonts<'_>, topic: Topic) {
    let k = Scale::of(c.w, c.h);
    let mut d = Draw { c, f, k };
    let rows = topic.rows();
    let rh = d.p(27);
    let (w, h) = (d.p(640), d.p(100) + rows.len() * rh);
    let (x, y) = (d.c.w.saturating_sub(w) / 2, d.c.h.saturating_sub(h) / 2);
    let t = d.line();
    d.c.boxed(x, y, w, h, d.p(16), t, ACC, PANEL);
    let tw = d.text(Face::Bold, x + d.p(22), y + d.p(12), d.p(30), topic.title(), 17, ACC, w / 2);
    d.text(Face::Bold, x + d.p(28) + tw, y + d.p(12), d.p(30), "도움말", 17, ACC, w / 3);
    d.c.rect(x + d.p(16), y + d.p(48), w - d.p(32), t, LINE);
    for (i, &(key, what)) in rows.iter().enumerate() {
        let ry = y + d.p(56) + i * rh;
        if !key.is_empty() {
            d.text(Face::Semi, x + d.p(24), ry, rh, key, 14, ACC, d.p(130));
        }
        d.text(Face::Regular, x + d.p(164), ry, rh, what, 14, TEXT, w - d.p(180));
    }
    d.text(Face::Regular, x + d.p(22), y + h - d.p(34), d.p(24), "Esc · Win+H 닫기", 12, FAINT, w - d.p(44));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_screen_has_help() {
        for t in Topic::ALL {
            assert!(!t.title().is_empty() && t.rows().len() >= 3 && !t.rows()[0].0.is_empty(), "{t:?}");
        }
    }
}
