/* 만든이: KimTaeWoo
 * 도와준이: Lee.J.H */
/*
 * fe.c - X86APPLEII 공통 프런트엔드 (UEFI 전용 2.9.9, 화면 시험기 host/fehost.c도 씀, 설계서 §8)
 *
 * 기계 화면 그리기(4:3, 세로 정수배, 모니터 색·스캔라인), 상태 줄, 스캔 코드 → Apple II 글자, 단축키, 소리,
 * 디스크 교체·자동 저장. 메뉴(F11)·파일 고르기·설정 파일·조이스틱·속도·붙여넣기는 fe_menu.inc (0.5).
 *
 * 색: 8비트 화면은 DAC 0~15 = Apple II 16색(fe_palette_rgb), 240~255 = 장식 색 (옛 레거시 VGA용, 2.9.9부터 쓰지 않음).
 *     32비트 화면은 같은 표를 RGB로.
 */
#include "fe.h"
#include "font.h"
#include "../src/emucore.h"
#include "zipx.h"                   /* 2.9.2: zip 안의 디스크 (X86MSX 4.0.34 zipx.c) */
#include <string.h>

#define VERSION "2.9.10"

static FeDisplay D;
static FePlatform P;
static const EmuCore *core;
/* 0.6: 꽂은 Disk II 카드의 드라이브 수 (카드 x 2, 최대 4) */
static int ndrives(void) { int n = core && core->media_count ? core->media_count() : 2; return n > 4 ? 4 : n < 0 ? 0 : n; }
/* 0.7: 드라이브 d가 있음 (카드가 꽂혔고 그 드라이브 포트에 Disk II 드라이브가 연결됨) */
static int drive_ok(int d) { return d >= 0 && d < ndrives() && (!core->media_connected || core->media_connected(d)); }

/* ------------------------------------------------------------------ */
/* 색                                                                   */
/* ------------------------------------------------------------------ */
/* Apple II LoRes 16색 (IIgs 표준 팔레트 값) */
static const uint8_t a2_rgb[16][3] = {
    {0x00,0x00,0x00}, {0xDD,0x00,0x33}, {0x00,0x00,0x99}, {0xDD,0x22,0xDD},
    {0x00,0x77,0x22}, {0x55,0x55,0x55}, {0x22,0x22,0xFF}, {0x66,0xAA,0xFF},
    {0x88,0x55,0x00}, {0xFF,0x66,0x00}, {0xAA,0xAA,0xAA}, {0xFF,0x99,0x88},
    {0x11,0xDD,0x00}, {0xFF,0xFF,0x00}, {0x44,0xFF,0x99}, {0xFF,0xFF,0xFF},
};
/* 지금 쓰는 색 32개: 0~15 = 모니터 종류를 입힌 16색, 16~31 = 스캔라인용 어두운 색 (8비트 화면 DAC 0~31) */
static uint8_t cur_rgb[32][3];
const uint8_t *fe_palette_rgb(void) { return &cur_rgb[0][0]; }

/* 장식 색 (8비트 화면 DAC 224~255: 옛 레거시 VGA용, UEFI는 fe_ui_rgb의 RGB를 바로 씀).
 * 0~15 = 상태 줄·오류 화면용 옛 색 (12~14 = Apple 무지개 주황·보라·파랑), 16~31 = 메뉴 디자인 (X86MSX fe_ui.inc와 같은 자리, 색만 Apple 초록) */
enum { U_BG, U_BLACK, U_CARD, U_SEL, U_LINE, U_TEXT, U_DIM, U_ACCENT, U_GOOD, U_BAD, U_BLUE, U_HEAD, U_ORANGE, U_PURPLE, U_SKY, U_WHITE };
enum { C_BACK = 16, C_CARD, C_HEAD, C_ROWSEL, C_LINE, C_TEXT, C_MUTED, C_ACC, C_ACC2, C_OK, C_WARN, C_BAD, C_FIELD, C_SHADOW, C_CHIP, C_FAINT };
static const uint8_t ui_rgb[32][3] = {
    /* 2.4.4: 쓰지 않던 옛 칸 2·3·4·5·6·8·10·11 = 떠 있는 막대의 회색 계열 (fe_mouse.inc T_*) */
    { 11, 15, 23}, {  0,  0,  0}, { 38, 41, 46}, {122,128,136}, {136,142,150}, {168,173,180}, {222,226,231}, {251,191, 36},
    {156,236,124}, {248,113,113}, { 70, 75, 82}, { 94,100,108}, {245,130, 31}, {150, 61,151}, {  0,157,220}, {255,255,255},
    /* 16 바탕, 17 카드, 18 머리·줄무늬, 19 고른 줄, 20 선, 21 글자, 22 흐린 글자, 23 강조(Apple 초록), 24 강조(진함),
     * 25 좋음, 26 주의(노랑), 27 위험(빨강), 28 입력 칸, 29 그림자, 30 키 칩, 31 꺼진 글자 */
    { 10, 14, 12}, { 20, 27, 23}, { 27, 36, 31}, { 34, 54, 41}, { 45, 61, 51}, {232,240,234}, {138,156,145},
    { 97,187, 70}, { 44,118, 52}, {120,214,140}, {253,184, 39}, {226, 56, 62}, { 14, 20, 16}, {  4,  6,  5},
    { 40, 52, 45}, { 80, 96, 87},
};
const uint8_t *fe_ui_rgb(void) { return &ui_rgb[0][0]; }
#define UI_DAC 224
static uint32_t pal32[32], ui32[32];

/* 모니터: 0 컬러, 1 흑백, 2 녹색, 3 호박색 */
static int monitor, scanlines;
static uint32_t rgb32(uint32_t r, uint32_t g, uint32_t b) { return D.bgr ? (r << 16) | (g << 8) | b : (b << 16) | (g << 8) | r; }
static void make_palette(void)
{
    for (int i = 0; i < 16; i++) {
        uint32_t r = a2_rgb[i][0], g = a2_rgb[i][1], b = a2_rgb[i][2];
        if (monitor) {
            uint32_t l = (r * 30 + g * 59 + b * 11) / 100;
            if (monitor == 1) { r = g = b = l; }
            else if (monitor == 2) { r = l * 20 / 100; g = l; b = l * 30 / 100; }
            else { r = l; g = l * 70 / 100; b = 0; }
        }
        cur_rgb[i][0] = (uint8_t)r; cur_rgb[i][1] = (uint8_t)g; cur_rgb[i][2] = (uint8_t)b;
        cur_rgb[16 + i][0] = (uint8_t)(r * 55 / 100); cur_rgb[16 + i][1] = (uint8_t)(g * 55 / 100); cur_rgb[16 + i][2] = (uint8_t)(b * 55 / 100);
    }
    for (int i = 0; i < 32; i++) pal32[i] = rgb32(cur_rgb[i][0], cur_rgb[i][1], cur_rgb[i][2]);
    for (int i = 0; i < 32; i++) ui32[i] = rgb32(ui_rgb[i][0], ui_rgb[i][1], ui_rgb[i][2]);
}

/* ------------------------------------------------------------------ */
/* 그리기                                                               */
/* ------------------------------------------------------------------ */
static uint32_t dirty_y0 = 0xFFFFFFFFu, dirty_y1;
static inline void mark_dirty(uint32_t y, uint32_t h)
{
    if (y < dirty_y0) dirty_y0 = y;
    if (y + h > dirty_y1) dirty_y1 = y + h;
}
void fe_take_dirty(uint32_t *y0, uint32_t *y1)
{
    *y0 = dirty_y0 == 0xFFFFFFFFu ? 0 : dirty_y0;
    *y1 = dirty_y1 > D.h ? D.h : dirty_y1;
    dirty_y0 = 0xFFFFFFFFu; dirty_y1 = 0;
}

void fe_fill(uint32_t x, uint32_t y, uint32_t w, uint32_t h, uint8_t c)
{
    if (!D.fb || x >= D.w || y >= D.h) return;
    if (x + w > D.w) w = D.w - x;
    if (y + h > D.h) h = D.h - y;
    mark_dirty(y, h);
    for (uint32_t r = 0; r < h; r++) {
        uint8_t *row = D.fb + (uintptr_t)(y + r) * D.pitch;
        if (D.bpp == 1) memset(row + x, UI_DAC + (c & 31), w);
        else { uint32_t *p = (uint32_t *)row + x, v = ui32[c & 31]; for (uint32_t i = 0; i < w; i++) p[i] = v; }
    }
}

uint32_t utf8_next(const char **s)
{
    const uint8_t *p = (const uint8_t *)*s;
    uint32_t c = *p++;
    if (c >= 0xF0 && p[0] && p[1] && p[2]) { c = ((c & 7) << 18) | ((uint32_t)(p[0] & 63) << 12) | ((uint32_t)(p[1] & 63) << 6) | (p[2] & 63); p += 3; }
    else if (c >= 0xE0 && p[0] && p[1]) { c = ((c & 15) << 12) | ((uint32_t)(p[0] & 63) << 6) | (p[1] & 63); p += 2; }
    else if (c >= 0xC0 && p[0]) { c = ((c & 31) << 6) | (p[0] & 63); p += 1; }
    *s = (const char *)p;
    return c;
}

const FontGlyph *font_glyph(const UiFont *f, uint32_t cp)
{
    int lo = 0, hi = f->count - 1;
    while (lo <= hi) {
        int mid = (lo + hi) / 2;
        if (f->glyphs[mid].cp == cp) return &f->glyphs[mid];
        if (f->glyphs[mid].cp < cp) lo = mid + 1; else hi = mid - 1;
    }
    return 0;
}

/* 글자 하나 (bg 0xFF = 투명), sc배 크게. 그린 폭 반환 */
static uint32_t glyph_s(const UiFont *f, uint32_t sc, uint32_t x, uint32_t y, uint32_t cp, uint8_t fg, uint8_t bg, int draw)
{
    const FontGlyph *g = font_glyph(f, cp);
    if (!g) g = font_glyph(f, '?');
    if (!g) return 0;
    uint32_t w = g->adv * sc;
    if (!draw || !D.fb || x + w > D.w || y + (uint32_t)f->height * sc > D.h) return w;
    const uint8_t *b = f->bits + g->off;
    mark_dirty(y, (uint32_t)f->height * sc);
    for (int r = 0; r < f->height; r++) {
        const uint8_t *row = b + r * g->bpr;
        for (uint32_t sy = 0; sy < sc; sy++) {
            uint8_t *line = D.fb + (uintptr_t)(y + (uint32_t)r * sc + sy) * D.pitch;
            for (int c = 0; c < g->adv; c++) {
                int on = (row[c >> 3] & (0x80 >> (c & 7))) != 0;
                if (!on && bg == 0xFF) continue;
                uint8_t col = on ? fg : bg;
                for (uint32_t sx = 0; sx < sc; sx++) {
                    uint32_t px = x + (uint32_t)c * sc + sx;
                    if (D.bpp == 1) line[px] = UI_DAC + (col & 31); else ((uint32_t *)line)[px] = ui32[col & 31];
                }
            }
        }
    }
    return w;
}

/* 글줄 (sc배). max_w > 0이면 그 폭까지만 */
static uint32_t text_fs(const UiFont *f, uint32_t sc, uint32_t x, uint32_t y, const char *s, uint8_t fg, uint8_t bg, uint32_t max_w, int draw)
{
    uint32_t w = 0;
    while (*s) {
        uint32_t cp = utf8_next(&s), gw = glyph_s(f, sc, 0, 0, cp, 0, 0, 0);
        if (max_w && w + gw > max_w) break;
        glyph_s(f, sc, x + w, y, cp, fg, bg, draw);
        w += gw;
    }
    return w;
}
static uint32_t text_f(const UiFont *f, uint32_t x, uint32_t y, const char *s, uint8_t fg, uint8_t bg, int draw) { return text_fs(f, 1, x, y, s, fg, bg, 0, draw); }
uint32_t fe_text(uint32_t x, uint32_t y, const char *s, uint8_t fg, uint8_t bg) { return text_f(&font_small, x, y, s, fg, bg, 1); }

static void str_cpy(char *d, int max, const char *s) { int i = 0; for (; s && s[i] && i < max - 1; i++) d[i] = s[i]; d[i] = 0; }
static void str_cat(char *d, int max, const char *s) { int n = (int)strlen(d); str_cpy(d + n, max - n, s); }
static void num_cat(char *d, int max, int v)
{
    char t[12]; int n = 0;
    if (v < 0) { str_cat(d, max, "-"); v = -v; }
    do { t[n++] = (char)('0' + v % 10); v /= 10; } while (v && n < 11);
    char o[12]; int k = 0;
    while (n) o[k++] = t[--n];
    o[k] = 0;
    str_cat(d, max, o);
}

#include "icons.h"
#include "png.h"
#define NO_POINTER 1                /* 2.9.9: 마우스는 Apple II 안에서만 (PC 포인터 · 메뉴 누르기 · 오른쪽 단추 메뉴 없음, 사용자 요청) */
#include "fe_ui.inc"

void fe_fatal(const char *msg, const char *detail)
{
    if (!D.fb) for (;;) __asm__ volatile("hlt");
    fe_fill(0, 0, D.w, D.h, C_BACK);
    fe_fill(0, 0, D.w, 6, C_BAD);
    fe_text(32, 32, "X86APPLEII: fatal error", C_BAD, 0xFF);
    fe_text(32, 32 + 16 * 2, msg, C_TEXT, 0xFF);
    if (detail) fe_text(32, 32 + 16 * 3, detail, C_MUTED, 0xFF);
    if (P.flush) P.flush();
    for (;;) __asm__ volatile("hlt");
}

/* ------------------------------------------------------------------ */
/* 기계 화면 배치: 세로 정수배(192 x k), 가로 = 4:3                       */
/* ------------------------------------------------------------------ */
static uint32_t scr_x, scr_y, scr_w, scr_h, scr_k;
static int ov_on, ov_dirty;                 /* 2.4 떠 있는 막대 (fe_mouse.inc) */
static uint32_t ovt_h;
static uint32_t rp_x, rp_y, rp_w, rp_h;       /* 2.4.4 오른쪽 드라이브 판 */
static int rp_fixed;                        /* 1 = 드라이브 판이 화면 옆 여백 안, 0 = 화면 위에 떠서 */
static uint32_t sb_x, sb_y, sb_w, sb_h, si_x, si_y, si_w, si_h;   /* 2.4.5 늘 보이는 표시: 왼쪽 기종 배지, 오른쪽 아래 드라이브 아이콘 */
static int sb_over, si_over;                /* 화면 위에 겹침 (여백이 좁음) */
static uint16_t xmap[4096];
static uint8_t prev[EMU_SCREEN_H][EMU_SCREEN_W];
static uint8_t row_valid[EMU_SCREEN_H];
static const UiFont *SF = &font_small;      /* 상태 줄 글꼴 (화면이 크면 큰 글꼴) */                  /* 상태 줄 아래 기계 화면을 다시 그렸음 */

static uint32_t row_y[EMU_SCREEN_H + 1];      /* 2.4: 줄마다 화면 y (정수가 아닌 배율, X86MSX처럼 세로를 꽉 채움) */
static void layout(void)
{
    /* 2.4 풀화면 (X86MSX 3.0과 같은 방식): 위아래 2 mm(EDID, 없으면 화면 높이 1 %)만 비우고 세로를 꽉 채움, 4:3, 가로 가운데.
     * 메뉴 막대·도구 막대·드라이브 막대는 화면 위에 떠서 그림 */
    uint32_t margin = D.mm_h ? 2u * D.h / D.mm_h : D.h / 100;
    if (margin * 2 + EMU_SCREEN_H > D.h) margin = 0;
    scr_h = D.h - 2 * margin;
    if (scr_h < EMU_SCREEN_H) scr_h = D.h < EMU_SCREEN_H ? D.h : EMU_SCREEN_H;
    scr_w = scr_h * 4 / 3;
    if (scr_w > D.w) { scr_w = D.w; scr_h = scr_w * 3 / 4; }
    if (scr_w > 4096) { scr_w = 4096; scr_h = scr_w * 3 / 4; }
    scr_k = scr_h / EMU_SCREEN_H ? scr_h / EMU_SCREEN_H : 1;
    scr_x = ((D.w - scr_w) / 2) & ~3u;
    scr_y = (D.h - scr_h) / 2;
    for (int y = 0; y <= EMU_SCREEN_H; y++) row_y[y] = scr_y + (uint32_t)y * scr_h / EMU_SCREEN_H;
    for (uint32_t i = 0; i < scr_w; i++) xmap[i] = (uint16_t)(i * EMU_SCREEN_W / scr_w);
    memset(row_valid, 0, sizeof row_valid);
}

static void draw_row(int y, const uint8_t *src)
{
    uint32_t y0 = row_y[y], y1 = row_y[y + 1];
    for (uint32_t dy = y0; dy < y1 && dy < D.h; dy++) {
        uint8_t *line = D.fb + (uintptr_t)dy * D.pitch;
        uint8_t add = (scanlines && y1 - y0 >= 2 && dy == y1 - 1) ? 16 : 0;   /* 스캔라인: 마지막 줄을 어둡게 */
        if (D.bpp == 1) {
            uint8_t *p = line + scr_x;
            for (uint32_t i = 0; i < scr_w; i++) p[i] = (uint8_t)((src[xmap[i]] & 15) + add);
        } else {
            uint32_t *p = (uint32_t *)line + scr_x;
            const uint32_t *pl = pal32 + add;
            for (uint32_t i = 0; i < scr_w; i++) p[i] = pl[src[xmap[i]] & 15];
        }
    }
    mark_dirty(y0, y1 - y0);
    if (((ov_on & 1) && y0 < ovt_h) || ((ov_on & 2) && !rp_fixed && y1 > rp_y && y0 < rp_y + rp_h) ||
        ((ov_on & 4) && ((sb_over && y0 < sb_y + sb_h && y1 > sb_y) || (si_over && y1 > si_y && y0 < si_y + si_h)))) ov_dirty = 1;   /* 2.4: 떠 있는 막대를 덮었음 */
}

static void draw_screen(const uint8_t *fb)
{
    for (int y = 0; y < EMU_SCREEN_H; y++) {
        const uint8_t *src = fb + y * EMU_SCREEN_W;
        if (row_valid[y] && !memcmp(prev[y], src, EMU_SCREEN_W)) continue;
        memcpy(prev[y], src, EMU_SCREEN_W);
        row_valid[y] = 1;
        draw_row(y, src);
    }
}

/* ------------------------------------------------------------------ */
/* 플랫폼이 알려 주는 상태 (정보 창에 보임)                               */
/* ------------------------------------------------------------------ */
static char wc_status[32] = "WC: ?", snd_status[32] = "snd: off", usb_status[32];
static int measured_speed = 100, measured_busy;

void fe_set_status_text(const char *wc, const char *snd) { str_cpy(wc_status, sizeof wc_status, wc); str_cpy(snd_status, sizeof snd_status, snd); }
void fe_set_usb_text(const char *usb) { str_cpy(usb_status, sizeof usb_status, usb); }

static uint32_t now_ms(void) { return P.ms ? P.ms() : 0; }

static int volume = 70, muted, caps = 1;
static char msg[96];                        /* 마지막 알림 (0.6.2: 화면 아래 상태 줄을 없앰. 정보 창에 보임) */

/* ------------------------------------------------------------------ */
/* 키: 스캔 코드 세트 1 → Apple II 글자                                   */
/* ------------------------------------------------------------------ */
static volatile uint8_t kq[256];
static volatile uint8_t kq_head, kq_tail;
void fe_push_key(uint8_t c)
{
    uint8_t h = kq_head;
    if ((uint8_t)(h + 1) == kq_tail) return;                    /* 가득 참: 버림 */
    kq[h] = c;
    kq_head = (uint8_t)(h + 1);
}

static const char key_lo[0x3A] = {
    0, 27, '1','2','3','4','5','6','7','8','9','0','-','=', 8, 9,
    'q','w','e','r','t','y','u','i','o','p','[',']', 13, 0, 'a','s',
    'd','f','g','h','j','k','l',';','\'','`', 0, '\\','z','x','c','v',
    'b','n','m',',','.','/', 0, '*', 0, ' ',
};
static const char key_hi[0x3A] = {
    0, 27, '!','@','#','$','%','^','&','*','(',')','_','+', 8, 9,
    'Q','W','E','R','T','Y','U','I','O','P','{','}', 13, 0, 'A','S',
    'D','F','G','H','J','K','L',':','"','~', 0, '|','Z','X','C','V',
    'B','N','M','<','>','?', 0, '*', 0, ' ',
};
static const char keypad[13] = { '7','8','9','-','4','5','6','+','1','2','3','0','.' };   /* 0x47 ~ 0x53 */

static int e0, e1_skip, lshift, rshift, lctrl, rctrl, lalt, ralt;
#define KDIAG_N 64
static uint8_t kdiag[KDIAG_N]; static unsigned kdiag_n;
static int kit_mdx, kit_mdy, kit_mdz, kit_mb, kit_mx, kit_my, kit_tone;   /* 2.9.3 진단 키트: 마우스 마지막 값·누적, 시험음 남은 프레임 */
static uint32_t kit_mev;    /* 2.8.1 키 진단 (정보 창 · 2.8.2 진단 파일): 마지막으로 받은 스캔 코드 */

/* ------------------------------------------------------------------ */
/* 디스크 (0.4): \DISKS 폴더의 이미지를 F3/F4로 차례로 넣고, 바뀐 내용은 모터가 멈추고 2초 뒤 USB에 다시 씀 */
/* ------------------------------------------------------------------ */
#define DISK_DIR "0:\\DISKS"
#define MEDIA_MAX 524288u                 /* 1.0: WOZ는 트랙이 길면 256 KB를 넘음 */
static uint8_t mbuf[MEDIA_MAX];
static FeDirEntry dlist[256];
static int dcount = -1;
#define NDRV 4                              /* 0.6: 디스크 카드 2장 x 드라이브 2대 */
static char dpath[NDRV][512];
static int didx[NDRV] = { -1, -1, -1, -1 };
static int wp[NDRV];                        /* 드라이브 쓰기 금지 (fe_menu.inc 설정) */
static uint32_t idle_since[NDRV];
static char ini_disk[NDRV][512];            /* 설정 파일의 디스크 경로 (드라이브가 빠져 있어도 남김) */
/* 0.9 하드 디스크 카드 1·2번 */
#define NHDD 2
#define HDD_DIR "0:\\HARDDISK"
static char hpath[NHDD][512], ini_hdd[NHDD][512];
static int hwp[NHDD];
static uint32_t hoff[NHDD];                 /* 데이터 시작 (바이트, .2mg 머리 뒤) */
static uint32_t hidle[NHDD];
static int hdirty[NHDD];
static void toast(const char *title, const char *sub);       /* 0.8: 모든 알림은 화면 가운데 카드로 (fe_state.inc) */
static void show_msg(const char *m)
{
    if (m[0] == 'D' && m[1] >= '1' && m[1] <= '4' && (m[2] == ' ' || m[2] == ':')) {   /* "D1: …" → 제목 "드라이브 1" */
        char t[24] = "드라이브 1";
        t[sizeof "드라이브 " - 1] = m[1];
        const char *r = m + 2;
        while (*r == ':' || *r == ' ') r++;
        toast(t, r);
        return;
    }
    toast(m, 0);
}

static int is_disk_name(const char *n)
{
    static const char *const ext[] = { ".dsk", ".do", ".po", ".nib", ".woz", ".zip", 0 };   /* 2.9.2: .zip = 안의 디스크 이미지 */
    int len = (int)strlen(n);
    for (int i = 0; ext[i]; i++) {
        int k = (int)strlen(ext[i]);
        if (len <= k) continue;
        int ok = 1;
        for (int j = 0; j < k && ok; j++) { char c = n[len - k + j]; if (c >= 'A' && c <= 'Z') c += 32; ok = c == ext[i][j]; }
        if (ok) return 1;
    }
    return 0;
}

static int lower_ch(int c) { return c >= 'A' && c <= 'Z' ? c + 32 : c; }
static int is_test_disk(const FeDirEntry *e) { const char *n = e->key[0] ? e->key : e->name, *t = "x86a2test.dsk"; while (*t && lower_ch(*n) == *t) { n++; t++; } return !*t && !*n; }
static int disk_before(const FeDirEntry *a, const FeDirEntry *b)
{
    int ta = is_test_disk(a), tb = is_test_disk(b);
    if (ta != tb) return tb;
    const char *x = a->key[0] ? a->key : a->name, *y = b->key[0] ? b->key : b->name;
    while (*x && lower_ch(*x) == lower_ch(*y)) { x++; y++; }
    return lower_ch(*x) < lower_ch(*y);
}

static void disk_scan(void)
{
    int n = P.list_dir ? P.list_dir(DISK_DIR, dlist, 256) : -1, k = 0;
    for (int i = 0; i < n; i++) {
        const char *nm = dlist[i].key[0] ? dlist[i].key : dlist[i].name;
        if (!dlist[i].is_dir && is_disk_name(nm)) dlist[k++] = dlist[i];
    }
    dcount = n < 0 ? 0 : k;
    /* 이름순으로, 시험 디스크(X86A2TEST.DSK)는 맨 뒤 → 켤 때 사용자 디스크가 먼저 들어감 */
    for (int i = 1; i < dcount; i++) {
        FeDirEntry t = dlist[i];
        int j = i;
        while (j > 0 && disk_before(&t, &dlist[j - 1])) { dlist[j] = dlist[j - 1]; j--; }
        dlist[j] = t;
    }
}

static int is_zip(const char *p) { int n = (int)strlen(p); return n > 4 && p[n - 4] == '.' && (p[n - 3] | 32) == 'z' && (p[n - 2] | 32) == 'i' && (p[n - 1] | 32) == 'p'; }
#define ZIP_EXTS "dsk|do|po|nib|woz"
static uint8_t zbuf[MEDIA_MAX * 2];                         /* 2.9.2: zip 파일 (1 MB까지) */
static int dz_idx[8], dz_total[8], dz_want = -1;            /* 드라이브마다 zip 안의 몇 번째 디스크 / 모두 몇 장 */
static void disk_save(int d)
{
    if (is_zip(dpath[d])) return;                               /* 2.9.2: zip에서 꺼낸 디스크는 저장하지 않음 (X86MSX 4.0.34와 같음) */
    if (!core->media_dirty || !core->media_dirty(d) || !dpath[d][0]) return;
    int n = core->media_save(d, mbuf, MEDIA_MAX);
    char t[96] = "D1 ";
    t[1] = (char)('1' + d);
    if (n <= 0) { str_cat(t, sizeof t, "저장 실패: 섹터를 읽을 수 없음"); show_msg(t); return; }
    if (!P.write_file || P.write_file(dpath[d], mbuf, (uint32_t)n)) { str_cat(t, sizeof t, "USB 쓰기 실패"); show_msg(t); return; }
    if (P.flush) { }
    str_cat(t, sizeof t, "저장함");
    show_msg(t);
}

static void disk_eject(int d)
{
    if (!core->media_eject) return;
    disk_save(d);
    core->media_eject(d);
    dpath[d][0] = 0;
    ini_disk[d][0] = 0;                                         /* 0.8: 꺼낸 디스크는 다시 켜도 비어 있게 */
    char t[16] = "D1 꺼냄";
    t[1] = (char)('1' + d);
    show_msg(t);
}

static int disk_next_set(int d);
static void disk_next(int d)
{
    if (!core->media_insert) return;
    char t[128] = "D1: ";
    t[1] = (char)('1' + d);
    if (!drive_ok(d)) { str_cat(t, sizeof t, "이 드라이브가 연결되어 있지 않음 (기기 구성)"); show_msg(t); return; }
    if (disk_next_set(d)) return;                               /* 2.7.8: 같은 게임의 다음 면·장, 아니면 같은 폴더의 다음 파일 */
    disk_scan();
    if (dcount <= 0) { str_cat(t, sizeof t, "\\DISKS 폴더에 디스크 이미지가 없음"); show_msg(t); return; }
    disk_save(d);
    didx[d] = (didx[d] + 1) % dcount;
    const char *nm = dlist[didx[d]].key[0] ? dlist[didx[d]].key : dlist[didx[d]].name;
    char path[512] = DISK_DIR "\\";
    str_cat(path, sizeof path, nm);
    uint32_t sz = 0;
    if (!P.read_file || P.read_file(path, mbuf, MEDIA_MAX, &sz) || sz > MEDIA_MAX) { str_cat(t, sizeof t, "읽기 실패 "); str_cat(t, sizeof t, nm); show_msg(t); return; }
    int r = core->media_insert(d, mbuf, sz, nm, wp[d]);
    if (r == -2) { str_cat(t, sizeof t, "Disk II ROM(\\SystemROMS\\DISK2.ROM)이 없음"); show_msg(t); return; }
    if (r == -4) { str_cat(t, sizeof t, "WOZ 트랙이 너무 많거나 김 "); str_cat(t, sizeof t, nm); show_msg(t); return; }
    if (r) { str_cat(t, sizeof t, "모르는 형식·크기 "); str_cat(t, sizeof t, nm); show_msg(t); return; }
    str_cpy(dpath[d], sizeof dpath[d], path);
    str_cat(t, sizeof t, nm);
    show_msg(t);
}

/* 바뀐 디스크: 그 드라이브가 2초 동안 안 돌면 저장 */
static void disk_autosave(void)
{
    uint32_t leds = core->leds ? core->leds() : 0, now = now_ms();
    for (int d = 0; d < ndrives(); d++) {
        if (leds & (1u << d)) { idle_since[d] = now; continue; }
        if (core->media_dirty && core->media_dirty(d) && now - idle_since[d] > 2000) disk_save(d);
    }
}

/* 1.1 기종: 폴더 \INI\<id>, 상태 \STATES\<id>. 코어는 폴더 이름 끝으로 기종을 정함 (src/apple2.c model_of) */
typedef struct { const char *id, *name, *cpu, *mem, *rom; } MachDef;
static const MachDef machs[] = {
    { "APPLE2P",  "Apple ][+",          "6502 1.02 MHz",  "48K",  "\\SystemROMS\\APPLE2P.ROM 또는 341-0011~0020 칩 6개 (없으면 내장 대체 ROM)" },
    { "APPLE2E",  "Apple //e",          "6502 1.02 MHz",  "128K", "\\SystemROMS\\342-0135-A.bin + 342-0134-A.bin, 글자 342-0133-A.bin (또는 APPLE2E.ROM)" },
    { "APPLE2EE", "Apple //e Enhanced", "65C02 1.02 MHz", "128K", "\\SystemROMS\\342-0304-A.bin + 342-0303-A.bin, 글자 342-0265-A.bin (또는 APPLE2EE.ROM)" },
    { "APPLE2C",  "Apple //c",          "65C02 1.02 MHz", "128K", "\\SystemROMS\\APPLE2C.ROM · APPLE2CO.ROM 등 (ROM 255 / 0 / 3 / 4, 내용으로 판을 알아냄)" },
    { "APPLE2",   "Apple ][",           "6502 1.02 MHz",  "48K",  "\\SystemROMS\\341-0001~0003 + 341-0004(처음 모니터) / 341-0020(자동 시작), 또는 APPLE2.ROM 12 KB" },
};
#define NMACH ((int)(sizeof machs / sizeof machs[0]))
static int mach_sel;
static char mdir[48], mset[64];
#define MACHINE_DIR mdir
static const MachDef *mach(void) { return &machs[mach_sel]; }
static int is_iic(void) { return !strcmp(mach()->id, "APPLE2C"); }   /* 2.0 */
static int is_efam(void) { return mach_sel >= 1 && mach_sel <= 3; }    /* 2.1: //e·Enhanced //e·//c (소문자, LC 본체) */
static int is_ii(void) { return !strcmp(mach()->id, "APPLE2"); }       /* 2.1: 처음 Apple ][ (자동 시작 없음) */
#define II_BOOT_HINT "자동 부팅이 없어요: 6 Ctrl+P, Enter로 디스크 부팅"
#define EMPTY_HINT "드라이브 1이 비어 있어 디스크를 기다림: F3 디스크 넣기, F12(리셋) = BASIC"   /* 2.2.1 //e·//c */
static int ii_no_auto(void) { return is_ii() && core && core->rom_var && core->rom_var() == 0; }   /* 2.2: ][의 처음 모니터 판만 */
static void mach_paths(void)
{
    str_cpy(mdir, sizeof mdir, "0:\\INI\\"); str_cat(mdir, sizeof mdir, mach()->id);
    str_cpy(mset, sizeof mset, mdir); str_cat(mset, sizeof mset, "\\settings.ini");
}
static int mach_of_id(const char *v) { for (int i = 0; i < NMACH; i++) if (!strcmp(v, machs[i].id)) return i; return 0; }
/* 기종 설정을 읽을 폴더: \INI\<id>\machine.ini. ][+는 0.6.0의 \MACHINES\APPLE2P도 읽음 */
static const char *machine_dir(void)
{
    static uint8_t probe[16];
    uint32_t sz = 0;
    char p[80];
    str_cpy(p, sizeof p, mdir); str_cat(p, sizeof p, "\\machine.ini");
    if (P.read_file && !P.read_file(p, probe, sizeof probe, &sz)) return mdir;
    if (!mach_sel && P.read_file && !P.read_file("0:\\MACHINES\\APPLE2P\\machine.ini", probe, sizeof probe, &sz)) return "0:\\MACHINES\\APPLE2P";
    return mdir;
}
static int plat_read_cb(const char *path, uint8_t *buf, uint32_t max, uint32_t *size);
/* 2.4 마우스 (fe_mouse.inc): 창이 그릴 때 남기는 누를 자리 */
static char mouse_nm[32];                   /* 마우스 이름 (fe_mouse.inc) */
static int mouse_n;
static uint32_t diag_gaps, diag_gap_max, diag_moves, diag_frame_max, diag_fjump, diag_fjump_max, diag_save_ms;   /* 2.9.7: 튐(화면 쪽)·진단 파일 저장 시간 */   /* 2.7.6 마우스 끊김 진단 (정보 창) */
static int ms_b;                            /* 조이스틱 "마우스" 단추 (fe_mouse.inc가 잡았을 때) */
static uint32_t chg_lx, chg_ly, chg_lw, chg_rh; static int chg_vis;           /* 파일 고르기 줄 (draw_chooser) */
static uint32_t pcg_tab_x[3], pcg_tab_w[3], pcg_tab_y, pcg_tab_h;             /* 기기 구성 탭 (draw_pc_tabs) */
static uint32_t pcg_row_x, pcg_row_y, pcg_row_w, pcg_row_h; static int pcg_row_n;   /* CPU · ROM 판 줄 */
static uint32_t pcg_port_y[24], pcg_port_x, pcg_port_w, pcg_port_h; static int pcg_port_i[24], pcg_port_n;   /* 슬롯카드변경: 포트 줄 */
static uint32_t pcg_lib_x, pcg_lib_y, pcg_lib_w, pcg_lib_h; static int pcg_lib_top, pcg_lib_n;              /* 라이브러리 줄 */
static void ov_show(void);
#include "fe_keys.inc"
#include "fe_menu.inc"
#include "fe_state.inc"
#include "fe_mouse.inc"
#include "fe_keyed.inc"
#include "fe_grow.inc"
#include "fe_swap.inc"
#include "fe_diag.inc"
#include "fe_kit.inc"

static void hotkey_reset(int cold)
{
    if (core) core->reset(cold);
}

/* 2.6.0: 단축키 동작 (키는 fe_keys.inc 표에서, 단축키 바꾸기 창에서 바꿈) */
static void hk_do(int act)
{
    switch (act) {
    case HK_DISKPOP: ov_show(); pop_disks(); return;
    case HK_SPEED: act_speed(speed_sel + 1); break;
    case HK_KIT: menu_open = 1; pop_mode = 1; depth = 0; bar_sel = 0; kit_open(); menu_redraw_full(); return;   /* 2.9.3 진단 키트 */
    case HK_D1INS: case HK_D2INS: case HK_H1INS: case HK_H2INS: {   /* 2.8.6: 넣을 디스크 창 (Esc = 모두 닫기) */
        int hd = act >= HK_H1INS, n = hd ? act - HK_H1INS : act - HK_D1INS;
        if (hd ? n >= hdd_n() : !drive_ok(n)) { toast(hd ? "하드 디스크 카드가 없음" : "그 드라이브가 없음", "구성 → 기기 구성에서 카드를 꽂을 수 있어요"); return; }
        menu_open = 1; pop_mode = 1; depth = 0; bar_sel = 0;
        ch_start(hd ? CH_HDD0 + n : n);
        menu_redraw_full();
        return; }
    case HK_D1NEXT: disk_next(0); settings_save(); break;
    case HK_D1EJECT: disk_eject(0); settings_save(); break;
    case HK_D2NEXT: disk_next(1); settings_save(); break;
    case HK_D2EJECT: disk_eject(1); settings_save(); break;
    case HK_MONITOR: act_monitor_next(); break;
    case HK_SCAN: act_scan(); break;
    case HK_INDIC: st_on = !st_on; settings_save(); { char t[48]; str_cpy(t, sizeof t, hk_label(HK_INDIC)); str_cat(t, sizeof t, "으로 다시 켬");
        toast(st_on ? "표시 켬" : "표시 끔", st_on ? "기종 배지 · 드라이브 아이콘" : t); } return;
    case HK_QLOAD: do_quick_load(); break;
    case HK_SLOAD: menu_open = 1; bar_sel = 0; depth = 0; st_open(); menu_redraw_full(); return;
    case HK_QSAVE: do_quick_save(); break;
    case HK_SSAVE: do_state_save(); break;
    case HK_MUTE: muted = !muted; settings_save(); break;
    case HK_JOY: act_joy_next(); break;
    case HK_RESET: case HK_RESET2: hotkey_reset(0); break;
    case HK_POWER: hotkey_reset(1); break;
    case HK_PAUSE: act_pause(); return;
    case HK_SHOT: do_screenshot(); return;
    case HK_VOLUP: case HK_VOLDN:
        volume += act == HK_VOLUP ? 10 : -10;
        if (volume < 0) volume = 0;
        if (volume > 100) volume = 100;
        break;
    default: return;
    }
    ov_show();                                                  /* 단축키: 막대를 잠깐 보임 */
}
static int hk_mods_now(void) { return ((lshift || rshift) ? HK_SHIFT : 0) | ((lctrl || rctrl) ? HK_CTRL : 0) | ((lalt || ralt) ? HK_ALT : 0); }

static void key_byte(uint8_t c)
{
    kdiag[kdiag_n++ % KDIAG_N] = c;
    if (e1_skip) { e1_skip--; return; }                         /* Pause: E1 1D 45 E1 9D C5 */
    if (c == 0xE1) {                                            /* 2.4 Pause (2.6.0: 바꿀 수 있음) */
        e1_skip = 5;
        if (menu_open && dialog == 7) { keyed_key(0x45, 1); return; }
        if (menu_open && dialog == 9) { menu_dirty = 1; return; }  /* 2.9.3 진단 키트: 기록만 */
        int a = hk_find(HK_PAUSE_KEY, hk_mods_now());
        if (a == HK_MENU) menu_key(MK_TOGGLE, 0);
        else if (!menu_open && a) hk_do(a);
        return;
    }
    if (c == 0xE0) { e0 = 1; return; }
    int ext = e0; e0 = 0;
    int up = c & 0x80, k = c & 0x7F;
    int ctrl, shift = lshift || rshift;

    switch (k) {                                                /* 수식 키 */
    case 0x2A: if (!ext) lshift = !up; return;
    case 0x36: rshift = !up; return;
    case 0x1D: if (ext) rctrl = !up; else lctrl = !up; if (!NO_POINTER && !up && m_capture && (lalt || ralt)) capture_set(0); return;
    case 0x38:
        if (ext) ralt = !up; else lalt = !up;
        if (!NO_POINTER && !up && m_capture && (lctrl || rctrl)) capture_set(0);   /* 2.4 Ctrl+Alt = 마우스 놓기 (2.9.9: 없음) */
        if (core) core->special(ext ? EMU_SP_SOLID_APPLE : EMU_SP_OPEN_APPLE, !up);
        return;
    }
    static uint8_t key_held[256];                               /* 2.9.4: 지금 눌려 있는 키 — 뗌 없이 또 오는 눌림 = 키보드 자동 반복 */
    int kc = k | (ext ? 0x80 : 0), rep = 0;
    if (up) key_held[kc] = 0; else { rep = key_held[kc]; key_held[kc] = 1; }
    if (menu_open && dialog == 9) { kit_key(k, ext, up); return; }  /* 2.9.3 진단 키트: 모든 키 (뗌 포함) */
    if (!ext && !menu_open && keypad_joy(k, up)) return;        /* 조이스틱 모드 1: 키패드 = 조이스틱 */
    if (up) { if (core && core->key_up && !menu_open) core->key_up(); return; }
    ctrl = lctrl || rctrl;
    if (menu_open && dialog == 7) { keyed_key(k, ext); return; }    /* 2.6.0 단축키 바꾸기: 모든 키를 먼저 */
    if (ctrl && (lalt || ralt) && (k == 0x53)) { diag_save("Ctrl+Alt+Del 직전"); if (P.reboot) P.reboot(); return; }   /* Ctrl+Alt+Del (고정) */
    int hcode = (k == 0x54 && !ext) ? 0xB7 : (k | (ext ? 0x80 : 0)), hmods = hk_mods_now();
    if (k == 0x54 && !ext) hmods &= ~HK_ALT;                    /* Alt+PrtScr(SysRq) = PrtScr */
    int act = hk_find(hcode, hmods);
    if (!act && hmods && ke_alone_ok(hcode) && !menu_open) {    /* 2.8.1: Ctrl·Alt·Shift가 눌린 채로 남은 것처럼 보이면 (노트북 터치패드 · Fn 키) */
        act = hk_find(hcode, 0);                                /*   F 키 · Pause · PrtScr는 수식 없이 한 번 더 찾음 */
        if (act) { lshift = rshift = lctrl = rctrl = lalt = ralt = 0; shift = 0; }
    }
    if (act == HK_MENU) { menu_key(MK_TOGGLE, 0); return; }    /* F11 메뉴 (바꿀 수 있음) */
    if (menu_key(k, ext)) return;                               /* 메뉴가 열렸으면 모든 키 */
    if (act) { hk_do(act); return; }                            /* 2.6.0 단축키 표 */

    if (k == 0x3A && !ext) { caps = !caps; return; }                 /* Caps Lock */

    int a = -1;
    if (ext) {
        switch (k) {
        case 0x4B: a = 0x08; break;                             /* ← */
        case 0x4D: a = 0x15; break;                             /* → */
        case 0x48: a = 0x0B; break;                             /* ↑ (IIe) */
        case 0x50: a = 0x0A; break;                             /* ↓ (IIe) */
        case 0x1C: a = 0x0D; break;                             /* 키패드 Enter */
        case 0x53: a = 0x7F; break;                             /* Delete */
        case 0x35: a = '/'; break;                              /* 키패드 / */
        }
    } else if (k < 0x3A) {
        char ch = shift ? key_hi[k] : key_lo[k];
        if (ch) {
            a = (uint8_t)ch;
            if (caps && a >= 'a' && a <= 'z') a -= 32;
            else if (caps && shift && a >= 'A' && a <= 'Z') a += 32;
        }
    } else if (k >= 0x47 && k <= 0x53) a = (uint8_t)keypad[k - 0x47];
    if (a < 0) return;
    if (ctrl) {
        if (a >= '@' && a <= '_') a &= 0x1F;
        else if (a >= 'a' && a <= 'z') a &= 0x1F;
    }
    if (core) core->key(a | (rep ? EMU_KEY_REPEAT : 0));        /* 2.9.4 */
}

/* ------------------------------------------------------------------ */
/* 시작과 프레임                                                        */
/* ------------------------------------------------------------------ */
void fe_init(const FeDisplay *d, const FePlatform *p)
{
    D = *d;
    P = *p;
    make_palette();
    if (P.set_palette) P.set_palette();
    if (D.h >= 720) SF = &font_large;
    ui_scale();
    if (D.fb) fe_fill(0, 0, D.w, D.h, U_BLACK);
    layout();
}

static int plat_read_cb(const char *path, uint8_t *buf, uint32_t max, uint32_t *size)
{
    return P.read_file ? P.read_file(path, buf, max, size) : -1;
}

void fe_start(void)
{
    char err[320] = "";
    core = &core_apple2;
    settings_load();                                            /* 1.1: 먼저 설정 (기종) */
    if (core_load(err, sizeof err)) {
        if (!mach_sel) fe_fatal("Machine setup failed:", err);
        char e2[320]; str_cpy(e2, sizeof e2, err);            /* IIe·IIc ROM이 없으면 ][+로 */
        const char *was = mach()->name;
        mach_sel = 0; mach_paths(); settings_load();
        mach_sel = 0; mach_paths();                             /* 2.2.1: 설정 파일의 Machine= 줄이 다시 //e·//c로 돌려놓던 문제 (ROM이 없으면 멈춰 버림) */
        if (core_load(err, sizeof err)) fe_fatal("Machine setup failed:", err);
        char t[64]; str_cpy(t, sizeof t, was); str_cat(t, sizeof t, "로 켤 수 없어 Apple ][+로 켰음");
        toast(t, e2);
    }
    if (core->set_clock && P.now) core->set_clock(P.now);       /* 1.0 시계 카드 = PC 시계 */
    icons_load();
    ports_load();
    apply_all();
    /* 디스크: 설정 파일의 마지막 디스크, 없으면 \DISKS 이름순 첫 이미지를 드라이브 1에 → 그 디스크로 부팅 */
    for (int d = 0; d < ndrives(); d++) if (ini_disk[d][0] && core->media_insert && drive_ok(d)) disk_insert_path(d, ini_disk[d]);
    for (int u = 0; u < hdd_n(); u++) if (ini_hdd[u][0]) hdd_insert_path(u, ini_hdd[u]);   /* 0.9 하드 디스크 */
    disk_scan();
    if (!mach_set_found && !dpath[0][0] && dcount > 0 && core->media_insert) disk_next(0);   /* 처음 켤 때만 DISKS 첫 디스크 */
    settings_save();
    core->reset(1);
    ov_show();                                                  /* 2.4: 켤 때 막대를 3초 */
    if (ii_no_auto()) toast("Apple ][", II_BOOT_HINT);
    else if (is_efam() && !disk_in(0)) toast(mach()->name, EMPTY_HINT);               /* 2.1: 처음 Apple ][는 모니터(*)로 켜짐 */
    side_draw(1);
}

int fe_speed_pct(void)
{
    static const int pct[4] = { 100, 200, 400, 0 };
    if (menu_open || !core) return 100;
    if (disk_turbo && (core->media_busy ? core->media_busy() : core->leds && core->leds())) return 0;   /* 0.8.1: 디스크를 읽고 쓰는 동안만 최대 속도 (모터가 멈추길 기다리는 1초는 1배) */
    return pct[speed_sel & 3];
}
uint32_t fe_frame_ns(void) { return core ? core->frame_ns : 16688154u; }

void fe_frame(void)
{
    if (P.hp_state) {                                           /* 2.9.1 (X86MSX 4.0.34): 이어폰 꽂음/뺌 알림. 스피커 끄고 켜기는 hda.c가 함 */
        static int hp_last = -1;
        int h = P.hp_state();
        if (h >= 0) {
            if (hp_last >= 0 && h != hp_last) toast(h ? "이어폰을 꽂았습니다" : "이어폰을 뺐습니다", h ? "스피커는 끄고 이어폰으로" : "스피커로 다시");
            hp_last = h;
        }
    }
    ptr_restore();                                              /* 2.4: 지난 프레임의 포인터 자리를 되돌리고 */
    while (kq_tail != kq_head) {
        uint8_t c = kq[kq_tail];
        kq_tail = (uint8_t)(kq_tail + 1);
        key_byte(c);
    }
    if (!core) return;
    if (P.mouse_use) P.mouse_use(m_usb, m_tp);                  /* 2.9.3 마우스 설정을 플랫폼에 */
    mouse_frame();
    if (!NO_POINTER && cap_mode == 2 && !cap_auto_done && !menu_open && mouse_n && machine_mouse()) { cap_auto_done = 1; capture_set(1); }   /* 2.9.3 Apple 마우스: 켜자마자 */
    diag_auto();                                                /* 2.8.2 진단 파일 자동 저장 */
    static int16_t snd[2048];
    if (menu_open || paused) {                                  /* 메뉴·멈춤: 기계는 멈추고 소리는 무음 */
        int tone = menu_open && dialog == 9 && kit_audio(snd, 801);   /* 2.9.3 진단 키트 시험음 */
        if (!tone) memset(snd, 0, 801 * sizeof snd[0]);
        if (P.audio) P.audio(snd, 801, tone ? (volume < 50 ? 50 : volume) : volume, !tone);
        if (menu_open && dialog == 9) { static int kf; if (++kf % 6 == 0) menu_dirty = 1; }   /* 진단 키트는 0.1초마다 다시 그림 */
        if (menu_open) menu_draw_if_needed();
        else { ov_tick(); toast_tick(); }
        if (ptr_wanted()) ptr_draw();
        return;
    }
    joy_frame();
    printer_frame();
    paste_feed();
    core->run_frame();
    int n = core->audio(snd, 2048);
    if (P.audio && n > 0) P.audio(snd, n, volume, muted || fe_speed_pct() != 100);
    draw_screen(core->frame());
    disk_autosave();
    hdd_autoflush();
    ov_tick();
    toast_tick();
    if (ptr_wanted()) ptr_draw();                               /* 이번 프레임 그림 위에 */
}

/* 플랫폼이 1초마다 잰 실제 속도. 메뉴가 열려 있던 1초는 버림 (그동안 기계가 멈춰 있음) */
void fe_set_speed(int sp, int busy) { static int skip; if (menu_open) { skip = 1; return; } if (skip) { skip = 0; return; } measured_speed = sp; measured_busy = busy; }
