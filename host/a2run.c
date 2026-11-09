/* 만든이: KimTaeWoo
 * 도와준이: Lee.J.H */
/*
 * a2run.c - 화면 없는 실행기 (호스트 시험용, 설계서 §8.4)
 *
 *   a2run 프레임수 [--key 글자코드 ...] [--type 프레임 문자열] [--ppm 파일] [--wav 파일] [--text]
 *     --key N       시작 직후 글자 코드 N(10진)을 누름 (여러 번 가능)
 *     --type F S    F번째 프레임부터 문자열 S를 한 글자씩 넣음 (\n = RETURN)
 *     --ppm 파일    마지막 화면을 560x384 PPM으로
 *     --wav 파일    소리를 48 kHz 16비트 모노 WAV로
 *     --reset F     F번째 프레임에 Ctrl+Reset
 *     --disk 파일   드라이브 1에 넣고 시작
 *     --save-disk 파일  끝에서 드라이브 1 내용을 원래 형식으로 저장
 *     --test-core   0.1 빈 기계 (기본은 Apple ][+)
 *     --text        끝에서 텍스트 화면 페이지 1을 글자로 출력
 *     --usb 폴더    USB 경로 "0:\\..."를 이 폴더로 (기본 build/usb)
 *     --romvar N    2.2 ROM 판 (-1 자동), --cpu N  0 기종 기본 / 1 6502 / 2 65C02, --probe  판 목록만 출력
 */
#include "../src/emucore.h"
#include "../src/apple2.h"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <dirent.h>
#include <sys/stat.h>

static const uint8_t pal[16][3] = {
    {0x00,0x00,0x00}, {0xDD,0x00,0x33}, {0x00,0x00,0x99}, {0xDD,0x22,0xDD},
    {0x00,0x77,0x22}, {0x55,0x55,0x55}, {0x22,0x22,0xFF}, {0x66,0xAA,0xFF},
    {0x88,0x55,0x00}, {0xFF,0x66,0x00}, {0xAA,0xAA,0xAA}, {0xFF,0x99,0x88},
    {0x11,0xDD,0x00}, {0xFF,0xFF,0x00}, {0x44,0xFF,0x99}, {0xFF,0xFF,0xFF},
};

static const char *usb_dir = "build/usb";              /* "0:\\..." 경로가 가리킬 호스트 폴더 (--usb) */
static int host_read(const char *path, uint8_t *buf, uint32_t max, uint32_t *size)
{
    char p[1024];
    if (path[0] == '0' && path[1] == ':') {
        snprintf(p, sizeof p, "%s%s", usb_dir, path + 2);
        for (char *q = p; *q; q++) if (*q == '\\') *q = '/';
        path = p;
    }
    FILE *f = fopen(path, "rb");
    if (!f) return -1;
    size_t n = fread(buf, 1, max, f);
    fseek(f, 0, SEEK_END);
    *size = (uint32_t)ftell(f);
    fclose(f);
    (void)n;
    return 0;
}

static void put32(FILE *f, uint32_t v) { fputc(v & 255, f); fputc((v >> 8) & 255, f); fputc((v >> 16) & 255, f); fputc(v >> 24, f); }
static void put16(FILE *f, uint32_t v) { fputc(v & 255, f); fputc((v >> 8) & 255, f); }

/* 0.9 하드 디스크 (--hdd 파일): 512바이트 블록을 파일에서 바로 */
static FILE *hdd_f;
static int hdd_rd(int u, uint32_t b, uint8_t *buf) { if (u || !hdd_f || fseek(hdd_f, (long)b * 512, SEEK_SET)) return -1; return fread(buf, 1, 512, hdd_f) == 512 ? 0 : -1; }
static int hdd_wr(int u, uint32_t b, const uint8_t *buf) { if (u || !hdd_f || fseek(hdd_f, (long)b * 512, SEEK_SET)) return -1; return fwrite(buf, 1, 512, hdd_f) == 512 ? 0 : -1; }

#include <time.h>
static int host_now(int t[6]) { time_t x = time(0); struct tm *m = localtime(&x); t[0] = m->tm_year + 1900; t[1] = m->tm_mon + 1; t[2] = m->tm_mday; t[3] = m->tm_hour; t[4] = m->tm_min; t[5] = m->tm_sec; return 0; }

int main(int argc, char **argv)
{
    if (argc < 2) { fprintf(stderr, "usage: a2run frames [--key N] [--type F S] [--ppm f] [--wav f] [--machine dir]\n"); return 2; }
    int frames = atoi(argv[1]);
    const char *ppm = 0, *wav = 0, *type_s = 0, *mdir = "machines/test";
    int ntype2 = 0, type2_f[4];
    const char *type2_s[4];
    int trace_n = 0, mouse_f = -1, mouse_dx = 0, mouse_dy = 0, mouse_b = 0;
    int type_f = 0, keys[64], nkeys = 0, reset_f = -1;
    const char *disk_path = 0, *save_path = 0, *disk2_path = 0;
    for (int i = 2; i < argc; i++) {
        if (!strcmp(argv[i], "--key") && i + 1 < argc && nkeys < 64) keys[nkeys++] = atoi(argv[++i]);
        else if (!strcmp(argv[i], "--type") && i + 2 < argc) {
            if (type_s && ntype2 < 4) { type2_f[ntype2] = atoi(argv[++i]); type2_s[ntype2++] = argv[++i]; }   /* 두 번째부터는 따로 */
            else { type_f = atoi(argv[++i]); type_s = argv[++i]; }
        }
        else if (!strcmp(argv[i], "--ppm") && i + 1 < argc) ppm = argv[++i];
        else if (!strcmp(argv[i], "--wav") && i + 1 < argc) wav = argv[++i];
        else if (!strcmp(argv[i], "--machine") && i + 1 < argc) mdir = argv[++i];
        else if (!strcmp(argv[i], "--usb") && i + 1 < argc) usb_dir = argv[++i];
        else if (!strcmp(argv[i], "--trace") && i + 1 < argc) trace_n = atoi(argv[++i]);
        else if (!strcmp(argv[i], "--mouse") && i + 4 < argc) { mouse_f = atoi(argv[++i]); mouse_dx = atoi(argv[++i]); mouse_dy = atoi(argv[++i]); mouse_b = atoi(argv[++i]); }   /* F dx dy 단추 */
        else if (!strcmp(argv[i], "--reset") && i + 1 < argc) reset_f = atoi(argv[++i]);
        else if (!strcmp(argv[i], "--disk") && i + 1 < argc) disk_path = argv[++i];
        else if (!strcmp(argv[i], "--save-disk") && i + 1 < argc) save_path = argv[++i];
        else if (!strcmp(argv[i], "--disk2") && i + 1 < argc) disk2_path = argv[++i];
        else if (!strcmp(argv[i], "--hdd") && i + 1 < argc) hdd_f = fopen(argv[++i], "r+b");      /* 0.8: 드라이브 2 (끝에서 바뀌었으면 같은 파일에 저장) */
    }
    const EmuCore *c = &core_apple2;
    for (int i = 2; i < argc; i++) if (!strcmp(argv[i], "--test-core")) c = &core_test;
    char err[160] = "";
    if (c->set_rom_files) {                                      /* 2.2.1: USB\SystemROMS의 ROM 크기 파일 */
        static char nb[64][64]; static const char *np[64]; int k = 0;
        char dp[600]; snprintf(dp, sizeof dp, "%s/SystemROMS", usb_dir);
        DIR *dd = opendir(dp); struct dirent *de;
        while (dd && (de = readdir(dd)) && k < 64) {
            char f[1200]; struct stat st; snprintf(f, sizeof f, "%s/%s", dp, de->d_name);
            if (stat(f, &st) || !S_ISREG(st.st_mode)) continue;
            if (!(st.st_size == 12288 || st.st_size == 16384 || st.st_size == 20480 || st.st_size == 32768)) continue;
            snprintf(nb[k], 64, "%s", de->d_name); np[k] = nb[k]; k++;
        }
        if (dd) closedir(dd);
        c->set_rom_files(np, k);
    }
    for (int i = 2; i < argc; i++) {                             /* 2.2 ROM 판·CPU */
        if (!strcmp(argv[i], "--romvar") && i + 1 < argc && c->set_option) c->set_option(EMU_OPT_ROMVAR, atoi(argv[i + 1]));
        if (!strcmp(argv[i], "--cpu") && i + 1 < argc && c->set_option) c->set_option(EMU_OPT_CPU, atoi(argv[i + 1]));
        if (!strcmp(argv[i], "--probe") && c->rom_probe) {
            uint32_t m = c->rom_probe(mdir, host_read);
            for (int v = 0; c->rom_var_name(mdir, v); v++) printf("%c %d %s\n", (m >> v) & 1 ? '*' : '-', v, c->rom_var_name(mdir, v));
            return 0;
        }
    }
    if (c->load(mdir, host_read, err, sizeof err)) { fprintf(stderr, "load failed: %s\n", err); return 1; }
    if (disk_path && c->media_insert) {
        static uint8_t dbuf[262144];
        uint32_t dsz = 0;
        if (host_read(disk_path, dbuf, sizeof dbuf, &dsz) || c->media_insert(0, dbuf, dsz, disk_path, 0)) fprintf(stderr, "disk insert failed: %s\n", disk_path);
    }
    if (disk2_path && c->media_insert) {
        static uint8_t dbuf2[262144];
        uint32_t dsz = 0;
        if (host_read(disk2_path, dbuf2, sizeof dbuf2, &dsz) || c->media_insert(1, dbuf2, dsz, disk2_path, 0)) fprintf(stderr, "disk2 insert failed: %s\n", disk2_path);
    }
    if (hdd_f && c->hdd_insert) {
        fseek(hdd_f, 0, SEEK_END);
        uint32_t blocks = (uint32_t)(ftell(hdd_f) / 512);
        c->set_block_io(hdd_rd, hdd_wr);
        if (c->hdd_insert(0, blocks, "HDD", 0)) fprintf(stderr, "hdd insert failed (no card?)\n");
    }
    if (c->set_clock) c->set_clock(host_now);
    c->reset(1);
    for (int i = 0; i < nkeys; i++) c->key(keys[i]);

    static int16_t audio[48000 * 60];
    long na = 0;
    const char *tp = type_s;
    for (int f = 0; f < frames; f++) {
        for (int t = 0; t < ntype2; t++) if (f == type2_f[t] && (!tp || !*tp)) { tp = type2_s[t]; type_f = f; }
        if (tp && *tp && f >= type_f && (f - type_f) % 3 == 0) {
            int ch = *tp++;
            if (ch == '\\' && *tp == 'n') { tp++; ch = 13; }
            c->key(ch);
        }
        if (f == reset_f) c->special(EMU_SP_RESET, 1);
        if (f == mouse_f && c->mouse_input) c->mouse_input(mouse_dx, mouse_dy, mouse_b);
        c->run_frame();
        if (trace_n && c == &core_apple2 && f % trace_n == 0) {
            extern Apple2 a2;
            printf("f%d pc=%04X a=%02X x=%02X y=%02X sp=%02X text=%d mixed=%d page2=%d hires=%d lcr=%d ht=%d mot=%d\n", f, a2.cpu.pc, a2.cpu.a, a2.cpu.x, a2.cpu.y, a2.cpu.s, a2.text, a2.mixed, a2.page2, a2.hires, a2.lc_read, a2.dsk[0].d[a2.dsk[0].cur].ht, a2.dsk[0].motor);
        }
        int16_t buf[2048];
        int n = c->audio(buf, 2048);
        for (int i = 0; i < n && na < (long)(sizeof audio / 2); i++) audio[na++] = buf[i];
    }
    if (ppm) {
        FILE *f = fopen(ppm, "wb");
        const uint8_t *fb = c->frame();
        fprintf(f, "P6\n%d %d\n255\n", EMU_SCREEN_W, EMU_SCREEN_H * 2);
        for (int y = 0; y < EMU_SCREEN_H * 2; y++)
            for (int x = 0; x < EMU_SCREEN_W; x++) fwrite(pal[fb[(y / 2) * EMU_SCREEN_W + x] & 15], 1, 3, f);
        fclose(f);
    }
    if (wav) {
        FILE *f = fopen(wav, "wb");
        fwrite("RIFF", 1, 4, f); put32(f, 36 + (uint32_t)na * 2); fwrite("WAVEfmt ", 1, 8, f);
        put32(f, 16); put16(f, 1); put16(f, 1); put32(f, EMU_AUDIO_RATE); put32(f, EMU_AUDIO_RATE * 2); put16(f, 2); put16(f, 16);
        fwrite("data", 1, 4, f); put32(f, (uint32_t)na * 2); fwrite(audio, 2, (size_t)na, f);
        fclose(f);
    }
    for (int i = 2; i < argc; i++) if (!strcmp(argv[i], "--text") && c == &core_apple2) {
        extern uint8_t a2_text_char(int row, int col);
        for (int r = 0; r < 24; r++) {
            char line[41];
            for (int k = 0; k < 40; k++) line[k] = (char)a2_text_char(r, k);
            line[40] = 0;
            printf("|%s|\n", line);
        }
    }
    if (save_path && c->media_save) {
        static uint8_t sbuf[262144];
        int dirty = c->media_dirty ? c->media_dirty(0) : 0;
        int n = c->media_save(0, sbuf, sizeof sbuf);
        FILE *f = n > 0 ? fopen(save_path, "wb") : 0;
        if (f) { fwrite(sbuf, 1, (size_t)n, f); fclose(f); }
        printf("save-disk: dirty %d, %d bytes -> %s\n", dirty, n, save_path);
    }
    if (disk2_path && c->media_dirty && c->media_dirty(1)) {
        static uint8_t sbuf2[262144];
        int n = c->media_save(1, sbuf2, sizeof sbuf2);
        FILE *f = n > 0 ? fopen(disk2_path, "wb") : 0;
        if (f) { fwrite(sbuf2, 1, (size_t)n, f); fclose(f); }
        printf("disk2 saved: %d bytes\n", n);
    }
    if (hdd_f) fclose(hdd_f);
    printf("%s: %d frames, %ld audio samples, status \"%s\"\n", c->name, frames, na, c->status ? c->status() : "");
    return 0;
}
