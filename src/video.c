/* 만든이: KimTaeWoo
 * 도와준이: Lee.J.H */
/*
 * video.c - Apple II 화면 (설계서 §5). 0.3: 텍스트 40열, LoRes, HiRes(NTSC 근사 색), 혼합, 페이지 1/2
 *
 * 출력: 560x192 색 번호 (HiRes 화소 하나 = 2점, 텍스트·LoRes 한 칸 = 14점). 텍스트는 흰색(색 죽임), HiRes는 NTSC 근사 색.
 * 줄마다 그 순간의 스위치로 그린다(apple2.c가 65사이클마다 부름) → 줄 단위 분할 화면이 맞다.
 */
#include "apple2.h"
#include <string.h>

static inline uint16_t text_base(int row) { return (uint16_t)(0x0400 + (row & 7) * 0x80 + (row >> 3) * 0x28); }
static inline uint16_t hires_base(int y) { return (uint16_t)(0x2000 + (y & 7) * 0x400 + ((y >> 3) & 7) * 0x80 + (y >> 6) * 0x28); }

/* 문자 ROM 한 줄: 7점 (비트 6 = 왼쪽), 반전·깜빡임 반영 */
static uint8_t char_row(const Apple2 *m, uint8_t c, int r)
{
    uint8_t bits = m->charrom[(c & 0x3F) * 8 + r];          /* 화면 코드 & $3F: 0~31 = '@'~'_', 32~63 = ' '~'?' */
    int inverse = c < 0x40 || (c < 0x80 && m->flash);
    return inverse ? (uint8_t)(~bits & 0x7F) : bits;
}

/* 1.1 IIe 글자 ROM: 7점 (비트 6 = 왼쪽으로 맞춰 돌려줌). 기본 글자 모음의 $40~$7F = 깜빡이는 대문자·기호,
 * 대체 글자 모음(ALTCHARSET) = $40~$5F MouseText, $60~$7F 반전 소문자 (ROM 앞 2 KB가 대체 모음, 깜빡임은 $80~ 정상 글자를 뒤집어서) */
static uint8_t iie_row(const Apple2 *m, uint8_t c, int r)
{
    int flash = 0;
    uint8_t g = c;
    if (!m->altchar && c >= 0x40 && c < 0x80) { g = (uint8_t)((c & 0x3F) | 0x80); flash = m->flash; }   /* 깜빡임: 정상 글자를 뒤집었다 폈다 */
    uint8_t v = (uint8_t)(~m->vidrom[g * 8 + r] & 0x7F), out = 0;
    if (flash) v = (uint8_t)(~v & 0x7F);
    for (int k = 0; k < 7; k++) if (v & (1 << k)) out |= (uint8_t)(0x40 >> k);
    return out;
}
static int disp_page2(const Apple2 *m) { return m->page2 && !m->s80store; }   /* 80STORE면 PAGE2는 보조 메모리 고르기 (화면은 1쪽) */

static void draw_text40(Apple2 *m, int y, uint8_t *o)
{
    uint16_t base = (uint16_t)(text_base(y >> 3) + (disp_page2(m) ? 0x400 : 0));
    int r = y & 7;
    for (int col = 0; col < 40; col++) {
        uint8_t bits = A2_IS_E(m) ? iie_row(m, m->ram[base + col], r) : char_row(m, m->ram[base + col], r);
        for (int k = 0; k < 7; k++) {
            uint8_t v = (bits & (0x40 >> k)) ? EC_WHITE : EC_BLACK;
            o[col * 14 + k * 2] = o[col * 14 + k * 2 + 1] = v;
        }
    }
}

/* 1.1 80열 텍스트: 보조 바이트, 본 바이트 순서로 7점씩 (한 점 = 화면 한 점) */
static void draw_text80(Apple2 *m, int y, uint8_t *o)
{
    uint16_t base = text_base(y >> 3);
    int r = y & 7;
    for (int col = 0; col < 40; col++)
        for (int h = 0; h < 2; h++) {
            uint8_t bits = iie_row(m, h ? m->ram[base + col] : m->aux[base + col], r);
            for (int k = 0; k < 7; k++) o[col * 14 + h * 7 + k] = (bits & (0x40 >> k)) ? EC_WHITE : EC_BLACK;
        }
}

/* 점 무늬(560점, 1 = 켜짐) → 색: 점 i의 색 = 주변 4점을 색 반송파 위상(점 & 3) 자리에 둔 4비트 (HiRes와 같은 방식) */
static void dots_to_color(const Apple2 *m, const uint8_t *dots, uint8_t *o)
{
    if (m->mono) { for (int i = 0; i < EMU_SCREEN_W; i++) o[i] = dots[i] ? EC_WHITE : EC_BLACK; return; }
    for (int i = 0; i < EMU_SCREEN_W; i++) {
        int n = 0;
        for (int p = i - 1; p <= i + 2; p++) if (p >= 0 && p < EMU_SCREEN_W && dots[p]) n |= 1 << (p & 3);
        o[i] = (uint8_t)n;
    }
}

/* 1.1 더블 LoRes: 80칸, 보조 칸 색은 한 비트 돌려 저장됨 */
static void draw_dlores(Apple2 *m, int y, uint8_t *o)
{
    uint16_t base = text_base(y >> 3);
    int hi = (y & 7) >= 4;
    uint8_t dots[EMU_SCREEN_W];
    for (int col = 0; col < 40; col++)
        for (int h = 0; h < 2; h++) {
            uint8_t b = h ? m->ram[base + col] : m->aux[base + col], c = hi ? (b >> 4) : (b & 15);
            if (!h) c = (uint8_t)(((c << 1) | (c >> 3)) & 15);
            for (int k = 0; k < 7; k++) { int x = col * 14 + h * 7 + k; dots[x] = (c >> (x & 3)) & 1; }
        }
    dots_to_color(m, dots, o);
}

/* 1.1 더블 HiRes: 보조 7비트, 본 7비트 순서로 560점 (반 점 밀림 없음) */
static void draw_dhires(Apple2 *m, int y, uint8_t *o)
{
    uint16_t base = (uint16_t)(0x2000 + (y & 7) * 0x400 + ((y >> 3) & 7) * 0x80 + (y >> 6) * 0x28);
    uint8_t dots[EMU_SCREEN_W];
    for (int col = 0; col < 40; col++)
        for (int h = 0; h < 2; h++) {
            uint8_t b = h ? m->ram[base + col] : m->aux[base + col];
            for (int k = 0; k < 7; k++) dots[col * 14 + h * 7 + k] = (b >> k) & 1;
        }
    dots_to_color(m, dots, o);
}

static void draw_lores(Apple2 *m, int y, uint8_t *o)
{
    uint16_t base = (uint16_t)(text_base(y >> 3) + (disp_page2(m) ? 0x400 : 0));
    int hi = (y & 7) >= 4;
    for (int col = 0; col < 40; col++) {
        uint8_t b = m->ram[base + col];
        uint8_t c = hi ? (b >> 4) : (b & 15);
        if (!m->mono) { memset(o + col * 14, c, 14); continue; }
        for (int k = 0; k < 14; k++) {                          /* 단색: 색 번호의 4비트가 점 무늬로 (위상 = 점 위치 & 3) */
            int x = col * 14 + k;
            o[x] = ((c >> (x & 3)) & 1) ? EC_WHITE : EC_BLACK;
        }
    }
}

/* HiRes 컬러 (NTSC 근사): 한 줄을 560점 비트열로 만든다 (HiRes 비트 하나 = 2점, 비트 7이 서면 그 바이트를 1점 늦춤 =
 * 앞 바이트의 마지막 점이 한 점 더 이어짐). 점 i의 색 = 주변 4점(i-1 ~ i+2)을 색 반송파 위상(점 위치 & 3) 자리에 놓은 4비트 값 =
 * LoRes 색 번호. 그래서 $55/$2A = 보라·초록, $D5/$AA = 파랑·주황, 연속 점 = 흰색이 저절로 나오고, 경계 번짐도 실제 TV와 비슷하다. */
static void hires_dots(Apple2 *m, int y, uint8_t *dots)          /* dots[0..561]: 1 = 켜짐 (앞뒤 1점 여유) */
{
    uint16_t base = (uint16_t)(hires_base(y) + (disp_page2(m) ? 0x2000 : 0));
    memset(dots, 0, 564);
    int last = 0;
    for (int col = 0; col < 40; col++) {
        uint8_t b = m->ram[base + col];
        int d = 1 + col * 14, shift = b >> 7;
        if (shift) dots[d] = (uint8_t)last;                     /* 늦춘 바이트: 첫 점 자리에 앞 점이 이어짐 */
        for (int k = 0; k < 7; k++) {
            int on = (b >> k) & 1;
            dots[d + shift + k * 2] = (uint8_t)on;
            if (k * 2 + 1 + shift < 14) dots[d + shift + k * 2 + 1] = (uint8_t)on;
            last = on;
        }
    }
}

static void draw_hires(Apple2 *m, int y, uint8_t *o)
{
    uint8_t dots[564];
    hires_dots(m, y, dots);
    if (m->mono) { for (int i = 0; i < EMU_SCREEN_W; i++) o[i] = dots[i + 1] ? EC_WHITE : EC_BLACK; return; }
    for (int i = 0; i < EMU_SCREEN_W; i++) {
        int n = 0;
        for (int p = i - 1; p <= i + 2; p++)
            if (p >= 0 && p < EMU_SCREEN_W && dots[p + 1]) n |= 1 << (p & 3);
        o[i] = (uint8_t)n;
    }
}

void a2_video_line(Apple2 *m, int y)
{
    uint8_t *o = m->fb[y];
    int text = m->text || (m->mixed && y >= 160);
    int e = A2_IS_E(m);
    if (text) { if (e && m->col80) draw_text80(m, y, o); else draw_text40(m, y, o); }
    else if (e && m->col80 && m->dhires) { if (m->hires) draw_dhires(m, y, o); else draw_dlores(m, y, o); }
    else if (m->hires) draw_hires(m, y, o);
    else draw_lores(m, y, o);
}
