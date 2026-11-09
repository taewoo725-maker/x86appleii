/* 만든이: KimTaeWoo
 * 도와준이: Lee.J.H */
/*
 * fe_keys.inc - 2.6.0 바꿀 수 있는 단축키 (X86MSX 2.9 단축키 편집기를 옮김).
 * fe.c 안에서 fe_menu.inc 앞에 include 한다.
 *
 * 키 = 스캔 코드 세트 1 (k | E0이면 0x80). Pause(E1 순서)는 0xC5.
 * 수식 = 1 Shift, 2 Ctrl, 4 Alt (왼쪽·오른쪽 구분 없음). 수식이 꼭 같아야 맞음.
 * 설정 X86APPLE.INI: Hotkeys= 표 순서대로 키·수식을 16진 4글자씩 (키 00 = 지움).
 */
enum {
    HK_NONE, HK_MENU, HK_DISKPOP, HK_SPEED, HK_D1NEXT, HK_D1EJECT, HK_D2NEXT, HK_D2EJECT,
    HK_MONITOR, HK_SCAN, HK_INDIC, HK_QLOAD, HK_SLOAD, HK_QSAVE, HK_SSAVE, HK_MUTE, HK_JOY,
    HK_RESET, HK_POWER, HK_PAUSE, HK_SHOT, HK_VOLUP, HK_VOLDN, HK_RESET2,
    HK_D1INS, HK_D2INS, HK_H1INS, HK_H2INS, HK_KIT, HK_N                                  /* 2.8.6 넣을 디스크 창 */
};
#define HK_SHIFT 1
#define HK_CTRL 2
#define HK_ALT 4
#define HK_PAUSE_KEY 0xC5

typedef struct { uint8_t key, mods, action; const char *name; } HotKey;
static const HotKey hk_def[] = {                /* 표 순서 = 설정 파일 순서 (새 줄은 끝에만 붙임) */
    { 0x57, 0, HK_MENU, "메뉴 열기 · 닫기" },
    { 0x3B, 0, HK_DISKPOP, "디스크 팝업 (드라이브 · 하드 디스크)" },
    { 0x3C, 0, HK_SPEED, "속도 바꾸기 (1배 · 2배 · 4배 · 최대)" },
    { 0x00, 0, HK_D1NEXT, "드라이브 1: 다음 디스크 (다음 면·장)" },        /* 2.8.6: F3은 넣을 디스크 창으로 (키 없음) */
    { 0x3D, HK_SHIFT, HK_D1EJECT, "드라이브 1: 꺼내기" },
    { 0x00, 0, HK_D2NEXT, "드라이브 2: 다음 디스크 (다음 면·장)" },
    { 0x3E, HK_SHIFT, HK_D2EJECT, "드라이브 2: 꺼내기" },
    { 0x3F, 0, HK_MONITOR, "모니터 바꾸기 (컬러 · 흑백 · 녹색 · 호박색)" },
    { 0x3F, HK_SHIFT, HK_SCAN, "스캔라인 켜기 · 끄기" },
    { 0x40, 0, HK_INDIC, "늘 보이는 표시 켜기 · 끄기 (배지 · 드라이브 아이콘)" },
    { 0x41, 0, HK_QLOAD, "빠른 불러오기" },
    { 0x41, HK_ALT, HK_SLOAD, "상태 목록에서 불러오기" },
    { 0x42, 0, HK_QSAVE, "빠른 저장" },
    { 0x42, HK_ALT, HK_SSAVE, "상태를 새 파일로 저장" },
    { 0x43, 0, HK_MUTE, "무음" },
    { 0x44, 0, HK_JOY, "조이스틱 바꾸기 (없음 · 키패드 · 게임패드 · 마우스)" },
    { 0x58, 0, HK_RESET, "리셋 (Ctrl+Reset)" },
    { 0x58, HK_CTRL, HK_POWER, "전원 다시 켜기 (콜드 부팅)" },
    { HK_PAUSE_KEY, 0, HK_PAUSE, "멈춤 · 계속" },
    { 0xB7, 0, HK_SHOT, "화면 저장 (PNG)" },
    { 0xC8, HK_CTRL, HK_VOLUP, "음량 크게" },
    { 0xD0, HK_CTRL, HK_VOLDN, "음량 작게" },
    { 0xC6, HK_CTRL, HK_RESET2, "리셋 (두 번째 키)" },
    { 0x3D, 0, HK_D1INS, "드라이브 1 폴더 (디스크 고르기)" },          /* 2.8.6 (사용자 요청) */
    { 0x3E, 0, HK_D2INS, "드라이브 2 폴더 (디스크 고르기)" },
    { 0x3D, HK_CTRL, HK_H1INS, "하드 디스크 1 폴더 (이미지 고르기)" },
    { 0x3E, HK_CTRL, HK_H2INS, "하드 디스크 2 폴더 (이미지 고르기)" },
    { 0x40, HK_CTRL, HK_KIT, "진단 키트 (키보드 · 마우스 · 소리 · 장치)" },   /* 2.9.3 */
};
#define HK_ROWS ((int)(sizeof hk_def / sizeof hk_def[0]))
static uint8_t hk_key[HK_ROWS], hk_mods[HK_ROWS];
static int hk_ready;
static void hk_reset(void) { for (int i = 0; i < HK_ROWS; i++) { hk_key[i] = hk_def[i].key; hk_mods[i] = hk_def[i].mods; } hk_ready = 1; }
static void hk_ensure(void) { if (!hk_ready) hk_reset(); }

static int hk_find(int key, int mods)
{
    hk_ensure();
    if (!key) return HK_NONE;
    for (int i = 0; i < HK_ROWS; i++) if (hk_key[i] == key && hk_mods[i] == mods) return hk_def[i].action;
    return HK_NONE;
}

/* 키 이름 (키 안내·막대·메뉴에 보이는 글) */
static void hk_keyname(int key, char *out, int max)
{
    static const char *const fk[] = { "F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10" };
    static const char lo[0x3A] = { 0, 0, '1', '2', '3', '4', '5', '6', '7', '8', '9', '0', '-', '=', 0, 0,
        'Q', 'W', 'E', 'R', 'T', 'Y', 'U', 'I', 'O', 'P', '[', ']', 0, 0, 'A', 'S', 'D', 'F', 'G', 'H', 'J', 'K', 'L', ';', '\'', '`', 0, '\\',
        'Z', 'X', 'C', 'V', 'B', 'N', 'M', ',', '.', '/', 0, 0, 0, 0 };
    const char *n = 0;
    char t[16];
    int k = key & 0x7F, ext = key & 0x80;
    if (key == HK_PAUSE_KEY) n = "Pause";
    else if (!ext && k >= 0x3B && k <= 0x44) n = fk[k - 0x3B];
    else if (!ext && k == 0x57) n = "F11";
    else if (!ext && k == 0x58) n = "F12";
    else if (ext) {
        switch (k) {
        case 0x37: n = "PrtScr"; break; case 0x46: n = "Break"; break;
        case 0x48: n = "↑"; break; case 0x50: n = "↓"; break; case 0x4B: n = "←"; break; case 0x4D: n = "→"; break;
        case 0x52: n = "Ins"; break; case 0x53: n = "Del"; break; case 0x47: n = "Home"; break; case 0x4F: n = "End"; break;
        case 0x49: n = "PgUp"; break; case 0x51: n = "PgDn"; break; case 0x1C: n = "키패드 Enter"; break; case 0x35: n = "키패드 /"; break;
        case 0x5D: n = "Menu"; break;
        }
    } else {
        switch (k) {
        case 0x01: n = "Esc"; break; case 0x0E: n = "Backspace"; break; case 0x0F: n = "Tab"; break; case 0x1C: n = "Enter"; break;
        case 0x39: n = "Space"; break; case 0x46: n = "Scroll Lock"; break; case 0x45: n = "Num Lock"; break;
        case 0x37: n = "키패드 *"; break; case 0x4A: n = "키패드 -"; break; case 0x4E: n = "키패드 +"; break;
        }
        if (!n && k >= 0x47 && k <= 0x53) { static const char kp[] = "789-456+1230."; t[0] = 0; str_cpy(t, sizeof t, "키패드 "); char c[2] = { kp[k - 0x47], 0 }; str_cat(t, sizeof t, c); n = t; }
        if (!n && k < 0x3A && lo[k]) { t[0] = lo[k]; t[1] = 0; n = t; }
    }
    if (!n) { t[0] = 0; str_cpy(t, sizeof t, "키 "); num_cat(t, sizeof t, (uint32_t)key); n = t; }
    str_cpy(out, max, n);
}
static void hk_combo(int key, int mods, char *out, int max)
{
    out[0] = 0;
    if (!key) { str_cpy(out, max, "없음"); return; }
    if (mods & HK_CTRL) str_cat(out, max, "Ctrl+");
    if (mods & HK_ALT) str_cat(out, max, "Alt+");
    if (mods & HK_SHIFT) str_cat(out, max, "Shift+");
    char t[24];
    hk_keyname(key, t, sizeof t);
    str_cat(out, max, t);
}
/* 그 동작의 지금 키 (첫 줄). 없으면 "" — 막대 칩·메뉴 오른쪽 글 */
static const char *hk_label(int action)
{
    static char lab[HK_N][32];
    hk_ensure();
    if (action <= HK_NONE || action >= HK_N) return "";
    lab[action][0] = 0;
    for (int i = 0; i < HK_ROWS; i++)
        if (hk_def[i].action == action && hk_key[i]) { hk_combo(hk_key[i], hk_mods[i], lab[action], sizeof lab[0]); break; }
    return lab[action];
}

/* 설정 파일 */
static void hk_save_str(char *t, int max)
{
    static const char hx[] = "0123456789ABCDEF";
    hk_ensure();
    char v[HK_ROWS * 4 + 1];
    for (int i = 0; i < HK_ROWS; i++) {
        v[i * 4] = hx[hk_key[i] >> 4]; v[i * 4 + 1] = hx[hk_key[i] & 15];
        v[i * 4 + 2] = hx[hk_mods[i] >> 4]; v[i * 4 + 3] = hx[hk_mods[i] & 15];
    }
    v[HK_ROWS * 4] = 0;
    str_cat(t, max, "\r\nHotkeys="); str_cat(t, max, v);
}
static int hk_hex(int c) { return c >= '0' && c <= '9' ? c - '0' : c >= 'A' && c <= 'F' ? c - 'A' + 10 : c >= 'a' && c <= 'f' ? c - 'a' + 10 : -1; }
static void hk_load_str(const char *v)
{
    hk_reset();
    int len = (int)strlen(v), cnt = len / 4;                    /* 표 끝에 새 줄이 붙었으면 앞부분만 읽음 */
    if (len % 4 || cnt > HK_ROWS) return;
    for (int i = 0; i < len; i++) if (hk_hex(v[i]) < 0) return;
    for (int i = 0; i < cnt; i++) {
        hk_key[i] = (uint8_t)(hk_hex(v[i * 4]) << 4 | hk_hex(v[i * 4 + 1]));
        hk_mods[i] = (uint8_t)((hk_hex(v[i * 4 + 2]) << 4 | hk_hex(v[i * 4 + 3])) & 7);
    }
    if (cnt <= 23) {                                            /* 2.8.6 전 설정: F3·F4 = 다음 디스크였으면 비움 (F3·F4는 넣을 디스크 창) */
        for (int i = 0; i < cnt; i++)
            if ((hk_def[i].action == HK_D1NEXT && hk_key[i] == 0x3D && !hk_mods[i]) || (hk_def[i].action == HK_D2NEXT && hk_key[i] == 0x3E && !hk_mods[i])) hk_key[i] = 0;
    }
    for (int i = cnt; i < HK_ROWS; i++)                         /* 새 줄의 처음 키를 이미 다른 동작이 쓰면 새 줄은 비움 */
        for (int j = 0; j < cnt; j++) if (hk_key[j] && hk_key[j] == hk_key[i] && hk_mods[j] == hk_mods[i]) { hk_key[i] = 0; break; }
}
