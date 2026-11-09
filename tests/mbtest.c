/* 만든이: KimTaeWoo
 * 도와준이: Lee.J.H */
/* mbtest.c - 0.6 슬롯 구성·Mockingboard 시험: machine.ini 읽기, 빈 슬롯은 떠 있는 버스, PSG 톤 주파수, VIA 타이머 IRQ */
#include <stdio.h>
#include <string.h>
#include "../src/apple2.h"

static int fails;
#define CHECK(c, ...) do { if (!(c)) { printf("FAIL: "); printf(__VA_ARGS__); printf("\n"); fails++; } } while (0)

static const char *ini_text;
static int rd(const char *path, uint8_t *buf, uint32_t max, uint32_t *size)
{
    if (!ini_text || !strstr(path, "machine.ini")) return -1;
    uint32_t n = (uint32_t)strlen(ini_text);
    if (n > max) n = max;
    memcpy(buf, ini_text, n);
    *size = n;
    return 0;
}

static uint8_t prog[512];
static int pn;
static void b(int v) { prog[pn++] = (uint8_t)v; }
static void sta(int a) { b(0x8D); b(a & 0xFF); b(a >> 8); }
static void lda(int v) { b(0xA9); b(v); }
static void psg(int r, int v) { lda(r); sta(0xC401); lda(7); sta(0xC400); lda(4); sta(0xC400); lda(v); sta(0xC401); lda(6); sta(0xC400); lda(4); sta(0xC400); }

int main(void)
{
    char err[128];
    /* 1. 기본 구성 (파일 없음) */
    ini_text = 0;
    core_apple2.load("X", rd, err, sizeof err);
    CHECK(a2.slot[0] == CARD_LANGUAGE && a2.slot[6] == CARD_DISK2 && a2.slot[4] == CARD_NONE, "default slots");
    CHECK(core_apple2.media_count() == 2 && core_apple2.media_slot(0) == 6, "default drives");
    /* 2. 두 디스크 카드 + Mockingboard */
    ini_text = "Slot0=LanguageCard\r\nslot4 = mockingboard ; 소리\r\nSlot5=DiskII\nSlot6=Disk II\nSlot7=Bogus\n";
    core_apple2.load("X", rd, err, sizeof err);
    CHECK(a2.slot[4] == CARD_MOCKING && a2.mb_slot == 4, "mockingboard slot 4");
    CHECK(core_apple2.media_count() == 4, "4 drives, got %d", core_apple2.media_count());
    CHECK(core_apple2.media_slot(0) == 6 && core_apple2.media_slot(2) == 5, "drive slots %d %d", core_apple2.media_slot(0), core_apple2.media_slot(2));
    CHECK(strstr(core_apple2.status(), "S7") != 0, "bad card reported: %s", core_apple2.status());
    CHECK(!strcmp(core_apple2.slot_card(4), "Mockingboard") && !strcmp(core_apple2.slot_card(3), ""), "slot names");
    /* 3. Language Card를 빼면 $C080 스위치가 없음 */
    ini_text = "Slot6=DiskII\n";
    core_apple2.load("X", rd, err, sizeof err);
    CHECK(!a2.lc_on && a2.slot[0] == CARD_NONE, "no language card");
    /* 4. Mockingboard 소리·타이머 */
    ini_text = "Slot0=LanguageCard\nSlot4=Mockingboard\nSlot6=DiskII\n";
    core_apple2.load("X", rd, err, sizeof err);
    core_apple2.reset(1);
    pn = 0;
    lda(0xFF); sta(0xC402); sta(0xC403);
    lda(0); sta(0xC400); lda(4); sta(0xC400);             /* PSG 리셋 */
    psg(0, 0x00); psg(1, 0x01);                           /* 톤 A 주기 $100 → 1,020,484 / 16 / 256 ≈ 249 Hz */
    psg(7, 0x3E);                                         /* 톤 A만 */
    psg(8, 15);
    lda(0x40); sta(0xC40B);                               /* 타이머 1 자유 실행 */
    lda(0x00); sta(0xC404); lda(0x10); sta(0xC405);       /* $1000 사이클마다 */
    lda(0xC0); sta(0xC40E);                               /* IER: 타이머 1 */
    b(0x4C); b((0x800 + pn) & 0xFF); b((0x800 + pn) >> 8); /* JMP * */
    memcpy(a2.ram + 0x800, prog, (size_t)pn);
    a2.cpu.pc = 0x800;
    a2.cpu.p |= 0x04;                                     /* SEI: IRQ 선만 확인 */
    static int16_t snd[64][2048];
    static int cnt[64];
    long sum = 0;
    int total = 0, cross = 0, prev = 0, peak = 0, lo = 99999, hi = -99999;
    for (int f = 0; f < 61; f++) {
        core_apple2.run_frame();
        cnt[f] = core_apple2.audio(snd[f], 2048);
        if (f) for (int i = 0; i < cnt[f]; i++) { sum += snd[f][i]; total++; if (snd[f][i] < lo) lo = snd[f][i]; if (snd[f][i] > hi) hi = snd[f][i]; }
    }
    int mean = total ? (int)(sum / total) : 0, first = 1;
    peak = hi - lo;                                       /* 스피커는 쉬는 동안 한쪽에 머무르므로 평균을 기준으로 */
    for (int f = 1; f < 61; f++)
        for (int i = 0; i < cnt[f]; i++) { int s = snd[f][i] > mean; if (!first && s != prev) cross++; prev = s; first = 0; }
    double secs = total / 48000.0, hz = cross / 2.0 / secs;
    printf("mockingboard: %d samples, peak-to-peak %d, tone %.1f Hz (want 249.1)\n", total, peak, hz);
    CHECK(peak > 1000, "tone audible");
    CHECK(hz > 240 && hz < 258, "tone frequency %.1f", hz);
    CHECK(a2.cpu.irq & 1, "VIA timer 1 IRQ line");
    CHECK(a2.mb.via[0].ifr & 0x40, "IFR T1");
    /* 빈 슬롯 3 읽기는 떠 있는 버스 (Mockingboard 슬롯 4는 VIA 레지스터) */
    CHECK(a2.cpu.read(&a2, 0xC40B) == 0x40, "VIA ACR read back");
    /* 5. 0.7: 드라이브 포트 (Slot6.Drive2=Empty), S.A.M. DAC 카드 */
    ini_text = "Slot0=LanguageCard\nSlot5=SAM\nSlot6=DiskII\nSlot6.Drive2=Empty\n";
    core_apple2.load("X", rd, err, sizeof err);
    CHECK(a2.sam_slot == 5 && !strcmp(core_apple2.slot_card(5), "S.A.M."), "SAM in slot 5");
    CHECK(core_apple2.media_connected(0) && !core_apple2.media_connected(1), "drive 2 port empty");
    static uint8_t img[143360];
    CHECK(core_apple2.media_insert(1, img, sizeof img, "X.DSK", 0) == -3, "insert into empty drive port refused");
    core_apple2.reset(1);
    pn = 0;                                               /* $C0D0에 0 / 255를 번갈아 (고리 한 바퀴 = 20사이클) */
    int top = 0x800;
    lda(0x00); sta(0xC0D0); lda(0xFF); sta(0xC0D0);       /* 2+4+2+4 = 12 */
    b(0x4C); b(top & 0xFF); b(top >> 8);                  /* +3 = 15사이클 */
    memcpy(a2.ram + 0x800, prog, (size_t)pn);
    a2.cpu.pc = 0x800;
    int lo2 = 99999, hi2 = -99999;
    for (int f = 0; f < 5; f++) {
        core_apple2.run_frame();
        int n = core_apple2.audio(snd[0], 2048);
        for (int i = 0; f && i < n; i++) { if (snd[0][i] < lo2) lo2 = snd[0][i]; if (snd[0][i] > hi2) hi2 = snd[0][i]; }
    }
    printf("sam: level %d..%d (fast 0/255 toggling averages near the middle)\n", lo2, hi2);
    CHECK(hi2 - lo2 < 6000 && hi2 > -6000, "SAM averaged output");
    printf(fails ? "mbtest: %d failed\n" : "mbtest: all passed\n", fails);
    return fails != 0;
}
