/* 만든이: KimTaeWoo
 * 도와준이: Lee.J.H */
/*
 * hdd.c - 하드 디스크 카드 ROM 만들기 (0.9). 슬롯마다 주소를 넣어 만든다 (슬롯 번호를 찾는 코드가 필요 없음).
 * 직접 짠 코드 (X86APPLEII, GPL v3). ProDOS 블록 장치 약속은 "ProDOS 8 Technical Reference Manual" 6.3을 따름.
 */
#include "hdd.h"
#include <string.h>

/* 시계 카드: ProDOS의 ThunderClock 드라이버가 찾는 서명($Cn00/02/04/06 = $08 $28 $58 $70)과 입구 두 개.
 * $Cn08 읽기: STA $C0n0 → 기계가 $0200에 시각 문자열(비트 7 켬)을 바로 써 줌. $Cn0B 방식 정하기: 받기만 함 */
void clock_make_rom(uint8_t *rom, int slot)
{
    uint8_t cn = (uint8_t)(0xC0 + slot), io = (uint8_t)(0x80 + (slot << 4));
    const uint8_t code[] = {
        0x08, 0x78, 0x28, 0x2C, 0x58, 0xFF, 0x70, 0x06,         /* PHP SEI PLP BIT $FF58 BVS $Cn0E (서명) */
        0x4C, 0x10, cn,                                         /* $08 읽기 */
        0x4C, 0x20, cn,                                         /* $0B 방식 */
        0x60,                                                   /* $0E */
    };
    memset(rom, 0, 256);
    memcpy(rom, code, sizeof code);
    rom[0x10] = 0x8D; rom[0x11] = io; rom[0x12] = 0xC0; rom[0x13] = 0x60;   /* STA $C0n0, RTS */
    rom[0x20] = 0x60;
}

void printer_make_rom(uint8_t *rom, int slot)
{
    uint8_t io = (uint8_t)(0x80 + (slot << 4));
    memset(rom, 0, 256);
    const uint8_t code[] = { 0x8D, io, 0xC0, 0x4C, 0xF0, 0xFD };   /* STA $C0n0, JMP $FDF0 (COUT1: 화면에도) */
    memcpy(rom, code, sizeof code);
}

void mouse_make_rom(uint8_t *rom, int slot)
{
    uint8_t io = (uint8_t)(0x80 + (slot << 4));
    memset(rom, 0, 256);
    rom[0x00] = 0x60;                                           /* PR#n/IN#n로 부르면 그냥 돌아감 */
    rom[0x05] = 0x38; rom[0x07] = 0x18; rom[0x0B] = 0x01; rom[0x0C] = 0x20; rom[0xFB] = 0xD6;
    for (int f = 0; f < 8; f++) {                               /* 함수 f: $Cn40 + f x 8 */
        uint8_t o = (uint8_t)(0x40 + f * 8);
        rom[0x12 + f] = o;
        const uint8_t e[] = { 0x8D, (uint8_t)(io + f), 0xC0, 0xAD, (uint8_t)(io + 8), 0xC0, 0x4A, 0x60 };   /* STA $C0n0+f, LDA $C0n8, LSR, RTS */
        memcpy(rom + o, e, sizeof e);
    }
}

void hdd_make_rom(uint8_t *rom, int slot)
{
    uint8_t s16 = (uint8_t)(slot << 4), cn = (uint8_t)(0xC0 + slot), io = (uint8_t)(0x80 + s16);
    const uint8_t code[] = {
        /* $00 부팅: 서명 바이트 $Cn01=$20 $Cn03=$00 $Cn05=$03 $Cn07=$3C (자동 시작 ROM이 찾는 값) */
        0xA2, 0x20, 0xA0, 0x00, 0xA2, 0x03, 0x86, 0x3C,
        0xA9, 0x01, 0x85, 0x42,                 /* $08 명령 = READ */
        0xA9, s16, 0x85, 0x43,                  /* $0C 장치 = 이 슬롯의 1번 */
        0xA9, 0x00, 0x85, 0x44,                 /* $10 버퍼 = $0800 */
        0xA9, 0x08, 0x85, 0x45,
        0xA9, 0x00, 0x85, 0x46, 0x85, 0x47,     /* $18 블록 0 */
        0x20, 0xF0, cn,                         /* $1E JSR $CnF0 (부팅 읽기: 1.2.1 플로피 먼저면 사양) */
        0xB0, 0x05,                             /* $21 BCS 실패 */
        0xA2, s16,                              /* $23 LDX #슬롯x16 */
        0x4C, 0x01, 0x08,                       /* $25 JMP $0801 */
        /* $28 실패: 자동 시작 ROM이 찾는 중이면($00 = 0, $01 = $Cn) 다음 슬롯으로 ($FABA), 아니면 BASIC */
        0xA5, 0x00, 0xD0, 0x09, 0xA5, 0x01, 0xC9, cn, 0xD0, 0x03, 0x4C, 0xBA, 0xFA,
        0x4C, 0x00, 0xE0,                       /* $35 JMP $E000 */
    };
    memset(rom, 0, 256);
    memcpy(rom, code, sizeof code);
    const uint8_t entry[] = {                   /* $E0 드라이버 입구 */
        0x8D, io, 0xC0,                         /* STA $C0n0  → 명령 실행 */
        0xAE, (uint8_t)(io + 2), 0xC0,          /* LDX $C0n2 */
        0xAC, (uint8_t)(io + 3), 0xC0,          /* LDY $C0n3 */
        0xAD, (uint8_t)(io + 1), 0xC0,          /* LDA $C0n1  결과 */
        0xC9, 0x01,                             /* CMP #1     → 오류면 C = 1 */
        0x60,                                   /* RTS */
    };
    memcpy(rom + 0xE0, entry, sizeof entry);
    const uint8_t boot_rd[] = {                 /* $F0 부팅 읽기: STA $C0n4 → 기계가 "플로피 먼저"를 보고 READ 또는 $28 */
        0x8D, (uint8_t)(io + 4), 0xC0,
        0x4C, 0xE3, cn,                         /* JMP $CnE3 (결과 읽기) */
    };
    memcpy(rom + 0xF0, boot_rd, sizeof boot_rd);
    rom[0xFC] = 0; rom[0xFD] = 0;               /* 블록 수: STATUS로 */
    rom[0xFE] = 0x17;                           /* 2대, 쓰기·읽기·상태 */
    rom[0xFF] = 0xE0;
}
