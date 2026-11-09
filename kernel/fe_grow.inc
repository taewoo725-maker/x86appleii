/* 만든이: KimTaeWoo
 * 도와준이: Lee.J.H */
/*
 * fe_grow.inc - 2.7.0 "USB 전체 용량 사용" 창 (대화 창 8). X86MSX 도움말 → 시스템 → USB 전체 용량 사용을 옮김.
 * 이미지(64 MB)를 큰 USB에 쓰면 FAT32 파티션이 이미지 크기로 남는다. 파일을 모두 메모리로 읽고, USB 전체 크기의
 * FAT32를 새로 만든 뒤 파일을 다시 쓰고 MBR 파티션 표를 고친다 (kernel/usbgrow.c, 플랫폼 P.grow_query·grow_run).
 * 끝나면 2.5초 뒤 PC를 다시 시작. fe.c 안에서 fe_keyed.inc 뒤에 include 한다.
 */
static int grow_state;                      /* 0 확인, 1 진행 중, 2 끝 (실패·이미 전체) */
static int grow_pct;
static char grow_msg[160];

static void grow_open(void) { grow_state = 0; grow_pct = 0; grow_msg[0] = 0; dialog = 8; }

static void size_txt(char *d, int max, uint64_t b)
{
    d[0] = 0;
    uint64_t mb = b >> 20;
    if (mb >= 1024) {                                           /* 1.0 GB 단위 (소수 한 자리) */
        uint64_t t = (b * 10) >> 30;
        num_cat(d, max, (int)(t / 10)); str_cat(d, max, "."); num_cat(d, max, (int)(t % 10)); str_cat(d, max, " GB");
    } else { num_cat(d, max, (int)mb); str_cat(d, max, " MB"); }
}

static void draw_grow(void)
{
    UiRect o = dlg_outer();
    UiRect b = ui_card(o.x, o.y, o.w, o.h, "USB 전체 용량 사용", "부팅한 USB의 파티션을 USB 전체 크기로 늘립니다", grow_state == 1 ? "진행 중" : "USB");
    uint32_t cb = ui_cmdbar_h(), x = b.x + 24 * S, w = b.w - 48 * S, y = b.y + 14 * S, rh = SLH + 14 * S, vx = x + w / 3;
    uint64_t part = 0, disk = 0;
    if (!P.grow_query || P.grow_query(&part, &disk)) {
        small_ell(x, y, "이 부팅 방식이나 장치에서는 쓸 수 없습니다.", C_TEXT, w); y += rh;
        small_ell(x, y, "(레거시 BIOS는 메모리 132 MB 이상, UEFI는 부팅한 USB를 찾을 수 있어야 함)", C_MUTED, w); y += rh * 2;
    } else {
        char v[32];
        y += ui_section(x, y, w, "USB");
        size_txt(v, sizeof v, part);
        small_text(x + 8 * S, ui_sty(y, rh), "지금 파티션", C_MUTED, 0); small_text(vx, ui_sty(y, rh), v, C_TEXT, 0); y += rh;
        size_txt(v, sizeof v, disk);
        small_text(x + 8 * S, ui_sty(y, rh), "USB 전체 크기", C_MUTED, 0); small_text(vx, ui_sty(y, rh), v, C_OK, 0); y += rh;
        if (disk) {                                             /* 쓰는 부분 막대 */
            uint32_t k = (uint32_t)((uint64_t)w * part / disk);
            ui_rrect(x, y + 4 * S, w, 8 * S, 4 * S, C_LINE);
            ui_rrect(x, y + 4 * S, k < 8 * S ? 8 * S : k, 8 * S, 4 * S, C_ACC);
            y += 28 * S;
        }
        small_ell(x, y, "파티션을 USB 전체 크기로 늘립니다. 들어 있는 파일(ROM · 디스크 · 상태 · 설정)은 그대로 남습니다.", C_TEXT, w); y += rh;
        small_ell(x, y, "진행하는 동안 전원을 끄거나 USB를 뽑지 마세요. 끝나면 PC를 다시 시작합니다.", C_WARN, w); y += rh + 10 * S;
        if (part >= disk - (disk >> 6) && grow_state == 0) { small_ell(x, y, "이미 USB 전체 크기를 거의 다 쓰고 있습니다.", C_MUTED, w); y += rh; }
    }
    if (grow_state == 1) {
        small_ell(x, y, "진행 중... (파일 읽기 → 새 FAT32 만들기 → 파일 다시 쓰기)", C_TEXT, w); y += rh + 6 * S;
        ui_rrect(x, y, w, LH, LH / 2, C_FIELD);
        uint32_t k = (w - 4 * S) * (uint32_t)grow_pct / 100;
        if (k) ui_rrect(x + 2 * S, y + 2 * S, k, LH - 4 * S, (LH - 4 * S) / 2, C_OK);
        char p[16] = ""; num_cat(p, sizeof p, grow_pct); str_cat(p, sizeof p, "%");
        small_text(x + w / 2 - ui_sw(p) / 2, ui_sty(y, LH), p, C_TEXT, 0);
    } else if (grow_state == 2) small_ell(x, y, grow_msg, C_TEXT, w);
    ui_cmdbar(b.x, b.y + b.h - cb, b.w, grow_state == 1 ? "진행 중  끄지 마세요" : grow_state == 0 ? "Enter 진행  Esc 취소" : "Esc 돌아가기");
}

static void grow_progress(int pct, const char *what)
{
    (void)what;
    grow_pct = pct < 0 ? 0 : pct > 100 ? 100 : pct;
    draw_grow();
    mark_dirty(0, D.h);
    if (P.flush) P.flush();
}

static void grow_start(void)
{
    uint64_t part, disk;
    if (!P.grow_run || grow_state != 0 || !P.grow_query || P.grow_query(&part, &disk)) return;
    for (int d = 0; d < ndrives(); d++) disk_save(d);           /* 바뀐 디스크는 먼저 USB에, 하드 디스크 파일은 닫음 */
    for (int u = 0; u < NHDD; u++) { if (P.hd_flush) P.hd_flush(u); if (P.hd_close) P.hd_close(u); }
    settings_save();
    grow_state = 1; grow_pct = 0;
    grow_progress(0, 0);
    char err[96] = "";
    int r = P.grow_run(grow_progress, err, sizeof err);
    grow_state = 2;
    if (r == 0) {
        str_cpy(grow_msg, sizeof grow_msg, "완료했습니다. 잠시 뒤 PC를 다시 시작합니다.");
        draw_grow(); mark_dirty(0, D.h); if (P.flush) P.flush();
        uint32_t t0 = now_ms();
        while (now_ms() - t0 < 2500) __asm__ volatile("pause");
        if (P.reboot) P.reboot();
    } else if (r == 1) str_cpy(grow_msg, sizeof grow_msg, "이미 USB 전체 크기를 쓰고 있습니다. 하드 디스크를 다시 쓰려면 PC를 다시 시작하세요.");
    else { str_cpy(grow_msg, sizeof grow_msg, "실패했습니다: "); str_cat(grow_msg, sizeof grow_msg, err); str_cat(grow_msg, sizeof grow_msg, " (PC를 다시 시작하세요)"); }
    menu_redraw_full();
}

static void grow_key(int k)
{
    menu_dirty = 1;
    if (grow_state == 1) return;
    if (k == 0x01) { dialog = 0; menu_redraw_full(); return; }
    if (k == 0x1C && grow_state == 0) grow_start();
}
