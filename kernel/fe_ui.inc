/* 만든이: KimTaeWoo
 * 도와준이: Lee.J.H */
/* fe_ui.inc - 메뉴·창 공통 디자인 (0.5.1, X86MSX 3.0 fe_ui.inc와 같은 틀, 색만 Apple 초록)
 *
 *   카드: 어두운 바탕 위의 둥근 카드 + 그림자. 머리(왼쪽 Apple 여섯 색 띠 + 제목 + 작은 부제, 오른쪽 상태 칩)
 *   줄: 고른 줄은 진한 초록 + 왼쪽 강조 띠. 목록은 줄무늬, 오른쪽 스크롤 막대
 *   아래: 명령 줄 — 키 칩 [Enter] 고르기  [Esc] 닫기 … (문자열 "키 설명  키 설명"을 두 칸 빈칸으로 나눔)
 * fe.c 안에 포함되어 그 정적 함수(fe_fill, text_fs …)를 쓴다. 색은 fe.c의 C_* (16~31). */

static const UiFont *F = &font_large;       /* 메뉴 글꼴 */
static uint32_t S = 1;                      /* 메뉴 배율 (화면 높이 1000 이상이면 2) */
static uint32_t LH = 21;                    /* 메뉴 글줄 높이 */
static const UiFont *MSF = &font_small;     /* 메뉴 작은 글꼴 (배율 1) */
static uint32_t SLH = 16;

static void ui_scale(void)
{
    if (D.h >= 1000) { F = &font_small; S = 2; MSF = &font_large; }
    else if (D.h >= 600) { F = &font_large; S = 1; MSF = &font_small; }
    else { F = &font_small; S = 1; MSF = &font_small; }
    LH = (uint32_t)F->height * S;
    SLH = (uint32_t)MSF->height;
}

static uint32_t text_w(const char *s) { return text_fs(F, S, 0, 0, s, 0, 0, 0, 0); }
static uint32_t text_clip(uint32_t x, uint32_t y, const char *s, uint8_t fg, uint8_t bg, uint32_t max_w) { return text_fs(F, S, x, y, s, fg, bg, max_w, 1); }
static uint32_t ui_sw(const char *s) { return text_fs(MSF, 1, 0, 0, s, 0, 0, 0, 0); }
static uint32_t small_text(uint32_t x, uint32_t y, const char *s, uint8_t fg, uint32_t max_w) { return text_fs(MSF, 1, x, y, s, fg, 0xFF, max_w, 1); }

/* 폭 max_w 안에. 넘치면 들어가는 만큼 + "..." */
static uint32_t ell_f(const UiFont *f, uint32_t sc, uint32_t x, uint32_t y, const char *s, uint8_t fg, uint32_t max_w)
{
    uint32_t w = text_fs(f, sc, 0, 0, s, 0, 0, 0, 0);
    if (w <= max_w) return text_fs(f, sc, x, y, s, fg, 0xFF, 0, 1);
    uint32_t dw = text_fs(f, sc, 0, 0, "...", 0, 0, 0, 0);
    if (dw > max_w) return 0;
    uint32_t used = text_fs(f, sc, x, y, s, fg, 0xFF, max_w - dw, 1);
    return used + text_fs(f, sc, x + used, y, "...", fg, 0xFF, 0, 1);
}
static uint32_t big_ell(uint32_t x, uint32_t y, const char *s, uint8_t fg, uint32_t max_w) { return ell_f(F, S, x, y, s, fg, max_w); }
static uint32_t small_ell(uint32_t x, uint32_t y, const char *s, uint8_t fg, uint32_t max_w) { return ell_f(MSF, 1, x, y, s, fg, max_w); }

/* 둥근 사각형 (반지름 r픽셀) */
static void ui_rrect(uint32_t x, uint32_t y, uint32_t w, uint32_t h, uint32_t r, uint8_t c)
{
    if (!w || !h) return;
    if (r * 2 > h) r = h / 2;
    if (r * 2 > w) r = w / 2;
    for (uint32_t i = 0; i < r; i++) {                  /* 위·아래 모서리 줄 */
        uint32_t dy = r - i, in = r;
        for (uint32_t k = r + 1; k-- > 0; ) if (k * k + dy * dy <= r * r + r) { in = r - k; break; }
        fe_fill(x + in, y + i, w - 2 * in, 1, c);
        fe_fill(x + in, y + h - 1 - i, w - 2 * in, 1, c);
    }
    fe_fill(x, y + r, w, h - 2 * r, c);
}
static void ui_rframe(uint32_t x, uint32_t y, uint32_t w, uint32_t h, uint32_t r, uint8_t line, uint8_t fill)
{
    ui_rrect(x, y, w, h, r, line);
    if (w > 2 * S && h > 2 * S) ui_rrect(x + S, y + S, w - 2 * S, h - 2 * S, r > S ? r - S : 0, fill);
}
static uint32_t ui_ty(uint32_t y, uint32_t h) { return y + (h > LH ? (h - LH) / 2 : 0); }
static uint32_t ui_sty(uint32_t y, uint32_t h) { return y + (h > SLH ? (h - SLH) / 2 : 0); }

/* 키 칩: 둥근 상자 안 작은 글자. 그린 폭 반환 */
static uint32_t ui_keychip(uint32_t x, uint32_t y, uint32_t h, const char *key, int hot)
{
    uint32_t w = ui_sw(key) + 12 * S;
    ui_rrect(x, y, w, h, 3 * S, hot ? C_ACC2 : C_CHIP);
    small_text(x + 6 * S, ui_sty(y, h), key, hot ? U_WHITE : C_TEXT, 0);
    return w;
}

/* Apple 여섯 색 띠 (초록·노랑·주황·빨강·보라·파랑): 세로 막대 n개 */
static const uint8_t apple_band[6] = { C_ACC, C_WARN, U_ORANGE, C_BAD, U_PURPLE, U_SKY };
static void ui_band(uint32_t x, uint32_t y, uint32_t h)
{
    for (int i = 0; i < 6; i++) fe_fill(x + (uint32_t)i * 3 * S, y, 2 * S, h, apple_band[i]);
}

typedef struct { uint32_t x, y, w, h; } UiRect;
static uint32_t ui_head_h(void) { return LH + SLH + 22 * S; }

/* 카드 하나 (제목, 부제, 오른쪽 칩). 안쪽(머리 아래) 자리를 돌려줌 */
static UiRect ui_card(uint32_t x, uint32_t y, uint32_t w, uint32_t h, const char *title, const char *sub, const char *chip)
{
    uint32_t r = 8 * S;
    ui_rrect(x + 4 * S, y + 6 * S, w, h, r, C_SHADOW);   /* 그림자 */
    ui_rframe(x, y, w, h, r, C_LINE, C_CARD);
    uint32_t hh = ui_head_h();
    ui_rrect(x + S, y + S, w - 2 * S, hh, r, C_HEAD);
    fe_fill(x + S, y + hh - r + S, w - 2 * S, r, C_HEAD);
    fe_fill(x + S, y + hh + S, w - 2 * S, S, C_LINE);
    uint32_t bx = x + 14 * S, bh = hh - 24 * S, by = y + 12 * S + S;
    ui_band(bx, by, bh);
    uint32_t tx = bx + 26 * S, cw = 0;
    if (chip && chip[0]) {
        cw = ui_sw(chip) + 20 * S;
        if (cw > w / 3) cw = w / 3;
        uint32_t ch = SLH + 8 * S;
        ui_rrect(x + w - cw - 14 * S, y + (hh - ch) / 2 + S, cw, ch, ch / 2, C_CHIP);
        small_ell(x + w - cw - 4 * S, ui_sty(y + (hh - ch) / 2 + S, ch), chip, C_TEXT, cw - 20 * S);
    }
    uint32_t tw = w - (tx - x) - cw - 30 * S;
    big_ell(tx, y + 10 * S, title, C_TEXT, tw);
    if (sub && sub[0]) small_ell(tx, y + 12 * S + LH + 2 * S, sub, C_MUTED, tw);
    UiRect b = { x + S, y + hh + 2 * S, w - 2 * S, h > hh + 3 * S ? h - hh - 3 * S : 0 };
    return b;
}

/* 명령 줄: "키 설명  키 설명 …" (두 칸 이상 띄어 나눔). 첫 낱말 = 키 */
static uint32_t ui_cmdbar_h(void) { return SLH + 22 * S; }
static void ui_cmdbar(uint32_t x, uint32_t y, uint32_t w, const char *hints)
{
    uint32_t h = ui_cmdbar_h();
    fe_fill(x, y, w, S, C_LINE);
    uint32_t cx = x + 14 * S, ch = SLH + 8 * S, cy = y + (h - ch) / 2;
    const char *p = hints;
    while (p && *p) {
        while (*p == ' ') p++;
        if (!*p) break;
        char seg[96]; int n = 0;
        while (*p && n < (int)sizeof seg - 1) {
            if (p[0] == ' ' && p[1] == ' ') break;
            seg[n++] = *p++;
        }
        seg[n] = 0;
        char key[40]; int k = 0;
        const char *d = seg;
        while (*d && *d != ' ' && k < (int)sizeof key - 1) key[k++] = *d++;
        key[k] = 0;
        while (*d == ' ') d++;
        uint32_t need = ui_sw(key) + 12 * S + (d[0] ? ui_sw(d) + 8 * S : 0) + 18 * S;
        if (cx + need > x + w - 8 * S) break;           /* 넘치면 여기까지 */
        cx += ui_keychip(cx, cy, ch, key, 0);
        if (d[0]) { cx += 6 * S; cx += small_text(cx, ui_sty(cy, ch), d, C_MUTED, 0); }
        cx += 18 * S;
    }
}

/* 구역 머리: 강조색 작은 제목 + 가는 선. 높이 반환 */
static uint32_t ui_section(uint32_t x, uint32_t y, uint32_t w, const char *label)
{
    uint32_t tw = ui_sw(label);
    small_text(x + 4 * S, y + 4 * S, label, C_ACC, 0);
    fe_fill(x + tw + 14 * S, y + 4 * S + SLH / 2, w > tw + 18 * S ? w - tw - 18 * S : 0, S, C_LINE);
    return SLH + 12 * S;
}

/* 목록 줄 바탕: 고른 줄 / 줄무늬 */
static void ui_list_row_bg(uint32_t x, uint32_t y, uint32_t w, uint32_t h, int sel, int zebra)
{
    if (sel) {
        ui_rrect(x, y, w, h, 4 * S, C_ACC2);
        ui_rrect(x, y + 3 * S, 3 * S, h > 6 * S ? h - 6 * S : h, S, C_ACC);
    } else if (zebra) fe_fill(x, y, w, h, C_HEAD);
}

/* 오른쪽 스크롤 막대 */
static void ui_scrollbar(uint32_t x, uint32_t y, uint32_t h, int top, int vis, int n)
{
    if (n <= vis || n <= 0) return;
    ui_rrect(x, y, 4 * S, h, 2 * S, C_LINE);
    uint32_t th = h * (uint32_t)vis / (uint32_t)n, ty = h * (uint32_t)top / (uint32_t)n;
    if (th < 12 * S) th = 12 * S;
    if (ty + th > h) ty = h - th;
    ui_rrect(x, y + ty, 4 * S, th, 2 * S, C_MUTED);
}

/* ------------------------------------------------------------------ */
/* 아이콘 (X86MSX 3.0과 같은 방식): USB의 Icons 폴더에서 읽어 쓰고, 없으면 본체에 든 그림(icons_hd.c).  */
/*   Icons\이름.png — 이름 = icon_name[] (kernel/icons.c), 64x64까지, 투명 배경. 색 그림은 그대로(꺼지면 흐리게), */
/*                    흑백(검정·회색) 그림은 모양으로 보고 상태 색으로 칠함. Icons\이름.txt(16x16 '#')도 받음  */
/* ------------------------------------------------------------------ */
/* 아무 색(RGB)으로 칠하기. 8비트 화면은 DAC 32~211의 6x6x5 색 상자에서 가장 가까운 색 (옛 레거시 VGA용, 2.9.9부터 UEFI는 32비트 화면) */
static void fe_fill_rgb(uint32_t x, uint32_t y, uint32_t w, uint32_t h, uint32_t r, uint32_t g, uint32_t b)
{
    if (!D.fb || x >= D.w || y >= D.h) return;
    if (x + w > D.w) w = D.w - x;
    if (y + h > D.h) h = D.h - y;
    mark_dirty(y, h);
    uint32_t c32 = rgb32(r, g, b);
    uint8_t c8 = (uint8_t)(32 + ((r * 5 + 127) / 255) * 30 + ((g * 5 + 127) / 255) * 5 + (b * 4 + 127) / 255);
    for (uint32_t k = 0; k < h; k++) {
        uint8_t *row = D.fb + (uintptr_t)(y + k) * D.pitch;
        if (D.bpp == 1) memset(row + x, c8, w);
        else { uint32_t *q = (uint32_t *)row + x; for (uint32_t i = 0; i < w; i++) q[i] = c32; }
    }
}

#define ICO_MAX 64
static uint8_t icon_px[ICON_COUNT][ICO_MAX * ICO_MAX * 4];      /* RGBA */
static uint8_t icon_w[ICON_COUNT], icon_h[ICON_COUNT], icon_kind[ICON_COUNT];   /* 0 본체 그림, 1 모양(알파만), 2 색 그림 */

static int load_png_rgba(const char *path, uint8_t *out, uint32_t maxw, uint32_t maxh, uint32_t *w, uint32_t *h, int *mono)
{
    static uint8_t buf[131072];
    uint32_t n = 0;
    if (!P.read_file || P.read_file(path, buf, sizeof buf, &n) || !n || n > sizeof buf) return -1;
    if (png_load(buf, n, w, h) || *w > maxw || *h > maxh || !*w || !*h) return -1;
    int alpha = png_has_alpha(), m = 1;
    for (uint32_t y = 0; y < *h; y++)
        for (uint32_t x = 0; x < *w; x++) {
            int c[4];
            png_rgba(x, y, c);
            if (!alpha) c[3] = 255;
            uint8_t *d = &out[(y * *w + x) * 4];
            d[0] = (uint8_t)c[0]; d[1] = (uint8_t)c[1]; d[2] = (uint8_t)c[2]; d[3] = (uint8_t)c[3];
            if (c[3] >= 32) {                                       /* 무채색이고 어두우면 모양 그림 */
                int mx = c[0] > c[1] ? (c[0] > c[2] ? c[0] : c[2]) : (c[1] > c[2] ? c[1] : c[2]);
                int mn = c[0] < c[1] ? (c[0] < c[2] ? c[0] : c[2]) : (c[1] < c[2] ? c[1] : c[2]);
                if (mx - mn > 24 || mx > 150) m = 0;
            }
        }
    if (!alpha && m)                                                /* 투명도 없는 흑백: 어두운 점이 그림 */
        for (uint32_t i = 0; i < *w * *h; i++) { uint8_t *d = &out[i * 4]; d[3] = (uint8_t)(255 - d[0]); }
    *mono = m;
    return 0;
}

static int icons_found;
static void icons_load(void)
{
    static uint8_t buf[1024];
    icons_found = 0;
    for (int i = 0; i < ICON_COUNT; i++) {
        char path[64] = "0:\\Icons\\";
        str_cat(path, sizeof path, icon_name[i]);
        char pp[64];
        str_cpy(pp, sizeof pp, path);
        str_cat(pp, sizeof pp, ".png");
        uint32_t w, h, n = 0;
        int mono;
        icon_kind[i] = 0;
        if (!load_png_rgba(pp, icon_px[i], ICO_MAX, ICO_MAX, &w, &h, &mono)) {
            icon_w[i] = (uint8_t)w; icon_h[i] = (uint8_t)h; icon_kind[i] = mono ? 1 : 2;
            icons_found++;
            continue;
        }
        str_cat(path, sizeof path, ".txt");                        /* 16줄 x 16글자, '#' = 그림 */
        if (!P.read_file || P.read_file(path, buf, sizeof buf - 1, &n) || !n) continue;
        int row = 0, col = 0;
        memset(icon_px[i], 0, 16 * 16 * 4);
        for (uint32_t k = 0; k < n && row < 16; k++) {
            char c = (char)buf[k];
            if (c == '\n') { if (col) { row++; col = 0; } continue; }
            if (c == '\r') continue;
            if (col < 16) { if (c == '#') icon_px[i][(row * 16 + col) * 4 + 3] = 255; col++; }
        }
        if (col && row < 16) row++;
        if (row == 16) { icon_w[i] = icon_h[i] = 16; icon_kind[i] = 1; icons_found++; }
    }
}

/* RGBA 그림(sw x sh)을 dw x dh로 줄여(면적 평균) bg 위에 섞어 그림. mono면 알파를 모양으로 보고 col 색.
 * dim: 0 그대로, 1 반쯤 흐리게, 2 많이 흐리게 (꺼진·없는 상태) */
static void draw_rgba_scaled(uint32_t x, uint32_t y, uint32_t dw, uint32_t dh, const uint8_t *px, uint32_t sw, uint32_t sh,
                             int mono, uint8_t col, uint8_t bg, int dim)
{
    const uint8_t *cb = ui_rgb[bg & 31], *cc = ui_rgb[col & 31];
    for (uint32_t oy = 0; oy < dh; oy++) {
        uint32_t sy0 = oy * sh / dh, sy1 = (oy + 1) * sh / dh;
        if (sy1 <= sy0) sy1 = sy0 + 1;
        uint32_t run_x = 0, run_c = 0xFFFFFFFFu;
        for (uint32_t ox = 0; ox <= dw; ox++) {
            uint32_t colr = 0xFFFFFFFFu;
            if (ox < dw) {
                uint32_t sx0 = ox * sw / dw, sx1 = (ox + 1) * sw / dw, t[4] = { 0, 0, 0, 0 }, n = 0;
                if (sx1 <= sx0) sx1 = sx0 + 1;
                for (uint32_t sy = sy0; sy < sy1; sy++)
                    for (uint32_t sx = sx0; sx < sx1; sx++, n++) {
                        const uint8_t *q = &px[(sy * sw + sx) * 4];
                        t[0] += q[0] * q[3]; t[1] += q[1] * q[3]; t[2] += q[2] * q[3]; t[3] += q[3];
                    }
                uint32_t a = t[3] / n, c[3];
                if (dim) a = a * (dim == 1 ? 55 : 30) / 100;
                for (int ch = 0; ch < 3; ch++) {
                    uint32_t fg = mono ? cc[ch] : (t[3] ? t[ch] / t[3] : 0);
                    c[ch] = (cb[ch] * (255 - a) + fg * a) / 255;
                }
                colr = c[0] << 16 | c[1] << 8 | c[2];
            }
            if (colr != run_c) {
                if (run_c != 0xFFFFFFFFu && ox > run_x) fe_fill_rgb(x + run_x, y + oy, ox - run_x, 1, run_c >> 16, (run_c >> 8) & 255, run_c & 255);
                run_c = colr; run_x = ox;
            }
        }
    }
}

/* 아이콘 sz x sz. main = 상태 색(C_TEXT 켜짐, C_MUTED 꺼짐, C_FAINT 없음), acc = 강조 색, bg = 그 자리 바탕 */
static void draw_icon_hd(uint32_t x, uint32_t y, uint32_t sz, int icon, uint8_t main, uint8_t acc, uint8_t bg)
{
    if (icon < 0 || icon >= ICON_COUNT || !sz) return;
    if (icon_kind[icon]) {                                          /* USB Icons 폴더의 그림 */
        int dim = main == C_FAINT ? 2 : main == C_MUTED ? 1 : 0;
        draw_rgba_scaled(x, y, sz, sz, icon_px[icon], icon_w[icon], icon_h[icon], icon_kind[icon] == 1, main, bg, icon_kind[icon] == 1 ? 0 : dim);
        return;
    }
    const uint8_t *cm = ui_rgb[main & 31], *ca = ui_rgb[acc & 31], *cb = ui_rgb[bg & 31];
    const uint8_t *L0 = icon_hd[icon][0], *L1 = icon_hd[icon][1];
    for (uint32_t oy = 0; oy < sz; oy++) {
        uint32_t sy0 = oy * 48 / sz, sy1 = (oy + 1) * 48 / sz;
        if (sy1 <= sy0) sy1 = sy0 + 1;
        uint32_t run_x = 0, run_c = 0xFFFFFFFFu;
        for (uint32_t ox = 0; ox <= sz; ox++) {
            uint32_t col = 0xFFFFFFFFu;
            if (ox < sz) {
                uint32_t sx0 = ox * 48 / sz, sx1 = (ox + 1) * 48 / sz, am = 0, aa = 0, n = 0;
                if (sx1 <= sx0) sx1 = sx0 + 1;
                for (uint32_t sy = sy0; sy < sy1; sy++)
                    for (uint32_t sx = sx0; sx < sx1; sx++) {
                        uint32_t i = sy * 48 + sx, sh = (i & 1) * 4;
                        am += (L0[i >> 1] >> sh) & 15; aa += (L1[i >> 1] >> sh) & 15; n++;
                    }
                uint32_t d = n * 15, c[3];
                for (int ch = 0; ch < 3; ch++) {
                    uint32_t v = (cb[ch] * (d - am) + cm[ch] * am) / d;
                    c[ch] = (v * (d - aa) + ca[ch] * aa) / d;
                }
                col = c[0] << 16 | c[1] << 8 | c[2];
            }
            if (col != run_c) {
                if (run_c != 0xFFFFFFFFu && ox > run_x) fe_fill_rgb(x + run_x, y + oy, ox - run_x, 1, run_c >> 16, (run_c >> 8) & 255, run_c & 255);
                run_c = col; run_x = ox;
            }
        }
    }
}
