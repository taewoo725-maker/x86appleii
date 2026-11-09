/* 만든이: KimTaeWoo
 * 도와준이: Lee.J.H */
/*
 * fe_keyed.inc - 2.6.0 단축키 바꾸기 창 (대화 창 7). X86MSX 2.9 단축키 편집기와 같은 쓰임:
 *   ↑↓ 고르기, Enter(또는 고른 줄을 한 번 더 누르기) = 새 키 잡기 → 수식 키와 함께 다음 키를 누름,
 *   Del 지우기, F5 처음대로, Esc 돌아가기. 같은 조합을 쓰던 다른 동작은 지우고 알림.
 * fe.c 안에서 fe_mouse.inc 뒤에 include 한다.
 */
static int ke_sel, ke_top, ke_cap, ke_vis;
static uint32_t keg_lx, keg_ly, keg_lw, keg_rh;             /* 마우스용 목록 자리 */

static void ke_open(void) { hk_ensure(); ke_cap = 0; if (ke_sel >= HK_ROWS) ke_sel = 0; dialog = 7; }

static void draw_keyed(void)
{
    UiRect o = dlg_outer();
    int changed = 0;
    for (int i = 0; i < HK_ROWS; i++) if (hk_key[i] != hk_def[i].key || hk_mods[i] != hk_def[i].mods) changed++;
    char chip[32] = "";
    if (changed) { num_cat(chip, sizeof chip, changed); str_cat(chip, sizeof chip, "개 바꿈"); }
    else { num_cat(chip, sizeof chip, HK_ROWS); str_cat(chip, sizeof chip, "개"); }
    UiRect b = ui_card(o.x, o.y, o.w, o.h, "단축키 바꾸기", "줄을 고르고 Enter → 새 키(Ctrl · Alt · Shift와 함께도)를 누르면 바뀝니다. 설정에 저장", chip);
    uint32_t cb = ui_cmdbar_h(), rh = SLH + 16 * S, lx = b.x + 10 * S, lw = b.w - 30 * S;
    uint32_t hy = b.y + 8 * S, ly = hy + SLH + 10 * S, lh = b.y + b.h > ly + cb + 8 * S ? b.y + b.h - ly - cb - 8 * S : 0;
    uint32_t vx = lx + lw * 11 / 20;
    small_text(lx + 14 * S, hy, "동작", C_MUTED, 0);
    small_text(vx, hy, "키", C_MUTED, 0);
    int vis = (int)(lh / rh);
    if (vis < 1) vis = 1;
    ke_vis = vis;
    if (ke_sel < ke_top) ke_top = ke_sel;
    if (ke_sel >= ke_top + vis) ke_top = ke_sel - vis + 1;
    keg_lx = lx; keg_ly = ly; keg_lw = lw; keg_rh = rh;
    for (int i = ke_top; i < HK_ROWS && i < ke_top + vis; i++) {
        uint32_t y = ly + (uint32_t)(i - ke_top) * rh;
        int sel = i == ke_sel;
        ui_list_row_bg(lx, y, lw, rh, sel, (i & 1) != 0);
        small_ell(lx + 14 * S, ui_sty(y, rh), hk_def[i].name, sel ? U_WHITE : C_TEXT, vx - lx - 28 * S);
        uint32_t ch = SLH + 6 * S, cy = y + (rh - ch) / 2;
        if (sel && ke_cap) {
            const char *m = "새 키를 누르세요 (Esc 취소)";
            ui_rrect(vx, cy, ui_sw(m) + 16 * S, ch, ch / 2, C_WARN);
            small_text(vx + 8 * S, ui_sty(cy, ch), m, C_SHADOW, 0);
        } else if (hk_key[i]) {
            char c[48];
            hk_combo(hk_key[i], hk_mods[i], c, sizeof c);
            uint32_t cx = vx;                                   /* "Ctrl+F12" → 칩 여러 개 */
            const char *p = c;
            while (*p) {
                char part[24]; int q = 0;
                while (*p && !(*p == '+' && q > 0) && q < (int)sizeof part - 1) part[q++] = *p++;
                part[q] = 0;
                if (*p == '+') p++;
                cx += ui_keychip(cx, cy, ch, part, sel) + 4 * S;
            }
            if (hk_key[i] != hk_def[i].key || hk_mods[i] != hk_def[i].mods) small_text(cx + 6 * S, ui_sty(cy, ch), "* 바꿈", C_WARN, 0);
        } else small_text(vx, ui_sty(cy, ch), "- (없음)", C_MUTED, 0);
    }
    ui_scrollbar(b.x + b.w - 12 * S, ly, (uint32_t)vis * rh, ke_top, vis, HK_ROWS);
    ui_cmdbar(b.x, b.y + b.h - cb, b.w, ke_cap ? "Esc 취소  Ctrl·Alt·Shift+키 새 단축키" : "↑↓ 고르기  Enter 바꾸기  Del 지우기  F5 처음대로  Esc 돌아가기");
}

/* 글자 키는 Apple에 가야 하므로 수식 없이는 막음 (F 키·Pause·PrtScr·Scroll Lock·Ins/Home/End/PgUp/PgDn·Menu만 혼자 됨) */
static int ke_alone_ok(int key)
{
    int k = key & 0x7F, ext = key & 0x80;
    if (key == HK_PAUSE_KEY) return 1;
    if (!ext) return (k >= 0x3B && k <= 0x44) || k == 0x57 || k == 0x58 || k == 0x46;
    return k == 0x37 || k == 0x46 || k == 0x52 || k == 0x47 || k == 0x4F || k == 0x49 || k == 0x51 || k == 0x5D;
}
static int ke_mods(void) { return ((lshift || rshift) ? HK_SHIFT : 0) | ((lctrl || rctrl) ? HK_CTRL : 0) | ((lalt || ralt) ? HK_ALT : 0); }

static void keyed_key(int k, int ext)
{
    menu_dirty = 1;
    int key = (k & 0x7F) | (ext ? 0x80 : 0), md = ke_mods();
    if (k == 0x54 && !ext) key = 0xB7;                          /* Alt+PrtScr(SysRq) = PrtScr */
    if (ke_cap) {
        if (key == 0x01 && !md) { ke_cap = 0; return; }
        if ((md & HK_CTRL) && (md & HK_ALT) && key == 0xD3) { toast("Ctrl+Alt+Del은 PC 다시 시작이라 쓸 수 없어요", 0); return; }
        if (k == 0x3A && !ext) { toast("Caps Lock은 쓸 수 없어요", "대문자 고정 키"); return; }
        if (!(md & (HK_CTRL | HK_ALT)) && !ke_alone_ok(key)) { toast("글자 · 방향 키는 Ctrl이나 Alt와 함께 눌러 주세요", "혼자 누르면 Apple 키보드로 가야 해서"); return; }
        for (int j = 0; j < HK_ROWS; j++)                       /* 같은 조합을 쓰던 다른 동작은 지움 */
            if (j != ke_sel && hk_key[j] == key && hk_mods[j] == md) { hk_key[j] = 0; toast("다른 동작에서 뺐어요", hk_def[j].name); }
        hk_key[ke_sel] = (uint8_t)key; hk_mods[ke_sel] = (uint8_t)md;
        ke_cap = 0;
        settings_save();
        return;
    }
    if (k == 0x01) { dialog = 0; menu_redraw_full(); return; }
    if (ext && k == 0x48) { if (ke_sel > 0) ke_sel--; }
    else if (ext && k == 0x50) { if (ke_sel + 1 < HK_ROWS) ke_sel++; }
    else if (ext && k == 0x49) ke_sel = ke_sel > ke_vis ? ke_sel - ke_vis : 0;
    else if (ext && k == 0x51) ke_sel = ke_sel + ke_vis < HK_ROWS ? ke_sel + ke_vis : HK_ROWS - 1;
    else if (ext && k == 0x47) ke_sel = 0;
    else if (ext && k == 0x4F) ke_sel = HK_ROWS - 1;
    else if (k == 0x1C) ke_cap = 1;
    else if ((ext && k == 0x53) || k == 0x0E) { hk_key[ke_sel] = 0; settings_save(); }
    else if (k == 0x3F && !ext) { hk_reset(); settings_save(); toast("단축키를 처음대로 되돌렸어요", 0); }
}

/* 마우스: 줄 누르기 = 고르기, 고른 줄을 한 번 더 = 새 키 잡기 */
static void keyed_click(uint32_t x, uint32_t y)
{
    if (ke_cap || !keg_rh || x < keg_lx || x >= keg_lx + keg_lw || y < keg_ly) return;
    int i = ke_top + (int)((y - keg_ly) / keg_rh);
    if (i >= HK_ROWS || i >= ke_top + ke_vis) return;
    if (i == ke_sel) ke_cap = 1; else ke_sel = i;
    menu_dirty = 1;
}
