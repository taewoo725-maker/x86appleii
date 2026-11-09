/* 만든이: KimTaeWoo
 * 도와준이: Lee.J.H */
/*
 * fe_kit.inc - 2.9.3 진단 키트 (대화 창 9). 사용자 요청: 소리 · 마우스 · 키보드 등을 진단할 수 있는 키트.
 * PC마다 사운드카드 · 메인보드 · 입력 장치가 달라서, 그 PC에서 실제로 무엇이 들어오고 나가는지 바로 본다.
 *   탭 1 키보드: 누른 키(스캔 코드 · 이름 · 누름/뗌), 수식 키 상태, 8042 · USB 키보드 정보
 *   탭 2 마우스: 장치, 지금 움직임 · 휠 · 단추, 누적 이동, 끊김, 마우스 설정
 *   탭 3 소리:   음량 · 무음 · 이어폰, T = 시험음 1초(440 Hz), HD Audio 진단 줄
 *   탭 4 장치:   플랫폼 정보 (부팅 방식 · 화면 · 8042 · HDA · USB)
 * 키: Tab 다음 탭, 1~4 탭, T 시험음, S 진단 파일 저장(\LOG\X86DIAG.TXT), Esc 닫기. 다른 키는 모두 키보드 탭에 기록만.
 * 열기: 도움말 → 진단 키트, 단축키 Ctrl+F6. fe.c 안에서 fe_diag.inc 뒤에 include 한다.
 */
static int kit_tab;
static char kit_snd[64][64]; static int kit_snd_n = -1;      /* 소리 진단 줄: 탭을 열 때 · R에서만 읽음 (칩에 명령을 자주 보내면 응답이 늦어 이어폰 감지가 꺼질 수 있음) */
static void kit_snd_read(void) { kit_snd_n = P.sound_diag ? P.sound_diag(kit_snd, 64) : 0; }
static uint32_t kit_tab_x[4], kit_tab_w[4], kit_tab_y, kit_tab_h;
static const char *const kit_tab_name[4] = { "1 키보드", "2 마우스", "3 소리", "4 장치" };

static void kit_open(void) { kit_tone = 0; kit_snd_n = -1; dialog = 9; menu_dirty = 1; }

static void kit_row(uint32_t x, uint32_t *y, uint32_t vx, uint32_t w, uint32_t rh, uint32_t bottom, const char *a, const char *b, uint8_t col)
{
    if (*y + rh > bottom) return;
    small_text(x + 8 * S, ui_sty(*y, rh), a, C_MUTED, 0);
    small_ell(vx, ui_sty(*y, rh), b, col, x + w - vx);
    *y += rh;
}
static void kit_line(uint32_t x, uint32_t *y, uint32_t w, uint32_t rh, uint32_t bottom, const char *s, uint8_t col)
{
    if (*y + rh > bottom) return;
    small_ell(x + 8 * S, ui_sty(*y, rh), s, col, w - 16 * S);
    *y += rh;
}
static void kit_chips(uint32_t x, uint32_t *y, uint32_t rh, uint32_t bottom, const char *const *names, const int *on, int n)
{
    if (*y + rh > bottom) return;
    uint32_t ch = SLH + 6 * S, cx = x + 8 * S, cy = *y + (rh - ch) / 2;
    for (int i = 0; i < n; i++) cx += ui_keychip(cx, cy, ch, names[i], on[i]) + 6 * S;
    *y += rh;
}
/* 플랫폼 정보 중 글자가 들어 있는 줄만 */
static void kit_info_lines(uint32_t x, uint32_t *y, uint32_t w, uint32_t rh, uint32_t bottom, const char *a, const char *b)
{
    static char li[64][64];
    if (!P.info) return;
    int m = P.info(li, 64);
    for (int i = 0; i < m; i++) {
        if (!li[i][0]) continue;
        int hit = !a;
        for (int k = 0; !hit && li[i][k]; k++) {
            int j = 0; while (a[j] && li[i][k + j] == a[j]) j++; if (!a[j]) hit = 1;
            if (!hit && b) { j = 0; while (b[j] && li[i][k + j] == b[j]) j++; if (!b[j]) hit = 1; }
        }
        if (hit) kit_line(x, y, w, rh, bottom, li[i], C_TEXT);
    }
}

static void draw_kit(void)
{
    UiRect o = dlg_outer();
    UiRect b = ui_card(o.x, o.y, o.w, o.h, "진단 키트", "이 PC에서 키보드 · 마우스 · 소리가 실제로 어떻게 들어오고 나가는지 봅니다", mach()->name);
    uint32_t cb = ui_cmdbar_h(), x = b.x + 20 * S, w = b.w - 40 * S, y = b.y + 10 * S, rh = SLH + 12 * S, vx = x + w / 4, bottom = b.y + b.h - cb - 6 * S;
    /* 탭 */
    uint32_t th = SLH + 14 * S, tx = x;
    kit_tab_y = y; kit_tab_h = th;
    for (int t = 0; t < 4; t++) {
        uint32_t tw = ui_sw(kit_tab_name[t]) + 28 * S;
        ui_rrect(tx, y, tw, th, 7 * S, t == kit_tab ? C_ACC : C_FIELD);
        small_text(tx + 14 * S, ui_sty(y, th), kit_tab_name[t], t == kit_tab ? U_WHITE : C_TEXT, 0);
        kit_tab_x[t] = tx; kit_tab_w[t] = tw;
        tx += tw + 8 * S;
    }
    y += th + 12 * S;
    char v[160];
    if (kit_tab == 0) {
        kit_line(x, &y, w, rh, bottom, "아무 키나 눌러 보세요. 누른 키가 아래에 나옵니다. 아무것도 안 나오면 그 키보드 신호가 에뮬에 안 들어오는 것입니다.", C_MUTED);
        static const char *const mn[7] = { "왼Shift", "오른Shift", "왼Ctrl", "오른Ctrl", "왼Alt", "오른Alt", "Caps(에뮬)" };
        int mo[7] = { lshift, rshift, lctrl, rctrl, lalt, ralt, caps };
        kit_chips(x, &y, rh + 4 * S, bottom, mn, mo, 7);
        v[0] = 0; num_cat(v, sizeof v, (int)kdiag_n); str_cat(v, sizeof v, " 바이트");
        kit_row(x, &y, vx, w, rh, bottom, "받은 신호 (켠 뒤)", v, C_TEXT);
        y += ui_section(x, y, w, "최근 키 (새것이 위)");
        /* kdiag(마지막 64바이트)를 키 단위로 풀기: E0 = 확장, E1 = Pause(뒤 5바이트) */
        int n = kdiag_n < KDIAG_N ? (int)kdiag_n : KDIAG_N, ne = 0;
        struct { uint8_t code, ext, up, raw; } ev[KDIAG_N];
        for (int i = 0, e0 = 0, skip = 0; i < n; i++) {
            uint8_t c = kdiag[(kdiag_n - n + i) % KDIAG_N];
            if (skip) { skip--; continue; }
            if (c == 0xE1) { ev[ne].code = 0x45; ev[ne].ext = 2; ev[ne].up = 0; ev[ne].raw = c; ne++; skip = 5; continue; }
            if (c == 0xE0) { e0 = 1; continue; }
            if ((c & 0x7F) == 0x2A && e0) { e0 = 0; continue; }        /* 가짜 Shift (E0 2A / E0 AA) */
            ev[ne].code = c & 0x7F; ev[ne].ext = (uint8_t)e0; ev[ne].up = (c & 0x80) != 0; ev[ne].raw = c; ne++; e0 = 0;
        }
        for (int i = ne - 1; i >= 0 && y + rh <= bottom; i--) {
            char nm[32];
            if (ev[i].ext == 2) str_cpy(nm, sizeof nm, "Pause");
            else hk_keyname(ev[i].code | (ev[i].ext ? 0x80 : 0), nm, sizeof nm);
            if (!ev[i].ext && ev[i].code == 0x2A) str_cpy(nm, sizeof nm, "왼Shift");
            if (!ev[i].ext && ev[i].code == 0x36) str_cpy(nm, sizeof nm, "오른Shift");
            if (ev[i].code == 0x1D) str_cpy(nm, sizeof nm, ev[i].ext ? "오른Ctrl" : "왼Ctrl");
            if (ev[i].code == 0x38) str_cpy(nm, sizeof nm, ev[i].ext ? "오른Alt" : "왼Alt");
            if (!ev[i].ext && ev[i].code == 0x3A) str_cpy(nm, sizeof nm, "Caps Lock");
            v[0] = 0; str_cat(v, sizeof v, ev[i].up ? "뗌   " : "누름 ");
            static const char hx[] = "0123456789ABCDEF";
            char h[12] = { 0 }; int q = 0;
            if (ev[i].ext == 1) { h[q++] = 'E'; h[q++] = '0'; h[q++] = ' '; }
            h[q++] = hx[ev[i].raw >> 4]; h[q++] = hx[ev[i].raw & 15]; h[q] = 0;
            str_cat(v, sizeof v, "(스캔 코드 "); str_cat(v, sizeof v, h); str_cat(v, sizeof v, ")");
            kit_row(x, &y, vx, w, rh, bottom, nm, v, ev[i].up ? C_MUTED : C_OK);
        }
        if (!ne) kit_line(x, &y, w, rh, bottom, "(아직 받은 키가 없음)", C_WARN);
        y += 4 * S;
        y += ui_section(x, y, w, "키보드 장치");
        kit_info_lines(x, &y, w, rh, bottom, "8042", "keyboard");
    } else if (kit_tab == 1) {
        kit_line(x, &y, w, rh, bottom, "마우스 · 터치패드를 움직이고 단추를 눌러 보세요. 숫자가 안 바뀌면 그 장치 신호가 안 들어오는 것입니다.", C_MUTED);
        kit_row(x, &y, vx, w, rh, bottom, "쓰는 장치", mouse_n ? mouse_nm : "없음", mouse_n ? C_TEXT : C_WARN);
        str_cpy(v, sizeof v, m_usb ? "USB 마우스 씀" : "USB 마우스 안 씀");
        str_cat(v, sizeof v, m_tp == 2 ? " · 터치패드 자동 (USB 마우스를 움직이는 동안 쉼)" : m_tp ? " · 터치패드 켬" : " · 터치패드 끔");
        kit_row(x, &y, vx, w, rh, bottom, "마우스 설정", v, C_TEXT);
        kit_row(x, &y, vx, w, rh, bottom, "Apple 마우스", cap_mode ? "켬 (Apple II 안에서만)" : "끔", C_TEXT);
        static const char *const bn[3] = { "왼쪽 단추", "오른쪽 단추", "가운데 단추" };
        int bo[3] = { kit_mb & 1, (kit_mb >> 1) & 1, (kit_mb >> 2) & 1 };
        kit_chips(x, &y, rh + 4 * S, bottom, bn, bo, 3);
        v[0] = 0; str_cat(v, sizeof v, "가로 "); num_cat(v, sizeof v, kit_mdx); str_cat(v, sizeof v, "  세로 "); num_cat(v, sizeof v, kit_mdy); str_cat(v, sizeof v, "  휠 "); num_cat(v, sizeof v, kit_mdz);
        kit_row(x, &y, vx, w, rh, bottom, "마지막 움직임", v, C_TEXT);
        v[0] = 0; str_cat(v, sizeof v, "가로 "); num_cat(v, sizeof v, kit_mx); str_cat(v, sizeof v, "  세로 "); num_cat(v, sizeof v, kit_my); str_cat(v, sizeof v, "  (보고 "); num_cat(v, sizeof v, (int)kit_mev); str_cat(v, sizeof v, "번)");
        kit_row(x, &y, vx, w, rh, bottom, "누적 이동", v, C_TEXT);
        v[0] = 0; num_cat(v, sizeof v, (int)diag_fjump); str_cat(v, sizeof v, "번 (가장 긴 "); num_cat(v, sizeof v, (int)diag_fjump_max); str_cat(v, sizeof v, " ms) · 쉼 "); num_cat(v, sizeof v, (int)diag_gaps); str_cat(v, sizeof v, "번");
        kit_row(x, &y, vx, w, rh, bottom, "끊김 (쉬었다 튐)", v, diag_fjump ? C_WARN : C_TEXT);
        y += 4 * S;
        y += ui_section(x, y, w, "마우스 장치");
        kit_info_lines(x, &y, w, rh, bottom, "mouse", "mice");
    } else if (kit_tab == 2) {
        v[0] = 0; num_cat(v, sizeof v, volume); str_cat(v, sizeof v, "%"); if (muted) str_cat(v, sizeof v, " (무음)");
        kit_row(x, &y, vx, w, rh, bottom, "음량", v, muted ? C_WARN : C_TEXT);
        kit_row(x, &y, vx, w, rh, bottom, "이어폰", !P.hp_state ? "-" : P.hp_state() > 0 ? "꽂힘 (스피커 끔)" : P.hp_state() == 0 ? "빠짐 (스피커)" : "모름 (꽂힘 감지가 안 되는 장치)", C_TEXT);
        kit_row(x, &y, vx, w, rh, bottom, "시험음", kit_tone > 0 ? "나는 중... (440 Hz)" : "T를 누르면 1초 동안 삐— (음량이 0이거나 무음이어도 50%로)", kit_tone > 0 ? C_OK : C_MUTED);
        kit_line(x, &y, w, rh, bottom, "시험음이 안 들리면 아래 stream RUN · LPIB(재생 위치)가 움직이는지, pin의 eapd · amp를 봅니다.", C_MUTED);
        y += 4 * S;
        y += ui_section(x, y, w, "HD Audio");
        if (kit_snd_n < 0) kit_snd_read();
        for (int i = 0; i < kit_snd_n; i++) if (kit_snd[i][0]) kit_line(x, &y, w, SLH + 6 * S, bottom, kit_snd[i], C_TEXT);
        if (!kit_snd_n) kit_line(x, &y, w, rh, bottom, "(소리 진단 없음)", C_WARN);
        kit_line(x, &y, w, rh, bottom, "R = 다시 읽기 (시험음을 내면서 R을 누르면 재생 위치가 움직이는지 볼 수 있음)", C_MUTED);
    } else {
        kit_info_lines(x, &y, w, SLH + 6 * S, bottom, 0, 0);
    }
    ui_cmdbar(b.x, b.y + b.h - cb, b.w, "Tab 다음 탭  1~4 탭  T 시험음  R 소리 다시 읽기  S 진단 파일 저장  Esc 닫기");
}

/* fe.c key_byte에서: 진단 키트가 열려 있으면 모든 키 (뗌 포함, 수식 키는 이미 기록됨) */
static void kit_key(int k, int ext, int up)
{
    menu_dirty = 1;
    if (up || ext) return;
    if (k == 0x01) { kit_tone = 0; dialog = 0; menu_redraw_full(); return; }
    if (k == 0x0F) { kit_tab = (kit_tab + 1) & 3; if (kit_tab == 2) kit_snd_n = -1; menu_redraw_full(); return; }
    if (k >= 0x02 && k <= 0x05) { kit_tab = k - 0x02; if (kit_tab == 2) kit_snd_n = -1; menu_redraw_full(); return; }
    if (k == 0x14) { kit_tone = 60; return; }                   /* T */
    if (k == 0x13) { kit_snd_read(); return; }                  /* R: 소리 진단 다시 읽기 */
    if (k == 0x1F) { if (!diag_save("진단 키트에서 저장")) toast("진단 파일을 저장함", "USB \\LOG\\X86DIAG.TXT"); else toast("진단 파일을 저장하지 못함", 0); }   /* S */
}
static void kit_click(uint32_t x, uint32_t y)
{
    for (int t = 0; t < 4; t++) if (x >= kit_tab_x[t] && x < kit_tab_x[t] + kit_tab_w[t] && y >= kit_tab_y && y < kit_tab_y + kit_tab_h) { kit_tab = t; if (t == 2) kit_snd_n = -1; menu_redraw_full(); return; }
}
/* 메뉴가 열려 있는 동안 소리: 시험음이면 440 Hz 네모파 */
static int kit_audio(int16_t *s, int n)
{
    if (kit_tone <= 0) return 0;
    static uint32_t ph;
    for (int i = 0; i < n; i++) { s[i] = (int16_t)(((ph / 55) & 1) ? 6000 : -6000); ph++; }   /* 48 kHz / 110 = 436 Hz */
    kit_tone--;
    return 1;
}
