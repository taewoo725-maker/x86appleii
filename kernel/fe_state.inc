/* 만든이: KimTaeWoo
 * 도와준이: Lee.J.H */
/*
 * fe_state.inc - 0.8 상태 저장·불러오기, 화면 저장(PNG), 새 디스크 만들기, 알림 (fe.c가 fe_menu.inc 다음에 포함)
 * X86MSX 2.10 fe_state.inc와 같은 방식 (상태 = 머리 + 코어 구조체, 디스크는 경로만 저장하고 파일에서 다시 넣음)
 *
 * 상태 파일: \STATES\<기종>\QUICK.STA (F8 저장 / F7 불러오기), \STATES\<기종>\STATE0001.STA … (Alt+F8 / Alt+F7 목록)
 *   기종마다 폴더가 따로라서 IIe·IIc가 들어와도 섞이지 않는다. 머리에 기기 구성(슬롯·드라이브 포트)과 디스크 경로가 있어,
 *   불러올 때 구성이 다르면 machine.ini를 저장 때 구성으로 바꾸고 기계를 다시 조립한 뒤 상태를 넣는다.
 * 화면 저장: \SCREENSHOTS\X86APPLEII_0001.PNG … (PrtScr), 560x384 (한 줄을 두 번), 지금 모니터 색
 * 새 디스크: \DISKS\이름.DSK/.PO — DOS 3.3 데이터 디스크, ProDOS 빈 볼륨, 포맷 안 된 빈 디스크
 */
#define MACH_ID   (mach()->id)              /* 1.1: 기종마다 */
#define ST_DIR    "0:\\STATES"
static char st_mdir_b[48], st_quick_b[64];
static const char *st_mdir(void) { str_cpy(st_mdir_b, sizeof st_mdir_b, ST_DIR "\\"); str_cat(st_mdir_b, sizeof st_mdir_b, MACH_ID); return st_mdir_b; }
static const char *st_quick(void) { str_cpy(st_quick_b, sizeof st_quick_b, st_mdir()); str_cat(st_quick_b, sizeof st_quick_b, "\\QUICK.STA"); return st_quick_b; }
#define ST_MDIR   st_mdir()
#define SHOT_DIR  "0:\\SCREENSHOTS"
#define ST_QUICK  st_quick()
#define ST_MAGIC  "X86A2ST2"            /* 0.9: 하드 디스크 경로가 더해짐 */
#define ST_OFF    0u                    /* 작업 메모리: 0~4 MiB 상태, 4~8 MiB PNG, 8 MiB~ 새 디스크 */
#define ST_MAX    (4u << 20)
#define SHOT_OFF  (4u << 20)
#define SHOT_MAX  (4u << 20)
#define ND_OFF    (8u << 20)

typedef struct {
    char magic[8];
    uint32_t header_size, core_size;
    char build[16];
    char machine[16];
    uint8_t card[8], drv[8][2];         /* 기기 구성 (SC_*, 드라이브 포트) */
    char dpath[NDRV][256];
    int32_t wp[NDRV];
    int32_t speed_sel, disk_turbo;
    char hpath[NHDD][256];              /* 0.9 하드 디스크 */
    int32_t hwp[NHDD];
    uint16_t year; uint8_t mon, day, hour, min, sec, pad;
    uint8_t boot64;                     /* 1 = UEFI(64비트)에서 저장. 구조체 배치가 달라 레거시(32비트)와 섞어 쓸 수 없음 */
    uint8_t reserved[63];
} StHeader;

static int st_ready(void) { return P.scratch && P.scratch_size >= ND_OFF + (1u << 20) && P.read_file && P.write_file && P.create && core && core->state_save; }

/* ---------------- 알림 (0.8: 모든 알림을 기계 화면 가운데에 잠깐 뜨는 카드로) ----------------
 * 메뉴가 열려 있으면 기다렸다가 닫힌 뒤 띄운다. 떠 있는 동안 매 프레임 다시 그려서 바뀐 화면 줄에 지워지지 않게 하고,
 * 사라질 때 그 아래 화면 줄을 다시 그린다. */
static char toast_t[96], toast_s[384];
static char toast_l[4][192];                  /* 2.2.1: 긴 알림은 " · "에서 줄을 나눠 4줄까지 */
static int toast_nl;
static uint32_t toast_until;
static int toast_pending;
static uint32_t toast_x, toast_y, toast_w, toast_h;
static void toast(const char *title, const char *sub)
{
    if (toast_shown) { toast_shown = 0; row_invalidate(); }      /* 앞 알림 자리는 다음 화면 그리기가 덮음 */
    str_cpy(toast_t, sizeof toast_t, title);
    str_cpy(toast_s, sizeof toast_s, sub ? sub : "");
    str_cpy(msg, sizeof msg, title);
    if (sub && sub[0]) { str_cat(msg, sizeof msg, ": "); str_cat(msg, sizeof msg, sub); }
    toast_pending = 1;
}
static void toast_clear(void)
{
    if (!toast_shown) return;
    toast_shown = 0;
    fe_fill(toast_x, toast_y, toast_w + 6 * S, toast_h + 8 * S, U_BLACK);
    row_invalidate();
    if (core) draw_screen(core->frame());
    side_draw(1);
}
/* fe_frame에서 (메뉴가 닫혀 있을 때, 화면을 그린 뒤) */
static void toast_tick(void)
{
    if (!D.fb) return;
    if (toast_pending) {
        toast_pending = 0;
        uint32_t lim = scr_w - 56 * S;                          /* 줄 나누기: " · " 조각을 한 줄에 들어가는 만큼 */
        toast_nl = 0;
        toast_l[0][0] = 0;
        const char *p = toast_s;
        while (*p && toast_nl < 4) {
            char piece[192]; int k = 0;
            const char *q = p;
            while (*q && !(q[0] == ' ' && (uint8_t)q[1] == 0xC2 && (uint8_t)q[2] == 0xB7 && q[3] == ' ') && k < 190) piece[k++] = *q++;
            piece[k] = 0;
            char t[192]; str_cpy(t, sizeof t, toast_l[toast_nl]);
            if (t[0]) str_cat(t, sizeof t, " \xC2\xB7 ");
            str_cat(t, sizeof t, piece);
            if (toast_l[toast_nl][0] && ui_sw(t) > lim) { if (toast_nl == 3) break; toast_nl++; str_cpy(toast_l[toast_nl], sizeof toast_l[0], piece); }
            else str_cpy(toast_l[toast_nl], sizeof toast_l[0], t);
            p = *q ? q + 4 : q;
        }
        if (toast_s[0]) toast_nl++;
        toast_until = now_ms() + 2500 + (toast_nl > 1 ? (uint32_t)(toast_nl - 1) * 1500 : 0);
        if (!toast_until) toast_until = 1;
    }
    if (!toast_until) return;
    if ((int32_t)(now_ms() - toast_until) >= 0) { toast_until = 0; toast_clear(); return; }
    uint32_t tw = text_w(toast_t), sw = 0;
    for (int i = 0; i < toast_nl; i++) { uint32_t w = ui_sw(toast_l[i]); if (w > sw) sw = w; }
    toast_w = (tw > sw ? tw : sw) + 48 * S;
    if (toast_w < 320 * S) toast_w = 320 * S;
    if (toast_w > scr_w - 24 * S) toast_w = scr_w - 24 * S;
    toast_h = toast_nl ? LH + (uint32_t)toast_nl * SLH + 30 * S : LH + 26 * S;
    toast_x = scr_x + (scr_w - toast_w) / 2;
    toast_y = scr_y + (scr_h - toast_h) / 2;
    ui_rrect(toast_x + 3 * S, toast_y + 5 * S, toast_w, toast_h, 10 * S, C_SHADOW);
    ui_rframe(toast_x, toast_y, toast_w, toast_h, 10 * S, C_ACC, C_CARD);
    uint32_t inner = toast_w - 32 * S;
    uint32_t t1 = tw < inner ? tw : inner;
    big_ell(toast_x + (toast_w - t1) / 2, toast_y + 12 * S, toast_t, C_TEXT, inner);
    for (int i = 0; i < toast_nl; i++) { uint32_t w = ui_sw(toast_l[i]), s1 = w < inner ? w : inner; small_ell(toast_x + (toast_w - s1) / 2, toast_y + 16 * S + LH + (uint32_t)i * SLH, toast_l[i], C_MUTED, inner); }
    toast_shown = 1;
}

/* ---------------- 이름 ---------------- */
static void num4_cat(char *d, int max, uint32_t v) { char t[5] = "0000"; for (int i = 3; i >= 0; i--) { t[i] = (char)('0' + v % 10); v /= 10; } str_cat(d, max, t); }
static void num2_cat(char *d, int max, int v) { if (v < 10) str_cat(d, max, "0"); num_cat(d, max, v); }
static int file_exists(const char *p) { static uint8_t tiny[4]; uint32_t n = 0; return P.read_file && !P.read_file(p, tiny, sizeof tiny, &n); }
/* "dir\prefixNNNN.ext" 중 아직 없는 이름 */
static int next_free_name(const char *dir, const char *prefix, const char *ext, char *out, int max)
{
    for (uint32_t k = 1; k < 10000; k++) {
        str_cpy(out, max, dir); str_cat(out, max, "\\"); str_cat(out, max, prefix); num4_cat(out, max, k); str_cat(out, max, ext);
        if (!file_exists(out)) return 0;
    }
    return -1;
}
static int st_mkdirs(void) { return P.create(ST_DIR, 1) || P.create(ST_MDIR, 1); }

/* 지금 기기 구성 */
static void cfg_now(uint8_t card[8], uint8_t drv[8][2])
{
    for (int sl = 0; sl < 8; sl++) { card[sl] = (uint8_t)sc_of_core(sl); drv[sl][0] = drv[sl][1] = 1; }
    for (int d = 0; d < ndrives(); d++) {
        int sl = core->media_slot ? core->media_slot(d) : -1;
        if (sl >= 0 && core->media_connected) drv[sl][d & 1] = (uint8_t)(core->media_connected(d) != 0);
    }
    for (int sl = 0; sl < 8; sl++) if (card[sl] != SC_DISK2) drv[sl][0] = drv[sl][1] = 0;
}

/* ---------------- 상태 저장 ---------------- */
static int state_save_to(const char *path)
{
    if (!st_ready() || st_mkdirs()) return -1;
    for (int d = 0; d < ndrives(); d++) disk_save(d);           /* 바뀐 디스크를 먼저 파일로 (상태에는 경로만) */
    uint8_t *b = P.scratch + ST_OFF;
    StHeader *h = (StHeader *)b;
    memset(h, 0, sizeof *h);
    memcpy(h->magic, ST_MAGIC, 8);
    h->header_size = sizeof *h;
    str_cpy(h->build, sizeof h->build, VERSION);
    str_cpy(h->machine, sizeof h->machine, MACH_ID);
    cfg_now(h->card, h->drv);
    for (int d = 0; d < NDRV; d++) { if (d < ndrives()) str_cpy(h->dpath[d], sizeof h->dpath[d], dpath[d]); h->wp[d] = wp[d]; }
    h->speed_sel = speed_sel; h->disk_turbo = disk_turbo;
    for (int u = 0; u < NHDD; u++) { if (u < hdd_n()) str_cpy(h->hpath[u], sizeof h->hpath[u], hpath[u]); h->hwp[u] = hwp[u]; if (P.hd_flush) P.hd_flush(u); }
    h->boot64 = sizeof(void *) == 8;
    int t[6];
    if (P.now && !P.now(t)) { h->year = (uint16_t)t[0]; h->mon = (uint8_t)t[1]; h->day = (uint8_t)t[2]; h->hour = (uint8_t)t[3]; h->min = (uint8_t)t[4]; h->sec = (uint8_t)t[5]; }
    int n = core->state_save(b + sizeof *h, ST_MAX - sizeof *h);
    if (n <= 0) return -1;
    h->core_size = (uint32_t)n;
    if (P.create(path, 0) || P.write_file(path, b, sizeof *h + (uint32_t)n)) return -1;
    return 0;
}

static int state_load_from(const char *path, char *err, int errlen)
{
    err[0] = 0;
    if (!st_ready() || !core->state_load) { str_cpy(err, errlen, "작업 메모리가 없음"); return -1; }
    uint8_t *b = P.scratch + ST_OFF;
    uint32_t size = 0;
    if (P.read_file(path, b, ST_MAX, &size) || size > ST_MAX) { str_cpy(err, errlen, "파일을 읽을 수 없음"); return -1; }
    StHeader *h = (StHeader *)b;
    if (size < sizeof *h || memcmp(h->magic, ST_MAGIC, 8)) { str_cpy(err, errlen, "상태 파일이 아님"); return -1; }
    if (h->header_size != sizeof *h || size != sizeof *h + h->core_size) { str_cpy(err, errlen, "다른 판의 상태 파일"); return -1; }
    if (h->boot64 != (sizeof(void *) == 8)) { str_cpy(err, errlen, h->boot64 ? "UEFI로 켰을 때 저장한 상태 (지금은 레거시)" : "레거시 BIOS로 켰을 때 저장한 상태 (지금은 UEFI)"); return -1; }
    if (strcmp(h->machine, MACH_ID)) { str_cpy(err, errlen, "다른 기종의 상태 파일: "); str_cat(err, errlen, h->machine); return -1; }
    /* 1. 기기 구성이 다르면 machine.ini를 그때 구성으로 바꾸고 다시 조립 */
    uint8_t card[8], drv[8][2];
    cfg_now(card, drv);
    int reconf = memcmp(card, h->card, sizeof card) || memcmp(drv, h->drv, sizeof drv);
    if (reconf) {
        for (int sl = 0; sl < 8; sl++) { pc_card[sl] = h->card[sl] < SC_N ? h->card[sl] : SC_EMPTY; pc_drv[sl][0] = h->drv[sl][0]; pc_drv[sl][1] = h->drv[sl][1]; }
        if (slots_write()) { str_cpy(err, errlen, "machine.ini를 쓸 수 없음"); return -1; }
        machine_reload();
        b = P.scratch + ST_OFF; h = (StHeader *)b;              /* (machine_reload는 작업 메모리를 쓰지 않음) */
    }
    /* 2. 디스크를 그때 파일로 (지금 파일 내용으로 다시 넣음) */
    int miss = 0;
    for (int d = 0; d < NDRV; d++) {
        wp[d] = h->wp[d] != 0;
        if (d >= ndrives()) continue;
        if (h->dpath[d][0] && drive_ok(d)) { if (disk_insert_path(d, h->dpath[d])) miss++; }
        else if (disk_in(d)) disk_eject(d);
    }
    for (int u = 0; u < NHDD; u++) {                            /* 하드 디스크도 그때 파일로 */
        hwp[u] = h->hwp[u] != 0;
        if (u >= hdd_n()) continue;
        if (h->hpath[u][0]) { if (strcmp(h->hpath[u], hpath[u]) && hdd_insert_path(u, h->hpath[u])) miss++; }
        else if (hdd_in(u)) hdd_eject(u);
        if (core->hdd_set_wp) core->hdd_set_wp(u, hwp[u]);
    }
    apply_all();
    /* 3. 기계 상태 */
    int r = core->state_load(b + sizeof *h, h->core_size);
    if (r) {
        str_cpy(err, errlen, r == -2 ? "다른 판(" : r == -3 ? "기기 구성이 맞지 않음" : "상태 내용이 잘못됨");
        if (r == -2) { str_cat(err, errlen, h->build); str_cat(err, errlen, ")에서 저장한 상태"); }
        core->reset(1);
        return -1;
    }
    speed_sel = h->speed_sel & 3; disk_turbo = h->disk_turbo != 0;
    paste_pos = paste_len = 0;
    kp_l = kp_r = kp_u = kp_d = kp_b0 = kp_b1 = 0;
    settings_save();
    row_invalidate();
    screen_redraw();
    if (miss) str_cpy(err, errlen, "디스크 파일 일부를 찾지 못함");
    else if (reconf) str_cpy(err, errlen, "기기 구성도 그때대로 바꿈");
    return 0;
}

static void do_quick_save(void)
{
    char t[64]; str_cpy(t, sizeof t, ST_QUICK + 3); str_cat(t, sizeof t, "  (F7로 불러오기)");
    toast(state_save_to(ST_QUICK) ? "상태 저장 실패" : "상태 저장함", t);
}
static void do_state_load_path(const char *p)
{
    char err[160];
    if (state_load_from(p, err, sizeof err)) { toast("상태 불러오기 실패", err); return; }
    toast("상태 불러옴", err[0] ? err : base_name(p));
}
static void do_quick_load(void)
{
    if (!file_exists(ST_QUICK)) { toast("빠른 저장이 없음", "F8로 먼저 저장하세요"); return; }
    do_state_load_path(ST_QUICK);
}
static void do_state_save(void)
{
    char p[160];
    if (!st_ready() || st_mkdirs() || next_free_name(ST_MDIR, "STATE", ".STA", p, sizeof p)) { toast("상태 저장 실패", "USB에 쓸 수 없음"); return; }
    toast(state_save_to(p) ? "상태 저장 실패" : "상태 저장함", base_name(p));
}

/* ---------------- 상태 목록 창 (dialog 5) ---------------- */
#define ST_LIST_MAX 64
static FeDirEntry st_list[ST_LIST_MAX];
static char st_info[ST_LIST_MAX][96];
static int st_n, st_sel, st_top, st_del;
static int st_date_key(const FeDirEntry *e) { return ((((e->year * 13 + e->mon) * 32 + e->day) * 24 + e->hour) * 60 + e->min); }
static int is_sta(const char *n) { int l = (int)strlen(n); return l > 4 && n[l - 4] == '.' && lower_ch(n[l - 3]) == 's' && lower_ch(n[l - 2]) == 't' && lower_ch(n[l - 1]) == 'a'; }
static void st_scan(void)
{
    st_n = 0;
    int n = P.list_dir ? P.list_dir(ST_MDIR, ch_list, 256) : -1;
    for (int i = 0; i < n && st_n < ST_LIST_MAX; i++) {
        const char *nm = ch_list[i].key[0] ? ch_list[i].key : ch_list[i].name;
        if (!ch_list[i].is_dir && is_sta(nm)) st_list[st_n++] = ch_list[i];
    }
    for (int i = 1; i < st_n; i++)                              /* 새것부터 */
        for (int j = i; j > 0 && st_date_key(&st_list[j]) > st_date_key(&st_list[j - 1]); j--) { FeDirEntry t = st_list[j]; st_list[j] = st_list[j - 1]; st_list[j - 1] = t; }
    static uint8_t hb[sizeof(StHeader)];
    for (int i = 0; i < st_n; i++) {                            /* 둘째 줄: 그때 넣은 디스크 */
        char p[200];
        str_cpy(p, sizeof p, ST_MDIR); str_cat(p, sizeof p, "\\");
        str_cat(p, sizeof p, st_list[i].key[0] ? st_list[i].key : st_list[i].name);
        uint32_t k = 0;
        st_info[i][0] = 0;
        if (P.read_file(p, hb, sizeof hb, &k) || k < sizeof hb || memcmp(((StHeader *)hb)->magic, ST_MAGIC, 8)) { str_cpy(st_info[i], 96, "(읽을 수 없는 파일)"); continue; }
        const StHeader *h = (const StHeader *)hb;
        int any = 0;
        for (int d = 0; d < NDRV; d++) if (h->dpath[d][0]) {
            if (any) str_cat(st_info[i], 96, " · ");
            char t[8] = "D1 "; t[1] = (char)('1' + d);
            str_cat(st_info[i], 96, t); str_cat(st_info[i], 96, base_name(h->dpath[d]));
            any = 1;
        }
        for (int u = 0; u < NHDD; u++) if (h->hpath[u][0]) {
            if (any) str_cat(st_info[i], 96, " · ");
            char t[8] = "H1 "; t[1] = (char)('1' + u);
            str_cat(st_info[i], 96, t); str_cat(st_info[i], 96, base_name(h->hpath[u]));
            any = 1;
        }
        if (!any) str_cpy(st_info[i], 96, "디스크 없음");
        if (strcmp(h->build, VERSION)) { str_cat(st_info[i], 96, "  · 판 "); str_cat(st_info[i], 96, h->build); }
        if (h->boot64 != (sizeof(void *) == 8)) str_cat(st_info[i], 96, h->boot64 ? "  · UEFI용" : "  · 레거시용");
    }
    if (st_sel >= st_n) st_sel = st_n ? st_n - 1 : 0;
}
static void st_open(void) { st_sel = 0; st_top = 0; st_del = 0; st_scan(); dialog = 5; }
static void st_path(int i, char *p, int max) { str_cpy(p, max, ST_MDIR); str_cat(p, max, "\\"); str_cat(p, max, st_list[i].key[0] ? st_list[i].key : st_list[i].name); }

static void draw_states(void)
{
    UiRect o = dlg_outer();
    char chip[32] = ""; num_cat(chip, sizeof chip, st_n); str_cat(chip, sizeof chip, "개");
    char sub[96];
    str_cpy(sub, sizeof sub, ST_MDIR + 2); str_cat(sub, sizeof sub, " · "); str_cat(sub, sizeof sub, mach()->name); str_cat(sub, sizeof sub, " 상태 (기종마다 폴더가 따로)");
    UiRect b = ui_card(o.x, o.y, o.w, o.h, "상태 불러오기", sub, chip);
    uint32_t cb = ui_cmdbar_h(), rh = LH + SLH + 18 * S, lx = b.x + 10 * S, lw = b.w - 30 * S;
    uint32_t ly = b.y + 8 * S, lh = b.h > cb + 16 * S ? b.h - cb - 16 * S : 0;
    int vis = (int)(lh / rh);
    if (vis < 1) vis = 1;
    if (st_sel < st_top) st_top = st_sel;
    if (st_sel >= st_top + vis) st_top = st_sel - vis + 1;
    if (!st_n) small_text(lx + 14 * S, ly + 10 * S, "저장한 상태가 없어요. F8(빠른 저장)이나 Alt+F8(새 파일로 저장)로 저장할 수 있어요.", C_MUTED, lw);
    for (int i = st_top; i < st_n && i < st_top + vis; i++) {
        uint32_t y = ly + (uint32_t)(i - st_top) * rh;
        int sel = i == st_sel;
        ui_list_row_bg(lx, y, lw, rh, sel, (i & 1) != 0);
        uint8_t bg = sel ? C_ACC2 : (i & 1) ? C_HEAD : C_CARD;
        uint32_t isz = LH + SLH;
        draw_icon_hd(lx + 12 * S, y + (rh - isz) / 2, isz, ICON_LOAD, sel ? U_WHITE : C_TEXT, sel ? U_WHITE : C_ACC, bg);
        const FeDirEntry *e = &st_list[i];
        char d[40] = "";
        if (e->year) {
            num_cat(d, sizeof d, e->year); str_cat(d, sizeof d, "-"); num2_cat(d, sizeof d, e->mon); str_cat(d, sizeof d, "-");
            num2_cat(d, sizeof d, e->day); str_cat(d, sizeof d, "  "); num2_cat(d, sizeof d, e->hour); str_cat(d, sizeof d, ":");
            num2_cat(d, sizeof d, e->min);
        }
        uint32_t tx = lx + 12 * S + isz + 14 * S, dw = ui_sw(d);
        small_text(lx + lw - dw - 16 * S, y + 10 * S, d, sel ? U_WHITE : C_MUTED, 0);
        uint32_t tmax = lx + lw > tx + dw + 40 * S ? lx + lw - tx - dw - 40 * S : 0;
        big_ell(tx, y + 7 * S, e->name, sel ? U_WHITE : C_TEXT, tmax);
        small_ell(tx, y + 11 * S + LH, st_del && sel ? "Del을 한 번 더 누르면 지웁니다" : st_info[i], sel ? U_WHITE : (st_del && sel ? C_BAD : C_MUTED), lx + lw - tx - 16 * S);
    }
    ui_scrollbar(b.x + b.w - 12 * S, ly, (uint32_t)vis * rh, st_top, vis, st_n);
    ui_cmdbar(b.x, b.y + b.h - cb, b.w, "↑↓ 고르기  Enter 불러오기  Del 지우기  Esc 돌아가기");
}

static void states_key(int k, int up, int down, int ext)
{
    if (!(ext && k == 0x53)) st_del = 0;
    if (k == 0x01) { dialog = 0; menu_redraw_full(); return; }
    if (up && st_sel > 0) st_sel--;
    else if (down && st_sel + 1 < st_n) st_sel++;
    else if (ext && k == 0x47) st_sel = 0;
    else if (ext && k == 0x4F) st_sel = st_n ? st_n - 1 : 0;
    else if (k == 0x1C && st_n) {
        char p[200];
        st_path(st_sel, p, sizeof p);
        menu_close();
        do_state_load_path(p);
    } else if (ext && k == 0x53 && st_n) {
        if (!st_del) { st_del = 1; return; }
        char p[200];
        st_path(st_sel, p, sizeof p);
        st_del = 0;
        if (P.delete_file && !P.delete_file(p)) st_scan(); else str_cpy(st_info[st_sel], 96, "지울 수 없음");
    }
}

/* ---------------- 화면 저장 (PNG, 압축 없는 zlib 저장 블록) ---------------- */
static uint32_t crc_tab[256];
static uint32_t crc32_upd(uint32_t c, const uint8_t *p, uint32_t n)
{
    if (!crc_tab[1]) for (uint32_t i = 0; i < 256; i++) { uint32_t k = i; for (int j = 0; j < 8; j++) k = k & 1 ? 0xEDB88320u ^ (k >> 1) : k >> 1; crc_tab[i] = k; }
    c = ~c;
    while (n--) c = crc_tab[(c ^ *p++) & 255] ^ (c >> 8);
    return ~c;
}
static void be32w(uint8_t *p, uint32_t v) { p[0] = (uint8_t)(v >> 24); p[1] = (uint8_t)(v >> 16); p[2] = (uint8_t)(v >> 8); p[3] = (uint8_t)v; }

static void do_screenshot(void)
{
    char path[160];
    if (!st_ready() || P.create(SHOT_DIR, 1) || next_free_name(SHOT_DIR, "X86APPLEII_", ".PNG", path, sizeof path)) { toast("화면 저장 실패", "USB에 쓸 수 없음"); return; }
    const uint8_t *fb = core->frame();
    uint32_t w = EMU_SCREEN_W, h = EMU_SCREEN_H * 2, row = w * 3 + 1, raw_len = row * h, n = 0;
    uint8_t *png = P.scratch + SHOT_OFF;
    if (raw_len + raw_len / 65535 * 5 + 1024 > SHOT_MAX) { toast("화면 저장 실패", "메모리 부족"); return; }
    static const uint8_t sig[8] = { 0x89, 'P', 'N', 'G', 13, 10, 26, 10 };
    memcpy(png, sig, 8); n = 8;
    be32w(png + n, 13); memcpy(png + n + 4, "IHDR", 4);
    be32w(png + n + 8, w); be32w(png + n + 12, h);
    png[n + 16] = 8; png[n + 17] = 2; png[n + 18] = 0; png[n + 19] = 0; png[n + 20] = 0;
    be32w(png + n + 21, crc32_upd(0, png + n + 4, 17)); n += 25;
    uint32_t idat = n;
    n += 8;
    png[n++] = 0x78; png[n++] = 0x01;
    uint32_t a1 = 1, a2s = 0, left = raw_len, blk = 0;
    static uint8_t line[EMU_SCREEN_W * 3 + 1];
    for (uint32_t y = 0; y < h; y++) {
        const uint8_t *src = fb + (y / 2) * EMU_SCREEN_W;
        line[0] = 0;
        for (uint32_t x = 0; x < w; x++) { const uint8_t *c = cur_rgb[src[x] & 15]; line[1 + x * 3] = c[0]; line[2 + x * 3] = c[1]; line[3 + x * 3] = c[2]; }
        for (uint32_t i = 0; i < row; i++) {
            if (!blk) {
                blk = left > 65535 ? 65535 : left;
                png[n++] = (uint8_t)(left <= 65535);
                png[n++] = (uint8_t)blk; png[n++] = (uint8_t)(blk >> 8);
                png[n++] = (uint8_t)~blk; png[n++] = (uint8_t)(~blk >> 8);
            }
            uint8_t v = line[i];
            png[n++] = v;
            a1 += v; if (a1 >= 65521) a1 -= 65521;
            a2s += a1; if (a2s >= 65521) a2s -= 65521;
            blk--; left--;
        }
    }
    be32w(png + n, (a2s << 16) | a1); n += 4;
    be32w(png + idat, n - idat - 8); memcpy(png + idat + 4, "IDAT", 4);
    be32w(png + n, crc32_upd(0, png + idat + 4, n - idat - 4)); n += 4;
    be32w(png + n, 0); memcpy(png + n + 4, "IEND", 4); be32w(png + n + 8, crc32_upd(0, png + n + 4, 4)); n += 12;
    if (P.create(path, 0) || P.write_file(path, png, n)) { toast("화면 저장 실패", "USB에 쓸 수 없음"); return; }
    toast("화면 저장함", path + 3);
}

/* ---------------- 새 디스크 만들기 (dialog 6) ---------------- */
enum { ND_DOS, ND_PRODOS, ND_BLANK, ND_HDV, ND_KINDS };
static const char *const nd_kind_name[ND_KINDS] = { "DOS 3.3 데이터 디스크 (.DSK)", "ProDOS 빈 볼륨 (.PO)", "포맷 안 된 빈 디스크 (.DSK)", "ProDOS 하드 디스크 (.HDV)" };
static const char *const nd_kind_note[ND_KINDS] = {
    "CATALOG·SAVE를 바로 쓸 수 있는 빈 디스크 (부팅은 안 됨, VTOC·목록만 있음). 부팅 디스크는 DOS로 INIT HELLO.",
    "ProDOS에서 바로 쓸 수 있는 빈 볼륨 (140 KB, 280블록). 이름은 볼륨 이름 /이름/ 이 됩니다.",
    "아무것도 없는 디스크. Apple II에서 INIT(DOS 3.3)이나 FORMAT(ProDOS)으로 포맷해서 씁니다.",
    "하드 디스크 카드용 빈 ProDOS 볼륨 (\\HARDDISK 폴더). 부팅 파일이 없으면 다음 슬롯(보통 디스크)으로 부팅이 넘어갑니다.",
};
static const uint32_t nd_hdv_blocks[4] = { 10240, 20480, 40960, 65535 };
static const char *const nd_hdv_size[4] = { "5 MB", "10 MB", "20 MB", "32 MB (ProDOS 최대)" };
static int nd_kind, nd_field, nd_after, nd_size = 3;   /* nd_after: 0 넣지 않음, 1~ 드라이브(디스크)·하드 디스크 번호 */
static char nd_name[16] = "NEWDISK";
static char nd_note[96];
static int nd_mode;                         /* 2.8.9: 0 모든 형식, 1 디스크만 (.DSK .PO, 드라이브 메뉴), 2 하드만 (.HDV, 하드 디스크 메뉴 = 새 하드 만들기) */
static void nd_open(int mode, int after)
{
    nd_mode = mode; nd_field = 0; nd_note[0] = 0; dialog = 6;
    if (mode == 1 && nd_kind == ND_HDV) nd_kind = 0;
    if (mode == 2) nd_kind = ND_HDV;
    if (mode) nd_after = after;                                 /* 그 드라이브 · 하드 디스크에 넣기 */
}
static int nd_is_hdv(void) { return nd_kind == ND_HDV; }
static const char *nd_ext(void) { return nd_kind == ND_PRODOS ? ".PO" : nd_kind == ND_HDV ? ".HDV" : ".DSK"; }

static const uint8_t nd_boot[] = {                              /* 부팅하면 "부팅 디스크가 아님"을 찍고 멈춤 ($0800) */
    0x01, 0x20, 0x58, 0xFC, 0xA0, 0x00, 0xB9, 0x14, 0x08, 0xF0, 0x06, 0x20, 0xED, 0xFD, 0xC8, 0xD0, 0xF5, 0x4C, 0x11, 0x08,
};
/* 하드 디스크용: 자동 시작 ROM이 찾는 중이면($00 = 0, $01 = $C1~$C7) 다음 슬롯으로($FABA), 아니면 같은 알림 */
static const uint8_t nd_boot_hd[] = {
    0x01, 0xA5, 0x00, 0xD0, 0x09, 0xA5, 0x01, 0xC9, 0xC1, 0x90, 0x03, 0x4C, 0xBA, 0xFA,
    0x20, 0x58, 0xFC, 0xA0, 0x00, 0xB9, 0x21, 0x08, 0xF0, 0x06, 0x20, 0xED, 0xFD, 0xC8, 0xD0, 0xF5, 0x4C, 0x1E, 0x08,
};
static const char nd_boot_msg[] = "\rTHIS IS A DATA DISK, NOT A BOOT DISK.\r(MADE BY X86APPLEII)\r";

static void nd_put_boot(uint8_t *img, int hd)
{
    uint32_t k = hd ? sizeof nd_boot_hd : sizeof nd_boot;
    memcpy(img, hd ? nd_boot_hd : nd_boot, k);
    for (const char *p = nd_boot_msg; *p; p++) img[k++] = (uint8_t)(*p | 0x80);
    img[k] = 0;
}

static void nd_make_dos(uint8_t *img)                           /* DOS 순서 140 KB: T17S0 VTOC, T17 S15~S1 목록 */
{
    nd_put_boot(img, 0);
    uint8_t *v = img + (17 * 16 + 0) * 256;
    v[1] = 17; v[2] = 15; v[3] = 3; v[6] = 254; v[0x27] = 122; v[0x30] = 17; v[0x31] = 1; v[0x34] = 35; v[0x35] = 16; v[0x36] = 0x00; v[0x37] = 0x01;
    for (int t = 3; t < 35; t++) if (t != 17) { v[0x38 + t * 4] = 0xFF; v[0x39 + t * 4] = 0xFF; }   /* 트랙 0~2(DOS 자리)·17(목록)은 씀 */
    for (int s = 15; s >= 1; s--) {
        uint8_t *c = img + (17 * 16 + s) * 256;
        if (s > 1) { c[1] = 17; c[2] = (uint8_t)(s - 1); }
    }
}

/* ProDOS 볼륨 앞부분: 0~1 부트, 2~5 볼륨 목록, 6~ 비트맵 (블록 4096개마다 1블록). img는 (6 + 비트맵) 블록 */
static uint32_t nd_make_prodos(uint8_t *img, const char *vol, uint32_t blocks, int hd)
{
    uint32_t nbm = (blocks + 4095) / 4096, used = 6 + nbm;
    nd_put_boot(img, hd);
    for (int bl = 2; bl <= 5; bl++) {
        uint8_t *d = img + bl * 512;
        d[0] = (uint8_t)(bl > 2 ? bl - 1 : 0); d[2] = (uint8_t)(bl < 5 ? bl + 1 : 0);
    }
    uint8_t *e = img + 2 * 512 + 4;
    int nl = (int)strlen(vol);
    e[0] = (uint8_t)(0xF0 | nl);
    memcpy(e + 1, vol, (size_t)nl);
    int t[6];
    if (P.now && !P.now(t)) {
        uint16_t date = (uint16_t)(((t[0] % 100) << 9) | (t[1] << 5) | t[2]);
        e[0x18] = (uint8_t)date; e[0x19] = (uint8_t)(date >> 8); e[0x1A] = (uint8_t)t[4]; e[0x1B] = (uint8_t)t[3];
    }
    e[0x1E] = 0xC3; e[0x1F] = 0x27; e[0x20] = 0x0D;             /* 접근, 항목 길이, 블록당 항목 */
    e[0x23] = 6; e[0x25] = (uint8_t)blocks; e[0x26] = (uint8_t)(blocks >> 8);   /* 비트맵 블록, 전체 블록 */
    uint8_t *bm = img + 6 * 512;
    for (uint32_t bl = used; bl < blocks; bl++) bm[bl >> 3] |= (uint8_t)(0x80 >> (bl & 7));
    return used;
}

static void nd_volname(char *vol)
{
    int k = 0;
    for (const char *p = nd_name; *p && k < 15; p++) {
        char c = *p;
        if (c >= 'a' && c <= 'z') c = (char)(c - 32);
        if (!((c >= 'A' && c <= 'Z') || (c >= '0' && c <= '9'))) c = '.';
        if (!k && !(c >= 'A' && c <= 'Z')) vol[k++] = 'V';
        if (k < 15) vol[k++] = c;
    }
    vol[k] = 0;
}

static void nd_progress(int pct) { (void)pct; }

static void nd_make(void)
{
    if (!nd_name[0]) { str_cpy(nd_note, sizeof nd_note, "이름을 넣어 주세요"); return; }
    if (!P.scratch || !P.create || !P.write_file) { str_cpy(nd_note, sizeof nd_note, "USB에 쓸 수 없음"); return; }
    const char *dir = nd_is_hdv() ? HDD_DIR : DISK_DIR;
    char path[96];
    str_cpy(path, sizeof path, dir); str_cat(path, sizeof path, "\\");
    str_cat(path, sizeof path, nd_name);
    str_cat(path, sizeof path, nd_ext());
    if (file_exists(path)) { str_cpy(nd_note, sizeof nd_note, "같은 이름의 파일이 이미 있어요"); return; }
    uint8_t *img = P.scratch + ND_OFF;
    if (P.create(dir, 1)) { str_cpy(nd_note, sizeof nd_note, "USB에 쓸 수 없음"); return; }
    if (nd_is_hdv()) {                                          /* 큰 파일: 앞부분만 만들고 나머지는 0으로 (make_file) */
        uint32_t blocks = nd_hdv_blocks[nd_size & 3];
        char vol[16]; nd_volname(vol);
        memset(img, 0, 32 * 512);
        uint32_t pre = nd_make_prodos(img, vol, blocks, 1) * 512;
        int e;
        if (P.make_file) e = P.make_file(path, blocks * 512, img, pre, nd_progress);
        else if (blocks * 512 <= P.scratch_size - ND_OFF) { memset(img + pre, 0, blocks * 512 - pre); e = P.create(path, 0) || P.write_file(path, img, blocks * 512); }
        else e = -1;
        if (e) { str_cpy(nd_note, sizeof nd_note, "만들 수 없음 (USB 빈 자리가 모자람?)"); return; }
    } else {
        memset(img, 0, 143360);
        if (nd_kind == ND_DOS) nd_make_dos(img);
        else if (nd_kind == ND_PRODOS) { char vol[16]; nd_volname(vol); nd_make_prodos(img, vol, 280, 0); }
        if (P.create(path, 0) || P.write_file(path, img, 143360)) { str_cpy(nd_note, sizeof nd_note, "USB에 쓸 수 없음"); return; }
    }
    int d = nd_after - 1;
    menu_close();
    if (nd_is_hdv() && d >= 0 && d < hdd_n()) { if (!hdd_insert_path(d, path)) toast("새 하드 디스크를 만들어 넣음", base_name(path)); }
    else if (!nd_is_hdv() && d >= 0 && drive_ok(d)) {
        disk_insert_path(d, path);
        char t[64] = "드라이브 1에 넣음: ";
        t[sizeof "드라이브 " - 1] = (char)('1' + d);
        str_cat(t, sizeof t, base_name(path));
        toast("새 디스크를 만듦", t);
    } else toast(nd_is_hdv() ? "새 하드 디스크를 만듦" : "새 디스크를 만듦", path + 3);
}

/* 보이는 항목: 0 형식, 1 이름, 2 크기(하드 디스크만), 3 만든 뒤 */
static int nd_next_field(int f, int dir)
{
    do f += dir; while (f == 2 && !nd_is_hdv());
    return f;
}

static void draw_newdisk(void)
{
    UiRect o = dlg_outer();
    uint32_t w = o.w > 760 * S ? 760 * S : o.w, hh = LH * 3 + SLH * 10 + 170 * S;
    if (hh > o.h) hh = o.h;
    UiRect b = ui_card(o.x + (o.w - w) / 2, o.y, w, hh, nd_is_hdv() ? "새 하드 만들기" : "새 디스크 만들기", nd_is_hdv() ? "ProDOS 하드 디스크 이미지를 \\HARDDISK 폴더에" : "5.25인치 140 KB 디스크 이미지를 \\DISKS 폴더에",
                       nd_is_hdv() ? "하드 디스크" : "Disk II");
    uint32_t x = b.x + 20 * S, fw = b.w - 40 * S, y = b.y + 12 * S, rh = LH + 16 * S, lx = x + 10 * S, vx = x + fw / 3;
    static const char *const lab[4] = { "형식", "파일 이름", "크기", "만든 뒤" };
    for (int f = 0; f < 4; f++) {
        if (f == 2 && !nd_is_hdv()) continue;
        int sel = f == nd_field;
        ui_rrect(x, y, fw, rh, 6 * S, sel ? C_ACC2 : C_FIELD);
        if (sel) ui_rrect(x, y + 4 * S, 3 * S, rh - 8 * S, S, C_ACC);
        text_clip(lx + 6 * S, ui_ty(y, rh), lab[f], sel ? U_WHITE : C_MUTED, 0xFF, 0);
        char v[96] = "";
        if (f == 0) str_cpy(v, sizeof v, nd_kind_name[nd_kind]);
        else if (f == 1) { str_cpy(v, sizeof v, nd_name); if (sel) str_cat(v, sizeof v, "_"); str_cat(v, sizeof v, "  "); str_cat(v, sizeof v, nd_ext()); }
        else if (f == 2) str_cpy(v, sizeof v, nd_hdv_size[nd_size & 3]);
        else if (!nd_after) str_cpy(v, sizeof v, "넣지 않음");
        else if (nd_is_hdv()) { str_cpy(v, sizeof v, "하드 디스크 1에 넣기"); v[sizeof "하드 디스크 " - 1] = (char)('1' + nd_after - 1); }
        else { str_cpy(v, sizeof v, "드라이브 1에 넣기"); v[sizeof "드라이브 " - 1] = (char)('1' + nd_after - 1); }
        if (f != 1) { text_clip(vx, ui_ty(y, rh), "◀", sel ? U_WHITE : C_FAINT, 0xFF, 0); }
        big_ell(vx + (f != 1 ? LH + 6 * S : 0), ui_ty(y, rh), v, sel ? U_WHITE : C_TEXT, x + fw - vx - LH * 2 - 20 * S);
        if (f != 1) text_clip(x + fw - LH - 6 * S, ui_ty(y, rh), "▶", sel ? U_WHITE : C_FAINT, 0xFF, 0);
        y += rh + 10 * S;
    }
    y += 6 * S;
    small_ell(x + 6 * S, y, nd_kind_note[nd_kind], C_MUTED, fw - 12 * S);
    y += SLH + 10 * S;
    char p[96] = "만들 곳: ";
    str_cat(p, sizeof p, nd_is_hdv() ? "\\HARDDISK\\" : "\\DISKS\\");
    str_cat(p, sizeof p, nd_name); str_cat(p, sizeof p, nd_ext());
    small_ell(x + 6 * S, y, p, C_TEXT, fw - 12 * S);
    y += SLH + 10 * S;
    if (nd_is_hdv() && !hdd_n()) { small_ell(x + 6 * S, y, "하드 디스크 카드가 없어요: 구성 → 기기 구성에서 슬롯 7에 꽂으면 넣을 수 있어요.", C_WARN, fw - 12 * S); y += SLH + 10 * S; }
    if (nd_note[0]) small_ell(x + 6 * S, y, nd_note, C_BAD, fw - 12 * S);
    uint32_t cb = ui_cmdbar_h();
    ui_cmdbar(b.x, b.y + b.h - cb, b.w, "↑↓ 항목  ←→ 값  글자 이름  Backspace 지우기  Enter 만들기  Esc 돌아가기");
}

static void newdisk_key(int k, int up, int down, int left, int right)
{
    nd_note[0] = 0;
    if (k == 0x01) { dialog = 0; menu_redraw_full(); return; }
    if (k == 0x1C) { nd_make(); return; }
    if (up && nd_field > 0) { nd_field = nd_next_field(nd_field, -1); return; }
    if ((down || k == 0x0F) && nd_field < 3) { nd_field = nd_next_field(nd_field, 1); return; }
    if (nd_field == 0 && (left || right)) {
        if (nd_mode == 2) return;                               /* 새 하드: .HDV만 */
        int nk = nd_mode == 1 ? ND_HDV : ND_KINDS;              /* 디스크만: .DSK .PO */
        nd_kind = (nd_kind + (right ? 1 : nk - 1)) % nk; if (!nd_mode) nd_after = 0; return;
    }
    if (nd_field == 2 && (left || right)) { nd_size = (nd_size + (right ? 1 : 3)) & 3; return; }
    if (nd_field == 3 && (left || right)) {                     /* 연결된 드라이브·하드 디스크만 */
        int n = nd_is_hdv() ? NHDD : NDRV;
        for (int i = 0; i < n + 1; i++) {
            nd_after = (nd_after + (right ? 1 : n)) % (n + 1);
            if (!nd_after || (nd_is_hdv() ? nd_after - 1 < hdd_n() : drive_ok(nd_after - 1))) break;
        }
        return;
    }
    if (nd_field == 1) {
        int n = (int)strlen(nd_name);
        if (k == 0x0E) { if (n) nd_name[n - 1] = 0; return; }
        if (k < 0x3A) {
            char c = key_lo[k];
            if (c >= 'a' && c <= 'z') c = (char)(c - 32);
            if ((lshift || rshift) && k == 0x0C) c = '_';
            if (((c >= 'A' && c <= 'Z') || (c >= '0' && c <= '9') || c == '-' || c == '_') && n < 12) { nd_name[n] = c; nd_name[n + 1] = 0; }
        }
    }
}
