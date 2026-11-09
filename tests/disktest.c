/* 만든이: KimTaeWoo
 * 도와준이: Lee.J.H */
/*
 * disktest.c - Disk II 컨트롤러 시험: 6502 프로그램(tests/diskio.s)이 실제 버스 사이클로 위상 스텝·주소 필드 찾기·
 *              데이터 필드 343 니블 받기·쓰기 모드를 하고, C가 결과를 이미지와 비교한다. 그리고 Language Card 스위치 규칙.
 *   disktest diskio.bin
 */
#include "../src/apple2.h"
#include "../src/nib.h"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static uint8_t img[DSK_SIZE], out[DSK_SIZE];
static int fails;
#define CHECK(c, ...) do { if (!(c)) { fails++; printf("FAIL: " __VA_ARGS__); printf("\n"); } } while (0)

static int rd(const char *path, uint8_t *buf, uint32_t max, uint32_t *size)
{
    if (strstr(path, "DISK2.ROM") && max >= 256) { memset(buf, 0, 256); *size = 256; return 0; }
    return -1;
}

static void run_until(uint16_t addr, uint8_t want, long max_cycles)
{
    uint64_t end = a2.cpu.cycles + (uint64_t)max_cycles;
    while (a2.ram[addr] != want && a2.cpu.cycles < end) cpu_step(&a2.cpu);
}

/* 1.0 WOZ: 니블 트랙 → WOZ2 (바이트마다 8비트, 이어 붙임) / 비트열 → 니블 (자기 동기) */
static uint8_t woz[600000], wout[600000];
static uint32_t put32(uint8_t *p, uint32_t v) { p[0] = (uint8_t)v; p[1] = (uint8_t)(v >> 8); p[2] = (uint8_t)(v >> 16); p[3] = (uint8_t)(v >> 24); return v; }
/* 시험 WOZ: 주소·데이터 필드는 8비트, 동기 바이트는 sync10에 따라. diskio.s는 니블마다 시간이 정확하지 않은(느린) 시험 프로그램이라
 * 읽기·쓰기 프로그램 시험은 8비트 동기로 하고, 10비트 동기(자기 동기)는 C로 비트를 직접 돌려 본다 */
static uint8_t *wb; static uint32_t wbit;
static void wbits(uint8_t v, int n) { for (int i = 0; i < n; i++) { if ((v >> (7 - i)) & 1) wb[wbit >> 3] |= (uint8_t)(0x80 >> (wbit & 7)); wbit++; } }
static int sync10;                          /* 1 = 동기 바이트 10비트 (진짜 디스크), 0 = 8비트 */
static void wsync(int n) { while (n--) { wbits(0xFF, 8); if (sync10) wbits(0, 2); } }
static void w44(uint8_t v) { wbits((uint8_t)((v >> 1) | 0xAA), 8); wbits((uint8_t)(v | 0xAA), 8); }
static int make_woz(const uint8_t *dsk, uint8_t *o)
{
    memset(o, 0, 1536 + 35 * 13 * 512);
    memcpy(o, "WOZ2\xFF\n\r\n", 8);
    memcpy(o + 12, "INFO", 4); put32(o + 16, 60); o[20] = 2; o[21] = 1; o[20 + 39] = 32;
    memcpy(o + 80, "TMAP", 4); put32(o + 84, 160); memset(o + 88, 0xFF, 160);
    for (int t = 0; t < 35; t++) { o[88 + t * 4] = (uint8_t)t; if (t * 4 + 1 < 160) o[88 + t * 4 + 1] = (uint8_t)t; if (t * 4 - 1 >= 0) o[88 + t * 4 - 1] = (uint8_t)t; }
    memcpy(o + 248, "TRKS", 4); put32(o + 252, 1280 + 35 * 13 * 512);
    for (int t = 0; t < 35; t++) {
        wb = o + (3 + t * 13) * 512; wbit = 0;
        if (!sync10) {                                          /* 니블 트랙 그대로 (바이트마다 8비트) */
            nib_encode_track(dsk, ORDER_DOS, t, 254, wb);
            uint8_t *e = o + 256 + t * 8;
            e[0] = (uint8_t)(3 + t * 13); e[1] = (uint8_t)((3 + t * 13) >> 8); e[2] = 13; put32(e + 4, NIB_TRACK_LEN * 8);
            continue;
        }
        wsync(40);
        for (int ps = 0; ps < 16; ps++) {
            wbits(0xD5, 8); wbits(0xAA, 8); wbits(0x96, 8);
            w44(254); w44((uint8_t)t); w44((uint8_t)ps); w44((uint8_t)(254 ^ t ^ ps));
            wbits(0xDE, 8); wbits(0xAA, 8); wbits(0xEB, 8);
            wsync(6);
            wbits(0xD5, 8); wbits(0xAA, 8); wbits(0xAD, 8);
            uint8_t n343[343];
            nib_encode_sector(dsk + (t * 16 + nib_dos_skew[ps]) * 256, n343);
            for (int i = 0; i < 343; i++) wbits(n343[i], 8);
            wbits(0xDE, 8); wbits(0xAA, 8); wbits(0xEB, 8);
            wsync(20);
        }
        uint8_t *e = o + 256 + t * 8;
        e[0] = (uint8_t)(3 + t * 13); e[1] = (uint8_t)((3 + t * 13) >> 8); e[2] = 13; put32(e + 4, wbit);
    }
    return 1536 + 35 * 13 * 512;
}
static void lc_tests(void)
{
    /* 홀수 주소 두 번 읽기 = 쓰기 허용, 쓰기 접근은 허용을 켜지 않음 */
    core_apple2.reset(1);
    static const uint8_t prog[] = {
        0xAD, 0x8B, 0xC0,  0xAD, 0x8B, 0xC0,     /* LDA $C08B x2: 뱅크 1, RAM 읽기, 쓰기 허용 */
        0xA9, 0x5A, 0x8D, 0x00, 0xD0,           /* LDA #$5A, STA $D000 */
        0xAD, 0x83, 0xC0,  0xAD, 0x83, 0xC0,     /* 뱅크 2 */
        0xA9, 0xA5, 0x8D, 0x00, 0xD0,           /* STA $D000 (뱅크 2) */
        0xA9, 0x77, 0x8D, 0x00, 0xE0,           /* STA $E000 (공통) */
        0xAD, 0x80, 0xC0,                       /* $C080: RAM 읽기, 쓰기 금지 (뱅크 2) */
        0xA9, 0x11, 0x8D, 0x00, 0xD0,           /* 쓰기 무시 */
        0x8D, 0x81, 0xC0, 0x8D, 0x81, 0xC0,     /* STA $C081 x2: 쓰기로는 허용 안 됨 */
        0xA9, 0x22, 0x8D, 0x01, 0xD0,           /* 무시돼야 함 */
        0x85, 0xFF, 0x4C, 0x30, 0x08,           /* STA $FF, JMP * ($0830) */
    };
    memcpy(a2.ram + 0x800, prog, sizeof prog);
    a2.ram[0xFF] = 0;
    a2.cpu.pc = 0x800;
    run_until(0xFF, 0x22, 2000);
    CHECK(a2.lc_ram[0] == 0x5A, "LC bank1 $D000 = %02X", a2.lc_ram[0]);
    CHECK(a2.lc_ram[4096] == 0xA5, "LC bank2 $D000 = %02X", a2.lc_ram[4096]);
    CHECK(a2.lc_ram[8192] == 0x77, "LC $E000 = %02X", a2.lc_ram[8192]);
    CHECK(a2.lc_ram[4097] == 0, "write via STA $C081 must not enable (got %02X)", a2.lc_ram[4097]);
    CHECK(!a2.lc_read && a2.lc_bank2, "state after $C081 writes: ROM read, bank 2");
}

int main(int argc, char **argv)
{
    const char *bin = argc > 1 ? argv[1] : "build/diskio.bin";
    FILE *f = fopen(bin, "rb");
    static uint8_t prog[4096];
    size_t pn = f ? fread(prog, 1, sizeof prog, f) : 0;
    if (f) fclose(f);
    if (!pn) { printf("no %s\n", bin); return 2; }

    char err[64];
    core_apple2.load("", rd, err, sizeof err);
    CHECK(a2.has_disk, "disk card present");
    lc_tests();

    srand(7);
    for (int i = 0; i < DSK_SIZE; i++) img[i] = (uint8_t)rand();
    core_apple2.reset(1);
    CHECK(!core_apple2.media_insert(0, img, DSK_SIZE, "TEST.DSK", 0), "insert");
    memcpy(a2.ram + 0x800, prog, pn);
    uint8_t want[343];                                          /* 쓰기용: 트랙 20 물리 섹터 5의 새 내용 */
    static uint8_t newsec[256];
    for (int i = 0; i < 256; i++) newsec[i] = (uint8_t)(i * 7 + 3);
    nib_encode_sector(newsec, want);
    memcpy(a2.ram + 0x3000, want, 343);
    a2.ram[0xFD] = 0; a2.ram[0xFF] = 0;
    a2.cpu.pc = 0x800;

    static const int tracks[] = { 0, 1, 17, 34, 3 };
    for (int k = 0; k < 5; k++) {
        uint64_t t0 = a2.cpu.cycles;
        run_until(0xFD, 1, 20000000);
        CHECK(a2.ram[0xFD] == 1, "track %d: program did not finish (pc %04X)", tracks[k], a2.cpu.pc);
        CHECK(a2.ram[0xFE] == tracks[k], "track id");
        CHECK(a2.dsk[0].d[0].ht == tracks[k] * 2, "head at half-track %d, want %d", a2.dsk[0].d[0].ht, tracks[k] * 2);
        int bad = 0;
        for (int ps = 0; ps < 16; ps++) {
            uint8_t data[256];
            int r = nib_decode_sector(a2.ram + 0x4000 + ps * 0x200, data);
            if (r || memcmp(data, img + (tracks[k] * 16 + nib_dos_skew[ps]) * 256, 256)) bad++;
        }
        CHECK(!bad, "track %d: %d sectors wrong", tracks[k], bad);
        printf("track %2d: 16 sectors read in %llu cycles (%.2f revolutions)\n", tracks[k],
               (unsigned long long)(a2.cpu.cycles - t0), (double)(a2.cpu.cycles - t0) / (32.0 * NIB_TRACK_LEN));
        a2.ram[0xFD] = 0;
    }
    run_until(0xFF, 0xAA, 20000000);
    CHECK(a2.ram[0xFF] == 0xAA, "write program (pc %04X, $FF=%02X)", a2.cpu.pc, a2.ram[0xFF]);
    CHECK(core_apple2.media_dirty(0), "dirty after write");
    int n = core_apple2.media_save(0, out, sizeof out);
    CHECK(n == DSK_SIZE, "save size %d", n);
    int logical = 20 * 16 + nib_dos_skew[5];
    CHECK(!memcmp(out + logical * 256, newsec, 256), "written sector content");
    memcpy(img + logical * 256, newsec, 256);
    CHECK(!memcmp(out, img, DSK_SIZE), "other sectors unchanged");
    /* 1.0 WOZ: 10비트 동기 WOZ2를 컨트롤러로 직접 (7사이클마다 래치를 읽는 RWTS 같은 읽기, 32사이클마다 래치를 넣는 쓰기) */
    {
        srand(11);
        for (int i = 0; i < DSK_SIZE; i++) img[i] = (uint8_t)rand();
        sync10 = 1;
        int wl = make_woz(img, woz);
        core_apple2.load("", rd, err, sizeof err);
        core_apple2.reset(1);
        CHECK(!core_apple2.media_insert(0, woz, (uint32_t)wl, "TEST.WOZ", 0), "woz insert");
        CHECK(a2.dsk[0].d[0].wm.on && a2.dsk[0].d[0].wm.ntrk == 35, "woz parsed");
        Disk2 *w2 = &a2.dsk[0];
        uint64_t t = 100;
        disk2_io(w2, 9, 0, 0, t); disk2_io(w2, 10, 0, 0, t); disk2_io(w2, 14, 0, 0, t);
        static uint8_t nb[NIB_TRACK_LEN * 3];
        #define READ_REV(nn) do { int hi = 0; nn = 0; \
            for (int i = 0; i < 2 * 215000 / 7 && nn < (int)sizeof nb; i++) { t += 7; uint8_t v = disk2_io(w2, 12, 0, 0, t); if ((v & 0x80) && !hi) nb[nn++] = v; hi = v & 0x80; } } while (0)
        int nn, okc = 0;
        READ_REV(nn);
        for (int ps = 0; ps < 16; ps++) { uint8_t sec[256]; int vol; okc += !nib_read_phys(nb, nn, 0, ps, sec, &vol) && !memcmp(sec, img + nib_dos_skew[ps] * 256, 256); }
        CHECK(okc == 16, "woz track 0: %d/16 sectors via latch", okc);
        /* 쓰기: 주소 필드(물리 섹터 5) 뒤에서 동기 5개(40사이클) + 데이터 필드(32사이클) */
        int st = 0, found = 0; uint8_t win[3] = { 0 };
        for (int i = 0; i < 300000 && !found; i++) {
            t += 7;
            uint8_t v = disk2_io(w2, 12, 0, 0, t);
            if ((v & 0x80) && !st) { win[0] = win[1]; win[1] = win[2]; win[2] = v;
                if (win[0] == 0xD5 && win[1] == 0xAA && win[2] == 0x96) {     /* 주소 필드: 볼륨·트랙·섹터 */
                    uint8_t f[8]; int k = 0, h2 = 1;
                    while (k < 8) { t += 7; uint8_t x = disk2_io(w2, 12, 0, 0, t); if ((x & 0x80) && !h2) f[k++] = x; h2 = x & 0x80; }
                    if ((((f[4] << 1) | 1) & f[5]) == 5) found = 1;
                    win[2] = 0;
                } }
            st = v & 0x80;
        }
        CHECK(found, "woz: address field of sector 5");
        for (int k = 0; k < 3; k++) { t += 32; disk2_io(w2, 12, 0, 0, t); }               /* DE AA EB 지나감 */
        disk2_io(w2, 13, 0, 0, t);                                                     /* Q6H */
        disk2_io(w2, 15, 1, 0xFF, t);                                                  /* Q7H + 첫 동기 */
        for (int k = 0; k < 4; k++) { t += 40; disk2_io(w2, 13, 1, 0xFF, t); }
        const uint8_t hdr[3] = { 0xD5, 0xAA, 0xAD }, tail[3] = { 0xDE, 0xAA, 0xEB };
        for (int k = 0; k < 3; k++) { t += 40 - (k ? 8 : 0); disk2_io(w2, 13, 1, hdr[k], t); }
        for (int k = 0; k < 343; k++) { t += 32; disk2_io(w2, 13, 1, want[k], t); }
        for (int k = 0; k < 3; k++) { t += 32; disk2_io(w2, 13, 1, tail[k], t); }
        t += 32; disk2_io(w2, 13, 1, 0xFF, t);
        t += 32; disk2_io(w2, 14, 0, 0, t); disk2_io(w2, 12, 0, 0, t);                 /* Q7L Q6L: 읽기로 */
        CHECK(core_apple2.media_dirty(0), "woz dirty after write");
        READ_REV(nn);
        uint8_t sec[256]; int vol;
        CHECK(!nib_read_phys(nb, nn, 0, 5, sec, &vol) && !memcmp(sec, newsec, 256), "woz written sector reads back");
        CHECK(!nib_read_phys(nb, nn, 0, 6, sec, &vol) && !memcmp(sec, img + nib_dos_skew[6] * 256, 256), "woz neighbour sector intact");
        int sl = core_apple2.media_save(0, wout, sizeof wout);
        CHECK(sl > 1536 && !memcmp(wout, "WOZ2", 4), "woz save %d", sl);
        static Disk2 w3;
        disk2_init(&w3);
        CHECK(!disk2_insert_woz(&w3, 0, wout, (uint32_t)sl, 0, "S.WOZ") && w3.d[0].wm.ntrk == 35, "saved woz re-inserts");
        printf("woz: 16 sectors via latch, sector written and read back, saved %d bytes\n", sl);
    }
    /* 대체 부트 ROM: DISK2.ROM 없이 → 시험 디스크 T0S0을 $0800에 읽고 $0801로 */
    {
        FILE *tf = fopen("build/X86A2TEST.DSK", "rb");
        static uint8_t td[DSK_SIZE];
        if (tf && fread(td, 1, DSK_SIZE, tf) == DSK_SIZE) {
            core_apple2.load("", 0, err, sizeof err);
            CHECK(a2.has_disk == 2, "alt disk rom");
            core_apple2.reset(1);
            core_apple2.media_insert(0, td, DSK_SIZE, "X86A2TEST.DSK", 0);
            a2.cpu.pc = 0xC600;                                 /* PR#6 과 같음: 덫이 T0S0을 $0800에 읽고 $0801로 */
            core_apple2.run_frame();
            CHECK(!memcmp(a2.ram + 0x800, td, 256), "alt boot: T0S0 at $0800");
            for (int i = 0; i < 30; i++) core_apple2.run_frame();
            extern uint8_t a2_text_char(int row, int col);
            char line[41];
            for (int k = 0; k < 40; k++) line[k] = (char)a2_text_char(5, k);
            line[40] = 0;
            CHECK(strstr(line, "DISK II BOOT OK, SLOT 6") != 0, "boot program text: '%s'", line);
            printf("alt boot ROM: %s\n", line);
        } else printf("(build/X86A2TEST.DSK 없음: 대체 부트 시험 건너뜀)\n");
        if (tf) fclose(tf);
    }
    printf("disktest: %s\n", fails ? "FAIL" : "all passed");
    return fails != 0;
}
