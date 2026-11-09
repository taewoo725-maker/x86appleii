/* 만든이: KimTaeWoo
 * 도와준이: Lee.J.H */
/*
 * fe_mouse.inc - 2.4 PC 마우스와 떠 있는 막대 (fe.c가 포함, 설계서 §33)
 *
 * X86MSX 3.0 마우스 모듈 방식: 플랫폼 mouse_read(USB HID·PS/2)로 이동량을 받아
 *   - 기계가 마우스를 잡지 않았으면 PC 포인터(Icons\POINTER.png 또는 본체 그림)를 움직이고, 메뉴·창·막대를 누름
 *   - 화면을 누르면 기계가 잡음(Apple 마우스 카드·//c 내장 마우스·조이스틱 "마우스" 모드), Ctrl+Alt 또는 F11로 놓음
 * 떠 있는 막대: 위 = 도구 막대(Virtual ][처럼 아이콘 + 이름 + 단축키), 아래 = 드라이브 막대.
 *   켤 때, 마우스를 움직일 때, 단축키를 누를 때 나타나고 3초 뒤 사라짐 (포인터가 막대 위에 있으면 그대로).
 *   2.9.8: 막대를 모두 없앰(NO_BARS). 마우스로는 오른쪽 단추 = F11 메뉴, 메뉴·창 누르기, 휠 = ↑↓. 메뉴는 시간 제한 없이 닫을 때까지.
 * 그리기 차례(fe_frame): ptr_restore → 키·마우스 → 기계 → 화면 줄 → 막대 → 알림 → ptr_draw
 */

#define NO_BARS 1                           /* 2.9.8: 위 도구 막대 · 오른쪽 드라이브 판(마우스 메뉴)을 모두 없앰. 메뉴는 F11 · 오른쪽 단추, 닫을 때까지 그대로 */
#define OV_MS 500                           /* 2.4.4: 포인터가 막대를 떠나면 0.5초 뒤 사라짐 (사용자 요청) */
#define OV_KEY_MS 1500                      /* 켤 때·단축키로 보일 때 */
#define PTR_MS 800                          /* 포인터: 움직이지 않으면 0.8초 뒤 숨김 (2.5.0) */
/* 2.4.4 막대 색 (회색 계열, 검은 기계 화면과 잘 구별되게) */
#define T_BG   U_HEAD                       /* 막대 바탕 */
#define T_HOT  U_SEL                        /* 가리킨 단추 */
#define T_LINE U_LINE                       /* 나눔 선·칩 테두리 */
#define T_OFF  U_TEXT                       /* 꺼진·없는 것 */
#define T_LBL  U_DIM                        /* 이름 글자 */
#define T_CHIP U_CARD                       /* 키 칩·밀대 바탕 (진한 회색) */
#define T_ACC  U_GOOD                       /* 밝은 초록 (키 글자·아이콘 강조) */
#define T_CARD U_BLUE                       /* 드라이브 칩 바탕 */
#define T_TXT  U_WHITE
static int mouse_n;                         /* 찾은 마우스 수 (0이면 포인터 없음) */

static uint32_t ptr_x, ptr_y, ptr_moved;
static int ptr_used, ptr_btn_prev, ptr_init;
static int m_capture;                       /* 기계가 마우스를 씀 */
/* paused는 2.8.0부터 fe_menu.inc 앞쪽에 (F11 기계 → 멈춤) */
static uint32_t ov_until;
static char ov_sig[320];

/* ---- 막대 위 누를 자리 ---- */
enum { OB_NONE, OB_MOUSE, OB_MACH, OB_MON, OB_SCAN, OB_CAPS, OB_JOY, OB_SAVE, OB_LOAD, OB_PAUSE, OB_SHOT, OB_SPEED, OB_VOL, OB_MUTE,
       OB_MENU, OB_RESET, OB_POWER, OB_DRIVE, OB_HDD };
typedef struct { uint32_t x, y, w, h; int kind, arg; } ObHit;
static ObHit ob_hits[40];
static int ob_n, ob_hover = -1;
static void ob_add(int kind, int arg, uint32_t x, uint32_t y, uint32_t w, uint32_t h)
{
    if (ob_n >= (int)(sizeof ob_hits / sizeof ob_hits[0])) return;
    ObHit *q = &ob_hits[ob_n++];
    q->x = x; q->y = y; q->w = w; q->h = h; q->kind = kind; q->arg = arg;
}
static int ob_at(uint32_t x, uint32_t y)
{
    if (!ov_on) return -1;
    for (int i = 0; i < ob_n; i++) if (x >= ob_hits[i].x && x < ob_hits[i].x + ob_hits[i].w && y >= ob_hits[i].y && y < ob_hits[i].y + ob_hits[i].h) return i;
    return -1;
}
/* 2.4.4 오른쪽 드라이브 판: 화면 옆 여백이 넓으면 그 안에 늘, 좁으면 화면 위에 떠서 (포인터가 오른쪽 끝으로 가면) */
#define RP_CH (SLH + LH + 23 * S)
static uint32_t tb_h(void) { return ovt_h ? ovt_h : 4 * S + 5 * S + LH + 2 * S + SLH + S + SLH + 2 * S + 6 * S + 4 * S; }
static void rp_layout(void)
{
    uint32_t m = D.w > scr_x + scr_w ? D.w - (scr_x + scr_w) : 0;
    int n = hdd_n();
    for (int d = 0; d < ndrives(); d++) if (drive_ok(d)) n++;
    if (m >= 120 * S) { rp_fixed = 1; rp_w = m - 16 * S; if (rp_w > 300 * S) rp_w = 300 * S; rp_x = scr_x + scr_w + (m - rp_w) / 2; }
    else { rp_fixed = 0; rp_w = 250 * S; if (rp_w > D.w / 2) rp_w = D.w / 2; rp_x = D.w - rp_w - 8 * S; }
    rp_y = tb_h() + 10 * S;
    rp_h = 8 * S + SLH + 8 * S + (uint32_t)n * (RP_CH + 6 * S) + 10 * S + 3 * (SLH + 3 * S) + 8 * S;
    if (rp_y + rp_h > D.h) rp_y = D.h > rp_h ? D.h - rp_h : 0;
}
/* 2.4.5 늘 보이는 표시: 왼쪽 위 = 기종 배지 (왼쪽 여백 안, 좁으면 화면 위에), 오른쪽 아래 = 드라이브·하드 디스크 아이콘만
 * (오른쪽 여백이 아이콘보다 넓으면 세로로, 좁으면 오른쪽 아래 구석에 가로로). 크기는 모니터 여백·배율 S에 맞춤 */
static int sb_mode, sb_split;               /* 2.4.8 배지 모양 (st_layout) */
static uint32_t st_isz(void) { return LH * 3 / 2; }
static void st_layout(void)
{
    uint32_t ml = scr_x, mr = D.w > scr_x + scr_w ? D.w - (scr_x + scr_w) : 0;
    /* 2.4.8: 배지가 기계 화면을 가리지 않게 — 왼쪽 여백에 맞춰 차례로 줄임:
     *   0 큰 이름 + 아래 줄, 1 작은 이름, 2 이름을 두 줄로 ("Apple //e" / "Enhanced"), 3 무지개 띠만.
     *   여백이 없으면(4:3) 왼쪽 아래 구석에 작게 */
    uint32_t avail = ml > 12 * S ? ml - 12 * S : 0;
    const char *nm = mach()->name;
    uint32_t w1 = 0, w2 = 0;
    { int sp = -1; for (int i = 0; nm[i]; i++) if (nm[i] == ' ' && i > 0) sp = i;   /* 둘로 나눌 자리 (마지막 빈칸) */
      sb_split = sp; char a[48] = ""; if (sp > 0) { for (int i = 0; i < sp && i < 47; i++) a[i] = nm[i]; a[sp < 47 ? sp : 47] = 0; w1 = ui_sw(a); w2 = ui_sw(nm + sp + 1); } }
    uint32_t sub = ui_sw("65C02 · 128K");
    uint32_t cand[4], hh[4];
    cand[0] = 34 * S + text_w(nm) + 14 * S;            hh[0] = LH + SLH + 18 * S;
    cand[1] = 34 * S + (ui_sw(nm) > sub ? ui_sw(nm) : sub) + 14 * S; hh[1] = 2 * SLH + 18 * S;
    cand[2] = 34 * S + (w1 > w2 ? (w1 > sub ? w1 : sub) : (w2 > sub ? w2 : sub)) + 14 * S; hh[2] = 3 * SLH + 20 * S;
    cand[3] = 26 * S; hh[3] = LH + SLH + 18 * S;
    sb_mode = 3;
    for (int k = 0; k < 4; k++) { if (k == 2 && sb_split <= 0) continue; if (cand[k] <= avail) { sb_mode = k; break; } }
    sb_w = cand[sb_mode]; sb_h = hh[sb_mode];
    if (sb_w <= avail) { sb_over = 0; sb_x = (ml - sb_w) / 2; sb_y = 8 * S; }
    else { sb_over = 1; sb_mode = 3; sb_w = cand[3]; sb_h = hh[3]; sb_x = 4 * S; sb_y = D.h > sb_h + 4 * S ? D.h - sb_h - 4 * S : 0; }   /* 여백 없음: 왼쪽 아래 띠만 */
    /* 2.4.9: 디스크는 디스크끼리, 하드는 하드끼리 가로 줄 (위 줄 = 드라이브 1·2, 아래 줄 = 하드 1·2), 오른쪽 화면 끝·아래에 붙임 */
    uint32_t isz = st_isz(), c = isz + 12 * S, g = 6 * S, nd = 0, nh = (uint32_t)hdd_n();
    for (int d = 0; d < ndrives(); d++) if (drive_ok(d)) nd++;
    uint32_t rows = (nd > 0) + (nh > 0), cols = nd > nh ? nd : nh;
    si_w = cols ? cols * c + (cols - 1) * g : 0; si_h = rows ? rows * (c + g) - g : 0;
    si_over = si_w + 12 * S > mr;
    si_x = D.w > si_w + 6 * S ? D.w - si_w - 6 * S : 0;
    si_y = D.h > si_h + 6 * S ? D.h - si_h - 6 * S : 0;
}
static void st_icons(int menu_mode);
static void st_draw(void)
{
    if (!core) return;
    if ((ov_on & 4) && !(ov_on & 1)) {                                         /* 기종 배지 (도구 막대가 보이면 그쪽에 있음) */
        ui_rframe(sb_x, sb_y, sb_w, sb_h, 8 * S, T_LINE, T_BG);
        ui_band(sb_x + (sb_mode == 3 ? 4 * S : 10 * S), sb_y + 8 * S, sb_h - 16 * S);
        char sub[48];
        str_cpy(sub, sizeof sub, core->cpu_type && core->cpu_type() ? "65C02" : "6502");
        str_cat(sub, sizeof sub, " · "); str_cat(sub, sizeof sub, mach()->mem);
        uint32_t tx = sb_x + 34 * S, tw = sb_w > 40 * S ? sb_w - 40 * S : 0;
        if (sb_mode == 0) { big_ell(tx, sb_y + 6 * S, mach()->name, T_TXT, tw); small_ell(tx, sb_y + 8 * S + LH, sub, T_LBL, tw); }
        else if (sb_mode == 1) { small_ell(tx, sb_y + 8 * S, mach()->name, T_TXT, tw); small_ell(tx, sb_y + 10 * S + SLH, sub, T_LBL, tw); }
        else if (sb_mode == 2) {
            char a[48] = ""; const char *nm = mach()->name;
            for (int i = 0; i < sb_split && i < 47; i++) a[i] = nm[i];
            a[sb_split < 47 ? sb_split : 47] = 0;
            small_ell(tx, sb_y + 8 * S, a, T_TXT, tw); small_ell(tx, sb_y + 9 * S + SLH, nm + sb_split + 1, T_TXT, tw);
            small_ell(tx, sb_y + 11 * S + 2 * SLH, sub, T_LBL, tw);
        }
        ob_add(OB_MACH, 0, sb_x, sb_y, sb_w, sb_h);
    }
    if ((ov_on & 4) || (ov_on & 3)) st_icons((ov_on & 3) != 0);   /* 2.8.5: 마우스 메뉴가 보이면 넣은 것 모두 */
}
static uint32_t st_shown_prev;
static void st_icons(int menu_mode)
{
    if (!core) return;
    st_layout();
    if ((ov_on & 2) && !menu_open && si_y < rp_y + rp_h && si_x + si_w > rp_x) return;   /* 드라이브 판과 겹치면 판에만 */
    uint32_t leds = core->leds ? core->leds() : 0, hl = core->hdd_leds ? core->hdd_leds() : 0;
    uint32_t isz = st_isz(), c = isz + 12 * S, g = 6 * S, nd = 0, nh = (uint32_t)hdd_n();
    for (int d = 0; d < ndrives(); d++) if (drive_ok(d)) nd++;
    uint32_t right = si_x + si_w, x = right + g - nd * (c + g), y = si_y;   /* 2.4.9: 줄마다 오른쪽 끝에 맞춤 */
    /* 2.8.4: 평소에는 읽고 쓰는 중인 것만 (불 켜짐). 2.8.5: F11 메뉴 · 마우스 메뉴가 보이면 디스크·하드가 들어 있는 것 모두 (사용자 요청). 자리는 그대로 */
    uint32_t shown = 0;
    for (int d = 0; d < ndrives() + hdd_n(); d++) {
        int is_h = d >= ndrives(), u = d - ndrives();
        if (!is_h && !drive_ok(d)) continue;
        const char *nm = is_h ? (core->hdd_name ? core->hdd_name(u) : 0) : (core->media_name ? core->media_name(d) : 0);
        if ((is_h ? (hl >> u) & 1 : (leds >> d) & 1) || (menu_mode && nm)) shown |= 1u << d;
    }
    if (!menu_open && (st_shown_prev & ~shown)) { st_shown_prev = shown; screen_redraw(); return; }   /* 꺼진 아이콘 자리를 지우고 다음에 다시 그림 */
    st_shown_prev = shown;
    for (int d = 0; d < ndrives() + hdd_n(); d++) {
        int is_h = d >= ndrives(), u = d - ndrives();
        if (!is_h && !drive_ok(d)) continue;
        if (is_h && u == 0) { if (nd) y += c + g; x = right + g - nh * (c + g); }   /* 아래 하드 줄로 */
        if (!((shown >> d) & 1)) { x += c + g; continue; }
        const char *nm = is_h ? (core->hdd_name ? core->hdd_name(u) : 0) : (core->media_name ? core->media_name(d) : 0);
        int busy = is_h ? (hl >> u) & 1 : (leds >> d) & 1, ic = is_h ? ICON_HDD : ICON_DRIVE;
        ui_rframe(x, y, c, c, 8 * S, busy ? C_WARN : T_LINE, T_BG);
        if (busy && icon_kind[ic]) draw_rgba_scaled(x + 6 * S, y + 6 * S, isz, isz, icon_px[ic], icon_w[ic], icon_h[ic], 1, C_WARN, T_BG, 0);
        else draw_icon_hd(x + 6 * S, y + 6 * S, isz, ic, busy ? C_WARN : nm ? T_TXT : T_OFF, busy ? C_WARN : nm ? T_ACC : T_OFF, T_BG);
        char t[4] = { is_h ? 'H' : (char)('1' + d), is_h ? (char)('1' + u) : 0, 0, 0 };
        small_text(x + c - ui_sw(t) - 4 * S, y + c - SLH - 2 * S, t, busy ? C_WARN : T_LBL, 0);   /* 몇 번인지 */
        /* 2.4.6: 누르는 기능 없음 — 동작할 때 노랗게 켜지는 것만 (사용자 요청) */
        x += c + g;
    }
}
static int ov_contains(uint32_t x, uint32_t y) { return ((ov_on & 1) && y < ovt_h) || ((ov_on & 2) && x >= rp_x && x < rp_x + rp_w && y >= rp_y && y < rp_y + rp_h) ||
    ((ov_on & 4) && x >= sb_x && x < sb_x + sb_w && y >= sb_y && y < sb_y + sb_h); }   /* 2.4.6: 오른쪽 아래 아이콘은 표시만 */   /* ov_on: 비트 0 위 막대, 비트 1 오른쪽 판 */

static void ov_show(void)
{
    if (NO_BARS || !D.fb) return;                               /* 2.9.8: 마우스 막대 없앰 (사용자 요청) */
    uint32_t now = now_ms();
    ov_until = now + OV_KEY_MS; if (!ov_until) ov_until = 1;
    if ((ov_on & 3) != 3) { int had4 = ov_on & 4; ov_on |= 3; ov_dirty = 1; if (had4) screen_redraw(); }
}
/* 2.4.2: 한쪽만 (포인터가 화면 위끝 = 도구 막대, 아래끝 = 드라이브 막대) */
static void ov_show_part(int m)
{
    if (NO_BARS || !D.fb) return;                               /* 2.9.8 */
    ov_until = now_ms() + OV_MS; if (!ov_until) ov_until = 1;
    if ((ov_on | m) != ov_on) { int had4 = ov_on & 4; ov_on |= m; ov_dirty = 1; if (had4) screen_redraw(); }   /* 늘 보이는 아이콘 자리를 지움 */
}
static void ov_hide(void)
{
    int keep = st_on ? 4 : 0;                                   /* 2.4.5: 늘 보이는 표시만 남김 (F6) */
    if (ov_on == keep) return;
    ov_on = keep; ob_n = 0; ob_hover = -1;
    screen_redraw();                                            /* 막대 밑 기계 화면을 다시 (여백 판은 다시 그림) */
}

/* 기계가 마우스를 받을 수 있나: 마우스 카드·//c, 또는 조이스틱 "마우스" */
static int machine_mouse(void) { return joy_mode == 3 || (core && core->mouse_input && core->mouse_input(0, 0, 0)); }
static void capture_set(int on)
{
    if (NO_POINTER) return;                                     /* 2.9.9: 잡기 · 놓기 없음 (mouse_frame이 정함) */
    if (on == m_capture) return;
    m_capture = on;
    if (on) { ov_hide(); toast(joy_mode == 3 ? "마우스 = 조이스틱" : "마우스를 기계가 씀", "Ctrl+Alt 또는 F11로 놓기"); }
    else { if (core && core->mouse_input && joy_mode != 3) core->mouse_input(0, 0, 0); toast("마우스를 놓음", "화면을 누르면 다시 기계로"); }
}

static void pop_disks(void);
/* ---- 단축키·단추가 같이 쓰는 동작 ---- */
static void act_monitor_next(void) { monitor = (monitor + 1) & 3; apply_video(); settings_save(); screen_redraw(); }
static void act_scan(void) { scanlines = !scanlines; settings_save(); screen_redraw(); }
static void act_joy_next(void) { joy_mode = (joy_mode + 1) & 3; kp_l = kp_r = kp_u = kp_d = kp_b0 = kp_b1 = 0; if (m_capture && joy_mode != 3 && !(core->mouse_input && core->mouse_input(0, 0, 0))) capture_set(0); settings_save(); }
static void act_speed(int s) { speed_sel = s & 3; settings_save(); }
static void act_pause(void) { paused = !paused; toast(paused ? "멈춤" : "계속", paused ? "Pause 또는 멈춤 단추로 계속" : 0); }

/* 단축키 (fe.c key_byte에서, 메뉴가 닫혀 있을 때). 처리했으면 1 */
/* ---- 그림 ---- */
static uint8_t ov_bg(int hot, int on) { return hot ? T_HOT : on ? C_ACC2 : T_BG; }
/* 일시 정지·스캔라인·메뉴는 아이콘이 없어 막대로 그림 */
static void glyph(uint32_t x, uint32_t y, uint32_t sz, int kind, uint8_t c)
{
    uint32_t t = sz / 10 ? sz / 10 : 1;
    if (kind == 0) { fe_fill(x + sz * 3 / 10, y + sz / 5, t * 2, sz * 3 / 5, c); fe_fill(x + sz * 6 / 10, y + sz / 5, t * 2, sz * 3 / 5, c); }   /* 멈춤 */
    else if (kind == 1) { for (int i = 0; i < 4; i++) fe_fill(x + sz / 6, y + sz / 5 + (uint32_t)i * sz / 6, sz * 2 / 3, t, c); }           /* 스캔라인 */
    else { for (int i = 0; i < 3; i++) fe_fill(x + sz / 6, y + sz / 4 + (uint32_t)i * sz / 4, sz * 2 / 3, t + 1, c); }                       /* 메뉴 */
}
/* 단추 하나: 아이콘(icon >= 0) 또는 그림(g >= 0), 이름, 단축키 칩. compact면 이름 없음. 폭을 돌려줌 */
typedef struct { int kind, arg, icon, g; const char *label, *key; int on, newkey; uint8_t acc; } ObBtn;
static uint32_t btn_w(const ObBtn *b, int compact)
{
    uint32_t w = LH, q = ui_sw(b->key) + 10 * S;
    if (!compact && ui_sw(b->label) > w) w = ui_sw(b->label);
    if (q > w) w = q;
    return w + 14 * S;
}
static void btn_draw(const ObBtn *b, uint32_t x, uint32_t w, int compact)
{
    uint32_t h = ovt_h - 8 * S, y = 4 * S;
    int hot = ob_hover >= 0 && ob_hits[ob_hover].kind == b->kind && ob_hits[ob_hover].x == x;
    uint8_t bg = ov_bg(hot, b->on);
    ui_rrect(x, y, w, h, 6 * S, bg);
    uint32_t iy = y + 5 * S;
    uint8_t mc = b->on ? U_WHITE : T_TXT;
    if (b->icon >= 0) draw_icon_hd(x + (w - LH) / 2, iy, LH, b->icon, mc, b->acc, bg);
    else glyph(x + (w - LH) / 2, iy, LH, b->g, b->on ? U_WHITE : T_TXT);
    uint32_t ly = iy + LH + 2 * S;
    if (!compact) { uint32_t lw = ui_sw(b->label); small_text(x + (w - lw) / 2, ly, b->label, b->on ? U_WHITE : T_LBL, 0); ly += SLH + S; }
    uint32_t kw = ui_sw(b->key) + 10 * S, kh = SLH + 2 * S;
    if (b->key && b->key[0]) {                                  /* 2.6.0: 단축키를 지웠으면 칩 없음 */
        ui_rrect(x + (w - kw) / 2, ly, kw, kh, 3 * S, b->newkey ? C_SHADOW : T_CHIP);
        small_text(x + (w - kw) / 2 + 5 * S, ly + S, b->key, b->newkey ? C_WARN : T_ACC, 0);
    }
    ob_add(b->kind, b->arg, x, 0, w, ovt_h);                   /* 누를 자리는 막대 위끝까지 (포인터가 맨 위에 있어도) */
}

static void ov_draw(void)
{
    if (!D.fb || !ov_on || (menu_open && !pop_mode) || !core) return;   /* 2.4.3: 팝업 때는 막대를 그대로 */
    static const char *const mon_n[4] = { "컬러", "흑백", "녹색", "호박색" };
    static const char *const joy_n[4] = { "조이 없음", "키패드", "게임패드", "마우스" };
    static const char *const spd_n[4] = { "1배", "2배", "4배", "최대" };
    ob_n = 0;
    /* ===== 위: 도구 막대 ===== */
    int compact = 0;
    if (!(ov_on & 1)) goto bottom_bar;
    ovt_h = 4 * S + 5 * S + LH + 2 * S + SLH + S + SLH + 2 * S + 6 * S + 4 * S;
    const ObBtn left[] = {
        { OB_MON, 0, ICON_MONITOR, -1, mon_n[monitor & 3], hk_label(HK_MONITOR), monitor != 0, 1, T_ACC },
        { OB_SCAN, 0, -1, 1, "스캔라인", hk_label(HK_SCAN), scanlines, 1, T_ACC },
        { OB_CAPS, 0, ICON_CAPS, -1, "Caps", "Caps", caps, 0, T_ACC },
        { OB_JOY, 0, ICON_JOY, -1, joy_n[joy_mode & 3], hk_label(HK_JOY), joy_mode != 0, 1, U_PURPLE },
        { OB_NONE, 0, -1, -1, 0, 0, 0, 0, 0 },
        { OB_SAVE, 0, ICON_SAVE, -1, "저장", hk_label(HK_QSAVE), 0, 0, T_ACC },
        { OB_LOAD, 0, ICON_LOAD, -1, "불러오기", hk_label(HK_QLOAD), 0, 0, T_ACC },
        { OB_PAUSE, 0, -1, 0, paused ? "계속" : "멈춤", hk_label(HK_PAUSE), paused, 1, T_ACC },
        { OB_SHOT, 0, ICON_CAMERA, -1, "화면 저장", hk_label(HK_SHOT), 0, 0, T_ACC },
    };
    const ObBtn right[] = {
        { OB_MENU, 0, -1, 2, "메뉴", hk_label(HK_MENU), 0, 0, T_ACC },
        { OB_RESET, 0, ICON_RESET, -1, "리셋", hk_label(HK_RESET), 0, 0, T_ACC },
        { OB_POWER, 0, ICON_POWER, -1, "전원", hk_label(HK_POWER), 0, 0, C_BAD },
    };
    int nl = (int)(sizeof left / sizeof left[0]), nr = (int)(sizeof right / sizeof right[0]);
    int small_badge = 0, narrow = 0;
    uint32_t badge_w = 26 * S + text_w(mach()->name) + 12 * S, spw = 0, vw = 110 * S, gap = 3 * S, sepw = 12 * S;
    uint32_t need = 0;
    for (int pass = 0; pass < 4; pass++) {                      /* 넓이가 모자라면: 배지 작은 글씨 → 이름 빼기 → 속도 한 칸·음량 짧게 → 배지 빼기 */
        compact = pass >= 2; narrow = pass >= 3; small_badge = pass >= 1;
        badge_w = small_badge ? 26 * S + ui_sw(mach()->name) + 12 * S : 26 * S + text_w(mach()->name) + 12 * S;
        spw = 0;
        if (narrow) spw = ui_sw("최대") + 14 * S;
        else for (int i = 0; i < 4; i++) spw += ui_sw(spd_n[i]) + 14 * S;
        if (narrow) vw = 70 * S;
        need = 12 * S + badge_w + sepw;
        for (int i = 0; i < nl; i++) need += left[i].kind ? btn_w(&left[i], compact) + gap : sepw;
        need += sepw + spw + 8 * S + sepw + vw + sepw;
        for (int i = 0; i < nr; i++) need += btn_w(&right[i], compact) + gap;
        if (need <= D.w) break;
    }
    if (need > D.w) badge_w = 0;                                /* 그래도 좁으면 기종 배지 빼기 */
    if (compact) ovt_h -= SLH + S;
    fe_fill(0, 0, D.w, ovt_h, T_BG);
    fe_fill(0, ovt_h - S, D.w, S, T_LINE);
    uint32_t x = 12 * S;
    if (badge_w) {
        ui_band(x, 10 * S, ovt_h - 20 * S);
        if (small_badge) small_ell(x + 24 * S, ovt_h / 2 - SLH, mach()->name, T_TXT, badge_w - 24 * S);
        else big_ell(x + 24 * S, ovt_h / 2 - LH + 2 * S, mach()->name, T_TXT, badge_w - 24 * S);
        char sub[48];
        str_cpy(sub, sizeof sub, core->cpu_type && core->cpu_type() ? "65C02" : "6502");
        str_cat(sub, sizeof sub, " · "); str_cat(sub, sizeof sub, mach()->mem);
        small_ell(x + 24 * S, ovt_h / 2 + 2 * S, sub, T_LBL, badge_w - 24 * S);
        ob_add(OB_MACH, 0, x, 0, badge_w, ovt_h);
        x += badge_w;
        fe_fill(x + sepw / 2, 12 * S, S, ovt_h - 24 * S, T_LINE); x += sepw;
    }
    for (int i = 0; i < nl; i++) {
        if (!left[i].kind) { fe_fill(x + sepw / 2, 12 * S, S, ovt_h - 24 * S, T_LINE); x += sepw; continue; }
        uint32_t w = btn_w(&left[i], compact);
        btn_draw(&left[i], x, w, compact);
        x += w + gap;
    }
    fe_fill(x + sepw / 2, 12 * S, S, ovt_h - 24 * S, T_LINE); x += sepw;
    {                                                           /* 속도: 네 칸 */
        uint32_t ty = 8 * S;
        small_text(x, ty, "속도", T_LBL, 0);
        const char *k2 = hk_label(HK_SPEED);
        uint32_t kw = ui_sw(k2) + 10 * S;
        if (narrow || !k2[0] || kw + ui_sw("속도") + 6 * S > spw) kw = 0;
        else ui_rrect(x + spw - kw, ty, kw, SLH + 2 * S, 3 * S, C_SHADOW);
        if (kw) small_text(x + spw - kw + 5 * S, ty + S, k2, C_WARN, 0);
        uint32_t py = ty + SLH + 8 * S, ph = ovt_h - py - 10 * S, px = x;
        for (int i = 0; i < 4; i++) {
            if (narrow && i != (speed_sel & 3)) continue;       /* 좁으면 지금 것만 (누르면 다음) */
            uint32_t w = narrow ? spw : ui_sw(spd_n[i]) + 14 * S;
            int on = (speed_sel & 3) == i;
            ui_rrect(px, py, w - 2 * S, ph, 5 * S, on ? C_ACC2 : T_CHIP);
            small_text(px + 6 * S, ui_sty(py, ph), spd_n[i], on ? U_WHITE : T_TXT, 0);
            ob_add(OB_SPEED, narrow ? (i + 1) & 3 : i, px, py, w, ovt_h - py);
            px += w;
        }
        x += spw + 8 * S;
    }
    fe_fill(x + sepw / 2, 12 * S, S, ovt_h - 24 * S, T_LINE); x += sepw;
    {                                                           /* 음량: 막대 + 무음 */
        uint32_t ty = 8 * S;
        char v[24] = "";
        if (!narrow) str_cpy(v, sizeof v, "음량 ");
        if (muted) str_cat(v, sizeof v, "무음"); else { num_cat(v, sizeof v, volume); str_cat(v, sizeof v, "%"); }
        small_text(x, ty, v, muted ? C_BAD : T_LBL, 0);
        const char *k9 = hk_label(HK_MUTE);
        uint32_t kw = ui_sw(k9) + 10 * S;
        if (k9[0] && kw + ui_sw(v) + 6 * S <= vw) { ui_rrect(x + vw - kw, ty, kw, SLH + 2 * S, 3 * S, T_CHIP); small_text(x + vw - kw + 5 * S, ty + S, k9, T_ACC, 0); }
        ob_add(OB_MUTE, 0, x, ty, vw, SLH + 4 * S);
        uint32_t by = ty + SLH + 8 * S, bh = ovt_h - by - 10 * S, ty2 = by + bh / 2 - 2 * S;
        ui_rrect(x, ty2, vw, 4 * S, 2 * S, T_CHIP);
        uint32_t fw = vw * (uint32_t)volume / 100;
        if (fw) ui_rrect(x, ty2, fw, 4 * S, 2 * S, muted ? T_OFF : T_ACC);
        ui_rrect(x + (fw > 6 * S ? fw - 6 * S : 0), ty2 - 4 * S, 12 * S, 12 * S, 6 * S, muted ? T_LBL : U_WHITE);
        ob_add(OB_VOL, 0, x, by, vw, bh);
        x += vw;
    }
    {                                                           /* 오른쪽 끝: 메뉴 · 리셋 · 전원 */
        uint32_t rw = 0;
        for (int i = 0; i < nr; i++) rw += btn_w(&right[i], compact) + gap;
        uint32_t rx = D.w > rw + 8 * S ? D.w - rw - 8 * S : x;
        if (rx < x + sepw) rx = x + sepw;
        for (int i = 0; i < nr; i++) { uint32_t w = btn_w(&right[i], compact); btn_draw(&right[i], rx, w, compact); rx += w + gap; }
    }
bottom_bar:
    st_draw();                                                  /* 2.4.5 늘 보이는 표시 */
    if (!(ov_on & 2)) { ov_dirty = 0; return; }
    /* ===== 2.4.4 오른쪽: 드라이브 판 (세로) ===== */
    rp_layout();
    ui_rframe(rp_x, rp_y, rp_w, rp_h, 10 * S, T_LINE, T_BG);
    uint32_t leds = core->leds ? core->leds() : 0, hl = core->hdd_leds ? core->hdd_leds() : 0;
    uint32_t cx = rp_x + 8 * S, cw = rp_w - 16 * S, cy = rp_y + 8 * S, ch = RP_CH;
    small_text(cx + 4 * S, cy, "드라이브", T_LBL, 0);
    { const char *k1 = hk_label(HK_DISKPOP); uint32_t kw = ui_sw(k1) + 10 * S; if (k1[0]) { ui_rrect(cx + cw - kw, cy, kw, SLH + 2 * S, 3 * S, C_SHADOW); small_text(cx + cw - kw + 5 * S, cy + S, k1, C_WARN, 0); } }
    cy += SLH + 8 * S;
    for (int d = 0; d < ndrives() + hdd_n(); d++) {
        int is_h = d >= ndrives(), u = d - ndrives();
        if (!is_h && !drive_ok(d)) continue;
        const char *n = is_h ? (core->hdd_name ? core->hdd_name(u) : 0) : (core->media_name ? core->media_name(d) : 0);
        int busy = is_h ? (hl >> u) & 1 : (leds >> d) & 1;
        int hot = ob_hover >= 0 && ob_hits[ob_hover].kind == (is_h ? OB_HDD : OB_DRIVE) && ob_hits[ob_hover].arg == (is_h ? u : d);
        uint8_t bg = hot ? T_HOT : T_CARD;
        ui_rframe(cx, cy, cw, ch, 8 * S, busy ? C_WARN : T_LINE, bg);
        uint32_t isz = ch - 16 * S;                              /* 판이 좁으면 아이콘도 작게 (모니터마다 여백 폭이 다름) */
        if (isz > cw / 5) isz = cw / 5;
        if (isz < LH * 2 / 3) isz = LH * 2 / 3;
        uint32_t iy = cy + (ch - isz) / 2;
        if (busy) {                                             /* 동작 중이면 아이콘을 노랗게 켬 (USB Icons 그림이어도 모양만 노랗게) */
            if (icon_kind[is_h ? ICON_HDD : ICON_DRIVE]) { int ic = is_h ? ICON_HDD : ICON_DRIVE; draw_rgba_scaled(cx + 8 * S, iy, isz, isz, icon_px[ic], icon_w[ic], icon_h[ic], 1, C_WARN, bg, 0); }
            else draw_icon_hd(cx + 8 * S, iy, isz, is_h ? ICON_HDD : ICON_DRIVE, C_WARN, C_WARN, bg);
        } else draw_icon_hd(cx + 8 * S, iy, isz, is_h ? ICON_HDD : ICON_DRIVE, n ? T_TXT : T_OFF, n ? T_ACC : T_OFF, bg);
        uint32_t tx = cx + 12 * S + isz, tw = cw > tx - cx + 5 * S ? cw - (tx - cx) - 5 * S : 0;
        const char *key = is_h ? (u == 0 ? hk_label(HK_H1INS) : u == 1 ? hk_label(HK_H2INS) : 0) : d == 0 ? hk_label(HK_D1INS) : d == 1 ? hk_label(HK_D2INS) : 0;   /* 2.8.6 */
        if (key && !key[0]) key = 0;
        uint32_t kw = key ? ui_sw(key) + 8 * S : 0, lw = tw > kw + 3 * S ? tw - kw - 3 * S : tw;
        char lb[48];
        str_cpy(lb, sizeof lb, is_h ? "하드 " : "드라이브 ");
        num_cat(lb, sizeof lb, (is_h ? u : d) + 1);
        int sl = is_h ? (core->hdd_slot ? core->hdd_slot() : -1) : (core->media_slot ? core->media_slot(d) : -1);
        if (sl >= 0) {                                          /* 슬롯은 자리가 있을 때만 */
            char t[48]; str_cpy(t, sizeof t, lb); str_cat(t, sizeof t, " · S"); num_cat(t, sizeof t, sl);
            if (ui_sw(t) <= lw) str_cpy(lb, sizeof lb, t);
        }
        if (ui_sw(lb) > lw) { str_cpy(lb, sizeof lb, is_h ? "HD " : "D"); num_cat(lb, sizeof lb, (is_h ? u : d) + 1); }   /* 아주 좁으면 짧게 */
        if ((is_h ? hwp[u] : wp[d]) && ui_sw(lb) + ui_sw(" · 금지") <= lw) str_cat(lb, sizeof lb, " · 금지");
        small_ell(tx, cy + 6 * S, lb, busy ? C_WARN : T_LBL, lw);
        if (key) { ui_rrect(cx + cw - kw - 5 * S, cy + 6 * S, kw, SLH + 2 * S, 3 * S, T_CHIP); small_text(cx + cw - kw - S, cy + 7 * S, key, T_ACC, 0); }
        if (n && text_w(n) <= tw) big_ell(tx, cy + 9 * S + SLH, n, T_TXT, tw);   /* 이름이 길면 작은 글씨 */
        else if (n) small_ell(tx, cy + 11 * S + SLH, n, T_TXT, tw);
        else small_ell(tx, cy + 11 * S + SLH, ui_sw("비어 있음 · 눌러서 넣기") <= tw ? "비어 있음 · 눌러서 넣기" : "비어 있음", T_OFF, tw);
        ob_add(is_h ? OB_HDD : OB_DRIVE, is_h ? u : d, cx, cy, cw, ch);
        cy += ch + 6 * S;
    }
    {                                                           /* 아래: 마우스 안내 · 지금 속도 */
        cy += 4 * S;
        fe_fill(cx, cy, cw, S, T_LINE); cy += 6 * S;
        const char *l[3];
        if (m_capture) { l[0] = "Apple 마우스"; l[1] = "Ctrl+Alt = PC 마우스"; l[2] = 0; }
        else if (mouse_n) { l[0] = "누르면 디스크 메뉴"; l[1] = machine_mouse() ? "화면 누르기 = Apple 마우스" : "오른쪽 단추 = F11 메뉴"; l[2] = 0; }
        else { l[0] = "F1 디스크 메뉴"; l[1] = "F11 메뉴"; l[2] = 0; }
        for (int i = 0; l[i] && i < 2; i++) { small_ell(cx + 4 * S, cy, l[i], T_LBL, cw - 8 * S); cy += SLH + 3 * S; }
        char t2[64];
        str_cpy(t2, sizeof t2, "지금 "); num_cat(t2, sizeof t2, measured_speed); str_cat(t2, sizeof t2, "%");
        if (paused) str_cpy(t2, sizeof t2, "멈춤 · Pause로 계속");
        small_ell(cx + 4 * S, cy, t2, paused ? C_WARN : T_ACC, cw - 8 * S);
    }
    ov_dirty = 0;
}

static void ov_draw_fwd(void) { ov_draw(); }
/* 막대 안 바뀐 것이 있나 (드라이브 불·이름·속도 …): 바뀌었으면 다시 그림 */
static void ov_check(void)
{
    if (!ov_on || !core) return;
    char s[320] = "";
    uint32_t leds = core->leds ? core->leds() : 0, hl = core->hdd_leds ? core->hdd_leds() : 0;
    for (int d = 0; d < ndrives(); d++) { const char *n = core->media_name ? core->media_name(d) : 0; str_cat(s, sizeof s, n ? n : "-"); str_cat(s, sizeof s, (leds >> d) & 1 ? "*" : "."); str_cat(s, sizeof s, wp[d] ? "w" : "."); }
    for (int u = 0; u < hdd_n(); u++) { const char *n = core->hdd_name ? core->hdd_name(u) : 0; str_cat(s, sizeof s, n ? n : "-"); str_cat(s, sizeof s, (hl >> u) & 1 ? "*" : "."); }
    num_cat(s, sizeof s, monitor); num_cat(s, sizeof s, scanlines); num_cat(s, sizeof s, caps); num_cat(s, sizeof s, joy_mode);
    num_cat(s, sizeof s, speed_sel); num_cat(s, sizeof s, volume); num_cat(s, sizeof s, muted); num_cat(s, sizeof s, paused);
    num_cat(s, sizeof s, m_capture); num_cat(s, sizeof s, ob_hover); num_cat(s, sizeof s, measured_speed / 5);
    if (strcmp(s, ov_sig)) { str_cpy(ov_sig, sizeof ov_sig, s); ov_dirty = 1; }
}

/* 매 프레임 (화면 줄을 그린 뒤) */
static void ov_tick(void)
{
    if (menu_open) return;
    rp_layout();
    st_layout();
    if (st_on && !(ov_on & 4) && D.fb) { ov_on |= 4; ov_dirty = 1; }   /* 2.4.5: 늘 보이는 표시 */
    if (!st_on && (ov_on & 4)) { ov_on &= ~4; screen_redraw(); }
    if ((ov_on & 3) && (int32_t)(now_ms() - ov_until) >= 0 && !(ptr_used && !m_capture && ov_contains(ptr_x, ptr_y))) { ov_hide(); return; }
    ov_check();
    if (ov_on && ov_dirty) ov_draw();
}

/* ---- 2.4.3 팝업 메뉴 (메뉴 막대 없이 그 자리에) ---- */
static int pop_ralign;                      /* 2.4.4: 다음 팝업은 x가 오른쪽 끝 */
static void pop_open(const Menu *m, uint32_t x, uint32_t y, int up)
{
    menu_open = 1; dialog = 0; depth = 0; bar_sel = 0;
    pop_mode = 1; pop_x = x; pop_y = y; pop_up = (uint32_t)up;
    open_level(m);
    pop_ralign_now = pop_ralign; pop_ralign = 0;
    menu_redraw_full();
}
static void pop_disks(void) { rp_layout(); pop_ralign = 1; pop_open(&m_disks, rp_x - 6 * S, rp_y, 0); }   /* F1: 디스크 팝업 (드라이브 판 왼쪽) */   /* F1: 디스크 팝업 (드라이브 막대 위) */

/* ---- 막대 단추 누름 ---- */
static void ob_click(int i, uint32_t px, int button)
{
    const ObHit *h = &ob_hits[i];
    ov_until = now_ms() + OV_MS; if (!ov_until) ov_until = 1;      /* 보이는 막대만 그대로 더 */
    switch (h->kind) {
    case OB_MOUSE:                                              /* PC 마우스 → Apple 마우스 */
        if (machine_mouse()) capture_set(1);
        else toast("이 구성에는 Apple 마우스가 없음", "기기 구성 → 슬롯카드변경에서 마우스 카드, 또는 조이스틱 = 마우스");
        return;
    case OB_MACH: menu_open = 1; bar_sel = 0; depth = 0; slots_open(); menu_redraw_full(); break;   /* 기기 구성 */
    case OB_MON: act_monitor_next(); break;
    case OB_SCAN: act_scan(); break;
    case OB_CAPS: caps = !caps; break;
    case OB_JOY: act_joy_next(); break;
    case OB_SAVE: pop_open(&m_save, h->x, h->y + h->h + 4 * S, 0); return;   /* 2.4.3 팝업: 빠른 저장 / 새 파일 */
    case OB_LOAD: pop_open(&m_load, h->x, h->y + h->h + 4 * S, 0); return;
    case OB_PAUSE: act_pause(); break;
    case OB_SHOT: ov_hide(); do_screenshot(); break;
    case OB_SPEED: act_speed(h->arg); break;
    case OB_MUTE: muted = !muted; settings_save(); break;
    case OB_VOL: { int v = (int)((px - h->x) * 100 / (h->w ? h->w : 1)); v = (v + 5) / 10 * 10; volume = v < 0 ? 0 : v > 100 ? 100 : v; muted = 0; settings_save(); break; }
    case OB_MENU: menu_key(MK_TOGGLE, 0); break;
    case OB_RESET: core->reset(0); break;
    case OB_POWER: core->reset(1); toast("전원을 다시 켬", 0); break;
    case OB_DRIVE:
        if (button == 2) { disk_eject(h->arg); settings_save(); }    /* 오른쪽 단추 = 꺼내기 */
        else { static const Menu *const dm[4] = { &m_drive1, &m_drive2, &m_drive3, &m_drive4 }; pop_ralign = 1; pop_open(dm[h->arg & 3], h->x - 6 * S, h->y, 0); }   /* 2.4.3 팝업: 그 드라이브 메뉴 */
        return;
    case OB_HDD:
        if (button == 2) { hdd_eject(h->arg); settings_save(); }
        else { pop_ralign = 1; pop_open(h->arg ? &m_hdd2 : &m_hdd1, h->x - 6 * S, h->y, 0); }
        return;
    }
    ov_dirty = 1;
}

/* ---- 메뉴·창 위 마우스 ---- */
static uint32_t dd_h(int d) { uint32_t h = 12 * S; for (int i = 0; i < open_menu[d]->n; i++) h += item_h(&open_menu[d]->items[i]); return h; }
/* 가리킨 곳: 1 = 메뉴 막대(*a = 막대 번호), 2 = 드롭다운(*a = 깊이, *b = 항목), 0 = 없음 */
static int menu_hit(uint32_t x, uint32_t y, int *a, int *b)
{
    for (int d = depth - 1; d >= 0; d--) {
        uint32_t h = dd_h(d);
        if (x < open_x[d] || x >= open_x[d] + open_w[d] || y < open_y[d] || y >= open_y[d] + h) continue;
        uint32_t iy = open_y[d] + 6 * S;
        for (int i = 0; i < open_menu[d]->n; i++) {
            uint32_t ih = item_h(&open_menu[d]->items[i]);
            if (y >= iy && y < iy + ih) { *a = d; *b = i; return 2; }
            iy += ih;
        }
        *a = d; *b = -1; return 2;
    }
    if (y < bar_h() && !pop_mode) {
        for (int i = 0; i < BAR_N; i++) { uint32_t bx = bar_x(i) - 10 * S, w = bar_lw(i) + 20 * S; if (x >= bx && x < bx + w) { *a = i; return 1; } }
        *a = -1; return 1;
    }
    return 0;
}
static int item_pickable(const MenuItem *it) { if (!it->label) return 0; int st = item_state(it); return st == 1 || st == 2; }
static void menu_hover(uint32_t x, uint32_t y)
{
    int a = -1, b = -1, k = menu_hit(x, y, &a, &b);
    if (k == 1 && a >= 0 && depth > 0 && a != bar_sel) { bar_sel = a; depth = 0; open_level(bar_menus[bar_sel]); menu_redraw_full(); return; }
    if (k == 2 && b >= 0 && item_pickable(&open_menu[a]->items[b])) {
        if (depth > a + 1 && open_sel[a] == b) return;          /* 2.5.1: 하위 메뉴가 열린 항목 위 = 그대로 (하위 메뉴로 가는 길) */
        if (depth > a + 1) { depth = a + 1; menu_redraw_full(); }
        if (open_sel[a] != b) { open_sel[a] = b; menu_dirty = 1; }
        const MenuItem *it = &open_menu[a]->items[b];
        if (it->sub && item_state(it) > 0 && depth == a + 1) { open_level(it->sub); menu_redraw_full(); }   /* 2.5.1: ▶ 항목은 가리키면 하위 메뉴 */
    }
}
static void menu_click(uint32_t x, uint32_t y)
{
    int a = -1, b = -1, k = menu_hit(x, y, &a, &b);
    if (k == 1) {
        if (a < 0) return;
        if (bar_sel == a && depth > 0) { depth = 1; menu_redraw_full(); return; }   /* 2.5.1: 이미 열린 메뉴를 누르면 그대로 (가리키기로 열린 것을 누르면 닫히던 문제) */
        bar_sel = a; depth = 0; open_level(bar_menus[bar_sel]); menu_redraw_full();
        return;
    }
    if (k == 2) {
        if (b < 0 || !item_pickable(&open_menu[a]->items[b])) return;
        if (depth > a + 1) { depth = a + 1; menu_redraw_full(); }
        open_sel[a] = b;
        menu_key(0x1C, 0);                                      /* Enter: 하위 메뉴 열기 또는 실행 */
        return;
    }
    menu_close();                                               /* 메뉴 밖 */
}

/* 창 위 누름 (창마다 그릴 때 남긴 자리) */
static int in_rect(uint32_t x, uint32_t y, uint32_t rx, uint32_t ry, uint32_t rw, uint32_t rh) { return x >= rx && x < rx + rw && y >= ry && y < ry + rh; }
static void dialog_click(uint32_t x, uint32_t y)
{
    menu_dirty = 1;
    if (dialog == 7) { keyed_click(x, y); return; }            /* 2.6.0 단축키 바꾸기 */
    if (dialog == 8) return;                                    /* 2.7.0 USB 전체 용량: 키보드만 (Enter·Esc) */
    if (dialog == 9) { kit_click(x, y); return; }               /* 2.9.3 진단 키트: 탭 */
    if (dialog == 1) {
        if (!chg_rh || x < chg_lx || x >= chg_lx + chg_lw || y < chg_ly) return;
        int i = ch_top + (int)((y - chg_ly) / chg_rh);
        if (i >= ch_n || i >= ch_top + chg_vis) return;
        if (i == ch_sel || (ch_list[i].is_dir && !strcmp(ch_list[i].name, ".."))) { ch_sel = i; ch_enter(); }   /* 고른 줄을 다시 누르면 넣기·열기, ..은 한 번에 위 폴더 */
        else { ch_sel = i; ch_remember(); }                       /* 2.7.5: 누른 줄도 기억 */
        return;
    }
    if (dialog == 4) {
        for (int t = 0; t < 3; t++) if (in_rect(x, y, pcg_tab_x[t], pcg_tab_y, pcg_tab_w[t], pcg_tab_h)) { if (!pc_confirm) pc_tab_go(t); return; }
        if (pc_confirm) return;
        if (pc_tab < 2) {
            if (!pcg_row_h || !in_rect(x, y, pcg_row_x, pcg_row_y, pcg_row_w, pcg_row_h * (uint32_t)pcg_row_n)) return;
            int i = (int)((y - pcg_row_y) / pcg_row_h);
            if (i == pc_tsel) slots_key(0x1C, 0, 0, 0, 0, 0); else pc_tsel = i;
            return;
        }
        for (int r = 0; r < pcg_port_n; r++)
            if (in_rect(x, y, pcg_port_x, pcg_port_y[r], pcg_port_w, pcg_port_h)) { pc_sel = pcg_port_i[r]; pc_focus = 0; pc_lib = 0; return; }
        if (pcg_lib_h && in_rect(x, y, pcg_lib_x, pcg_lib_y, pcg_lib_w, pcg_lib_h * (uint32_t)pcg_lib_n)) {
            int i = pcg_lib_top + (int)((y - pcg_lib_y) / pcg_lib_h);
            if (pc_focus && i == pc_lib) slots_key(0x1C, 0, 0, 0, 0, 0);
            else { if (!pc_focus) slots_key(0x1C, 0, 0, 0, 0, 0); pc_lib = i; }
        }
        return;
    }
    if (dialog == 2 || dialog == 3) { dialog = 0; menu_redraw_full(); }   /* 키 안내·정보: 누르면 닫기 */
}

/* ---- 포인터 그림 ---- */
#define PTR_MAX 72
static uint8_t ptr_save[PTR_MAX * PTR_MAX * 4];
static uint32_t ptr_sx, ptr_sy, ptr_sw, ptr_sh;
static int ptr_drawn, ptr_built;
static uint8_t ptr_builtin[48 * 48 * 4];
static void ptr_restore(void)
{
    if (!ptr_drawn || !D.fb) return;
    uint32_t bpp = D.bpp == 1 ? 1 : 4;
    for (uint32_t r = 0; r < ptr_sh; r++) memcpy(D.fb + (uintptr_t)(ptr_sy + r) * D.pitch + ptr_sx * bpp, ptr_save + r * ptr_sw * bpp, ptr_sw * bpp);
    mark_dirty(ptr_sy, ptr_sh);
    ptr_drawn = 0;
}
static void ptr_draw(void)
{
    if (!D.fb) return;
    const uint8_t *px;
    uint32_t sw, sh;
    if (icon_kind[ICON_POINTER] == 2 || icon_kind[ICON_POINTER] == 1) { px = icon_px[ICON_POINTER]; sw = icon_w[ICON_POINTER]; sh = icon_h[ICON_POINTER]; }
    else {
        if (!ptr_built) {                                       /* 본체 그림: 바탕 = 테두리(어두움), 강조 = 안(흰색) */
            for (int i = 0; i < 48 * 48; i++) {
                uint32_t am = ((icon_hd[ICON_POINTER][0][i >> 1] >> ((i & 1) * 4)) & 15) * 17, aa = ((icon_hd[ICON_POINTER][1][i >> 1] >> ((i & 1) * 4)) & 15) * 17;
                uint32_t oa = aa + am * (255 - aa) / 255;
                uint8_t *d = &ptr_builtin[i * 4];
                uint32_t c = oa ? (255 * aa) / oa : 0;
                d[0] = d[1] = d[2] = (uint8_t)(c > 255 ? 255 : c); d[3] = (uint8_t)oa;
            }
            ptr_built = 1;
        }
        px = ptr_builtin; sw = sh = 48;
    }
    int mono = icon_kind[ICON_POINTER] == 1;
    uint32_t sz = 22 * (S > 3 ? 3 : S), bpp = D.bpp == 1 ? 1 : 4;
    if (sz > PTR_MAX) sz = PTR_MAX;
    if (ptr_x >= D.w || ptr_y >= D.h) return;
    uint32_t w = sz, h = sz;
    if (ptr_x + w > D.w) w = D.w - ptr_x;
    if (ptr_y + h > D.h) h = D.h - ptr_y;
    ptr_sx = ptr_x; ptr_sy = ptr_y; ptr_sw = w; ptr_sh = h;
    for (uint32_t r = 0; r < h; r++) memcpy(ptr_save + r * w * bpp, D.fb + (uintptr_t)(ptr_y + r) * D.pitch + ptr_x * bpp, w * bpp);
    for (uint32_t oy = 0; oy < h; oy++) {
        uint32_t sy0 = oy * sh / sz, sy1 = (oy + 1) * sh / sz;
        if (sy1 <= sy0) sy1 = sy0 + 1;
        uint8_t *row = D.fb + (uintptr_t)(ptr_y + oy) * D.pitch;
        for (uint32_t ox = 0; ox < w; ox++) {
            uint32_t sx0 = ox * sw / sz, sx1 = (ox + 1) * sw / sz, t[4] = { 0, 0, 0, 0 }, n = 0;
            if (sx1 <= sx0) sx1 = sx0 + 1;
            for (uint32_t yy = sy0; yy < sy1; yy++)
                for (uint32_t xx = sx0; xx < sx1; xx++, n++) {
                    const uint8_t *q = &px[(yy * sw + xx) * 4];
                    uint32_t a = q[3];
                    if (mono) { t[0] += 255 * a; t[1] += 255 * a; t[2] += 255 * a; }
                    else { t[0] += q[0] * a; t[1] += q[1] * a; t[2] += q[2] * a; }
                    t[3] += a;
                }
            uint32_t a = t[3] / n;
            if (!a) continue;
            uint32_t c[3] = { t[0] / t[3], t[1] / t[3], t[2] / t[3] };
            if (D.bpp == 1) {                                   /* 8비트 화면: 반 넘게 덮인 점만, 흰색 / 그림자 */
                if (a >= 128) row[ptr_x + ox] = (uint8_t)(UI_DAC + ((c[0] + c[1] + c[2]) > 384 ? U_WHITE : C_SHADOW));
                continue;
            }
            uint32_t *pp = (uint32_t *)row + ptr_x + ox, old = *pp, o[3];
            if (D.bgr) { o[0] = (old >> 16) & 255; o[1] = (old >> 8) & 255; o[2] = old & 255; }
            else { o[2] = (old >> 16) & 255; o[1] = (old >> 8) & 255; o[0] = old & 255; }
            for (int k = 0; k < 3; k++) o[k] = (o[k] * (255 - a) + c[k] * a) / 255;
            *pp = rgb32(o[0], o[1], o[2]);
        }
    }
    mark_dirty(ptr_y, h);
    ptr_drawn = 1;
}
static int ptr_wanted(void)
{
    if (!mouse_n || !ptr_used || m_capture) return 0;
    if (menu_open) return 1;
    if (ov_contains(ptr_x, ptr_y)) return 1;                    /* 2.4.9: 막대·드라이브 판·배지 위에서는 숨기지 않음 */
    return now_ms() - ptr_moved < PTR_MS;                        /* 기계 화면 위: 0.8초 움직이지 않으면 숨김 */
}

/* ---- 매 프레임 처음: 마우스 읽기 ---- */
static void mouse_frame(void)
{
    if (!P.mouse_read) { mouse_n = 0; return; }
    int dx = 0, dy = 0, dz = 0, b = 0;
    mouse_n = P.mouse_read(&dx, &dy, &dz, &b, mouse_nm, sizeof mouse_nm);
    if (mouse_n < 0) mouse_n = 0;
    if (dx || dy || dz || b != kit_mb) { kit_mev++; kit_mdx = dx; kit_mdy = dy; kit_mdz = dz; kit_mb = b; kit_mx += dx; kit_my += dy; }   /* 2.9.3 진단 키트 */
    {   /* 2.7.6 진단: 움직이던 중 마우스 자료가 0.1~2초 끊긴 횟수와 가장 긴 끊김 (정보 창에 보임) */
        static uint32_t last_mv, prev_frame;
        uint32_t t = now_ms();
        if (prev_frame && t - prev_frame > diag_frame_max && t - prev_frame < 5000) diag_frame_max = t - prev_frame;   /* 가장 긴 프레임 사이 */
        prev_frame = t;
        if (dx || dy) {
            static uint32_t avg16;                              /* 2.9.7: 이어서 움직일 때 프레임당 평균 이동량 x16 */
            uint32_t gap = last_mv ? t - last_mv : 0, mag = (uint32_t)((dx < 0 ? -dx : dx) + (dy < 0 ? -dy : dy));
            if (gap >= 100 && gap < 2000) {
                diag_gaps++; if (gap > diag_gap_max) diag_gap_max = gap;
                if (mag >= avg16 / 16 * 4 + 12) { diag_fjump++; if (gap > diag_fjump_max) diag_fjump_max = gap; }   /* 쉬었다 크게 튐 = 그사이 자료가 안 옴 */
            } else if (gap < 100) avg16 = avg16 - avg16 / 16 + mag;
            last_mv = t;
            diag_moves++;
        }
    }
    if (NO_POINTER) {                                           /* 2.9.9: 마우스는 Apple II 안에서만 */
        int want = cap_mode && machine_mouse() && !menu_open && !paused;
        if (!want) {
            if (m_capture && core && core->mouse_input && joy_mode != 3) core->mouse_input(0, 0, 0);   /* 단추를 뗀 것으로 */
            if (m_capture && joy_mode == 3) ms_b = 0;
            m_capture = 0;
            return;
        }
        m_capture = 1;
        if (joy_mode == 3) {
            ms_x += dx; ms_y += dy;
            if (ms_x < 0) ms_x = 0;
            if (ms_x > 255) ms_x = 255;
            if (ms_y < 0) ms_y = 0;
            if (ms_y > 255) ms_y = 255;
            ms_b = b;
        } else if (core->mouse_input) core->mouse_input(dx, dy, b & 1);
        return;
    }
    if (!ptr_init) { ptr_init = 1; ptr_x = D.w / 2; ptr_y = D.h / 2; }
    int press = b & ~ptr_btn_prev;
    ptr_btn_prev = b;
    if (m_capture) {                                            /* 기계가 씀 */
        if (menu_open || !machine_mouse()) { capture_set(0); return; }
        if (paused) return;
        if (joy_mode == 3) {
            ms_x += dx; ms_y += dy;
            if (ms_x < 0) ms_x = 0;
            if (ms_x > 255) ms_x = 255;
            if (ms_y < 0) ms_y = 0;
            if (ms_y > 255) ms_y = 255;
            ms_b = b;
        } else if (core->mouse_input) core->mouse_input(dx, dy, b & 1);
        return;
    }
    if (!mouse_n) return;
    uint32_t now = now_ms();
    if (dx || dy) {
        int nx = (int)ptr_x + dx * (int)S, ny = (int)ptr_y + dy * (int)S;
        ptr_x = (uint32_t)(nx < 0 ? 0 : nx >= (int)D.w ? (int)D.w - 1 : nx);
        ptr_y = (uint32_t)(ny < 0 ? 0 : ny >= (int)D.h ? (int)D.h - 1 : ny);
        ptr_used = 1; ptr_moved = now;
        if (menu_open) { if (!dialog) menu_hover(ptr_x, ptr_y); }
        else {
            if (ptr_y < 3 * S) ov_show_part(3);                 /* 2.4.5: 위끝 = 도구 막대 + 드라이브 판 */
            else if (ptr_x >= D.w - 3 * S) ov_show_part(2);     /* 2.4.4 오른쪽 끝 = 드라이브 판 (여백이 좁을 때) */
            else if (ov_contains(ptr_x, ptr_y)) { ov_until = now + OV_MS; if (!ov_until) ov_until = 1; }   /* 막대 위면 더 */
            int h = ob_at(ptr_x, ptr_y);
            if (h != ob_hover) { ob_hover = h; ov_dirty = 1; }
        }
    }
    if (press || dz) { ptr_used = 1; ptr_moved = now; }
    if (menu_open) {
        if (press & 1) { if (dialog) dialog_click(ptr_x, ptr_y); else menu_click(ptr_x, ptr_y); }
        if (press & 2) menu_key(0x01, 0);                       /* 오른쪽 단추 = Esc (뒤로) */
        if (dz) { int n = dz > 0 ? dz : -dz; if (n > 5) n = 5; for (int i = 0; i < n; i++) menu_key(dz > 0 ? 0x48 : 0x50, 1); }   /* 휠 = ↑/↓ */
        return;
    }
    int h = ob_at(ptr_x, ptr_y);
    if (dz && h >= 0 && (ob_hits[h].kind == OB_VOL || ob_hits[h].kind == OB_MUTE)) {   /* 음량 위 휠 */
        volume += dz > 0 ? 10 : -10; if (volume < 0) volume = 0; if (volume > 100) volume = 100;
        settings_save(); ov_show_part(1);
    }
    if (press & 1) {
        if (h >= 0) ob_click(h, ptr_x, 1);
        else if (ov_contains(ptr_x, ptr_y)) ov_show_part((ov_on & 1) && ptr_y < ovt_h ? 1 : 2);
        else if (cap_mode && machine_mouse()) capture_set(1);   /* 화면을 누르면 Apple 마우스 (2.9.3: 마우스 설정이 '쓰지 않음'이면 안 함) */
    }
    if (press & 2) {
        if (h >= 0 && (ob_hits[h].kind == OB_DRIVE || ob_hits[h].kind == OB_HDD)) ob_click(h, ptr_x, 2);
        else if (!ov_contains(ptr_x, ptr_y)) menu_key(MK_TOGGLE, 0);    /* 화면 위 오른쪽 단추 = 메뉴 */
    }
}
