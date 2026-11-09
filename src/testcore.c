/* 만든이: KimTaeWoo
 * 도와준이: Lee.J.H */
/*
 * testcore.c - 0.1 "빈 기계": 플랫폼 이식 확인용 코어 (설계서 §9.1 0.1)
 *
 * 화면: 위쪽 LoRes 16색 막대, 아래쪽에 마지막으로 누른 키의 글자 코드를 큰 점 숫자로.
 * 소리: 키를 누를 때마다 440 Hz 사각파 0.2초 (Apple II 스피커처럼 1비트 토글을 48 kHz로 바꿈).
 * 실제 6502 코어는 0.2, Apple II+ 기계는 0.3에서 이 자리를 바꾼다.
 */
#include "emucore.h"
#include "cpu6502.h"
#include <string.h>

/* 0.2: USB의 \TESTS\6502TEST.BIN(Klaus Dormann 기능 시험)이 있으면 6502·65C02 코어로 실기에서 돌려 본다.
 * 한 프레임에 백만 사이클씩 (화면이 멈추지 않게). 성공 = PC가 $3469에서 맴돎 */
static uint8_t st_img[65536], st_mem[65536];
static int st_have, st_model = -1, st_result[2];      /* 0 아직, 1 통과, -1 실패 */
static uint16_t st_stop[2];
static Cpu6502 st_cpu;
static uint16_t st_last;
static int st_same;
static char st_text[128] = "CPU self-test: USB에 \\TESTS\\6502TEST.BIN이 없음 (0.2 이상 이미지 전체를 USB에 다시 기록)";
static uint8_t st_rd(void *c, uint16_t a) { (void)c; return st_mem[a]; }
static void st_wr(void *c, uint16_t a, uint8_t v) { (void)c; st_mem[a] = v; }
static void hex4(char *d, unsigned v) { for (int i = 0; i < 4; i++) d[i] = "0123456789ABCDEF"[(v >> (12 - 4 * i)) & 15]; d[4] = 0; }
static void st_status(void)
{
    char *t = st_text, h[5];
    const char *s1 = "CPU self-test: ", *names[2] = { "6502 ", "65C02 " };
    while (*s1) *t++ = *s1++;
    for (int m = 0; m < 2; m++) {
        const char *n = names[m], *r = st_result[m] > 0 ? "PASS  " : st_result[m] < 0 ? "FAIL at $" : (st_model == m ? "running  " : "wait  ");
        while (*n) *t++ = *n++;
        while (*r) *t++ = *r++;
        if (st_result[m] < 0) { hex4(h, st_stop[m]); for (int i = 0; i < 4; i++) *t++ = h[i]; *t++ = ' '; *t++ = ' '; }
    }
    *t = 0;
}
static void st_start(int model)
{
    memcpy(st_mem, st_img, sizeof st_mem);
    cpu_init(&st_cpu, model, st_rd, st_wr, 0);
    st_cpu.pc = 0x0400;
    st_model = model; st_last = 0xFFFF; st_same = 0;
}
static void st_run(void)
{
    if (!st_have || st_model < 0) return;
    uint64_t until = st_cpu.cycles + 1000000;
    while (st_cpu.cycles < until) {
        uint16_t pc = st_cpu.pc;
        cpu_step(&st_cpu);
        if (st_cpu.pc == pc || st_cpu.pc == st_last) {
            if (++st_same > 4) {
                st_result[st_model] = st_cpu.pc == 0x3469 ? 1 : -1;
                st_stop[st_model] = st_cpu.pc;
                if (st_model == 0) st_start(1); else st_model = -1;
                break;
            }
        } else st_same = 0;
        st_last = pc;
        if (st_cpu.cycles > 300000000ull) { st_result[st_model] = -1; st_stop[st_model] = st_cpu.pc; st_model = -1; break; }
    }
    st_status();
}

static uint8_t fb[EMU_SCREEN_H][EMU_SCREEN_W];
static int last_key = -1, key_count, tone_left, phase, frame_no, reset_flash;

/* 3x5 숫자·16진 글자 */
static const uint8_t hexfont[16][5] = {
    {7,5,5,5,7},{2,6,2,2,7},{7,1,7,4,7},{7,1,7,1,7},{5,5,7,1,1},{7,4,7,1,7},{7,4,7,5,7},{7,1,1,1,1},
    {7,5,7,5,7},{7,5,7,1,7},{7,5,7,5,5},{6,5,6,5,6},{7,4,4,4,7},{6,5,5,5,6},{7,4,7,4,7},{7,4,7,4,4},
};

static void block(int x, int y, int w, int h, uint8_t c)
{
    for (int r = y; r < y + h && r < EMU_SCREEN_H; r++)
        for (int k = x; k < x + w && k < EMU_SCREEN_W; k++) fb[r][k] = c;
}

/* 결과 글에 쓰는 글자 (3x5) */
static const struct { char ch; uint8_t rows[5]; } letters[] = {
    {'A',{7,5,7,5,5}},{'C',{7,4,4,4,7}},{'D',{6,5,5,5,6}},{'E',{7,4,7,4,7}},{'F',{7,4,7,4,4}},{'G',{7,4,5,5,7}},
    {'I',{7,2,2,2,7}},{'K',{5,5,6,5,5}},{'L',{4,4,4,4,7}},{'N',{7,5,5,5,5}},{'O',{7,5,5,5,7}},{'P',{7,5,7,4,4}},
    {'R',{7,5,6,5,5}},{'S',{7,4,7,1,7}},{'T',{7,2,2,2,2}},{'U',{5,5,5,5,7}},{'W',{5,5,5,7,5}},{'X',{5,5,2,5,5}},
    {'0',{7,5,5,5,7}},{'2',{7,1,7,4,7}},{'5',{7,4,7,1,7}},{'6',{7,4,7,5,7}},{'-',{0,0,7,0,0}},{'.',{0,0,0,0,2}},
};
static void word(int x, int y, const char *s, int cw, int ch, uint8_t c)   /* 칸 하나 = cw x ch 점 (가로 점은 세로의 절반 폭) */
{
    for (; *s; s++, x += cw * 4) {
        for (unsigned i = 0; i < sizeof letters / sizeof letters[0]; i++) {
            if (letters[i].ch != *s) continue;
            for (int r = 0; r < 5; r++)
                for (int k = 0; k < 3; k++)
                    if (letters[i].rows[r] & (4 >> k)) block(x + k * cw, y + r * ch, cw, ch, c);
        }
    }
}

static void glyph(int x, int y, int v, int cell, uint8_t c)
{
    for (int r = 0; r < 5; r++)
        for (int k = 0; k < 3; k++)
            if (hexfont[v & 15][r] & (4 >> k)) block(x + k * cell, y + r * cell, cell - 1, cell - 1, c);
}

static int t_load(const char *dir, EmuReadFn rd, char *err, int errlen)
{
    (void)dir; (void)err; (void)errlen;
    uint32_t sz = 0;
    int r = rd ? rd("0:\\TESTS\\6502TEST.BIN", st_img, sizeof st_img, &sz) : -99;
    if (!r && sz == sizeof st_img) {
        st_have = 1;
        st_start(0);
        st_status();
    } else {                                                /* 원인을 상태 줄에: 읽기 결과 코드와 크기 */
        char *t = st_text;
        const char *m1 = "CPU self-test: 0:\\TESTS\\6502TEST.BIN read ";
        while (*m1) *t++ = *m1++;
        if (r) { const char *m2 = "failed (code "; while (*m2) *t++ = *m2++; if (r < 0) { *t++ = '-'; r = -r; } char d[12]; int n = 0; do { d[n++] = (char)('0' + r % 10); r /= 10; } while (r); while (n) *t++ = d[--n]; *t++ = ')'; }
        else { const char *m2 = "size "; while (*m2) *t++ = *m2++; char d[12]; int n = 0; uint32_t v = sz; do { d[n++] = (char)('0' + v % 10); v /= 10; } while (v); while (n) *t++ = d[--n]; const char *m3 = " (need 65536)"; while (*m3) *t++ = *m3++; }
        *t = 0;
    }
    return 0;
}

static void t_reset(int cold)
{
    reset_flash = cold ? 60 : 20;
    if (cold) { last_key = -1; key_count = 0; }
}

static void t_run_frame(void)
{
    frame_no++;
    memset(fb, EC_BLACK, sizeof fb);
    for (int i = 0; i < 16; i++) block(i * 35, 0, 35, 96, (uint8_t)i);          /* 색 막대 (560 / 16 = 35점) */
    block(0, 100, EMU_SCREEN_W, 2, EC_GRAY1);
    if (last_key >= 0) {                                                       /* 마지막 키 코드 16진 2자리 */
        glyph(470, 112, last_key >> 4, 10, EC_WHITE);
        glyph(512, 112, last_key & 15, 10, EC_WHITE);
    }
    for (int i = 0; i < (key_count & 63); i++) block(8 + i * 8, 182, 6, 6, EC_GREEN);   /* 누른 횟수 */
    block((frame_no * 4) % EMU_SCREEN_W, 176, 8, 4, EC_ORANGE);                  /* 움직이는 점 = 프레임이 돈다 */
    if (reset_flash) { reset_flash--; block(0, 102, EMU_SCREEN_W, 2, EC_WHITE); }   /* 리셋 표시: 가운데 흰 줄 */
    /* CPU 자체 시험 결과를 큰 글로 (오른쪽 아래): 6502 / 65C02 줄마다 PASS·FAIL·TESTING, 파일이 없으면 NO TEST FILE */
    if (!st_have) word(16, 112, "NO TEST FILE", 9, 5, EC_ORANGE);
    for (int m = 0; m < 2 && st_have; m++) {
        int y = 112 + m * 32;
        word(16, y, m ? "65C02" : "6502", 9, 5, EC_WHITE);
        word(16 + 9 * 4 * 6, y, st_result[m] > 0 ? "PASS" : st_result[m] < 0 ? "FAIL" : "TESTING", 9, 5,
             st_result[m] > 0 ? EC_GREEN : st_result[m] < 0 ? EC_MAGENTA : EC_GRAY2);
    }
    st_run();
}

static const uint8_t *t_frame(void) { return &fb[0][0]; }

static int t_audio(int16_t *out, int max)
{
    int n = 801;                                        /* 48,000 Hz x 16.688 ms ≈ 801 */
    if (n > max) n = max;
    for (int i = 0; i < n; i++) {
        int16_t v = 0;
        if (tone_left > 0) {
            tone_left--;
            phase += 440 * 2;                           /* 반주기마다 토글 */
            if (phase >= EMU_AUDIO_RATE * 2) phase -= EMU_AUDIO_RATE * 2;
            v = phase < EMU_AUDIO_RATE ? 6000 : -6000;
        }
        out[i] = v;
    }
    return n;
}

static void t_key(int ascii)
{
    last_key = ascii & 0x7F;
    key_count++;
    tone_left = EMU_AUDIO_RATE / 5;
}

static void t_key_up(void) {}
static void t_special(int what, int down) { if (what == EMU_SP_RESET && down) t_reset(0); }
static void t_paddle(int n, int v, int b) { (void)n; (void)v; (void)b; }
static uint32_t t_leds(void) { return 0; }
static const char *t_status(void) { return st_text; }

const EmuCore core_test = {
    .name = "X86APPLEII test machine",
    .load = t_load, .reset = t_reset, .run_frame = t_run_frame,
    .frame_ns = 16688154u,                              /* 17,030 사이클 / 1,020,484.32 Hz */
    .frame = t_frame, .audio = t_audio, .key = t_key, .key_up = t_key_up, .special = t_special,
    .paddle = t_paddle, .leds = t_leds, .status = t_status,
};
