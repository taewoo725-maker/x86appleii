/* 만든이: KimTaeWoo
 * 도와준이: Lee.J.H */
/*
 * fe_diag.inc - 2.8.2 진단 파일: 지금 상태를 USB \LOG\X86DIAG.TXT에 글로 저장 (사진 대신 파일로 받기).
 * 언제: 도움말 → 진단 파일 저장, 정보 창을 열 때, 켜고 30초·2분 뒤 (자동), PC 다시 시작·끄기 직전.
 * 들어가는 것: 버전·시각·기종, 최근 스캔 코드 64개와 수식 키 상태, 메뉴·멈춤·마우스 잡기 상태,
 *   단축키 표, 마우스·프레임 진단, 속도, 플랫폼 정보(부팅 방식 · 8042 · USB 키보드·마우스 · PS/2 마우스 · 소리).
 * fe.c 안에서 fe_swap.inc 뒤에 include 한다.
 */
#define DIAG_DIR "0:\\LOG"
#define DIAG_PATH "0:\\LOG\\X86DIAG.TXT"            /* 2.8.3: USB 맨 위 LOG 폴더 (사용자 요청) */
static char diag_buf[12288];
static uint32_t diag_t0; static int diag_t0_set;           /* 에뮬이 시작된 때 (P.ms는 PC 전원부터일 수 있음) */
static uint32_t diag_secs(void) { if (!diag_t0_set) { diag_t0 = now_ms(); diag_t0_set = 1; } return (now_ms() - diag_t0) / 1000; }

static void dg_line(const char *a, const char *b)
{
    str_cat(diag_buf, sizeof diag_buf, a);
    if (b) { str_cat(diag_buf, sizeof diag_buf, ": "); str_cat(diag_buf, sizeof diag_buf, b); }
    str_cat(diag_buf, sizeof diag_buf, "\r\n");
}
static void dg_num(const char *a, int v) { char t[16] = ""; if (v < 0) { str_cat(t, sizeof t, "-"); v = -v; } num_cat(t, sizeof t, v); dg_line(a, t); }
static void dg_hex(char *t, int max, uint8_t v) { static const char hx[] = "0123456789ABCDEF"; char s[4] = { hx[v >> 4], hx[v & 15], ' ', 0 }; str_cat(t, max, s); }

static int diag_save(const char *why)
{
    diag_buf[0] = 0;
    dg_line("X86APPLEII " VERSION " 진단 파일", 0);
    dg_line("저장한 까닭", why);
    int t[6];
    if (P.now && !P.now(t)) {
        char d[32] = ""; num_cat(d, sizeof d, t[0]); str_cat(d, sizeof d, "-"); num_cat(d, sizeof d, t[1]); str_cat(d, sizeof d, "-"); num_cat(d, sizeof d, t[2]);
        str_cat(d, sizeof d, " "); num_cat(d, sizeof d, t[3]);
        for (int k = 4; k < 6; k++) { str_cat(d, sizeof d, t[k] < 10 ? ":0" : ":"); num_cat(d, sizeof d, t[k]); }
        dg_line("PC 시각", d);
    }
    dg_num("에뮬 시작 뒤 초", (int)diag_secs());
    dg_line("기종", mach()->name);
    dg_line("상태", core && core->status ? core->status() : "-");
    dg_line("", 0);
    dg_line("[키보드]", 0);
    char kd[256] = "";
    int n = kdiag_n < KDIAG_N ? (int)kdiag_n : KDIAG_N;
    for (int i = 0; i < n; i++) dg_hex(kd, sizeof kd, kdiag[(kdiag_n - n + i) % KDIAG_N]);
    dg_num("받은 스캔 코드 수 (켠 뒤 모두)", (int)kdiag_n);
    dg_line("최근 스캔 코드 (오래된 것부터, 16진)", n ? kd : "(없음)");
    char md[64] = "";
    if (lshift) str_cat(md, sizeof md, "왼Shift ");
    if (rshift) str_cat(md, sizeof md, "오른Shift ");
    if (lctrl) str_cat(md, sizeof md, "왼Ctrl ");
    if (rctrl) str_cat(md, sizeof md, "오른Ctrl ");
    if (lalt) str_cat(md, sizeof md, "왼Alt ");
    if (ralt) str_cat(md, sizeof md, "오른Alt ");
    dg_line("눌린 것으로 보는 수식 키", md[0] ? md : "없음");
    dg_line("Caps Lock (에뮬)", caps ? "켬" : "끔");
    dg_num("메뉴 열림", menu_open); dg_num("대화 창", dialog); dg_num("멈춤", paused); dg_num("Apple 마우스로 잡음", m_capture);
    dg_line("", 0);
    dg_line("[단축키 (지금)]", 0);
    hk_ensure();
    for (int i = 0; i < HK_ROWS; i++) {
        char c[48], ln[96] = "  ";
        hk_combo(hk_key[i], hk_mods[i], c, sizeof c);
        str_cat(ln, sizeof ln, c); str_cat(ln, sizeof ln, " (키 ");
        char h[8] = ""; dg_hex(h, sizeof h, hk_key[i]); str_cat(ln, sizeof ln, h); str_cat(ln, sizeof ln, "수식 ");
        num_cat(ln, sizeof ln, hk_mods[i]); str_cat(ln, sizeof ln, ")");
        dg_line(ln, hk_def[i].name);
    }
    dg_line("", 0);
    dg_line("[마우스 · 프레임 · 속도]", 0);
    dg_line("마우스", mouse_n ? mouse_nm : "없음");
    dg_line("마우스 설정", m_usb ? (m_tp == 2 ? "USB 씀 · 터치패드 자동 · " : m_tp ? "USB 씀 · 터치패드 켬 · " : "USB 씀 · 터치패드 끔 · ") : (m_tp == 2 ? "USB 안 씀 · 터치패드 자동 · " : m_tp ? "USB 안 씀 · 터치패드 켬 · " : "USB 안 씀 · 터치패드 끔 · "));
    dg_line("Apple 마우스", cap_mode ? "켬 (Apple II 안에서만)" : "끔");
    dg_num("마우스 움직임", (int)diag_moves); dg_num("움직임 사이 쉼 (100 ms 넘게, 손을 멈춘 것 포함)", (int)diag_gaps); dg_num("가장 긴 쉼 ms", (int)diag_gap_max);
    dg_num("쉬었다 크게 튐 (자료가 안 온 끊김)", (int)diag_fjump); dg_num("가장 긴 튐 ms", (int)diag_fjump_max);   /* 2.9.7 */
    dg_num("지난번 진단 파일 저장 ms", (int)diag_save_ms);
    dg_num("가장 긴 프레임 사이 ms", (int)diag_frame_max);
    dg_num("실제 속도 %", measured_speed); dg_num("CPU 사용 %", measured_busy);
    dg_line("USB", usb_status); dg_line("화면 쓰기", wc_status); dg_line("소리", snd_status);
    dg_line("", 0);
    dg_line("[플랫폼]", 0);
    static char li[64][64];
    if (P.info) {
        int m = P.info(li, 64);
        for (int i = 0; i < m; i++) if (li[i][0]) dg_line(li[i], 0);
    }
    dg_line("", 0);
    dg_line("[소리 장치 (HD Audio)]", 0);                          /* 2.9.0: PC마다 사운드카드가 달라서 자세히 */
    dg_num("음량 %", volume); dg_num("무음", muted);
    dg_line("이어폰", !P.hp_state ? "-" : P.hp_state() > 0 ? "꽂힘 (스피커 끔)" : P.hp_state() == 0 ? "빠짐 (스피커)" : "모름 (꽂힘 감지 안 되는 장치)");
    if (P.sound_diag) {
        int m = P.sound_diag(li, 64);
        for (int i = 0; i < m; i++) if (li[i][0]) dg_line(li[i], 0);
    } else dg_line("(소리 진단 없음)", 0);
    if (P.create) P.create(DIAG_DIR, 1);                       /* LOG 폴더가 없으면 만듦 */
    uint32_t t0 = now_ms();
    int r = write_new(DIAG_PATH, (const uint8_t *)diag_buf, (uint32_t)strlen(diag_buf));
    diag_save_ms = now_ms() - t0;                                  /* 2.9.7: 다음 저장 때 적힘 (저장이 프레임을 멈추는지) */
    return r;
}
static void diag_save_toast(void)
{
    if (!diag_save("도움말 메뉴에서 저장")) toast("진단 파일을 저장함", "USB \\LOG\\X86DIAG.TXT");
    else toast("진단 파일을 저장하지 못함", 0);
}
static void diag_auto(void)                     /* fe_frame에서: 켜고 30초 · 2분 뒤 한 번씩 */
{
    static int done;
    uint32_t s = diag_secs();
    if (done == 0 && s >= 30) { done = 1; diag_save("자동 (켜고 30초)"); }
    else if (done == 1 && s >= 120) { done = 2; diag_save("자동 (켜고 2분)"); }
}
