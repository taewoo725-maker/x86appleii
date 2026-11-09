/* 만든이: KimTaeWoo
 * 도와준이: Lee.J.H */
/* iictest.c - 2.0 Apple //c: 내장 ROM(늘 켬)·ROM 뱅크($C028), IOUDIS, VBL 인터럽트, 마우스 직교 신호·인터럽트,
 * 직렬 포트 1(→ 프린터 버퍼), 더블 HiRes 스위치, 내장 Disk II. 진짜 ROM 없이 가짜 32 KB / 16 KB ROM으로 */
#include <stdio.h>
#include <string.h>
#include "../src/apple2.h"

static int fails;
#define CHECK(c, ...) do { if (!(c)) { printf("FAIL: "); printf(__VA_ARGS__); printf("\n"); fails++; } } while (0)
static uint8_t rom[32768];
static uint32_t rom_size = 32768;
static int rd(const char *path, uint8_t *buf, uint32_t max, uint32_t *size)
{
    (void)max;
    if (strstr(path, "APPLE2C.ROM")) { memcpy(buf, rom, rom_size); *size = rom_size; return 0; }
    if (strstr(path, "\\APPLE2.ROM") && rom_size == 12288) { memcpy(buf, rom + 0x1000, 12288); buf[12284] = 0x59; buf[12285] = 0xFF; *size = 12288; return 0; }   /* 리셋 $FF59 = 처음 모니터 */
    return -1;
}
static uint8_t R(uint16_t a) { return a2.cpu.read(a2.cpu.ctx, a); }
static void W(uint16_t a, uint8_t v) { a2.cpu.write(a2.cpu.ctx, a, v); }
int main(void)
{
    char err[200];
    for (int i = 0; i < 32768; i++) rom[i] = (uint8_t)(((i >> 8) & 0x3F) | (i >= 0x4000 ? 0x80 : 0));   /* 뱅크 1: (주소-$C000)>>8, 뱅크 2: 같은 값 | $80 */
    for (int b = 0; b < 2; b++) {                                       /* 두 뱅크 다: 리셋 → $FA00: SEI; JMP $FA01 */
        uint8_t *r = rom + b * 0x4000;
        r[0x3FFC] = 0x00; r[0x3FFD] = 0xFA;
        r[0x3A00] = 0x78; r[0x3A01] = 0x4C; r[0x3A02] = 0x01; r[0x3A03] = 0xFA;
    }
    rom[0x3BB3] = 0x06; rom[0x3BC0] = 0x00; rom[0x3BBF] = 0x00;      /* 2.2: //c 표시 ($FBB3 = 06, $FBC0 = 00), $FBBF = 0 → ROM 0 */
    CHECK(!core_apple2.load("0:\\INI\\APPLE2C", rd, err, sizeof err), "load: %s", err);
    CHECK(a2.romvar == 1, "ROM 0 detected (var %d)", a2.romvar);
    CHECK(a2.model == A2M_IIC && a2.cpu.model == CPU_65C02 && a2.lc_on && a2.iic_rom32, "//c, 65C02, LC, 32 KB ROM");
    CHECK(core_apple2.media_count() == 2 && core_apple2.media_slot(0) == 6 && a2.slot[6] == CARD_DISK2, "built-in Disk II (slot 6, 2 drives)");
    core_apple2.reset(1);
    CHECK(a2.ioudis && !a2.romsw && a2.intcxrom, "power-on: IOUDIS on, ROM bank 1");
    /* 내장 ROM은 늘 보임, $C028로 뱅크 바꿈 */
    CHECK(R(0xC600) == 0x06 && R(0xC100) == 0x01 && R(0xC800) == 0x08 && R(0xD000) == 0x10 && R(0xFF00) == 0x3F, "internal ROM bank 1");
    W(0xC006, 0); CHECK(R(0xC600) == 0x06, "INTCXROM off still internal");
    R(0xC028); CHECK(a2.romsw && R(0xC600) == 0x86 && R(0xD000) == 0x90, "ROM bank 2 after $C028");
    W(0xC028, 0); CHECK(!a2.romsw && R(0xD000) == 0x10, "bank 1 again");
    /* LC는 본체: RAM 읽기·쓰기 */
    R(0xC083); R(0xC083); W(0xD000, 0x5A); CHECK(R(0xD000) == 0x5A, "LC RAM"); R(0xC082); CHECK(R(0xD000) == 0x10, "LC ROM");
    /* IOUDIS 끔 → $C05B = VBL 인터럽트 허용 → 192줄에 IRQ, $C019 비트 7, $C070으로 지움 */
    W(0xC07F, 0); CHECK(!a2.ioudis && !(R(0xC07E) & 0x80), "IOUDIS off");
    R(0xC05B); CHECK(a2.vblmask && (R(0xC041) & 0x80), "VBL mask on");
    core_apple2.run_frame();
    CHECK((a2.cpu.irq & 8) && (R(0xC019) & 0x80), "VBL interrupt pending");
    R(0xC070); CHECK(!(a2.cpu.irq & 8) && !(R(0xC019) & 0x80), "$C070 clears VBL");
    R(0xC05A); core_apple2.run_frame(); CHECK(!(a2.cpu.irq & 8), "VBL masked");
    /* 마우스: XY 허용, 오른쪽 3칸 → X0가 뒤집히며 인터럽트, X1 = 1. 단추 = $C063 비트 7 = 0 */
    R(0xC059); CHECK(a2.xymask && (R(0xC040) & 0x80), "XY mask on");
    core_apple2.mouse_input(3, -2, 1);
    core_apple2.run_frame();
    CHECK(a2.mcount_x > 0 && a2.mcount_x < 6 && a2.mcount_y < 0 && a2.mcount_y > -4, "mouse steps wait for the firmware (%d %d)", a2.mcount_x, a2.mcount_y);
    CHECK(a2.xirq && a2.yirq && (a2.cpu.irq & 16), "mouse X/Y interrupts");
    CHECK((R(0xC066) & 0x80) && (R(0xC067) & 0x80), "X1 = right, Y1 = up");
    CHECK(!(R(0xC063) & 0x80), "mouse button down");
    CHECK((R(0xC015) & 0x80) && !(a2.cpu.irq & 16), "$C015 reads X int, lowers IRQ");
    R(0xC048); CHECK(!a2.xirq && !a2.yirq, "$C048 clears mouse flags");
    core_apple2.mouse_input(0, 0, 0); CHECK(R(0xC063) & 0x80, "mouse button up");
    R(0xC058); a2.mcount_x = a2.mcount_y = 0; core_apple2.mouse_input(-1, 0, 0); core_apple2.run_frame(); CHECK(!a2.xirq && !(R(0xC066) & 0x80), "XY masked, X1 = left");
    /* IOUDIS 켬 → $C05E/$C05F = 더블 HiRes */
    W(0xC07E, 0); CHECK(a2.ioudis, "IOUDIS on"); R(0xC05E); CHECK(a2.dhires && (R(0xC07F) & 0x80), "DHIRES on"); R(0xC05F); CHECK(!a2.dhires, "DHIRES off");
    /* 직렬 포트 1 → 프린터 */
    CHECK(R(0xC099) & 0x10, "ACIA1 TDRE");
    W(0xC09A, 0x0B); W(0xC09B, 0x1E); W(0xC098, 'H'); W(0xC098, 'I'); W(0xC0A8, 'X');
    uint8_t out[8];
    int n = core_apple2.printer_take(out, 8);
    CHECK(n == 2 && out[0] == 'H' && out[1] == 'I', "port 1 → printer (%d)", n);
    CHECK(R(0xC09A) == 0x0B && R(0xC09B) == 0x1E, "ACIA command/control");
    /* 상태 저장 왕복 */
    static uint8_t st[1 << 20];
    int sz = core_apple2.state_save(st, sizeof st);
    R(0xC028);
    CHECK(sz > 0 && !core_apple2.state_load(st, (uint32_t)sz) && !a2.romsw && a2.iic_rom32 && R(0xD000) == 0x10, "state round trip");
    /* 16 KB ROM (ROM 255): $C028은 바꿀 뱅크가 없음 */
    rom_size = 16384;
    CHECK(core_apple2.load("0:\\INI\\APPLE2C", rd, err, sizeof err), "16 KB ROM 0 (no bank 2) refused");
    rom[0x3BBF] = 0xFF;                                                 /* ROM 255 */
    CHECK(!core_apple2.load("0:\\INI\\APPLE2C", rd, err, sizeof err), "load 16K: %s", err);
    core_apple2.reset(1);
    CHECK(!a2.iic_rom32, "16 KB ROM"); R(0xC028); CHECK(R(0xD000) == 0x10, "no second bank");
    /* ROM이 없으면 실패 + 알림 */
    rom_size = 1000;
    CHECK(core_apple2.load("0:\\INI\\APPLE2C", rd, err, sizeof err) && strstr(err, "APPLE2C.ROM"), "missing ROM message");
    /* 2.1 처음 Apple ][: 폴더 \\INI\\APPLE2 → Integer 기계 (6502, 대문자, //e 스위치 없음), ROM 없으면 실패 */
    rom_size = 12288;
    CHECK(!core_apple2.load("0:\\INI\\APPLE2", rd, err, sizeof err), "load ][: %s", err);
    CHECK(a2.model == A2M_II && a2.cpu.model == CPU_6502 && a2.upper_only && !A2_IS_E(&a2) && R(0xD000) == 0x10, "Apple ][ machine");
    core_apple2.reset(1); W(0xC005, 0); W(0x1234, 0x77); CHECK(a2.ram[0x1234] == 0x77, "][: no aux memory");
    rom_size = 1;
    CHECK(core_apple2.load("0:\\INI\\APPLE2", rd, err, sizeof err) && strstr(err, "341-0001"), "][ missing ROM message");
    CHECK(!core_apple2.load("0:\\INI\\APPLE2P", rd, err, sizeof err) && a2.model == A2M_PLUS, "][+ still ][+");
    /* 2.2 ROM 판·CPU 바꾸기 */
    rom_size = 32768; rom[0x3BBF] = 0x00;
    CHECK(core_apple2.rom_probe("0:\\INI\\APPLE2C", rd) == 2u, "probe: only ROM 0 (mask %x)", core_apple2.rom_probe("0:\\INI\\APPLE2C", rd));
    CHECK(core_apple2.rom_var_name("0:\\INI\\APPLE2C", 3) && !core_apple2.rom_var_name("0:\\INI\\APPLE2C", 4), "//c has 4 variants");
    core_apple2.set_option(EMU_OPT_ROMVAR, 3);                          /* ROM 4가 없으면 자동 (ROM 0) */
    CHECK(!core_apple2.load("0:\\INI\\APPLE2C", rd, err, sizeof err) && a2.romvar == 1 && strstr(core_apple2.status(), "자동"), "missing variant falls back");
    core_apple2.set_option(EMU_OPT_CPU, 1);
    CHECK(!core_apple2.load("0:\\INI\\APPLE2C", rd, err, sizeof err) && a2.cpu.model == CPU_6502 && core_apple2.cpu_type() == CPU_6502, "//c with NMOS 6502");
    core_apple2.set_option(EMU_OPT_CPU, 2);
    CHECK(!core_apple2.load("0:\\INI\\APPLE2P", rd, err, sizeof err) && a2.cpu.model == CPU_65C02, "][+ with 65C02");
    CHECK(a2.romvar == 1 && !a2.has_rom, "][+ without ROM = built-in variant");
    core_apple2.set_option(EMU_OPT_CPU, 0); core_apple2.set_option(EMU_OPT_ROMVAR, -1);
    CHECK(!core_apple2.load("0:\\INI\\APPLE2P", rd, err, sizeof err) && a2.cpu.model == CPU_6502, "][+ default CPU");
    rom_size = 12288;
    CHECK(core_apple2.rom_probe("0:\\INI\\APPLE2", rd) == 1u, "][ probe: original only");
    printf(fails ? "iictest: %d FAILED\n" : "iictest: all passed\n", fails);
    return fails != 0;
}
