/* 만든이: KimTaeWoo
 * 도와준이: Lee.J.H */
/* iietest.c - 1.1 Apple //e: 보조 메모리 스위치(RAMRD·RAMWRT·ALTZP·80STORE+PAGE2), 상태 읽기, 내부 ROM(INTCXROM·SLOTC3ROM·INTC8ROM),
 * 80열 화면(보조·본 바이트 차례), 리셋. 진짜 ROM 없이 가짜 16 KB ROM으로 */
#include <stdio.h>
#include <string.h>
#include "../src/apple2.h"

static int fails;
#define CHECK(c, ...) do { if (!(c)) { printf("FAIL: "); printf(__VA_ARGS__); printf("\n"); fails++; } } while (0)
static uint8_t rom[16384];
static int rd(const char *path, uint8_t *buf, uint32_t max, uint32_t *size)
{
    if (strstr(path, "APPLE2EE.ROM")) { memcpy(buf, rom, 16384); *size = 16384; (void)max; return 0; }
    return -1;
}
static uint8_t R(uint16_t a) { return a2.cpu.read(a2.cpu.ctx, a); }
static void W(uint16_t a, uint8_t v) { a2.cpu.write(a2.cpu.ctx, a, v); }
int main(void)
{
    char err[160];
    for (int i = 0; i < 16384; i++) rom[i] = (uint8_t)(i >> 8);           /* $Cxyy → 값 = (주소 - $C000) >> 8 */
    rom[0x3FFC] = 0x00; rom[0x3FFD] = 0xFA;
    rom[0x3BB3] = 0x06; rom[0x3BC0] = 0xE0;                                                      /* $FBC0 = $E0: Enhanced //e 표시 (2.1부터 내용으로 고름) */
    CHECK(!core_apple2.load("0:\\INI\\APPLE2EE", rd, err, sizeof err), "load: %s", err);
    CHECK(a2.model == A2M_IIEE && a2.cpu.model == CPU_65C02 && a2.lc_on, "enhanced //e, 65C02, LC");
    core_apple2.reset(1);
    /* RAMWRT / RAMRD */
    W(0x1234, 0x11); W(0xC005, 0); W(0x1234, 0x22); W(0xC004, 0);
    CHECK(a2.ram[0x1234] == 0x11 && a2.aux[0x1234] == 0x22, "RAMWRT");
    CHECK(R(0x1234) == 0x11, "main read"); W(0xC003, 0); CHECK(R(0x1234) == 0x22 && (R(0xC013) & 0x80), "RAMRD + status"); W(0xC002, 0);
    /* ALTZP: 0~1FF와 LC */
    W(0x0080, 0x33); W(0xC009, 0); W(0x0080, 0x44); CHECK(a2.aux[0x80] == 0x44 && a2.ram[0x80] == 0x33 && (R(0xC016) & 0x80), "ALTZP"); W(0xC008, 0);
    /* 80STORE + PAGE2: $0400~$07FF를 보조로 (RAMWRT와 상관없이) */
    W(0xC001, 0); R(0xC055); W(0x0400, 0x55); R(0xC054); W(0x0400, 0x66);
    CHECK(a2.aux[0x400] == 0x55 && a2.ram[0x400] == 0x66 && (R(0xC018) & 0x80), "80STORE+PAGE2");
    W(0xC000, 0);
    /* 내부 ROM: 슬롯 3 (SLOTC3ROM 끔) → 내부, $C800 내부 켜짐, $CFFF로 꺼짐 */
    CHECK(R(0xC300) == 0x03 && a2.intc8rom, "slot 3 internal ROM");
    CHECK(R(0xC800) == 0x08, "C800 internal after C3 access"); R(0xCFFF); CHECK(!a2.intc8rom, "CFFF clears INTC8ROM");
    W(0xC007, 0); CHECK(R(0xC600) == 0x06 && (R(0xC015) & 0x80), "INTCXROM"); W(0xC006, 0);
    W(0xC00B, 0); CHECK(R(0xC300) != 0x03 || a2.slot[3] != CARD_NONE, "SLOTC3ROM on: slot 3 card space"); W(0xC00A, 0);
    /* 80열 화면: 첫 칸 = 보조 $0400, 둘째 칸 = 본 $0400 */
    W(0xC00D, 0); R(0xC051);
    memset(a2.vidrom, 0xFF, sizeof a2.vidrom);                              /* 모든 글자 = 빈칸 (뒤집힌 값) */
    for (int r = 0; r < 8; r++) a2.vidrom[0xC1 * 8 + r] = 0x00;             /* $C1 = 꽉 찬 칸 */
    a2.aux[0x400] = 0xC1; a2.ram[0x400] = 0xA0;
    a2_video_line(&a2, 0);
    CHECK(a2.fb[0][0] == EC_WHITE && a2.fb[0][6] == EC_WHITE && a2.fb[0][7] == EC_BLACK, "80-col: aux char first");
    CHECK((R(0xC01F) & 0x80), "80COL status");
    /* 리셋은 스위치를 끔 */
    W(0xC003, 0); W(0xC009, 0);
    core_apple2.reset(0);
    CHECK(!a2.ramrd && !a2.altzp && !a2.col80 && !a2.s80store, "reset clears MMU switches");
    printf(fails ? "iietest: %d FAILED\n" : "iietest: all passed\n", fails);
    return fails != 0;
}
