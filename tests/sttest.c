/* 만든이: KimTaeWoo
 * 도와준이: Lee.J.H */
/* sttest.c - 0.8 상태 저장 왕복: 저장 → N프레임 → 불러오기 → N프레임이 같은 결과인지 (RAM·화면·사이클·소리),
 * 디스크 파일 정보는 지금 것이 남는지, 기기 구성이 다르면 거절하는지 */
#include <stdio.h>
#include <stdlib.h>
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
    memcpy(buf, ini_text, n); *size = n;
    return 0;
}
static uint8_t st[1 << 21], dsk[143360];
static uint8_t ram_a[0xC000], fb_a[EMU_SCREEN_H * EMU_SCREEN_W];
static int16_t snd_a[4096], snd_b[4096];
static int run(int n, int16_t *snd)
{
    int t = 0;
    for (int i = 0; i < n; i++) { core_apple2.run_frame(); int k = core_apple2.audio(snd + (t < 3000 ? t : 0), 1000); if (t < 3000) t += k; }
    return t;
}
int main(void)
{
    char err[128];
    ini_text = "Slot0=LanguageCard\nSlot4=Mockingboard\nSlot6=DiskII\n";
    core_apple2.load("X", rd, err, sizeof err);
    core_apple2.reset(1);
    FILE *f = fopen("build/X86A2TEST.DSK", "rb");
    size_t dn = f ? fread(dsk, 1, sizeof dsk, f) : 0;
    if (f) fclose(f);
    CHECK(dn == sizeof dsk, "test disk");
    CHECK(core_apple2.media_insert(0, dsk, (uint32_t)dn, "X86A2TEST.DSK", 0) == 0, "insert");
    core_apple2.key('5');                                       /* 대체 ROM: 5 = 드라이브 1로 부팅 */
    run(40, snd_a);                                             /* 디스크가 도는 중에 저장 */
    int sz = core_apple2.state_save(st, sizeof st);
    CHECK(sz > 0 && (uint32_t)sz == core_apple2.state_size(), "save size %d", sz);
    printf("state: %d bytes\n", sz);
    int na = run(90, snd_a);
    memcpy(ram_a, a2.ram, sizeof ram_a); memcpy(fb_a, a2.fb, sizeof fb_a);
    uint64_t cyc_a = a2.cpu.cycles;
    uint16_t pc_a = a2.cpu.pc;
    /* 다른 디스크 이름으로 바꿔 두고 불러오기: 이름은 지금 것이 남아야 함 */
    strcpy(a2.dsk[0].d[0].name, "NOW.DSK");
    CHECK(core_apple2.state_load(st, (uint32_t)sz) == 0, "load");
    CHECK(!strcmp(core_apple2.media_name(0), "NOW.DSK"), "drive name kept");
    int nb = run(90, snd_b);
    CHECK(a2.cpu.cycles == cyc_a && a2.cpu.pc == pc_a, "cpu same (cycles %llu/%llu pc %04X/%04X)", (unsigned long long)a2.cpu.cycles, (unsigned long long)cyc_a, a2.cpu.pc, pc_a);
    CHECK(!memcmp(ram_a, a2.ram, sizeof ram_a), "ram same");
    CHECK(!memcmp(fb_a, a2.fb, sizeof fb_a), "screen same");
    CHECK(na == nb && !memcmp(snd_a, snd_b, (size_t)na * 2), "sound same");
    /* 잘못된 파일, 다른 구성 */
    st[0] ^= 1;
    CHECK(core_apple2.state_load(st, (uint32_t)sz) == -1, "bad magic");
    st[0] ^= 1;
    CHECK(core_apple2.state_load(st, (uint32_t)sz - 1) == -2, "bad size");
    ini_text = "Slot0=LanguageCard\nSlot6=DiskII\n";
    core_apple2.load("X", rd, err, sizeof err);
    CHECK(core_apple2.state_load(st, (uint32_t)sz) == -3, "slot config differs");
    printf(fails ? "sttest: %d FAILED\n" : "sttest: all passed\n", fails);
    return fails != 0;
}
