/* 만든이: KimTaeWoo
 * 도와준이: Lee.J.H */
/* hddtest.c - 0.9 하드 디스크 카드: ROM 서명, ProDOS 드라이버 STATUS·READ·WRITE, 쓰기 금지, 장치 없음 */
#include <stdio.h>
#include <string.h>
#include "../src/apple2.h"

static int fails;
#define CHECK(c, ...) do { if (!(c)) { printf("FAIL: "); printf(__VA_ARGS__); printf("\n"); fails++; } } while (0)
static int rd(const char *path, uint8_t *buf, uint32_t max, uint32_t *size)
{
    const char *t = "Slot0=LanguageCard\nSlot1=Clock\nSlot2=Printer\nSlot4=Mouse\nSlot6=DiskII\nSlot7=HardDisk\n";
    if (!strstr(path, "machine.ini")) return -1;
    uint32_t n = (uint32_t)strlen(t); memcpy(buf, t, n); *size = n; (void)max; return 0;
}
static uint8_t disk[2][64][512];
static int br(int u, uint32_t b, uint8_t *buf) { if (b >= 64) return -1; memcpy(buf, disk[u][b], 512); return 0; }
static int bw(int u, uint32_t b, const uint8_t *buf) { if (b >= 64) return -1; memcpy(disk[u][b], buf, 512); return 0; }
/* 드라이버를 부르는 작은 프로그램 ($300): JSR $C7E0, A→$3F0, P→$3F1, X→$3F2, Y→$3F3, 끝 = $314 (JMP *) */
static int call(int cmd, int unit, int buf, int blk)
{
    static const uint8_t p[] = { 0x20, 0xE0, 0xC7, 0x8D, 0xF0, 0x03, 0x08, 0x68, 0x8D, 0xF1, 0x03, 0x8E, 0xF2, 0x03, 0x8C, 0xF3, 0x03, 0x4C, 0x14, 0x03, 0x4C, 0x14, 0x03 };
    memcpy(&a2.ram[0x300], p, sizeof p);
    a2.ram[0x42] = (uint8_t)cmd; a2.ram[0x43] = (uint8_t)unit; a2.ram[0x44] = (uint8_t)buf; a2.ram[0x45] = (uint8_t)(buf >> 8);
    a2.ram[0x46] = (uint8_t)blk; a2.ram[0x47] = (uint8_t)(blk >> 8);
    a2.cpu.pc = 0x300;
    for (int i = 0; i < 200 && a2.cpu.pc != 0x314; i++) cpu_step(&a2.cpu);
    return a2.ram[0x3F0] | (a2.ram[0x3F1] & 1) << 8;           /* 결과 | C << 8 */
}
static int fixed_now(int t[6]) { t[0] = 2026; t[1] = 10; t[2] = 5; t[3] = 23; t[4] = 41; t[5] = 7; return 0; }
int main(void)
{
    char err[64];
    core_apple2.load("X", rd, err, sizeof err);
    core_apple2.reset(1);
    CHECK(a2.hdd_slot == 7 && core_apple2.hdd_count() == 2, "card in slot 7");
    uint8_t *r = a2.hdd.rom;
    CHECK(r[1] == 0x20 && r[3] == 0x00 && r[5] == 0x03 && r[7] == 0x3C && r[0xFF] == 0xE0 && r[0xFE] == 0x17, "ProDOS block device signature");
    core_apple2.set_block_io(br, bw);
    CHECK(call(1, 0x70, 0x2000, 0) == 0x128, "no device -> $28 + carry");
    for (int b = 0; b < 64; b++) memset(disk[0][b], b, 512);
    core_apple2.hdd_insert(0, 64, "T.HDV", 0);
    CHECK(call(0, 0x70, 0x2000, 0) == 0 && a2.ram[0x3F2] == 64 && a2.ram[0x3F3] == 0, "status = 64 blocks");
    CHECK(call(1, 0x70, 0x2000, 5) == 0 && a2.ram[0x2000] == 5 && a2.ram[0x21FF] == 5, "read block 5");
    memset(&a2.ram[0x4000], 0xA5, 512);
    CHECK(call(2, 0x70, 0x4000, 9) == 0 && disk[0][9][0] == 0xA5 && disk[0][9][511] == 0xA5, "write block 9");
    CHECK(call(1, 0x70, 0x2000, 64) == 0x12D, "block out of range -> $2D");
    core_apple2.hdd_set_wp(0, 1);
    CHECK(call(2, 0x70, 0x4000, 9) == 0x12B, "write protect -> $2B");
    CHECK(call(1, 0xF0, 0x2000, 0) == 0x128, "unit 2 empty -> $28");
    CHECK(core_apple2.hdd_leds() & 1, "busy led");
    /* 1.0 시계 카드 (슬롯 1): ThunderClock 서명, $C108 → $0200 "10,01,05,23,41,07" (2026-10-05 월요일) */
    CHECK(a2.clock_slot == 1 && a2.clock_rom[0] == 0x08 && a2.clock_rom[2] == 0x28 && a2.clock_rom[4] == 0x58 && a2.clock_rom[6] == 0x70, "clock signature");
    core_apple2.set_clock(fixed_now);
    static const uint8_t p2[] = { 0x20, 0x08, 0xC1, 0x4C, 0x03, 0x03 };
    memcpy(&a2.ram[0x300], p2, sizeof p2);
    a2.cpu.pc = 0x300;
    for (int i = 0; i < 50 && a2.cpu.pc != 0x303; i++) cpu_step(&a2.cpu);
    char tb[18]; for (int i = 0; i < 17; i++) tb[i] = (char)(a2.ram[0x200 + i] & 0x7F); tb[17] = 0;
    CHECK(!strcmp(tb, "10,01,05,23,41,07") && a2.ram[0x211] == 0x8D, "clock string '%s'", tb);
    /* 1.2 프린터 (슬롯 2): $C200에 A = 글자 → 기계 버퍼 + 화면 (COUT1 $FDF0은 대체 ROM에서도 RTS만 있으면 됨) */
    a2.rom[0xFDF0 - 0xD000] = 0x60;
    static const uint8_t p3[] = { 0xA9, 0xC8, 0x20, 0x00, 0xC2, 0xA9, 0xC9, 0x20, 0x00, 0xC2, 0x4C, 0x0A, 0x03 };
    memcpy(&a2.ram[0x300], p3, sizeof p3);
    a2.cpu.pc = 0x300;
    for (int i = 0; i < 100 && a2.cpu.pc != 0x30A; i++) cpu_step(&a2.cpu);
    uint8_t pb[8];
    CHECK(core_apple2.printer_take(pb, 8) == 2 && pb[0] == 0xC8 && pb[1] == 0xC9, "printer bytes");
    /* 1.2 마우스 (슬롯 4): 서명, INITMOUSE, 움직임 → READMOUSE 화면 구멍 */
    CHECK(a2.mouse_slot == 4 && a2.mouse_rom[5] == 0x38 && a2.mouse_rom[7] == 0x18 && a2.mouse_rom[0x0B] == 0x01 && a2.mouse_rom[0x0C] == 0x20, "mouse signature");
    #define MCALL(fn, av) do { uint8_t q[] = { 0xA9, (av), 0x20, a2.mouse_rom[0x12 + (fn)], 0xC4, 0x4C, 0x05, 0x03 }; memcpy(&a2.ram[0x300], q, sizeof q); \
        a2.cpu.pc = 0x300; for (int i = 0; i < 100 && a2.cpu.pc != 0x305; i++) cpu_step(&a2.cpu); } while (0)
    MCALL(7, 0); MCALL(0, 1);
    core_apple2.mouse_input(30, 12, 1);
    MCALL(2, 0);
    CHECK(a2.ram[0x47C] == 30 && a2.ram[0x4FC] == 12 && (a2.ram[0x77C] & 0xA0) == 0xA0, "readmouse x=%d y=%d st=%02X", a2.ram[0x47C], a2.ram[0x4FC], a2.ram[0x77C]);
    core_apple2.mouse_input(-100, 0, 0);
    MCALL(2, 0);
    CHECK(a2.ram[0x47C] == 0 && a2.ram[0x57C] == 0 && (a2.ram[0x77C] & 0xC0) == 0x40, "clamp at 0, button released");
    printf(fails ? "hddtest: %d FAILED\n" : "hddtest: all passed\n", fails);
    return fails != 0;
}
