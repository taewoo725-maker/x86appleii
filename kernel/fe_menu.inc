/*
 * fe_menu.inc - 0.5 메뉴(F11)·파일 고르기·설정 파일·조이스틱·속도·붙여넣기 (fe.c가 포함, 설계서 §8.1)
 *
 * 0.5.1: X86MSX 3.0과 같은 메뉴 디자인 (메뉴 막대 파일·실행·옵션·도움말 + 드롭다운 + 카드 창), 색은 Apple 초록.
 * 메뉴가 열려 있는 동안 기계는 멈추고(소리는 무음을 흘림), 키는 메뉴로 간다. 모든 동작은 키보드만으로:
 *   ←/→ 메뉴, ↑/↓ 항목, Enter 실행, Esc 한 단계 닫기, F11 모두 닫기, Del 디스크 꺼내기
 * 설정은 바뀔 때마다 \X86APPLE.INI에 쓴다 (화면·속도·소리·조이스틱·디스크 경로·쓰기 금지).
 */

/* ------------------------------------------------------------------ */
/* 설정                                                                 */
/* ------------------------------------------------------------------ */
#define INI_PATH "0:\\X86APPLE.INI"
static int speed_sel;                       /* 0 1배, 1 2배, 2 4배, 3 최대 */
static int disk_turbo = 1;                  /* 디스크가 도는 동안 최대 속도 */
static int joy_mode;                        /* 0 없음, 1 키패드, 2 게임패드, 3 마우스 */
static int upper = 1;
static int settings_loaded;
static int toast_shown;                     /* 0.8 알림 카드가 그려져 있음 (fe_state.inc) */
static int iie_enh = 1;                    /* 2.1: 실행 → 기종 → Apple //e가 Enhanced //e (설정 IIeEnhanced=) */
static int rom_var_sel = -1;                /* 2.2: 기기 구성 → ROM 판 탭 (-1 자동, 기종마다 RomVar=) */
static int cpu_sel;                         /* 2.2: 기기 구성 → CPU 탭 (0 기종 기본, 1 6502, 2 65C02, 기종마다 Cpu=) */
static uint32_t rom_mask;                   /* 2.2: ROM이 있는 판 (비트) */
static char force_msg[96];                  /* 2.2: 같은 기종을 다시 켤 때 알림 글 */
static int m_capture;                       /* (fe_mouse.inc에 같은 선언) */
static int m_usb = 1, m_tp = 1, cap_mode = 1, cap_auto_done;   /* 2.9.6: 터치패드 처음 값 = 켬 */   /* 2.9.3 마우스 설정: USB 마우스, 터치패드 0 끔 1 켬 2 자동, Apple 마우스 0 안 씀 1 화면을 누르면 2 켜자마자 */
static int st_on = 1;                       /* 2.4.5: 늘 보이는 표시 (기종 배지·드라이브 아이콘), F6 (설정 Indicators=) */
static int floppy_first = 1;               /* 1.2.1: 드라이브 1에 디스크가 있으면 하드 디스크보다 먼저 부팅 (옵션) */
static int remember_disks = 1;              /* 0.8: 다음에 켤 때 디스크를 다시 넣음 (옵션) */
static int mach_set_found;                  /* 0.8: 기종별 설정 파일이 있었음 (없으면 처음 켬 → DISKS 첫 디스크) */
/* 0.8: 기종별 설정 \INI\<기종>\settings.ini = 디스크·쓰기 금지 (IIe·IIc가 들어와도 기종마다 따로) */
#define MACH_SET mset                       /* 1.1: \INI\<기종>\settings.ini (fe.c mach_paths) */

/* 파일 쓰기 (없으면 만들고). 성공 0 */
static int write_new(const char *path, const uint8_t *d, uint32_t n)
{
    if (!P.write_file) return -1;
    if (!P.write_file(path, d, n)) return 0;
    if (P.create && !P.create(path, 0)) return P.write_file(path, d, n);
    return -1;
}

static void settings_save(void)
{
    if (!settings_loaded) return;
    static char t[8192];                                        /* 2.7.1: 긴 디스크 경로 4개 + 하드 2개가 들어가게 (1024면 잘림) */
    t[0] = 0;
    str_cat(t, sizeof t, "; X86APPLEII settings (written automatically)\r\n; 만든이: KimTaeWoo\r\n; 도와준이: Lee.J.H\r\n");
    str_cat(t, sizeof t, "Monitor="); num_cat(t, sizeof t, monitor);
    str_cat(t, sizeof t, "\r\nScanlines="); num_cat(t, sizeof t, scanlines);
    str_cat(t, sizeof t, "\r\nSpeed="); num_cat(t, sizeof t, speed_sel);
    str_cat(t, sizeof t, "\r\nDiskTurbo="); num_cat(t, sizeof t, disk_turbo);
    str_cat(t, sizeof t, "\r\nVolume="); num_cat(t, sizeof t, volume);
    str_cat(t, sizeof t, "\r\nMute="); num_cat(t, sizeof t, muted);
    str_cat(t, sizeof t, "\r\nJoystick="); num_cat(t, sizeof t, joy_mode);
    str_cat(t, sizeof t, "\r\nMachine="); str_cat(t, sizeof t, mach()->id);
    str_cat(t, sizeof t, "\r\nRememberDisks="); num_cat(t, sizeof t, remember_disks);
    str_cat(t, sizeof t, "\r\nFloppyFirst="); num_cat(t, sizeof t, floppy_first);
    str_cat(t, sizeof t, "\r\nIIeEnhanced="); num_cat(t, sizeof t, iie_enh);
    str_cat(t, sizeof t, "\r\nIndicators="); num_cat(t, sizeof t, st_on);
    str_cat(t, sizeof t, "\r\nMouseUSB="); num_cat(t, sizeof t, m_usb);
    str_cat(t, sizeof t, "\r\nTouchpadMode="); num_cat(t, sizeof t, m_tp);   /* 2.9.6: 새 이름 (2.9.3~2.9.5가 처음 값 2를 Touchpad=로 저장해 둠 → 읽지 않음) */
    str_cat(t, sizeof t, "\r\nMouseCapture="); num_cat(t, sizeof t, cap_mode);
    hk_save_str(t, sizeof t);                                   /* 2.6.0 단축키 */
    str_cat(t, sizeof t, "\r\n");
    write_new(INI_PATH, (const uint8_t *)t, (uint32_t)strlen(t));
    /* 기종별: 쓰기 금지, 디스크 (드라이브 3·4 = 두 번째 Disk II 카드) */
    t[0] = 0;
    str_cat(t, sizeof t, "; X86APPLEII "); str_cat(t, sizeof t, mach()->name); str_cat(t, sizeof t, " drives (written automatically)\r\n; 만든이: KimTaeWoo\r\n; 도와준이: Lee.J.H\r\n");
    str_cat(t, sizeof t, "Upper="); num_cat(t, sizeof t, upper); str_cat(t, sizeof t, "\r\n");
    str_cat(t, sizeof t, "RomVar="); num_cat(t, sizeof t, rom_var_sel); str_cat(t, sizeof t, "\r\nCpu="); num_cat(t, sizeof t, cpu_sel); str_cat(t, sizeof t, "\r\n");
    for (int d = 0; d < NDRV; d++) {
        char k[8] = "WP1=";
        k[2] = (char)('1' + d);
        str_cat(t, sizeof t, k); num_cat(t, sizeof t, wp[d]); str_cat(t, sizeof t, "\r\n");
    }
    for (int u = 0; u < NHDD; u++) {                        /* 0.9 하드 디스크 */
        char k[10] = "HWP1=";
        k[3] = (char)('1' + u);
        str_cat(t, sizeof t, k); num_cat(t, sizeof t, hwp[u]); str_cat(t, sizeof t, "\r\n");
        char q[10] = "HDD1=";
        q[3] = (char)('1' + u);
        str_cat(t, sizeof t, q);
        if (remember_disks) str_cat(t, sizeof t, hpath[u][0] ? hpath[u] : ini_hdd[u]);
        str_cat(t, sizeof t, "\r\n");
    }
    for (int d = 0; d < NDRV; d++) {
        char k[10] = "Disk1=";
        k[4] = (char)('1' + d);
        str_cat(t, sizeof t, k);
        if (remember_disks) str_cat(t, sizeof t, dpath[d][0] ? dpath[d] : ini_disk[d]);   /* 카드가 빠져 있어도 경로는 남김 */
        str_cat(t, sizeof t, "\r\n");
    }
    uint32_t n = (uint32_t)strlen(t);
    if (write_new(MACH_SET, (const uint8_t *)t, n) && P.create) { P.create("0:\\INI", 1); P.create(MACHINE_DIR, 1); if (write_new(MACH_SET, (const uint8_t *)t, n)) return; }
    mach_set_found = 1;
}

static int ini_num(const char *v) { int n = 0, neg = *v == '-'; if (neg) v++; while (*v >= '0' && *v <= '9') n = n * 10 + (*v++ - '0'); return neg ? -n : n; }

/* 설정 파일 하나 읽기: 값만 채움 (디스크 경로는 ini_disk에) */
static void settings_parse(const char *path)
{
    static uint8_t buf[8192];                                   /* 2.7.1: 2048 → 8192 (긴 경로) */
    uint32_t sz = 0;
    if (!P.read_file || P.read_file(path, buf, sizeof buf - 1, &sz)) return;
    if (sz > sizeof buf - 1) sz = sizeof buf - 1;
    buf[sz] = 0;
    char *p = (char *)buf;
    while (*p) {
        char *line = p;
        while (*p && *p != '\n' && *p != '\r') p++;
        if (*p) *p++ = 0;
        char *eq = line;
        while (*eq && *eq != '=') eq++;
        if (!*eq || line[0] == ';') continue;
        *eq = 0;
        const char *k = line, *v = eq + 1;
        if (!strcmp(k, "Monitor")) monitor = ini_num(v) & 3;
        else if (!strcmp(k, "Scanlines")) scanlines = ini_num(v) != 0;
        else if (!strcmp(k, "Speed")) speed_sel = ini_num(v) & 3;
        else if (!strcmp(k, "DiskTurbo")) disk_turbo = ini_num(v) != 0;
        else if (!strcmp(k, "Volume")) { volume = ini_num(v); if (volume < 0) volume = 0; if (volume > 100) volume = 100; }
        else if (!strcmp(k, "Mute")) muted = ini_num(v) != 0;
        else if (!strcmp(k, "Joystick")) joy_mode = ini_num(v) & 3;
        else if (!strcmp(k, "Upper")) upper = ini_num(v) != 0;
        else if (!strcmp(k, "Machine")) { mach_sel = mach_of_id(v); mach_paths(); if (mach_sel == 1) iie_enh = 0; if (mach_sel == 2) iie_enh = 1; }
        else if (!strcmp(k, "RememberDisks")) remember_disks = ini_num(v) != 0;
        else if (!strcmp(k, "FloppyFirst")) floppy_first = ini_num(v) != 0;
        else if (!strcmp(k, "IIeEnhanced")) iie_enh = ini_num(v) != 0;
        else if (!strcmp(k, "Indicators")) st_on = ini_num(v) != 0;
        else if (!strcmp(k, "MouseUSB")) m_usb = ini_num(v) != 0;
        else if (!strcmp(k, "TouchpadMode")) { m_tp = ini_num(v); if (m_tp < 0 || m_tp > 2) m_tp = 1; }
        else if (!strcmp(k, "MouseCapture")) { cap_mode = ini_num(v); if (cap_mode < 0 || cap_mode > 2) cap_mode = 1; }
        else if (!strcmp(k, "Hotkeys")) hk_load_str(v);
        else if (!strcmp(k, "RomVar")) { rom_var_sel = ini_num(v); if (rom_var_sel < -1 || rom_var_sel > 7) rom_var_sel = -1; }
        else if (!strcmp(k, "Cpu")) { cpu_sel = ini_num(v); if (cpu_sel < 0 || cpu_sel > 2) cpu_sel = 0; }
        else if (k[0] == 'W' && k[1] == 'P' && k[2] >= '1' && k[2] <= '0' + NDRV && !k[3]) wp[k[2] - '1'] = ini_num(v) != 0;
        else if (!strncmp(k, "Disk", 4) && k[4] >= '1' && k[4] <= '0' + NDRV && !k[5]) str_cpy(ini_disk[k[4] - '1'], sizeof ini_disk[0], v);
        else if (!strncmp(k, "HDD", 3) && k[3] >= '1' && k[3] <= '0' + NHDD && !k[4]) str_cpy(ini_hdd[k[3] - '1'], sizeof ini_hdd[0], v);
        else if (!strncmp(k, "HWP", 3) && k[3] >= '1' && k[3] <= '0' + NHDD && !k[4]) hwp[k[3] - '1'] = ini_num(v) != 0;
    }
}

/* 설정 읽기: 공통 \X86APPLE.INI, 그다음 기종별 \INI\<기종>\settings.ini (있으면 0.7까지 공통 파일의 디스크 값을 덮음) */
static void settings_load(void)
{
    if (!mdir[0]) mach_paths();
    settings_parse(INI_PATH);
    upper = !is_efam();                                         /* 기종마다: ][·][+는 소문자를 대문자로, //e·//c는 그대로 */
    mach_set_found = 0;
    rom_var_sel = -1; cpu_sel = 0;                              /* 2.2: 기종마다 (없으면 자동·기종 기본) */
    static uint8_t probe[8];
    uint32_t sz = 0;
    if (P.read_file && !P.read_file(MACH_SET, probe, sizeof probe, &sz)) {
        for (int d = 0; d < NDRV; d++) { ini_disk[d][0] = 0; wp[d] = 0; }
        for (int u = 0; u < NHDD; u++) { ini_hdd[u][0] = 0; hwp[u] = 0; }
        settings_parse(MACH_SET);
        mach_set_found = 1;
    }
    if (!remember_disks) { for (int d = 0; d < NDRV; d++) ini_disk[d][0] = 0; for (int u = 0; u < NHDD; u++) ini_hdd[u][0] = 0; }
    settings_loaded = 1;
}

static void row_invalidate(void) { memset(row_valid, 0, sizeof row_valid); }

static void apply_video(void)
{
    make_palette();
    if (P.set_palette) P.set_palette();
    if (core && core->set_option) core->set_option(EMU_OPT_MONO, monitor != 0);
    row_invalidate();
}

static void apply_all(void)
{
    apply_video();
    if (core && core->set_option) {
        core->set_option(EMU_OPT_UPPER, upper);
        core->set_option(EMU_OPT_FLOPPY_FIRST, floppy_first);
        for (int d = 0; d < NDRV; d++) core->set_option(EMU_OPT_WP_BASE + d, wp[d]);
    }
}

/* 2.2: 기계 조립 (ROM 판·CPU를 먼저 알려 줌), ROM이 있는 판 목록도 다시 */
static int core_load(char *err, int errlen)
{
    if (core->set_rom_files && (P.list_dir_all || P.list_dir)) {   /* 2.2.1: \SystemROMS의 ROM 크기 파일을 모두 알려 줌 (이름이 달라도 내용으로 찾게) */
        static FeDirEntry rl[160];
        static const char *nm[64];
        int n = P.list_dir_all ? P.list_dir_all("0:\\SystemROMS", rl, 160) : P.list_dir("0:\\SystemROMS", rl, 160), k = 0;
        for (int i = 0; i < n; i++) {
            uint32_t z = rl[i].size;
            if (k >= 64 || rl[i].is_dir || !(z == 12288 || z == 16384 || z == 20480 || z == 32768)) continue;
            nm[k++] = rl[i].key[0] ? rl[i].key : rl[i].name;
        }
        core->set_rom_files(nm, k);
    }
    if (core->set_option) { core->set_option(EMU_OPT_ROMVAR, rom_var_sel); core->set_option(EMU_OPT_CPU, cpu_sel); }
    int r = core->load(machine_dir(), plat_read_cb, err, errlen);
    rom_mask = core->rom_probe ? core->rom_probe(machine_dir(), plat_read_cb) : 0;
    return r;
}

/* ------------------------------------------------------------------ */
/* 디스크 넣기 (경로)                                                    */
/* ------------------------------------------------------------------ */
static const char *base_name(const char *p) { const char *b = p; for (; *p; p++) if (*p == '\\' || *p == ':') b = p + 1; return b; }

static int disk_insert_path(int d, const char *path)
{
    if (!core->media_insert) return -1;
    char t[160] = "D1: ";
    t[1] = (char)('1' + d);
    const char *nm = base_name(path);
    uint32_t sz = 0;
    disk_save(d);
    char zn[96] = "";
    int zi = 0, zt = 0;
    if (is_zip(path)) {                                         /* 2.9.2: zip 안의 디스크 이미지 (이름순 n번째, 처음엔 첫 장) */
        uint32_t zl = 0;
        zi = dz_want >= 0 ? dz_want : 0; dz_want = -1;
        if (!P.read_file || P.read_file(path, zbuf, sizeof zbuf, &zl) || zl > sizeof zbuf) { str_cat(t, sizeof t, "zip 읽기 실패 (1 MB까지) "); str_cat(t, sizeof t, nm); show_msg(t); return -1; }
        int e = zip_extract_nth(zbuf, zl, ZIP_EXTS, zi, mbuf, MEDIA_MAX, &sz, zn, sizeof zn, &zt);
        if (e == ZIPX_NONE) { str_cat(t, sizeof t, "zip 안에 디스크 이미지가 없음 "); str_cat(t, sizeof t, nm); show_msg(t); return -1; }
        if (e) { str_cat(t, sizeof t, e == ZIPX_METHOD ? "zip 압축 방식을 모름 " : e == ZIPX_BIG ? "zip 안 파일이 너무 큼 " : "zip이 깨짐 "); str_cat(t, sizeof t, nm); show_msg(t); return -1; }
        nm = zn;
    } else if (!P.read_file || P.read_file(path, mbuf, MEDIA_MAX, &sz) || sz > MEDIA_MAX) { str_cat(t, sizeof t, "읽기 실패 "); str_cat(t, sizeof t, nm); show_msg(t); return -1; }
    int r = core->media_insert(d, mbuf, sz, nm, wp[d]);
    if (r == -2) { str_cat(t, sizeof t, "디스크 카드가 없음"); show_msg(t); return -1; }
    if (r == -4) { str_cat(t, sizeof t, "WOZ 트랙이 너무 많거나 김 "); str_cat(t, sizeof t, nm); show_msg(t); return -1; }
    if (r) { str_cat(t, sizeof t, "모르는 형식·크기 "); str_cat(t, sizeof t, nm); show_msg(t); return -1; }
    str_cpy(dpath[d], sizeof dpath[d], path);
    dz_idx[d] = zi; dz_total[d] = zt;
    str_cat(t, sizeof t, nm);
    if (zt > 1) { str_cat(t, sizeof t, " (zip "); num_cat(t, sizeof t, zi + 1); str_cat(t, sizeof t, "/"); num_cat(t, sizeof t, zt); str_cat(t, sizeof t, ")"); }
    show_msg(t);
    settings_save();
    return 0;
}

/* ------------------------------------------------------------------ */
/* 하드 디스크 (0.9): 이미지 파일을 열어 두고 블록 단위로 (메모리에 올리지 않음, 32 MB까지)           */
/*   .hdv .po = ProDOS 순서 그대로, .2mg = 64바이트 머리 뒤 (머리의 데이터 위치·길이·잠금)               */
/* ------------------------------------------------------------------ */
static int hdd_n(void) { return core && core->hdd_count ? core->hdd_count() : 0; }
static int hdd_in(int u) { return u < hdd_n() && core->hdd_name && core->hdd_name(u) != 0; }
static uint8_t hsec[1024];
static int hdd_blk_read(int u, uint32_t blk, uint8_t *buf)
{
    if (!P.hd_read || u < 0 || u >= NHDD) return -1;
    uint32_t off = hoff[u], s = off / 512, r = off % 512;
    s += blk;
    if (!r) return P.hd_read(u, s, buf);
    if (P.hd_read(u, s, hsec) || P.hd_read(u, s + 1, hsec + 512)) return -1;
    memcpy(buf, hsec + r, 512);
    return 0;
}
static int hdd_blk_write(int u, uint32_t blk, const uint8_t *buf)
{
    if (!P.hd_write || u < 0 || u >= NHDD) return -1;
    uint32_t off = hoff[u], s = off / 512 + blk, r = off % 512;
    int e;
    if (!r) e = P.hd_write(u, s, buf);
    else {
        if (P.hd_read(u, s, hsec) || P.hd_read(u, s + 1, hsec + 512)) return -1;
        memcpy(hsec + r, buf, 512);
        e = P.hd_write(u, s, hsec) || P.hd_write(u, s + 1, hsec + 512);
    }
    if (!e) { hdirty[u] = 1; hidle[u] = now_ms(); }
    return e;
}
static int is_hdd_name(const char *n)
{
    static const char *const ext[] = { ".hdv", ".po", ".2mg", ".2img", 0 };
    int len = (int)strlen(n);
    for (int i = 0; ext[i]; i++) {
        int k = (int)strlen(ext[i]), ok = len > k;
        for (int j = 0; j < k && ok; j++) ok = lower_ch(n[len - k + j]) == ext[i][j];
        if (ok) return 1;
    }
    return 0;
}
static void hdd_eject(int u)
{
    if (u < 0 || u >= NHDD) return;
    if (P.hd_flush) P.hd_flush(u);
    if (P.hd_close) P.hd_close(u);
    if (core && core->hdd_eject) core->hdd_eject(u);
    hpath[u][0] = 0; ini_hdd[u][0] = 0; hdirty[u] = 0;
    char t[24] = "하드 디스크 1";
    t[sizeof "하드 디스크 " - 1] = (char)('1' + u);
    toast(t, "꺼냄");
}
static int hdd_insert_path(int u, const char *path)
{
    char t[24] = "하드 디스크 1";
    t[sizeof "하드 디스크 " - 1] = (char)('1' + u);
    if (!core || !core->hdd_insert || u >= hdd_n()) { toast(t, "하드 디스크 카드가 없음 (기기 구성)"); return -1; }
    if (!P.hd_open || !P.hd_read) { toast(t, "이 PC에서는 하드 디스크를 쓸 수 없음"); return -1; }
    if (P.hd_close) P.hd_close(u);
    if (core->hdd_eject) core->hdd_eject(u);
    hpath[u][0] = 0;
    uint32_t secs = 0;
    if (P.hd_open(u, path, &secs)) { toast(t, "열 수 없음"); return -1; }
    uint32_t blocks = secs, off = 0;
    int lock = 0;
    static uint8_t h[512];
    if (!P.hd_read(u, 0, h) && h[0] == '2' && h[1] == 'I' && h[2] == 'M' && h[3] == 'G') {      /* .2mg */
        uint32_t fmt = h[0x0C] | h[0x0D] << 8, flags = (uint32_t)(h[0x10] | h[0x11] << 8 | h[0x12] << 16 | h[0x13] << 24);
        off = (uint32_t)(h[0x18] | h[0x19] << 8 | h[0x1A] << 16 | (uint32_t)h[0x1B] << 24);
        uint32_t len = (uint32_t)(h[0x1C] | h[0x1D] << 8 | h[0x1E] << 16 | (uint32_t)h[0x1F] << 24);
        if (fmt != 1) { P.hd_close(u); toast(t, ".2mg가 ProDOS 순서가 아님 (DOS 순서·니블은 드라이브에)"); return -1; }
        blocks = len / 512;
        if (!len && flags & 0x100) blocks = (uint32_t)(h[0x14] | h[0x15] << 8);
        if (off + (uint64_t)blocks * 512 > (uint64_t)secs * 512) blocks = off < secs * 512 ? (secs * 512 - off) / 512 : 0;
        lock = (flags & 0x80000000u) != 0;
    }
    if (blocks > 65535) blocks = 65535;
    if (!blocks) { P.hd_close(u); toast(t, "빈 파일"); return -1; }
    hoff[u] = off;
    core->set_block_io(hdd_blk_read, hdd_blk_write);
    if (core->hdd_insert(u, blocks, base_name(path), hwp[u] || lock || !P.hd_write)) { P.hd_close(u); toast(t, "넣을 수 없음"); return -1; }
    str_cpy(hpath[u], sizeof hpath[u], path);
    char sz[64] = "";
    str_cpy(sz, sizeof sz, base_name(path));
    str_cat(sz, sizeof sz, "  ");
    num_cat(sz, sizeof sz, (int)((blocks + 1) / 2)); str_cat(sz, sizeof sz, " KB");
    toast(t, sz);
    settings_save();
    return 0;
}
/* 바뀐 하드 디스크: 1초 동안 안 쓰면 장치에 (UEFI 파일 Flush) */
static void hdd_autoflush(void)
{
    uint32_t now = now_ms();
    for (int u = 0; u < NHDD; u++) if (hdirty[u] && now - hidle[u] > 1000) { if (P.hd_flush) P.hd_flush(u); hdirty[u] = 0; }
}

/* ------------------------------------------------------------------ */
/* 붙여넣기: 텍스트 파일을 키 입력으로 (CR LF → CR, 탭 → 빈칸)          */
/* ------------------------------------------------------------------ */
static uint8_t paste_buf[32768];
static uint32_t paste_len, paste_pos;

static void paste_start(const char *path)
{
    uint32_t sz = 0;
    if (!P.read_file || P.read_file(path, paste_buf, sizeof paste_buf, &sz)) { show_msg("붙여넣기: 읽기 실패"); return; }
    paste_len = sz > sizeof paste_buf ? sizeof paste_buf : sz;
    paste_pos = 0;
    char t[96] = "붙여넣기: ";
    str_cat(t, sizeof t, base_name(path));
    show_msg(t);
}

static void paste_feed(void)
{
    if (paste_pos >= paste_len || !core->key_room) return;
    int room = core->key_room();
    while (room-- > 0 && paste_pos < paste_len) {
        uint8_t c = paste_buf[paste_pos++];
        if (c == '\n') { if (paste_pos >= 2 && paste_buf[paste_pos - 2] == '\r') continue; c = '\r'; }
        if (c == '\t') c = ' ';
        if (c == 0xEF || c == 0xBB || c == 0xBF) continue;       /* UTF-8 BOM */
        if (c < 0x80 && (c >= 0x20 || c == '\r')) core->key(c);
    }
}

/* ------------------------------------------------------------------ */
/* 조이스틱                                                             */
/* ------------------------------------------------------------------ */
static int kp_l, kp_r, kp_u, kp_d, kp_b0, kp_b1;            /* 키패드 누름 상태 */
static int ms_x = 128, ms_y = 128;

/* 키패드 키 (조이스틱 모드 1일 때 글자 대신): 4·6 좌우, 8·2 위아래, 7·9·1·3 대각선, 0 단추 0, . 단추 1 */
static int keypad_joy(int k, int up)
{
    if (joy_mode != 1 || k < 0x47 || k > 0x53 || k == 0x4A || k == 0x4E) return 0;
    int on = !up;
    switch (k) {
    case 0x47: kp_u = kp_l = on; break;
    case 0x48: kp_u = on; break;
    case 0x49: kp_u = kp_r = on; break;
    case 0x4B: kp_l = on; break;
    case 0x4C: break;
    case 0x4D: kp_r = on; break;
    case 0x4F: kp_d = kp_l = on; break;
    case 0x50: kp_d = on; break;
    case 0x51: kp_d = kp_r = on; break;
    case 0x52: kp_b0 = on; break;
    case 0x53: kp_b1 = on; break;
    }
    return 1;
}

/* 1.2 마우스 카드가 있으면 PC 마우스를 카드로 (조이스틱 방식이 마우스면 조이스틱이 먼저) */
/* 1.2 프린터 카드: 나온 글을 모아 두었다가 2초 동안 더 안 오면 \PRINTER\PRINTnnnn.TXT에 (켤 때마다 새 파일) */
static uint8_t prn_out[262144];
static uint32_t prn_len, prn_last;
static char prn_path[64];
static void printer_frame(void)
{
    if (!core->printer_take) return;
    static uint8_t b[512];
    int n = core->printer_take(b, sizeof b);
    for (int i = 0; i < n && prn_len < sizeof prn_out - 2; i++) {
        uint8_t c = b[i] & 0x7F;
        if (c == 13) { prn_out[prn_len++] = 13; prn_out[prn_len++] = 10; }
        else if (c >= 32 || c == 9 || c == 12) prn_out[prn_len++] = c;
    }
    uint32_t now = now_ms();
    if (n > 0) { prn_last = now ? now : 1; return; }
    if (!prn_last || now - prn_last < 2000 || !P.write_file || !P.create) return;
    prn_last = 0;
    if (!prn_path[0]) {
        P.create("0:\\PRINTER", 1);
        for (int k = 1; k < 10000; k++) {
            str_cpy(prn_path, sizeof prn_path, "0:\\PRINTER\\PRINT");
            char d[8]; int v = k; for (int j = 3; j >= 0; j--) { d[j] = (char)('0' + v % 10); v /= 10; } d[4] = 0;
            str_cat(prn_path, sizeof prn_path, d); str_cat(prn_path, sizeof prn_path, ".TXT");
            static uint8_t tiny[4]; uint32_t sz;
            if (P.read_file(prn_path, tiny, sizeof tiny, &sz)) break;
        }
        if (P.create(prn_path, 0)) { prn_path[0] = 0; return; }
    }
    if (!P.write_file(prn_path, prn_out, prn_len)) toast("프린터 출력을 저장함", prn_path + 3);
}

static void joy_frame(void)
{
    if (!core->paddle || !joy_mode) return;
    int x = 127, y = 127, b0 = 0, b1 = 0;
    if (joy_mode == 1) {
        x = kp_l ? 0 : kp_r ? 255 : 127;
        y = kp_u ? 0 : kp_d ? 255 : 127;
        b0 = kp_b0; b1 = kp_b1;
    } else if (joy_mode == 2 && P.pad_read) {
        char nm[32];
        int b = P.pad_read(0, nm, sizeof nm);
        if (b >= 0) {
            x = (b & 0x04) ? 0 : (b & 0x08) ? 255 : 127;        /* PAD_LEFT / PAD_RIGHT */
            y = (b & 0x01) ? 0 : (b & 0x02) ? 255 : 127;        /* PAD_UP / PAD_DOWN */
            b0 = (b & 0x10) != 0; b1 = (b & 0x20) != 0;
        }
    } else if (joy_mode == 3) {                                 /* 2.4: 마우스를 기계가 잡았을 때만 (fe_mouse.inc가 ms_x·ms_y를 움직임) */
        x = ms_x; y = ms_y; b0 = ms_b & 1; b1 = (ms_b >> 1) & 1;
    }
    core->paddle(0, x, b0 || lalt);
    core->paddle(1, y, b1 || ralt);
}

/* ------------------------------------------------------------------ */
/* 메뉴 (0.5.1): X86MSX 3.0과 같은 메뉴 막대 + 드롭다운 + 카드 창, 색만 Apple 초록                */
/* ------------------------------------------------------------------ */
enum {
    A_NONE, A_D_INSERT0, A_D_NEXT0 = A_D_INSERT0 + NDRV, A_D_EJECT0 = A_D_NEXT0 + NDRV, A_D_WP0 = A_D_EJECT0 + NDRV,
    A_H_INSERT0 = A_D_WP0 + NDRV, A_H_EJECT0 = A_H_INSERT0 + NHDD, A_H_WP0 = A_H_EJECT0 + NHDD,   /* 0.9 하드 디스크 */
    A_SLOTS = A_H_WP0 + NHDD,
    A_PASTE, A_PASTE_STOP, A_REBOOT, A_OFF,
    A_RESET, A_POWER, A_SPEED0, A_SPEED1, A_SPEED2, A_SPEED3, A_TURBO,
    A_MON0, A_MON1, A_MON2, A_MON3, A_SCAN, A_VOL_INFO, A_VOL_UP, A_VOL_DOWN, A_MUTE,
    A_JOY0, A_JOY1, A_JOY2, A_JOY3, A_UPPER, A_HELP, A_ABOUT,
    A_QSAVE, A_QLOAD, A_SSAVE, A_SLOAD, A_SHOT, A_NEWDISK, A_REMEMBER, A_FLOPPY1ST,    /* 0.8, 1.2.1 */
    A_MACH0, A_MACH1, A_MACH2, A_MACH3, A_MACH4, A_ENH,                     /* 1.1 기종, 2.0 //c, 2.1 ][ · Enhanced 고르기 */
    A_ROMVA, A_ROMV0, A_ROMV7 = A_ROMV0 + 7, A_CPU0, A_CPU1, A_CPU2,        /* 2.2 ROM 판 (자동, 0~7), CPU */
    A_KEYS,                                                                 /* 2.6.0 단축키 바꾸기 */
    A_GROW,                                                                 /* 2.7.0 USB 전체 용량 사용 */
    A_AMOUSE,                                                               /* 2.7.2 Apple 마우스로 쓰기 (막대에서 옮김) */
    A_PAUSE, A_INDIC, A_CAPS, A_DIAG,
    A_NEWFL0, A_NEWHD0 = A_NEWFL0 + NDRV, A_NEWHD_END = A_NEWHD0 + NHDD,
    A_MUSB, A_TP0, A_TP1, A_TP2, A_CAP0, A_CAP1, A_CAP2, A_KIT,                     /* 2.9.3 마우스 설정 */    /* 2.8.9 드라이브 · 하드 디스크마다 새 디스크 */                                               /* 2.8.0 막대에만 있던 것을 F11에도 */
};
#define MK_TOGGLE 0x7E                      /* 2.6.0: 메뉴 열기·닫기 (F11 대신 단축키 표의 키, 마우스 단추) */
static void ke_open(void);
static void draw_keyed(void);
static void keyed_key(int k, int ext);
static void keyed_click(uint32_t x, uint32_t y);
static void grow_open(void);
static void draw_grow(void);
static void grow_key(int k);
static int machine_mouse(void);
static void capture_set(int on);
static void act_pause(void);
static void kit_open(void);
static void draw_kit(void);
static void kit_click(uint32_t x, uint32_t y);
static void st_icons(int menu_mode);
static int paused;                          /* 멈춤 (Pause, 도구 막대, F11 기계) */
static int diag_save(const char *why);
static void diag_save_toast(void);
/* 0.8 fe_state.inc */
static void do_quick_save(void);
static void do_quick_load(void);
static void do_state_save(void);
static void do_screenshot(void);
static void st_open(void);
static void nd_open(int mode, int after);
static void draw_states(void);
static void draw_newdisk(void);
static void states_key(int k, int up, int down, int ext);
static void newdisk_key(int k, int up, int down, int left, int right);
typedef struct Menu Menu;
typedef struct { const char *label; int action; const Menu *sub; } MenuItem;   /* label 0 = 나눔 선 */
struct Menu { int n; const MenuItem *items; };
#define MENU(name, ...) static const MenuItem name##_items[] = { __VA_ARGS__ }; \
    static const Menu name = { (int)(sizeof name##_items / sizeof name##_items[0]), name##_items }
#define SEP { 0, A_NONE, 0 }

MENU(m_drive1, { "디스크 넣기... (.DSK .DO .PO .NIB .WOZ)", A_D_INSERT0 + 0, 0 }, { "다음 디스크 (같은 게임의 다음 면·장)", A_D_NEXT0 + 0, 0 }, { "꺼내기", A_D_EJECT0 + 0, 0 }, SEP, { "쓰기 금지", A_D_WP0 + 0, 0 }, SEP, { "새 디스크 만들기... (.DSK .PO)", A_NEWFL0 + 0, 0 });
MENU(m_drive2, { "디스크 넣기... (.DSK .DO .PO .NIB .WOZ)", A_D_INSERT0 + 1, 0 }, { "다음 디스크 (같은 게임의 다음 면·장)", A_D_NEXT0 + 1, 0 }, { "꺼내기", A_D_EJECT0 + 1, 0 }, SEP, { "쓰기 금지", A_D_WP0 + 1, 0 }, SEP, { "새 디스크 만들기... (.DSK .PO)", A_NEWFL0 + 1, 0 });
MENU(m_drive3, { "디스크 넣기...", A_D_INSERT0 + 2, 0 }, { "다음 디스크 (같은 게임의 다음 면·장)", A_D_NEXT0 + 2, 0 }, { "꺼내기", A_D_EJECT0 + 2, 0 }, SEP, { "쓰기 금지", A_D_WP0 + 2, 0 }, SEP, { "새 디스크 만들기... (.DSK .PO)", A_NEWFL0 + 2, 0 });
MENU(m_drive4, { "디스크 넣기...", A_D_INSERT0 + 3, 0 }, { "다음 디스크 (같은 게임의 다음 면·장)", A_D_NEXT0 + 3, 0 }, { "꺼내기", A_D_EJECT0 + 3, 0 }, SEP, { "쓰기 금지", A_D_WP0 + 3, 0 }, SEP, { "새 디스크 만들기... (.DSK .PO)", A_NEWFL0 + 3, 0 });
MENU(m_hdd1, { "하드 디스크 넣기... (.HDV .PO .2MG)", A_H_INSERT0 + 0, 0 }, { "꺼내기", A_H_EJECT0 + 0, 0 }, SEP, { "쓰기 금지", A_H_WP0 + 0, 0 }, SEP, { "새 하드 만들기... (.HDV)", A_NEWHD0 + 0, 0 });
MENU(m_hdd2, { "하드 디스크 넣기... (.HDV .PO .2MG)", A_H_INSERT0 + 1, 0 }, { "꺼내기", A_H_EJECT0 + 1, 0 }, SEP, { "쓰기 금지", A_H_WP0 + 1, 0 }, SEP, { "새 하드 만들기... (.HDV)", A_NEWHD0 + 1, 0 });
/* 2.4.1: 도구 막대·드라이브 막대에 있는 것(빠른 저장·불러오기, 화면 저장, 리셋, 전원, 속도, 모니터, 스캔라인, 소리, 조이스틱)은
 * 메뉴에서 뺌 (사용자 요청: 이중으로 있음). 키보드로는 단축키 F7 F8 PrtScr F12 Ctrl+F12 F2 F5 F6 F9 Ctrl+↑↓ F10 그대로.
 * 2.4.3: 드라이브·하드 디스크·새 디스크·상태 저장/불러오기도 뺌 → 막대를 누르면 뜨는 팝업 메뉴 (아래 m_disks·m_save·m_load,
 *   드라이브 칩 = 그 드라이브 메뉴). 키보드: F1 = 디스크 팝업, Alt+F8 / Alt+F7 그대로 */
/* 2.4.3 팝업 메뉴 (fe_mouse.inc pop_open) */
MENU(m_disks, { "드라이브 1", A_NONE, &m_drive1 }, { "드라이브 2", A_NONE, &m_drive2 }, { "드라이브 3", A_NONE, &m_drive3 }, { "드라이브 4", A_NONE, &m_drive4 },
     { "하드 디스크 1", A_NONE, &m_hdd1 }, { "하드 디스크 2", A_NONE, &m_hdd2 }, SEP, { "새 디스크 만들기...", A_NEWDISK, 0 });
MENU(m_save, { "빠른 저장", A_QSAVE, 0 }, { "상태 저장 (새 파일)", A_SSAVE, 0 });
MENU(m_load, { "빠른 불러오기", A_QLOAD, 0 }, { "상태 불러오기...", A_SLOAD, 0 });
MENU(m_speed, { "1배 (1.02 MHz)", A_SPEED0, 0 }, { "2배", A_SPEED1, 0 }, { "4배", A_SPEED2, 0 }, { "최대", A_SPEED3, 0 });
MENU(m_mach, { "Apple ][", A_MACH4, 0 }, { "Apple ][+", A_MACH0, 0 }, { "Apple //e", A_MACH1, 0 }, { "Apple //c", A_MACH3, 0 });
/* 2.2 ROM 판: 이름은 코어가 줌 (기종마다 처음 판·개량 판), ROM 파일이 없는 판은 흐리게.
 * 2.2.3: 실행 메뉴에서 뺐고 기기 구성 창의 CPU·ROM 판 탭이 이 두 목록을 줄로 씀 (pc_tab_rows) */
MENU(m_romv, { "자동 (있는 ROM으로)", A_ROMVA, 0 }, { 0, A_ROMVA, 0 }, { "", A_ROMV0 + 0, 0 }, { "", A_ROMV0 + 1, 0 }, { "", A_ROMV0 + 2, 0 }, { "", A_ROMV0 + 3, 0 });
MENU(m_cpu, { "기종 기본", A_CPU0, 0 }, SEP, { "6502 (NMOS · Apple ][ · ][+ · 원판 //e)", A_CPU1, 0 }, { "65C02 (CMOS · Enhanced //e · //c)", A_CPU2, 0 });
MENU(m_mon, { "컬러", A_MON0, 0 }, { "흑백", A_MON1, 0 }, { "녹색", A_MON2, 0 }, { "호박색", A_MON3, 0 });
MENU(m_joy, { "없음", A_JOY0, 0 }, { "키패드 (8 4 6 2, 0 . 단추)", A_JOY1, 0 }, { "USB 게임패드", A_JOY2, 0 }, { "마우스", A_JOY3, 0 });
MENU(m_help, { "키 안내", A_HELP, 0 }, SEP, { "USB 전체 용량 사용", A_GROW, 0 }, SEP, { "X86APPLEII 정보", A_ABOUT, 0 },
     { "진단 키트... (키보드 · 마우스 · 소리)", A_KIT, 0 }, { "진단 파일 저장 (USB \\LOG\\X86DIAG.TXT)", A_DIAG, 0 });   /* 2.8.2 */

/* 2.8.0: 마우스 막대(위 도구 막대 · 오른쪽 드라이브 판)에 있는 것을 모두 F11에도 — 마우스가 없어도 다 쓸 수 있게. 막대는 그대로 */
MENU(m_file, { "드라이브 1", A_NONE, &m_drive1 }, { "드라이브 2", A_NONE, &m_drive2 }, { "드라이브 3", A_NONE, &m_drive3 }, { "드라이브 4", A_NONE, &m_drive4 },
     { "하드 디스크 1", A_NONE, &m_hdd1 }, { "하드 디스크 2", A_NONE, &m_hdd2 }, SEP,   /* 2.8.9: 새 디스크는 드라이브 · 하드 디스크 하위로 */
     { "빠른 저장", A_QSAVE, 0 }, { "상태를 새 파일로 저장...", A_SSAVE, 0 }, { "빠른 불러오기", A_QLOAD, 0 }, { "상태 목록에서 불러오기...", A_SLOAD, 0 },
     { "화면 저장 (PNG)", A_SHOT, 0 }, SEP,
     { "텍스트 붙여넣기... (.TXT .BAS)", A_PASTE, 0 }, { "붙여넣기 멈춤", A_PASTE_STOP, 0 }, SEP,
     { "PC 다시 시작", A_REBOOT, 0 }, { "PC 끄기", A_OFF, 0 });
MENU(m_ctl, { "멈춤 / 계속", A_PAUSE, 0 }, { "리셋 (Ctrl+Reset)", A_RESET, 0 }, { "전원 다시 켜기 (콜드 부팅)", A_POWER, 0 }, SEP,
     { "속도", A_NONE, &m_speed }, { "디스크를 읽고 쓰는 동안 최대 속도", A_TURBO, 0 });
MENU(m_vol, { "음량", A_VOL_INFO, 0 }, { "크게", A_VOL_UP, 0 }, { "작게", A_VOL_DOWN, 0 }, SEP, { "무음", A_MUTE, 0 });   /* 2.8.9: 무음을 음량 아래로 */
MENU(m_av, { "모니터", A_NONE, &m_mon }, { "스캔라인", A_SCAN, 0 }, { "늘 보이는 표시 (배지 · 드라이브 아이콘)", A_INDIC, 0 }, SEP,
     { "음량", A_NONE, &m_vol });   /* 2.8.9: 무음은 음량 아래로 */
MENU(m_mouse, { "USB 마우스 쓰기", A_MUSB, 0 }, SEP,                    /* 2.9.3 마우스 설정 (사용자 요청) */
     { "터치패드: 자동 (USB 마우스를 움직이는 동안 쉼)", A_TP2, 0 }, { "터치패드: 켬", A_TP1, 0 }, { "터치패드: 끔", A_TP0, 0 }, SEP,
     { "Apple 마우스로 쓰기: 켬", A_CAP2, 0 }, { "Apple 마우스로 쓰기: 끔", A_CAP0, 0 });   /* 2.9.9: 마우스는 Apple II 안에서만 */
MENU(m_cfg, { "기종", A_NONE, &m_mach }, { "기기 구성...", A_SLOTS, 0 }, SEP, { "조이스틱", A_NONE, &m_joy },
     { "마우스", A_NONE, &m_mouse }, { "Caps Lock (대문자 고정)", A_CAPS, 0 }, { "소문자를 대문자로", A_UPPER, 0 }, SEP,
     { "다시 켜도 디스크 그대로 (기종마다)", A_REMEMBER, 0 }, { "드라이브 1 디스크로 먼저 부팅 (하드 디스크보다)", A_FLOPPY1ST, 0 }, SEP,
     { "단축키 바꾸기...", A_KEYS, 0 });   /* 2.8.0: 옵션 메뉴를 구성에 합침 (막대 5개 이하) */

#define BAR_N 5
static const char *const bar_label[BAR_N] = { "파일", "Apple //", "화면·소리", "구성", "도움말" };   /* 2.8.9: 기계 → Apple // (여섯 색 띠와 함께) */
static uint32_t bar_lw(int i) { return text_w(bar_label[i]) + (i == 1 ? 22 * S : 0); }   /* 2.8.0: 기계 · 화면·소리 새로, 옵션은 구성에 */
static const Menu *const bar_menus[BAR_N] = { &m_file, &m_ctl, &m_av, &m_cfg, &m_help };

static int menu_open, menu_dirty, menu_full;  /* menu_full: 아래 기계 화면부터 다시 */
static void ov_draw_fwd(void);
static int pop_mode, pop_dlg;                        /* 2.4.3: 메뉴 막대 없이 뜬 팝업 (막대 단추·드라이브 칩·F1) */
static uint32_t pop_x, pop_y, pop_up;       /* 팝업 자리: pop_up이면 pop_y가 아래끝 */
static int pop_ralign_now;                  /* 2.4.4: pop_x가 팝업의 오른쪽 끝 (오른쪽 드라이브 판 옆) */
static int bar_sel, depth;
static const Menu *open_menu[4];
static int open_sel[4];
static uint32_t open_x[4], open_y[4], open_w[4];
static int dialog;                          /* 0 없음, 1 파일 고르기, 2 키 안내, 3 정보, 4 슬롯 구성 */

/* 파일 고르기 */
#define CH_PASTE NDRV                       /* 파일 고르기 종류: 0~3 드라이브, CH_PASTE 붙여넣기, CH_HDD0~ 하드 디스크 (0.9) */
#define CH_HDD0 (CH_PASTE + 1)
static int ch_kind, ch_n, ch_sel, ch_top;
static char ch_path[512];
#define CH_MAX 8192                         /* 2.7.1: 256 → 2048, 2.7.7: 8192 (한 폴더에 게임 파일 2000개 넘게) */
static FeDirEntry ch_list[CH_MAX];

static int disk_in(int d) { return core && d < ndrives() && core->media_name && core->media_name(d) != 0; }
static int drive_of_sub(const Menu *m) { return m == &m_drive1 ? 0 : m == &m_drive2 ? 1 : m == &m_drive3 ? 2 : m == &m_drive4 ? 3 : -1; }
static int act_in(int a, int base) { return a >= base && a < base + NDRV; }
static int hdd_of_sub(const Menu *m) { return m == &m_hdd1 ? 0 : m == &m_hdd2 ? 1 : -1; }
static int hact_in(int a, int base) { return a >= base && a < base + NHDD; }

/* 항목 상태: -1 숨김, 0 흐림(못 고름), 1 보통, 2 체크, 3 정보 줄(고를 수 없음, 강조색) */
static int item_state(const MenuItem *it)
{
    if (it->sub && hdd_of_sub(it->sub) >= 0) return hdd_of_sub(it->sub) < hdd_n() ? 1 : -1;      /* 하드 디스크 카드가 없으면 숨김 */
    if (it->sub) return drive_of_sub(it->sub) >= 0 && !drive_ok(drive_of_sub(it->sub)) ? -1 : 1;   /* 디스크 카드·드라이브가 없는 드라이브는 숨김 */
    if (hact_in(it->action, A_H_EJECT0)) return hdd_in(it->action - A_H_EJECT0) ? 1 : 0;
    if (hact_in(it->action, A_H_WP0)) return hwp[it->action - A_H_WP0] ? 2 : 1;
    if (act_in(it->action, A_D_EJECT0)) return disk_in(it->action - A_D_EJECT0) ? 1 : 0;
    if (act_in(it->action, A_D_WP0)) return wp[it->action - A_D_WP0] ? 2 : 1;
    switch (it->action) {
    case A_PASTE_STOP: return paste_pos < paste_len ? 1 : 0;
    case A_SPEED0: case A_SPEED1: case A_SPEED2: case A_SPEED3: return speed_sel == it->action - A_SPEED0 ? 2 : 1;
    case A_TURBO: return disk_turbo ? 2 : 1;
    case A_PAUSE: return paused ? 2 : 1;
    case A_INDIC: return st_on ? 2 : 1;
    case A_CAPS: return caps ? 2 : 1;
    case A_AMOUSE: return 1;                                    /* 없으면 누를 때 안내 */
    case A_MUSB: return m_usb ? 2 : 1;
    case A_TP0: case A_TP1: case A_TP2: return m_tp == it->action - A_TP0 ? 2 : 1;
    case A_CAP0: return cap_mode ? 1 : 2;
    case A_CAP1: case A_CAP2: return cap_mode ? 2 : 1;
    case A_MON0: case A_MON1: case A_MON2: case A_MON3: return monitor == it->action - A_MON0 ? 2 : 1;
    case A_SCAN: return scanlines ? 2 : 1;
    case A_VOL_INFO: return 3;
    case A_VOL_UP: return volume < 100 ? 1 : 0;
    case A_VOL_DOWN: return volume > 0 ? 1 : 0;
    case A_MUTE: return muted ? 2 : 1;
    case A_JOY0: case A_JOY1: case A_JOY2: case A_JOY3: return joy_mode == it->action - A_JOY0 ? 2 : 1;
    case A_UPPER: return upper ? 2 : 1;
    case A_REMEMBER: return remember_disks ? 2 : 1;
    case A_FLOPPY1ST: return floppy_first ? 2 : 1;
    case A_MACH1: return mach_sel == 1 || mach_sel == 2 ? 2 : 1;
    case A_MACH0: case A_MACH2: case A_MACH3: case A_MACH4: return mach_sel == it->action - A_MACH0 ? 2 : 1;
    case A_ENH: return iie_enh ? 2 : 1;
    case A_ROMVA: return mach_sel == 1 || mach_sel == 2 ? -1 : rom_var_sel < 0 ? 2 : 1;   /* //e는 판 = 기종 폴더 */
    case A_CPU0: case A_CPU1: case A_CPU2: return cpu_sel == it->action - A_CPU0 ? 2 : 1;
    }
    if (it->action >= A_ROMV0 && it->action <= A_ROMV7) {
        int v = it->action - A_ROMV0;
        if (!core->rom_var_name || !core->rom_var_name(machine_dir(), v)) return -1;
        if (!(rom_mask >> v & 1)) return 0;
        return core->rom_var && core->rom_var() == v ? 2 : 1;
    }
    return 1;
}

/* 항목 글자 (드라이브 이름·음량은 지금 값을 붙임) */
static const char *item_text(const MenuItem *it, char *b, int max)
{
    if (drive_of_sub(it->sub) >= 0) {                      /* "드라이브 1 (슬롯 6): 이름" */
        int d = drive_of_sub(it->sub);
        const char *n = core && core->media_name ? core->media_name(d) : 0;
        str_cpy(b, max, it->label);
        int sl = core && core->media_slot ? core->media_slot(d) : -1;
        if (sl >= 0) { str_cat(b, max, " (슬롯 "); num_cat(b, max, sl); str_cat(b, max, ")"); }
        str_cat(b, max, ": ");
        str_cat(b, max, n ? n : "(비어 있음)");
        return b;
    }
    if (hdd_of_sub(it->sub) >= 0) {                        /* "하드 디스크 1 (슬롯 7): 이름" */
        int u = hdd_of_sub(it->sub);
        const char *n = core && core->hdd_name ? core->hdd_name(u) : 0;
        str_cpy(b, max, it->label);
        int sl = core && core->hdd_slot ? core->hdd_slot() : -1;
        if (sl >= 0) { str_cat(b, max, " (슬롯 "); num_cat(b, max, sl); str_cat(b, max, ")"); }
        str_cat(b, max, ": ");
        str_cat(b, max, n ? n : "(비어 있음)");
        return b;
    }
    if (it->action >= A_ROMV0 && it->action <= A_ROMV7 && core->rom_var_name) {     /* 2.2 */
        int v = it->action - A_ROMV0;
        const char *n = core->rom_var_name(machine_dir(), v);
        str_cpy(b, max, n ? n : "");
        if (n && !(rom_mask >> v & 1)) str_cat(b, max, " - ROM 없음");
        return b;
    }
    if (it->action == A_CPU0) {
        str_cpy(b, max, "기종 기본 (");
        str_cat(b, max, mach_sel == 2 || mach_sel == 3 ? "65C02)" : "6502)");
        return b;
    }
    if (it->action == A_VOL_INFO) {
        str_cpy(b, max, "음량 ");
        num_cat(b, max, volume);
        str_cat(b, max, muted ? "% (무음)" : "%");
        return b;
    }
    return it->label;
}

/* 메뉴 오른쪽 단축키 */
static const char *item_keys(int a)
{
    const char *r = 0;
    switch (a) {                                                /* 2.6.0: 단축키 표에서 (바꾸면 메뉴에도) */
    case A_D_INSERT0: r = hk_label(HK_D1INS); break;
    case A_D_INSERT0 + 1: r = hk_label(HK_D2INS); break;
    case A_H_INSERT0: r = hk_label(HK_H1INS); break;
    case A_H_INSERT0 + 1: r = hk_label(HK_H2INS); break;
    case A_D_NEXT0: r = hk_label(HK_D1NEXT); break;
    case A_D_NEXT0 + 1: r = hk_label(HK_D2NEXT); break;
    case A_D_EJECT0: r = hk_label(HK_D1EJECT); break;
    case A_D_EJECT0 + 1: r = hk_label(HK_D2EJECT); break;
    case A_RESET: r = hk_label(HK_RESET); break;
    case A_POWER: r = hk_label(HK_POWER); break;
    case A_REBOOT: return "Ctrl+Alt+Del";
    case A_PAUSE: r = hk_label(HK_PAUSE); break;
    case A_KIT: r = hk_label(HK_KIT); break;
    case A_SCAN: r = hk_label(HK_SCAN); break;
    case A_INDIC: r = hk_label(HK_INDIC); break;
    case A_CAPS: return "Caps Lock";
    case A_AMOUSE: return "놓기 Ctrl+Alt";
    case A_VOL_UP: r = hk_label(HK_VOLUP); break;
    case A_VOL_DOWN: r = hk_label(HK_VOLDN); break;
    case A_MUTE: r = hk_label(HK_MUTE); break;
    case A_QSAVE: r = hk_label(HK_QSAVE); break;
    case A_QLOAD: r = hk_label(HK_QLOAD); break;
    case A_SSAVE: r = hk_label(HK_SSAVE); break;
    case A_SLOAD: r = hk_label(HK_SLOAD); break;
    case A_SHOT: r = hk_label(HK_SHOT); break;
    }
    return r && r[0] ? r : 0;
}

static uint32_t item_h(const MenuItem *it)
{
    if ((it->label || it->action) && item_state(it) < 0) return 0;   /* 2.2: 동작이 붙은 나눔 선도 숨길 수 있음 */
    return it->label ? LH + 12 * S : 11 * S;
}
static uint32_t bar_h(void) { return (pop_dlg && (ov_on & 1) && ovt_h) ? ovt_h : LH + 14 * S; }   /* 2.4.9: 팝업에서 연 창은 도구 막대 밑에 */
static uint32_t bar_x(int i)
{
    uint32_t x = 18 * S;
    for (int k = 0; k < i; k++) x += bar_lw(k) + 28 * S;
    return x;
}

/* ---- 옆 자리: 왼쪽 기계 배지, 오른쪽 드라이브·속도·소리·조이스틱 칩 (화면 양옆이 넓을 때) ---- */
static uint32_t side_w(void) { return scr_x > 24 * S ? scr_x - 24 * S : 0; }
static int side_fits(void) { return scr_x >= 150 * S; }
static char side_last[512];

static void side_chip(uint32_t x, uint32_t y, uint32_t w, uint32_t h, int icon, const char *label, const char *value, uint8_t im, uint8_t ia, uint8_t lc)
{
    ui_rrect(x + 3 * S, y + 4 * S, w, h, 6 * S, C_SHADOW);
    ui_rframe(x, y, w, h, 6 * S, C_LINE, C_CARD);
    uint32_t isz = h - 12 * S;
    draw_icon_hd(x + 10 * S, y + (h - isz) / 2, isz, icon, im, ia, C_CARD);
    uint32_t tx = x + 10 * S + isz + 10 * S, tw = w > tx - x + 10 * S ? w - (tx - x) - 10 * S : 0;
    if (value && value[0]) {
        small_ell(tx, y + h / 2 - SLH, label, lc, tw);
        small_ell(tx, y + h / 2, value, C_MUTED, tw);
    } else small_ell(tx, ui_sty(y, h), label, lc, tw);
}

/* 기계 카드 둘째 줄: 꽂은 카드 ("48K · LC · Disk II x2 · Mockingboard") */
static const char *mach_line(void)
{
    static char t[96];
    str_cpy(t, sizeof t, mach()->mem);
    if (!core || !core->slot_card) return t;
    int nd = 0;
    for (int sl = 0; sl < 8; sl++) {
        const char *c = core->slot_card(sl);
        if (!strcmp(c, "Disk II")) { nd++; continue; }
        if (!c[0]) continue;
        str_cat(t, sizeof t, " · ");
        str_cat(t, sizeof t, !strcmp(c, "Language Card") ? "LC" : !strcmp(c, "Hard Disk") ? "HDD" : !strcmp(c, "Clock") ? "시계" : !strcmp(c, "Printer") ? "프린터" : !strcmp(c, "Mouse") ? "마우스" : c);
    }
    if (nd) { str_cat(t, sizeof t, " · Disk II"); if (nd > 1) { str_cat(t, sizeof t, " x"); num_cat(t, sizeof t, nd); } }
    return t;
}

static void side_draw(int force)
{
    if (force >= 0) return;                                     /* 2.4: 옆 칩 대신 떠 있는 막대 (fe_mouse.inc) */
    if (!D.fb || !side_fits() || !core) return;
    static const char *const sp[4] = { "1배", "2배", "4배", "최대" };
    static const char *const jn[4] = { "없음", "키패드", "게임패드", "마우스" };
    uint32_t leds = core->leds ? core->leds() : 0;
    char sig[256] = "";
    int nd = ndrives();
    for (int d = 0; d < nd; d++) {
        const char *n = core->media_name ? core->media_name(d) : 0;
        str_cat(sig, sizeof sig, n ? n : "-");
        str_cat(sig, sizeof sig, (leds >> d) & 1 ? "*" : ".");
        str_cat(sig, sizeof sig, wp[d] ? "w" : ".");
        str_cat(sig, sizeof sig, core->media_dirty && core->media_dirty(d) ? "+" : ".");
    }
    uint32_t hl = core->hdd_leds ? core->hdd_leds() : 0;
    for (int u = 0; u < hdd_n(); u++) {
        const char *n = core->hdd_name ? core->hdd_name(u) : 0;
        str_cat(sig, sizeof sig, n ? n : "-");
        str_cat(sig, sizeof sig, (hl >> u) & 1 ? "*" : ".");
        str_cat(sig, sizeof sig, hwp[u] ? "w" : ".");
    }
    str_cat(sig, sizeof sig, sp[speed_sel & 3]); str_cat(sig, sizeof sig, disk_turbo ? "T" : "t");
    num_cat(sig, sizeof sig, measured_speed / 5 * 5);          /* 실측 속도 (5% 단위로 바뀔 때만 다시 그림) */
    num_cat(sig, sizeof sig, muted ? -1 : volume); str_cat(sig, sizeof sig, jn[joy_mode & 3]);
    if (!force && !strcmp(sig, side_last)) return;
    str_cpy(side_last, sizeof side_last, sig);

    uint32_t w = side_w(), top = scr_y;                         /* 기계 화면 위끝에 맞춤 */
    if (menu_open && top < bar_h() + 10 * S) top = bar_h() + 10 * S;   /* 메뉴 막대가 있으면 그 아래 */
    uint32_t clr = top > 2 * S ? top - 2 * S : 0;
    if (w > 240 * S) w = 240 * S;
    /* 왼쪽: 기계 배지 */
    {
        uint32_t x = 12 * S, h = LH + SLH + 26 * S;
        fe_fill(0, clr, scr_x, h + 12 * S, U_BLACK);
        ui_rrect(x + 4 * S, top + 6 * S, w, h, 8 * S, C_SHADOW);
        ui_rframe(x, top, w, h, 8 * S, C_LINE, C_CARD);
        ui_band(x + 12 * S, top + 10 * S, h - 20 * S);
        uint32_t tx = x + 12 * S + 24 * S, tw = w > 50 * S ? w - 50 * S : 0;
        big_ell(tx, top + 8 * S, mach()->name, C_TEXT, tw);
        small_ell(tx, top + 12 * S + LH, mach_line(), C_MUTED, tw);
    }
    /* 오른쪽: 칩 */
    uint32_t x = scr_x + scr_w + 12 * S, h = 2 * SLH + 16 * S, y = top;
    fe_fill(scr_x + scr_w, clr, D.w - scr_x - scr_w, (h + 10 * S) * (uint32_t)(NDRV + NHDD + 3) + 26 * S, U_BLACK);
    for (int d = 0; d < nd; d++) {
        if (!drive_ok(d)) continue;                             /* 드라이브 포트가 빈 드라이브 */
        const char *n = core->media_name ? core->media_name(d) : 0;
        char lb[48] = "드라이브 1";
        lb[sizeof "드라이브 " - 1] = (char)('1' + d);
        int sl = core->media_slot ? core->media_slot(d) : -1;
        if (sl >= 0) { str_cat(lb, sizeof lb, " · S"); num_cat(lb, sizeof lb, sl); }
        if (wp[d]) str_cat(lb, sizeof lb, " (쓰기 금지)");
        else if (core->media_dirty && core->media_dirty(d)) str_cat(lb, sizeof lb, " *");
        uint8_t ia = (leds >> d) & 1 ? C_BAD : n ? C_ACC : C_FAINT;
        side_chip(x, y, w, h, ICON_DRIVE, lb, n ? n : "비어 있음", n ? C_TEXT : C_FAINT, ia, n ? C_TEXT : C_FAINT);
        y += h + 10 * S;
    }
    for (int u = 0; u < hdd_n(); u++) {                         /* 0.9 하드 디스크 (2번은 넣었을 때만) */
        const char *n = core->hdd_name ? core->hdd_name(u) : 0;
        if (u && !n) continue;
        char lb[48] = "하드 디스크 1";
        lb[sizeof "하드 디스크 " - 1] = (char)('1' + u);
        int sl = core->hdd_slot ? core->hdd_slot() : -1;
        if (sl >= 0) { str_cat(lb, sizeof lb, " · S"); num_cat(lb, sizeof lb, sl); }
        if (hwp[u]) str_cat(lb, sizeof lb, " (쓰기 금지)");
        uint8_t ia = (hl >> u) & 1 ? C_BAD : n ? C_ACC : C_FAINT;
        side_chip(x, y, w, h, ICON_HDD, lb, n ? n : "비어 있음", n ? C_TEXT : C_FAINT, ia, n ? C_TEXT : C_FAINT);
        y += h + 10 * S;
    }
    y += 10 * S;
    {                                                           /* 0.8.1: 실제로 잰 속도 (1.02 MHz = 100%) */
        char lb[40] = "속도 · 지금 ", v[40] = "";
        num_cat(lb, sizeof lb, measured_speed); str_cat(lb, sizeof lb, "%");
        str_cpy(v, sizeof v, sp[speed_sel & 3]);
        if (disk_turbo && speed_sel != 3) str_cat(v, sizeof v, " · 디스크 읽을 때 최대");
        side_chip(x, y, w, h, ICON_SPEED, lb, v, C_TEXT, C_WARN, C_TEXT);
    }
    y += h + 10 * S;
    {
        char v[24] = "";
        if (muted) str_cpy(v, sizeof v, "무음"); else { num_cat(v, sizeof v, volume); str_cat(v, sizeof v, "%"); }
        side_chip(x, y, w, h, muted ? ICON_MUTE : ICON_SOUND, "소리", v, muted ? C_MUTED : C_TEXT, muted ? C_BAD : U_SKY, C_TEXT);
    }
    y += h + 10 * S;
    side_chip(x, y, w, h, ICON_JOY, "조이스틱", jn[joy_mode & 3], joy_mode ? C_TEXT : C_MUTED, joy_mode ? U_PURPLE : C_FAINT, C_TEXT);
}

/* 기계 화면부터 다시 (메뉴를 닫거나 드롭다운이 줄었을 때) */
static void screen_redraw(void)
{
    if (!D.fb) return;
    if (scr_y) { fe_fill(0, 0, D.w, scr_y, U_BLACK); fe_fill(0, scr_y + scr_h, D.w, D.h - scr_y - scr_h, U_BLACK); }
    if (scr_x) { fe_fill(0, 0, scr_x, D.h, U_BLACK); fe_fill(scr_x + scr_w, 0, D.w - scr_x - scr_w, D.h, U_BLACK); }
    row_invalidate();
    if (core) draw_screen(core->frame());
    side_draw(1);
    if (ov_on) ov_dirty = 1;                                    /* 2.4: 떠 있는 막대도 다시 */
}

/* ---- 메뉴 막대 ---- */
/* X86APPLEII 로고: [여섯 색 줄 상징] X86 APPLE II 판 번호 · 오른쪽 끝이 right. draw 0이면 왼쪽 x만 돌려줌 */
static uint32_t logo_draw(uint32_t right, uint32_t bh, int draw)
{
    const char *ver = VERSION;
    uint32_t es = LH + 4 * S;                                   /* 상징 칸 */
    uint32_t w1 = text_w("X86"), w2 = text_w("APPLE"), w3 = text_w("II"), wv = ui_sw(ver);
    uint32_t tot = es + 10 * S + w1 + w2 + 3 * S + w3 + S + 10 * S + wv;
    uint32_t x = right > tot ? right - tot : 0;
    if (!draw) return x;
    uint32_t ey = (bh - es) / 2;
    ui_rrect(x, ey, es, es, 6 * S, C_LINE);                     /* 상징: 어두운 둥근 칸 안에 여섯 색 줄 */
    ui_rrect(x + S, ey + S, es - 2 * S, es - 2 * S, 5 * S, C_SHADOW);
    uint32_t sw = 2 * S, gap = S, bw = 6 * sw + 5 * gap, sx = x + (es - bw) / 2, sh = es * 5 / 9, sy = ey + (es - sh) / 2;
    for (int i = 0; i < 6; i++) ui_rrect(sx + (uint32_t)i * (sw + gap), sy, sw, sh, S, apple_band[i]);
    uint32_t tx = x + es + 10 * S, ty = ui_ty(0, bh);
    text_clip(tx, ty, "X86", C_ACC, 0xFF, 0); text_clip(tx + 1, ty, "X86", C_ACC, 0xFF, 0);          /* 굵게: 한 점 옆에 한 번 더 */
    tx += w1;
    text_clip(tx, ty, "APPLE", U_WHITE, 0xFF, 0); text_clip(tx + 1, ty, "APPLE", U_WHITE, 0xFF, 0);
    tx += w2 + 3 * S;
    text_clip(tx, ty, "II", C_WARN, 0xFF, 0); text_clip(tx + 1, ty, "II", C_WARN, 0xFF, 0);
    tx += w3 + S + 10 * S;
    small_text(tx, ty + LH - SLH - S, ver, C_MUTED, 0);         /* 판: 글자 아래줄에 맞춤 */
    return x;
}

static void draw_bar(void)
{
    uint32_t bh = bar_h();
    fe_fill(0, 0, D.w, bh, C_HEAD);
    fe_fill(0, bh - S, D.w, S, C_LINE);
    for (int i = 0; i < BAR_N; i++) {
        uint32_t x = bar_x(i), w = bar_lw(i) + 20 * S;
        int sel = i == bar_sel;
        if (sel) { ui_rrect(x - 10 * S, 3 * S, w, bh - 6 * S, 5 * S, depth ? C_ROWSEL : C_ACC2); fe_fill(x - 4 * S, bh - 3 * S, w - 12 * S, 2 * S, C_ACC); }
        uint32_t tx = x;
        if (i == 1) { ui_band(x, bh / 4, bh / 2); tx += 22 * S; }   /* 2.8.9: Apple // = 여섯 색 띠 + 글 (X86APPLEII 상징) */
        text_clip(tx, ui_ty(0, bh), bar_label[i], sel ? U_WHITE : C_TEXT, 0xFF, 0);
    }
    /* 오른쪽 끝: X86APPLEII 로고 (X86MSX 3.2의 X86MSX 로고와 같은 자리·모양) */
    uint32_t right = D.w - 14 * S, lx = logo_draw(right, bh, 0);
    if (lx > bar_x(BAR_N) + 16 * S) logo_draw(right, bh, 1);
}

static void layout_menu(int d)
{
    const Menu *m = open_menu[d];
    uint32_t lw = 0, kw = 0;
    for (int i = 0; i < m->n; i++) {
        const MenuItem *it = &m->items[i];
        if (!it->label) continue;
        char tb[160];
        uint32_t w = text_w(item_text(it, tb, sizeof tb));
        if (w > D.w / 2) w = D.w / 2;                   /* 긴 디스크 이름은 잘라서 */
        if (w > lw) lw = w;
        const char *ks = it->sub ? 0 : item_keys(it->action);
        if (ks) { uint32_t q = ui_sw(ks) + 12 * S; if (q > kw) kw = q; }
    }
    open_w[d] = LH + 14 * S + lw + (kw ? kw + 32 * S : 0) + LH + 20 * S;
    if (d == 0 && pop_mode) {                                   /* 2.4.3 팝업 */
        uint32_t h = 12 * S;
        for (int i = 0; i < m->n; i++) h += item_h(&m->items[i]);
        open_x[0] = pop_ralign_now ? (pop_x > open_w[0] ? pop_x - open_w[0] : 0) : pop_x; open_y[0] = pop_up ? (pop_y > h ? pop_y - h : 0) : pop_y;
    } else if (d == 0) { open_x[0] = bar_x(bar_sel) - 10 * S; open_y[0] = bar_h() + 2 * S; }
    else {
        uint32_t y = open_y[d - 1] + 6 * S;
        for (int i = 0; i < open_sel[d - 1]; i++) y += item_h(&open_menu[d - 1]->items[i]);
        open_x[d] = open_x[d - 1] + open_w[d - 1] - 6 * S;
        open_y[d] = y - 6 * S;
    }
    if (open_x[d] + open_w[d] > D.w) open_x[d] = D.w > open_w[d] ? D.w - open_w[d] : 0;
}

/* 항목 왼쪽 아이콘 (체크 항목은 초록 점) */
static int item_icon(const MenuItem *it)
{
    if (drive_of_sub(it->sub) >= 0) return ICON_DRIVE;
    if (hdd_of_sub(it->sub) >= 0) return ICON_HDD;
    if (hact_in(it->action, A_H_INSERT0) || hact_in(it->action, A_H_EJECT0)) return ICON_HDD;
    if (hact_in(it->action, A_H_WP0)) return ICON_LOCK;
    if (it->sub == &m_speed) return ICON_SPEED;
    if (it->sub == &m_mach || it->sub == &m_cpu) return ICON_CPU;
    if (it->sub == &m_romv) return ICON_SAVE;                    /* 2.2 ROM 판 (칩 그림이 없어 저장 아이콘) */
    if (it->sub == &m_mon) return ICON_MONITOR;
    if (it->sub == &m_vol) return ICON_SOUND;
    if (it->sub == &m_joy) return ICON_JOY;
    if (act_in(it->action, A_D_INSERT0) || act_in(it->action, A_D_NEXT0) || act_in(it->action, A_D_EJECT0)) return ICON_FDD;
    if (act_in(it->action, A_D_WP0)) return ICON_LOCK;
    switch (it->action) {
    case A_SLOTS: return ICON_CPU;
    case A_PASTE: case A_PASTE_STOP: return ICON_PASTE;
    case A_RESET: case A_REBOOT: return ICON_RESET;
    case A_POWER: case A_OFF: return ICON_POWER;
    case A_VOL_INFO: case A_VOL_UP: case A_VOL_DOWN: return ICON_SOUND;
    case A_MUTE: return ICON_MUTE;
    case A_UPPER: return ICON_CAPS;
    case A_HELP: return ICON_HELP;
    case A_KEYS: return ICON_KEYBOARD;
    case A_GROW: return ICON_HDD;
    case A_QSAVE: case A_SSAVE: return ICON_SAVE;
    case A_QLOAD: case A_SLOAD: return ICON_LOAD;
    case A_SHOT: return ICON_CAMERA;
    case A_NEWDISK: return ICON_NEWDISK;
    case A_NEWFL0: case A_NEWFL0 + 1: case A_NEWFL0 + 2: case A_NEWFL0 + 3: case A_NEWHD0: case A_NEWHD0 + 1: return ICON_NEWDISK;
    case A_ABOUT: case A_DIAG: return ICON_INFO;
    case A_AMOUSE: return ICON_POINTER;
    case A_KIT: return ICON_INFO;
    case A_CAPS: return ICON_CAPS;
    case A_SCAN: case A_INDIC: return ICON_MONITOR;
    }
    return -1;
}

static void draw_dropdown(int d)
{
    const Menu *m = open_menu[d];
    uint32_t h = 12 * S;
    for (int i = 0; i < m->n; i++) h += item_h(&m->items[i]);
    uint32_t x = open_x[d], y = open_y[d], w = open_w[d];
    if (y + h > D.h) y = D.h > h ? D.h - h : 0;
    open_y[d] = y;
    ui_rrect(x + 4 * S, y + 6 * S, w, h, 8 * S, C_SHADOW);
    ui_rframe(x, y, w, h, 8 * S, C_LINE, C_CARD);
    uint32_t iy = y + 6 * S;
    int active = d == depth - 1;
    for (int i = 0; i < m->n; i++) {
        const MenuItem *it = &m->items[i];
        uint32_t ih = item_h(it);
        if (!it->label) { if (!ih) continue; fe_fill(x + 12 * S, iy + ih / 2, w - 24 * S, S, C_LINE); iy += ih; continue; }
        int st = item_state(it);
        if (st < 0) continue;
        int sel = i == open_sel[d] && st != 3;
        uint8_t fg = sel ? U_WHITE : (st == 0 ? C_FAINT : st == 3 ? C_ACC : C_TEXT);
        if (sel) {
            ui_rrect(x + 6 * S, iy, w - 12 * S, ih, 5 * S, active ? C_ACC2 : C_ROWSEL);
            if (active) ui_rrect(x + 6 * S, iy + 4 * S, 3 * S, ih - 8 * S, S, C_ACC);
        }
        uint32_t ty = ui_ty(iy, ih);
        if (st == 2) {                                  /* 체크: 초록 점 */
            uint32_t d0 = LH / 3;
            ui_rrect(x + 14 * S + (LH - d0) / 2, iy + (ih - d0) / 2, d0, d0, d0 / 2, sel ? U_WHITE : C_ACC);
        } else {
            int ic = item_icon(it);
            if (ic >= 0) {
                uint8_t bgc = sel ? (active ? C_ACC2 : C_ROWSEL) : C_CARD;
                draw_icon_hd(x + 14 * S, iy + (ih - LH) / 2, LH, ic, sel ? U_WHITE : st == 0 ? C_FAINT : C_TEXT, sel ? U_WHITE : st == 0 ? C_FAINT : C_ACC, bgc);
            }
        }
        char tb[160];
        uint32_t kw = 0;
        const char *ks = it->sub ? 0 : item_keys(it->action);
        if (ks) kw = ui_sw(ks) + 12 * S + 24 * S;
        uint32_t tx = x + LH + 18 * S, tmax = w > (tx - x) + kw + LH + 12 * S ? w - (tx - x) - kw - LH - 12 * S : 0;
        big_ell(tx, ty, item_text(it, tb, sizeof tb), fg, tmax + (it->sub ? 0 : LH));
        if (it->sub) text_clip(x + w - LH - 4 * S, ty, "▶", sel ? U_WHITE : C_MUTED, 0xFF, 0);
        else if (ks) {
            uint32_t ch = SLH + 6 * S, q = ui_sw(ks) + 12 * S;
            if (st != 0) ui_keychip(x + w - q - 16 * S, iy + (ih - ch) / 2, ch, ks, 0);
            else small_text(x + w - ui_sw(ks) - 22 * S, ui_sty(iy, ih), ks, C_FAINT, 0);
        }
        iy += ih;
    }
}

/* ---- 창: 파일 고르기 ---- */
static UiRect dlg_outer(void)
{
    uint32_t m = 14 * S, top = bar_h() + 10 * S;
    UiRect o;
    o.w = scr_w > 2 * m ? scr_w - 2 * m : scr_w;
    if (o.w > 1100 * S) o.w = 1100 * S;
    if (o.w < 480 * S && D.w > 520 * S) o.w = 480 * S;
    if (o.w > D.w - 2 * m) o.w = D.w - 2 * m;
    o.x = (D.w - o.w) / 2;
    o.y = top;
    o.h = D.h > top + m + 6 * S ? D.h - top - m - 6 * S : D.h - top;
    return o;
}

static void ch_up(void);
/* 2.7.4: 폴더마다 마지막으로 고른 항목을 기억 (다시 그 폴더에 오면 그 자리). 32개, 오래된 것부터 지움 */
#define CH_MEM 32
static struct { char dir[512]; char name[256]; uint32_t age; } ch_mem[CH_MEM];
static uint32_t ch_age;
static int ch_same(const char *a, const char *b) { while (*a && *b && lower_ch(*a) == lower_ch(*b)) { a++; b++; } return !*a && !*b; }
static void ch_remember(void)
{
    if (!ch_path[0] || ch_sel < 0 || ch_sel >= ch_n) return;
    const char *nm = ch_list[ch_sel].key[0] ? ch_list[ch_sel].key : ch_list[ch_sel].name;
    if (!strcmp(nm, "..")) return;
    int slot = -1, old = 0;
    for (int i = 0; i < CH_MEM; i++) {
        if (ch_mem[i].dir[0] && ch_same(ch_mem[i].dir, ch_path)) { slot = i; break; }
        if (ch_mem[i].age < ch_mem[old].age) old = i;
    }
    if (slot < 0) slot = old;
    str_cpy(ch_mem[slot].dir, sizeof ch_mem[slot].dir, ch_path);
    str_cpy(ch_mem[slot].name, sizeof ch_mem[slot].name, nm);
    ch_mem[slot].age = ++ch_age;
}
static int ch_find(const char *name)
{
    for (int i = 0; i < ch_n; i++) { const char *nm = ch_list[i].key[0] ? ch_list[i].key : ch_list[i].name; if (ch_same(nm, name)) return i; }
    return -1;
}
static int ch_recall(void)                      /* ch_load 뒤: 이 폴더에서 전에 고른 것. 찾았으면 1 */
{
    for (int i = 0; i < CH_MEM; i++)
        if (ch_mem[i].dir[0] && ch_same(ch_mem[i].dir, ch_path)) { int k = ch_find(ch_mem[i].name); if (k >= 0) { ch_sel = k; return 1; } return 0; }
    return 0;
}
static int ch_recalled;                     /* 2.7.5: ch_load가 기억한 줄을 골랐음 */
static int ch_fail;                         /* 2.7.1: 이 폴더를 읽지 못했음 (목록에 안내) */
static void ch_load(void)
{
    ch_n = 0; ch_sel = 0; ch_top = 0;
    int n = P.list_dir ? P.list_dir(ch_path, ch_list, CH_MAX - 1) : -1;   /* 한 칸은 ".." 자리 */
    ch_fail = n < 0;
    if (n < 0) n = 0;
    int k = 0;
    for (int i = 0; i < n; i++) {                                /* 폴더 + 이 종류의 파일만 */
        const char *nm = ch_list[i].key[0] ? ch_list[i].key : ch_list[i].name;
        int ok = ch_list[i].is_dir || (ch_kind < CH_PASTE ? is_disk_name(nm) : ch_kind >= CH_HDD0 ? is_hdd_name(nm) : 1);
        if (ch_kind == CH_PASTE && !ch_list[i].is_dir) {                /* .txt / .bas */
            int len = (int)strlen(nm);
            char e[4] = { 0 };
            for (int j = 0; j < 3 && len > 4; j++) e[j] = (char)lower_ch(nm[len - 3 + j]);
            ok = len > 4 && nm[len - 4] == '.' && (!strcmp(e, "txt") || !strcmp(e, "bas"));
        }
        if (ok) ch_list[k++] = ch_list[i];
    }
    ch_n = k;
    {                                                            /* 폴더 먼저, 이름순 (2.7.7: 셸 정렬 — 수천 개도 빠르게) */
        static const int gaps[] = { 1750, 701, 301, 132, 57, 23, 10, 4, 1 };
        for (int g = 0; g < 9; g++) {
            int h = gaps[g];
            for (int i = h; i < ch_n; i++) {
                FeDirEntry t = ch_list[i];
                int j = i;
                while (j >= h && ((t.is_dir && !ch_list[j - h].is_dir) || (t.is_dir == ch_list[j - h].is_dir && disk_before(&t, &ch_list[j - h])))) { ch_list[j] = ch_list[j - h]; j -= h; }
                ch_list[j] = t;
            }
        }
    }
    if (ch_path[0] && ch_n >= 0) {                               /* 2.4.7: 맨 위에 ".." = 위 폴더 (드라이브 목록까지) */
        if (ch_n >= CH_MAX) ch_n = CH_MAX - 1;
        memmove(&ch_list[1], &ch_list[0], sizeof ch_list[0] * (size_t)ch_n);
        memset(&ch_list[0], 0, sizeof ch_list[0]);
        str_cpy(ch_list[0].name, sizeof ch_list[0].name, "..");
        ch_list[0].is_dir = 1;
        ch_n++;
        if (ch_n > 1) ch_sel = 1;                                /* 고른 줄은 첫 항목 (..은 바로 위) */
    }
    ch_recalled = ch_recall();                                   /* 2.7.4 */
}

static void ch_start(int kind)
{
    ch_kind = kind;
    dialog = 1;
    const char *cur = kind < CH_PASTE ? dpath[kind] : kind >= CH_HDD0 ? hpath[kind - CH_HDD0] : "";
    if (cur[0]) {                                                /* 지금 디스크가 있는 폴더 */
        str_cpy(ch_path, sizeof ch_path, cur);
        int n = (int)strlen(ch_path);
        while (n > 0 && ch_path[n - 1] != '\\') n--;
        if (n > 0) ch_path[n - 1] = 0;
        if (n > 1 && ch_path[n - 2] == ':') ch_path[n - 1] = 0;
    } else str_cpy(ch_path, sizeof ch_path, kind >= CH_HDD0 ? HDD_DIR : DISK_DIR);
    ch_load();
    /* 2.7.1: 기억한 폴더를 못 읽으면 (USB가 바뀜·이름이 바뀜) DISKS → USB 맨 위 → 드라이브 목록 차례로.
     * 2.4.7부터 ".." 줄 때문에 ch_n이 0이 아니어서 이 되돌림이 안 되던 문제 */
    if (ch_fail) { str_cpy(ch_path, sizeof ch_path, kind >= CH_HDD0 ? HDD_DIR : DISK_DIR); ch_load(); }
    if (ch_fail) { str_cpy(ch_path, sizeof ch_path, "0:"); ch_load(); }
    if (ch_fail) { ch_path[0] = 0; ch_load(); }
    if (cur[0] && !ch_fail && !ch_recalled) {                   /* 2.7.5: 이 폴더에서 고른(녹색) 줄이 기억돼 있으면 그것, 없으면 지금 넣은 디스크 */
        int k = (int)strlen(cur);
        while (k > 0 && cur[k - 1] != '\\') k--;
        int i = ch_find(cur + k);
        if (i >= 0) ch_sel = i;
    }
}

/* 디스크 이미지 종류 (확장자로) */
static const char *disk_kind(const char *n)
{
    int len = (int)strlen(n);
    char e[5] = { 0 };
    int dot = len;
    while (dot > 0 && n[dot - 1] != '.') dot--;
    for (int j = 0; j < 4 && dot + j < len; j++) e[j] = (char)lower_ch(n[dot + j]);
    if (!strcmp(e, "do")) return "DOS 순서";
    if (!strcmp(e, "dsk")) return "섹터 이미지";
    if (!strcmp(e, "po")) return "ProDOS 순서";
    if (!strcmp(e, "nib")) return "니블";
    if (!strcmp(e, "woz")) return "WOZ (원본 비트)";
    if (!strcmp(e, "zip")) return "ZIP (안의 디스크)";
    if (!strcmp(e, "hdv")) return "하드 디스크";
    if (!strcmp(e, "2mg")) return "2IMG";
    if (!strcmp(e, "bas")) return "BASIC";
    if (!strcmp(e, "txt")) return "텍스트";
    return "";
}

static void draw_chooser(void)
{
    UiRect o = dlg_outer();
    char title[64] = "드라이브 1 폴더";                         /* 2.8.9: 이름 (사용자 요청) */
    if (ch_kind < CH_PASTE) title[sizeof "드라이브 " - 1] = (char)('1' + ch_kind);
    else if (ch_kind >= CH_HDD0) { str_cpy(title, sizeof title, "하드 디스크 1 폴더"); title[sizeof "하드 디스크 " - 1] = (char)('1' + ch_kind - CH_HDD0); }
    else str_cpy(title, sizeof title, "붙여넣을 텍스트 파일");
    char chip[96] = "";
    if (ch_kind < CH_PASTE) {
        const char *n = core->media_name ? core->media_name(ch_kind) : 0;
        str_cpy(chip, sizeof chip, "지금: ");
        str_cat(chip, sizeof chip, n ? n : "비어 있음");
    } else if (ch_kind >= CH_HDD0) {
        const char *n = core->hdd_name ? core->hdd_name(ch_kind - CH_HDD0) : 0;
        str_cpy(chip, sizeof chip, "지금: ");
        str_cat(chip, sizeof chip, n ? n : "비어 있음");
    } else str_cpy(chip, sizeof chip, "키 입력으로 보냄");
    UiRect b = ui_card(o.x, o.y, o.w, o.h, title, ch_path[0] ? ch_path : "드라이브 목록", chip);
    uint32_t cb = ui_cmdbar_h(), rh = LH + 12 * S, lx = b.x + 10 * S, lw = b.w - 30 * S;
    uint32_t ly = b.y + 8 * S, lh = b.h > cb + 16 * S ? b.h - cb - 16 * S : 0;
    int vis = (int)(lh / rh);
    if (vis < 1) vis = 1;
    if (ch_sel < ch_top) ch_top = ch_sel;
    if (ch_sel >= ch_top + vis) ch_top = ch_sel - vis + 1;
    chg_lx = lx; chg_ly = ly; chg_lw = lw; chg_rh = rh; chg_vis = vis;   /* 2.4 마우스 */
    if (!ch_n) small_text(lx + 14 * S, ly + 10 * S, "이 폴더에는 고를 파일이 없어요. ..이나 Backspace로 위 폴더로 갈 수 있어요.", C_MUTED, lw);
    else if (ch_n == 1 && ch_list[0].is_dir && !strcmp(ch_list[0].name, ".."))   /* 2.7.1: ..만 있음 = 비었거나 못 읽음 */
        small_text(lx + 14 * S, ly + rh + 10 * S, ch_fail ? "이 폴더를 읽을 수 없어요 (이름이 너무 길거나 USB가 빠짐). ..이나 Backspace로 위 폴더로" : "이 폴더에는 고를 파일이 없어요. ..이나 Backspace로 위 폴더로", ch_fail ? C_WARN : C_MUTED, lw);
    for (int i = ch_top; i < ch_n && i < ch_top + vis; i++) {
        uint32_t y = ly + (uint32_t)(i - ch_top) * rh;
        int sel = i == ch_sel;
        ui_list_row_bg(lx, y, lw, rh, sel, (i & 1) != 0);
        const FeDirEntry *e = &ch_list[i];
        uint32_t isz = LH;
        uint8_t bg = sel ? C_ACC2 : (i & 1) ? C_HEAD : C_CARD;
        if (e->is_dir) draw_icon_hd(lx + 14 * S, y + (rh - isz) / 2, isz, ICON_FOLDER, C_WARN, U_ORANGE, bg);
        else draw_icon_hd(lx + 14 * S, y + (rh - isz) / 2, isz, ch_kind < CH_PASTE ? ICON_FDD : ch_kind >= CH_HDD0 ? ICON_HDD : ICON_FILE, C_TEXT, C_ACC, bg);
        uint32_t tx = lx + 14 * S + isz + 12 * S, rw = 0;
        if (!e->is_dir) {
            char sz[48] = "";
            const char *k = disk_kind(e->key[0] ? e->key : e->name);
            if (k[0]) { str_cat(sz, sizeof sz, k); str_cat(sz, sizeof sz, "  "); }
            num_cat(sz, sizeof sz, (int)((e->size + 1023) / 1024));
            str_cat(sz, sizeof sz, " KB");
            rw = ui_sw(sz);
            small_text(lx + lw - rw - 16 * S, ui_sty(y, rh), sz, sel ? U_WHITE : C_MUTED, 0);
        } else {
            const char *dl = !strcmp(e->name, "..") ? "위 폴더" : "폴더";
            rw = ui_sw(dl);
            small_text(lx + lw - rw - 16 * S, ui_sty(y, rh), dl, sel ? U_WHITE : C_MUTED, 0);
        }
        uint32_t tmax = lx + lw > tx + rw + 32 * S ? lx + lw - tx - rw - 32 * S : 0;
        big_ell(tx, ui_ty(y, rh), e->name, sel ? U_WHITE : C_TEXT, tmax);
    }
    ui_scrollbar(b.x + b.w - 12 * S, ly, (uint32_t)vis * rh, ch_top, vis, ch_n);
    ui_cmdbar(b.x, b.y + b.h - cb, b.w, ch_kind != CH_PASTE ? "↑↓ 고르기  ←→ 한 페이지  A~Z·0~9 첫 글자로  Enter 넣기·열기  Backspace 위 폴더  Del 꺼내기  Esc 돌아가기"
                                                   : "↑↓ 고르기  ←→ 한 페이지  A~Z·0~9 첫 글자로  Enter 붙여넣기·열기  Backspace 위 폴더  Esc 돌아가기");
}

/* ---- 창: 키 안내, 정보 ---- */
static void draw_help(void)
{
    UiRect o = dlg_outer();
    /* 2.6.0: 키는 지금 단축키 표에서 (구성 → 단축키 바꾸기) */
    static char kb[12][64];
    static const int pr[12][4] = {
        { HK_MENU }, { HK_DISKPOP }, { HK_D1INS, HK_D2INS, HK_H1INS, HK_H2INS }, { HK_D1EJECT, HK_D2EJECT }, { HK_QSAVE, HK_QLOAD }, { HK_SSAVE, HK_SLOAD },
        { HK_SHOT }, { HK_RESET }, { HK_SPEED, HK_MONITOR, HK_SCAN, HK_JOY }, { HK_INDIC }, { HK_PAUSE }, { HK_POWER },
    };
    for (int i = 0; i < 12; i++) {
        kb[i][0] = 0;
        for (int j = 0; j < 4 && pr[i][j]; j++) {
            if (j) str_cat(kb[i], sizeof kb[0], " / ");
            const char *l = hk_label(pr[i][j]);
            str_cat(kb[i], sizeof kb[0], l[0] ? l : "-");
        }
    }
    char vk[64] = "";
    { const char *u = hk_label(HK_VOLUP), *d = hk_label(HK_VOLDN); str_cpy(vk, sizeof vk, u[0] ? u : "-"); str_cat(vk, sizeof vk, " / "); str_cat(vk, sizeof vk, d[0] ? d : "-"); }
    char mchip[32]; str_cpy(mchip, sizeof mchip, kb[0]); str_cat(mchip, sizeof mchip, " 메뉴");
    UiRect b = ui_card(o.x, o.y, o.w, o.h, "키 안내", "키는 구성 → 단축키 바꾸기에서 바꿀 수 있어요", mchip);
    const char *const rows[][2] = {
        { 0, "메뉴와 디스크" },
        { kb[0], "메뉴 열기·닫기" },
        { kb[1], "디스크 메뉴 (드라이브·하드 디스크 넣기·꺼내기·쓰기 금지, 새 디스크)" },
        { kb[2], "드라이브 1 / 2 폴더, 하드 디스크 1 / 2 폴더 (파일 고르기 창)" },
        { "마우스", "Apple II 안에서만 (마우스 카드 · //c · 조이스틱 = 마우스). 메뉴 · 창은 키보드로, 메뉴는 닫을 때까지 그대로" },
        { kb[3], "드라이브 1 / 2 디스크 꺼내기" },
        { 0, "상태와 화면" },
        { kb[4], "빠른 저장 / 빠른 불러오기 (STATES\\<기종>\\QUICK.STA)" },
        { kb[5], "상태를 새 파일로 저장 / 상태 목록에서 불러오기" },
        { kb[6], "화면 저장 (SCREENSHOTS 폴더, PNG)" },
        { 0, "기계" },
        { kb[7], "리셋 (Ctrl+Reset)" },
        { kb[8], "속도 · 모니터 · 스캔라인 · 조이스틱 차례로 바꾸기" },
        { kb[9], "늘 보이는 표시 켜기·끄기 (왼쪽 위 기종 배지, 오른쪽 아래 드라이브 아이콘)" },
        { kb[10], "멈춤 / 계속" },
        { "Apple 마우스", "구성 → 마우스 → Apple 마우스로 쓰기: 켬이면 마우스 카드·//c·조이스틱=마우스일 때 마우스가 늘 기계로 (2.9.9)" },
        { kb[11], "전원 다시 켜기 (콜드 부팅)" },
        { "왼쪽 Alt / 오른쪽 Alt", "Open Apple / Solid Apple (단추 0 / 1)" },
        { "Caps Lock", "대문자 고정" },
        { 0, "소리와 PC" },
        { hk_label(HK_MUTE)[0] ? hk_label(HK_MUTE) : "-", "무음" },
        { vk, "음량 크게 / 작게" },
        { "Ctrl+Alt+Del", "PC 다시 시작" },
    };
    uint32_t x = b.x + 20 * S, w = b.w - 40 * S, y = b.y + 8 * S, cb = ui_cmdbar_h(), bottom = b.y + b.h - cb - 4 * S;
    uint32_t kx = x + 8 * S, dx = 0, ch = SLH + 8 * S, rh = SLH + 16 * S;
    for (unsigned i = 0; i < sizeof rows / sizeof rows[0]; i++) if (rows[i][0]) { uint32_t q = ui_sw(rows[i][0]) + 12 * S; if (q > dx) dx = q; }
    dx += kx + 28 * S;
    for (unsigned i = 0; i < sizeof rows / sizeof rows[0]; i++) {
        if (!rows[i][0]) { if (y + SLH + 12 * S > bottom) break; y += 4 * S; y += ui_section(x, y, w, rows[i][1]); continue; }
        if (y + rh > bottom) break;
        ui_keychip(kx, y + (rh - ch) / 2, ch, rows[i][0], 0);
        small_ell(dx, ui_sty(y, rh), rows[i][1], C_TEXT, x + w - dx);
        y += rh;
    }
    ui_cmdbar(b.x, b.y + b.h - cb, b.w, "Esc 돌아가기  Enter 닫기");
}

static void draw_about(void)
{
    UiRect o = dlg_outer();
    UiRect b = ui_card(o.x, o.y, o.w, o.h, "X86APPLEII " VERSION, "Apple ][ · ][+ · //e · //c 에뮬레이터 · USB 단독 부팅 (UEFI)", mach()->name);
    uint32_t x = b.x + 20 * S, w = b.w - 40 * S, y = b.y + 8 * S, cb = ui_cmdbar_h(), rh = SLH + 14 * S, vx = x + w / 3;
    char scr[64] = "";
    num_cat(scr, sizeof scr, (int)D.w); str_cat(scr, sizeof scr, " x "); num_cat(scr, sizeof scr, (int)D.h);
    str_cat(scr, sizeof scr, D.bpp == 1 ? "  8비트" : "  32비트");
    char mline[96] = "", sline[96] = "";
    str_cpy(mline, sizeof mline, mach()->name); str_cat(mline, sizeof mline, " · ");
    if (core && core->cpu_type) str_cat(mline, sizeof mline, core->cpu_type() ? "65C02 1.02 MHz" : "6502 1.02 MHz");   /* 2.2: 지금 CPU */
    else str_cat(mline, sizeof mline, mach()->cpu);
    if (cpu_sel) str_cat(mline, sizeof mline, " (바꾼 CPU)");
    char vline[96] = "";
    const char *vn = core && core->rom_var_name && core->rom_var ? core->rom_var_name(machine_dir(), core->rom_var()) : 0;
    str_cpy(vline, sizeof vline, vn ? vn : "-");
    if (rom_var_sel < 0 && mach_sel != 1 && mach_sel != 2) str_cat(vline, sizeof vline, " (자동)");
    str_cat(mline, sizeof mline, " · RAM "); str_cat(mline, sizeof mline, mach()->mem);
    str_cpy(sline, sizeof sline, mdir + 2); str_cat(sline, sizeof sline, "\\machine.ini (구성 → 기기 구성...)");
    char spd[64] = "";                                          /* 0.8.1: 메뉴를 열기 전 1초 동안 잰 속도 */
    num_cat(spd, sizeof spd, measured_speed); str_cat(spd, sizeof spd, "% (1.02 MHz = 100%) · CPU 사용 "); num_cat(spd, sizeof spd, measured_busy); str_cat(spd, sizeof spd, "%");
    char st[160] = "";
    str_cpy(st, sizeof st, core && core->status ? core->status() : "");
    char mdiag[128] = "", fdiag[64] = "";                       /* 2.7.6 마우스가 끊기는지 보기 */
    str_cpy(mdiag, sizeof mdiag, mouse_n ? mouse_nm : "없음");
    str_cat(mdiag, sizeof mdiag, " · 움직임 "); num_cat(mdiag, sizeof mdiag, (int)diag_moves);
    str_cat(mdiag, sizeof mdiag, " · 끊김(튐) "); num_cat(mdiag, sizeof mdiag, (int)diag_fjump);
    str_cat(mdiag, sizeof mdiag, "번 (가장 긴 "); num_cat(mdiag, sizeof mdiag, (int)diag_fjump_max); str_cat(mdiag, sizeof mdiag, " ms)");
    str_cpy(fdiag, sizeof fdiag, "가장 긴 프레임 사이 "); num_cat(fdiag, sizeof fdiag, (int)diag_frame_max); str_cat(fdiag, sizeof fdiag, " ms (보통 17)");
    char kd[96] = "";                                           /* 2.8.1 키 진단: 최근 스캔 코드 + 눌린 수식 키 */
    { static const char hx[] = "0123456789ABCDEF"; int n = kdiag_n < 12 ? (int)kdiag_n : 12;
      for (int i = 0; i < n; i++) { uint8_t v = kdiag[(kdiag_n - n + i) % KDIAG_N]; char t[4] = { hx[v >> 4], hx[v & 15], ' ', 0 }; str_cat(kd, sizeof kd, t); }
      if (!n) str_cat(kd, sizeof kd, "(아직 없음) ");
      str_cat(kd, sizeof kd, "· 눌림:");
      if (lctrl || rctrl) str_cat(kd, sizeof kd, " Ctrl");
      if (lalt || ralt) str_cat(kd, sizeof kd, " Alt");
      if (lshift || rshift) str_cat(kd, sizeof kd, " Shift");
      if (!(lctrl || rctrl || lalt || ralt || lshift || rshift)) str_cat(kd, sizeof kd, " 없음"); }
    const char *rows[][2] = {
        { "기계", mline },
        { "만든이", "KimTaeWoo" },                                /* 2.9.10 (사용자 요청) */
        { "도와준이", "Lee.J.H" },
        { "키 (최근)", kd },
        { "카드", mach_line() },
        { "슬롯 설정", sline },
        { "ROM 판", vline },
        { "ROM", mach()->rom },
        { "상태", st },
        { "실제 속도", spd },
        { "마지막 알림", msg[0] ? msg : "-" },
        { "화면", scr },
        { "마우스", mdiag },
        { "프레임", fdiag },
        { "설정", "\\X86APPLE.INI (바꿀 때마다 저장)" },
        { "글꼴", "Galmuri (SIL Open Font License 1.1)" },
    };
    y += ui_section(x, y, w, "정보");
    for (unsigned i = 0; i < sizeof rows / sizeof rows[0]; i++) {
        if (y + rh > b.y + b.h - cb) break;
        small_text(x + 8 * S, ui_sty(y, rh), rows[i][0], C_MUTED, 0);
        small_ell(vx, ui_sty(y, rh), rows[i][1], C_TEXT, x + w - vx);
        y += rh;
    }
    ui_cmdbar(b.x, b.y + b.h - cb, b.w, "Esc 돌아가기  Enter 닫기");
}

/* ------------------------------------------------------------------ */
/* 기기 구성 창 (0.7, OpenEmulator의 기기 창·하드웨어 라이브러리처럼)                                      */
/*   기계에는 "포트"가 있고(슬롯 0~7, 화면 포트, 게임 포트), 카드에도 포트가 있다(Disk II 카드의 드라이브 1·2). */
/*   포트를 고르면 오른쪽에 연결된 기기와, 라이브러리에서 그 포트에 꽂을 수 있는 기기가 나온다.            */
/*   OpenEmulator EDL의 port / connector type 구조를 따름 (GPL v3, third_party/NOTICE.txt)                 */
/* ------------------------------------------------------------------ */
enum { CN_SLOT0, CN_SLOT, CN_DRIVE, CN_VIDEO, CN_GAME };
enum { SC_EMPTY, SC_LC, SC_DISK2, SC_MOCK, SC_SAM, SC_HDD, SC_CLOCK, SC_PRN, SC_MOUSE, SC_N };          /* 카드 (코어 CARD_* 순서와 같음) */
static const char *const sc_tok[SC_N] = { "Empty", "LanguageCard", "DiskII", "Mockingboard", "SAM", "HardDisk", "Clock", "Printer", "Mouse" };   /* machine.ini 이름 */
static const char *const sc_name[SC_N] = { "", "Language Card", "Disk II", "Mockingboard", "S.A.M.", "Hard Disk", "Clock", "Printer", "Mouse" };  /* 코어 slot_card 이름 */
#ifndef PORT_IMG_MAX
#define PORT_IMG_MAX 128
#endif
/* 기기 사진 (Icons\DEV_*.png, 128x128까지. 없으면 본체 아이콘) */
static uint8_t dev_px[16][PORT_IMG_MAX * PORT_IMG_MAX * 4];
static uint32_t dev_w[16], dev_h[16];
static uint8_t mach_px[PORT_IMG_MAX * PORT_IMG_MAX * 4];
static uint32_t mach_w, mach_h;
static void devs_load(void);
typedef struct { int conn, val, icon; const char *name, *maker, *d1, *d2, *photo; } LibDev;   /* photo: Icons\DEV_*.png (OpenEmulator 기기 사진) */
static const LibDev libdev[] = {                               /* 하드웨어 라이브러리 */
    { CN_SLOT0, SC_LC,    ICON_CPU,     "Language Card",            "Apple Computer",        "16 KB 램 카드. $D000~$FFFF에 램을 겹쳐 64K로.", "ProDOS·Pascal·Integer BASIC에 필요 (슬롯 0에만)." , "DEV_LANGUAGE" },
    { CN_SLOT,  SC_DISK2, ICON_DRIVE,   "Disk II 인터페이스 카드",  "Apple Computer",        "5.25인치 디스크 드라이브 2대를 연결 (16섹터).", "보통 슬롯 6. 2장까지 꽂을 수 있음." , "DEV_DISK2CARD" },
    { CN_SLOT,  SC_MOCK,  ICON_SOUND,   "Mockingboard",             "Sweet Micro Systems",   "소리 카드: AY-3-8910 PSG 2개 + 6522 VIA 2개.", "보통 슬롯 4. 음악·효과음 (1장)." , 0 },
    { CN_SLOT,  SC_SAM,   ICON_SOUND,   "S.A.M. 음성 카드",         "Don't Ask Software",    "8비트 DAC 카드: $C0n0에 쓴 값이 소리로.", "음성 합성 S.A.M. 프로그램용 (1장)." , "DEV_SAM" },
    { CN_SLOT,  SC_HDD,   ICON_HDD,     "하드 디스크 카드",         "ProDOS 블록 장치",      "하드 디스크 이미지 2대 (.hdv .po .2mg, 32 MB까지).", "보통 슬롯 7 (먼저 부팅). F1 또는 F11 파일 → 하드 디스크 1·2 (1장)." , "DEV_HDDCARD" },
    { CN_SLOT,  SC_CLOCK, ICON_CLOCK,   "시계 카드 (ThunderClock 호환)", "PC 시계",          "ProDOS가 파일 날짜·시각을 PC 시계로 적음.", "년도는 ProDOS가 요일로 정함 (ProDOS 판에 따라 다름). 1장." , 0 },
    { CN_SLOT,  SC_PRN,   ICON_PRINTER, "프린터 카드 (병렬)",       "PRINTER 폴더",          "PR#n으로 보낸 글을 \\PRINTER\\PRINT0001.TXT 등에 씀.", "보통 슬롯 1. 화면에도 같이 나옴 (1장)." , 0 },
    { CN_SLOT,  SC_MOUSE, ICON_POINTER, "마우스 카드 (Apple Mouse)", "PC 마우스",            "Apple Mouse 약속(READMOUSE 등)·VBL 인터럽트.", "보통 슬롯 4. 마우스를 쓰는 프로그램용 (1장)." , 0 },
    { CN_DRIVE, 1,        ICON_FDD,     "Disk II 드라이브",         "Apple Computer",        "5.25인치 플로피 드라이브 (140 KB).", ".dsk .do .po .nib" , "DEV_DISK2" },
    { CN_VIDEO, 0,        ICON_MONITOR, "컬러 모니터 (NTSC)",       "",                      "컬러 TV처럼 HiRes·LoRes를 색으로.", "" , "DEV_MON_COLOR" },
    { CN_VIDEO, 1,        ICON_MONITOR, "흑백 모니터",              "",                      "점 무늬 그대로 흰색으로.", "" , "DEV_MON_MONO" },
    { CN_VIDEO, 2,        ICON_MONITOR, "녹색 모니터",              "",                      "녹색 형광 단색 모니터.", "" , "DEV_MON_GREEN" },
    { CN_VIDEO, 3,        ICON_MONITOR, "호박색 모니터",            "",                      "호박색 단색 모니터.", "" , "DEV_MON_AMBER" },
    { CN_GAME,  1,        ICON_JOY,     "조이스틱 (키패드)",        "",                      "키패드 8 4 6 2로 움직이고 0 . 단추.", "" , "DEV_JOY" },
    { CN_GAME,  2,        ICON_JOY,     "조이스틱 (USB 게임패드)",  "",                      "USB 게임패드의 방향·단추 1·2.", "" , "DEV_JOY" },
    { CN_GAME,  3,        ICON_JOY,     "조이스틱 (마우스)",        "",                      "PC 마우스를 아날로그 조이스틱으로.", "" , "DEV_JOY" },
};
#define NLIB ((int)(sizeof libdev / sizeof libdev[0]))
static void devs_load(void)
{
    for (int i = 0; i < NLIB && i < 16; i++) {
        dev_w[i] = 0;
        if (!libdev[i].photo) continue;
        char path[64] = "0:\\Icons\\";
        str_cat(path, sizeof path, libdev[i].photo);
        str_cat(path, sizeof path, ".png");
        int mono;
        if (load_png_rgba(path, dev_px[i], PORT_IMG_MAX, PORT_IMG_MAX, &dev_w[i], &dev_h[i], &mono)) dev_w[i] = 0;
    }
    int mono;
    if (is_iic()) {                                                     /* 2.0: //c 사진 (없으면 아이콘) */
        if (load_png_rgba("0:\\Icons\\DEV_APPLE2C.png", mach_px, PORT_IMG_MAX, PORT_IMG_MAX, &mach_w, &mach_h, &mono)) mach_w = 0;
    } else if ((!is_efam() || load_png_rgba("0:\\Icons\\DEV_APPLE2E.png", mach_px, PORT_IMG_MAX, PORT_IMG_MAX, &mach_w, &mach_h, &mono)) &&   /* 1.2: //e 사진 */
        load_png_rgba("0:\\Icons\\DEV_APPLE2.png", mach_px, PORT_IMG_MAX, PORT_IMG_MAX, &mach_w, &mach_h, &mono)) mach_w = 0;
}
/* 기기 그림: 사진이 있으면 사진, 없으면 아이콘 */
static void dev_draw(int d, uint32_t x, uint32_t y, uint32_t sz, uint8_t main, uint8_t acc, uint8_t bg)
{
    if (d >= 0 && d < 16 && dev_w[d]) draw_rgba_scaled(x, y, sz, sz, dev_px[d], dev_w[d], dev_h[d], 0, 0, bg, 0);
    else if (d >= 0) draw_icon_hd(x, y, sz, libdev[d].icon, main, acc, bg);
}
static const char *const cn_name[] = { "Apple II 슬롯 0", "Apple II 슬롯", "Disk II 드라이브 포트", "화면 포트 (컴포지트)", "게임 포트 (DIP 16)" };

/* 포트 그림 (OpenEmulator의 커넥터 그림, Icons\PORT_*.png) */
#define PORT_IMG_MAX 128
static uint8_t port_px[4][PORT_IMG_MAX * PORT_IMG_MAX * 4];
static uint32_t port_w[4], port_h[4];
static void ports_load(void)
{
    static const char *const f[4] = { "0:\\Icons\\PORT_SLOT.png", "0:\\Icons\\PORT_DRIVE.png", "0:\\Icons\\PORT_VIDEO.png", "0:\\Icons\\PORT_GAME.png" };
    for (int i = 0; i < 4; i++) {
        int mono;
        port_w[i] = 0;
        if (load_png_rgba(f[i], port_px[i], PORT_IMG_MAX, PORT_IMG_MAX, &port_w[i], &port_h[i], &mono)) port_w[i] = 0;
    }
    devs_load();
}
static int port_img_of(int conn) { return conn == CN_DRIVE ? 1 : conn == CN_VIDEO ? 2 : conn == CN_GAME ? 3 : 0; }

static void menu_redraw_full(void);
static void menu_close(void);
static uint8_t pc_card[8], pc_drv[8][2], pc_mon, pc_joy;           /* 고치는 중인 구성 */
static uint8_t po_card[8], po_drv[8][2], po_mon, po_joy;           /* 창을 열 때 구성 */
static int pc_sel, pc_focus, pc_lib, pc_confirm;                   /* 고른 포트, 0 목록 1 라이브러리, 라이브러리 줄, 확인 창 */
static int pc_tab, pc_tsel;                                        /* 2.2.2 탭: 0 CPU, 1 ROM 판, 2 슬롯카드변경. 앞 두 탭의 고른 줄 */
static const char *const pc_tab_name[3] = { "CPU", "ROM 판", "슬롯카드변경" };
static void pc_tab_go(int t);
static int do_action(int a);
static char pc_note[96];

typedef struct { int conn, slot, sub; } PortRow;                   /* sub: 드라이브 0/1 */
static PortRow pc_rows[24];
static int pc_nrows;

static void pc_build(void)
{
    pc_nrows = 0;
    for (int sl = 0; sl < 8; sl++) {
        PortRow r = { sl ? CN_SLOT : CN_SLOT0, sl, 0 };
        pc_rows[pc_nrows++] = r;
        if (pc_card[sl] == SC_DISK2)
            for (int k = 0; k < 2; k++) { PortRow d = { CN_DRIVE, sl, k }; pc_rows[pc_nrows++] = d; }
    }
    PortRow v = { CN_VIDEO, -1, 0 }, g = { CN_GAME, -1, 0 };
    pc_rows[pc_nrows++] = v;
    pc_rows[pc_nrows++] = g;
    if (pc_sel >= pc_nrows) pc_sel = pc_nrows - 1;
}

static int sc_of_core(int sl)
{
    const char *c = core && core->slot_card ? core->slot_card(sl) : "";
    for (int i = 0; i < SC_N; i++) if (!strcmp(c, sc_name[i])) return i;
    return SC_EMPTY;
}

static void slots_open(void)
{
    for (int sl = 0; sl < 8; sl++) {
        pc_card[sl] = (uint8_t)sc_of_core(sl);
        pc_drv[sl][0] = pc_drv[sl][1] = 1;
    }
    for (int d = 0; d < ndrives(); d++) {                              /* 지금 연결된 드라이브 */
        int sl = core->media_slot ? core->media_slot(d) : -1;
        if (sl >= 0 && core->media_connected) pc_drv[sl][d & 1] = (uint8_t)(core->media_connected(d) != 0);
    }
    pc_mon = (uint8_t)monitor; pc_joy = (uint8_t)joy_mode;
    memcpy(po_card, pc_card, sizeof po_card); memcpy(po_drv, pc_drv, sizeof po_drv); po_mon = pc_mon; po_joy = pc_joy;
    pc_sel = 6; pc_focus = 0; pc_lib = 0; pc_confirm = 0; pc_note[0] = 0;
    pc_tab_go(pc_tab);                                          /* 2.2.2: 마지막에 본 탭으로 */
    pc_build();
    for (int i = 0; i < pc_nrows; i++) if (pc_rows[i].conn == CN_SLOT && pc_rows[i].slot == 6) pc_sel = i;
    dialog = 4;
}

static int pc_core_changed(void) { return memcmp(pc_card, po_card, sizeof pc_card) || memcmp(pc_drv, po_drv, sizeof pc_drv); }
static int pc_changed(void) { return pc_core_changed() || pc_mon != po_mon || pc_joy != po_joy; }

/* 포트에 지금 연결된 기기 (라이브러리 번호, 없으면 -1) */
static int pc_dev_at(const PortRow *r)
{
    for (int i = 0; i < NLIB; i++) {
        const LibDev *L = &libdev[i];
        if (r->conn == CN_SLOT0 || r->conn == CN_SLOT) { if ((L->conn == CN_SLOT0 || L->conn == CN_SLOT) && L->val == pc_card[r->slot] && pc_card[r->slot]) return i; }
        else if (r->conn == CN_DRIVE) { if (L->conn == CN_DRIVE && pc_drv[r->slot][r->sub]) return i; }
        else if (r->conn == CN_VIDEO) { if (L->conn == CN_VIDEO && L->val == pc_mon) return i; }
        else if (r->conn == CN_GAME) { if (L->conn == CN_GAME && L->val == pc_joy) return i; }
    }
    return -1;
}

/* 이 포트의 라이브러리 목록: [0] = 비우기(화면 포트 빼고), 그다음 맞는 기기 */
static int pc_lib_list(const PortRow *r, int *out)
{
    int n = 0;
    if (r->conn != CN_VIDEO) out[n++] = -1;
    for (int i = 0; i < NLIB; i++) if (libdev[i].conn == r->conn) out[n++] = i;
    return n;
}

static const char *pc_plug(const PortRow *r, int dev)               /* 꽂기 (NULL 성공, 아니면 까닭) */
{
    if (is_iic() && r->conn != CN_VIDEO && r->conn != CN_GAME) return "//c는 슬롯이 없음 (본체에 들어 있는 장치)";
    if (r->conn == CN_SLOT0 && is_efam()) return "//e는 Language Card가 본체에 있음";
    if (r->conn == CN_SLOT0 || r->conn == CN_SLOT) {
        int c = dev < 0 ? SC_EMPTY : libdev[dev].val, nd = 0, nm = 0, ns = 0, nh = 0;
        for (int k = 0; k < 8; k++) if (k != r->slot) { nd += pc_card[k] == SC_DISK2; nm += pc_card[k] == SC_MOCK; ns += pc_card[k] == SC_SAM; nh += pc_card[k] == SC_HDD; }
        if (c == SC_HDD && nh) return "하드 디스크 카드는 1장만";
        for (int k = 0; k < 8; k++) if (k != r->slot && (c == SC_CLOCK || c == SC_PRN || c == SC_MOUSE) && pc_card[k] == c) return "이 카드는 1장만";
        if (c == SC_DISK2 && nd >= 2) return "Disk II 카드는 2장까지";
        if (c == SC_MOCK && nm) return "Mockingboard는 1장만";
        if (c == SC_SAM && ns) return "S.A.M.은 1장만";
        if (c == SC_DISK2 && pc_card[r->slot] != SC_DISK2) pc_drv[r->slot][0] = pc_drv[r->slot][1] = 1;
        pc_card[r->slot] = (uint8_t)c;
    } else if (r->conn == CN_DRIVE) pc_drv[r->slot][r->sub] = dev >= 0;
    else if (r->conn == CN_VIDEO) { if (dev >= 0) pc_mon = (uint8_t)libdev[dev].val; }
    else if (r->conn == CN_GAME) pc_joy = (uint8_t)(dev < 0 ? 0 : libdev[dev].val);
    pc_build();
    return 0;
}

/* machine.ini 쓰기 */
static int slots_write(void)
{
    static char t[1536];
    t[0] = 0;
    str_cat(t, sizeof t, "; X86APPLEII 기종 설정: "); str_cat(t, sizeof t, mach()->name); str_cat(t, sizeof t, " (F11 → 구성 → 기기 구성에서도 바꿀 수 있음)\r\n");
    str_cat(t, sizeof t, ";   SlotN = LanguageCard (슬롯 0에만) / DiskII (2장까지) / Mockingboard / SAM / HardDisk / Clock / Printer / Mouse / Empty\r\n");
    str_cat(t, sizeof t, ";   SlotN.Drive1, SlotN.Drive2 = DiskII / Empty  (Disk II 카드의 드라이브 포트)\r\n");
    for (int sl = 0; sl < 8; sl++) {
        char k[24] = "Slot0=";
        k[4] = (char)('0' + sl);
        str_cat(t, sizeof t, k);
        str_cat(t, sizeof t, sc_tok[pc_card[sl]]);
        str_cat(t, sizeof t, "\r\n");
        if (pc_card[sl] == SC_DISK2)
            for (int d = 0; d < 2; d++) {
                char q[24] = "Slot0.Drive1=";
                q[4] = (char)('0' + sl); q[11] = (char)('1' + d);
                str_cat(t, sizeof t, q);
                str_cat(t, sizeof t, pc_drv[sl][d] ? "DiskII\r\n" : "Empty\r\n");
            }
    }
    uint32_t n = (uint32_t)strlen(t);
    char path[80];
    str_cpy(path, sizeof path, mdir); str_cat(path, sizeof path, "\\machine.ini");
    if (!P.write_file) return -1;
    if (!P.write_file(path, (const uint8_t *)t, n)) return 0;
    if (P.create && !P.create("0:\\INI", 1) && !P.create(MACHINE_DIR, 1) && !P.create(path, 0)) return P.write_file(path, (const uint8_t *)t, n);
    return -1;
}

/* 기계를 새 구성으로 다시 조립하고 켬. 디스크 경로는 남겨 두었다가 드라이브가 있으면 다시 넣음 */
static void machine_reload(void)
{
    for (int d = 0; d < ndrives(); d++) disk_save(d);
    for (int d = 0; d < NDRV; d++) { if (dpath[d][0]) str_cpy(ini_disk[d], sizeof ini_disk[d], dpath[d]); dpath[d][0] = 0; }
    for (int u = 0; u < NHDD; u++) { if (hpath[u][0]) str_cpy(ini_hdd[u], sizeof ini_hdd[u], hpath[u]); hpath[u][0] = 0; if (P.hd_close) P.hd_close(u); }
    char err[320] = "";
    if (core_load(err, sizeof err)) fe_fatal("Machine setup failed:", err);
    apply_all();
    for (int d = 0; d < ndrives(); d++)
        if (ini_disk[d][0] && core->media_insert && (!core->media_connected || core->media_connected(d))) disk_insert_path(d, ini_disk[d]);
    for (int u = 0; u < hdd_n(); u++) if (ini_hdd[u][0]) hdd_insert_path(u, ini_hdd[u]);
    settings_save();
    core->reset(1);
}

/* 1.1 기종 바꾸기: 지금 기종의 디스크를 저장하고 설정을 써 둔 뒤, 새 기종의 설정·machine.ini로 다시 조립. ROM이 없으면 되돌림 */
static void mach_switch_f(int to, int force)                   /* 2.2 force: 같은 기종을 다시 조립 (ROM 판·CPU 바꿈) */
{
    if ((to == mach_sel && !force) || to < 0 || to >= NMACH) return;
    int from = mach_sel;
    cap_auto_done = 0;                                          /* 2.9.3: 기종이 바뀌면 '켜자마자'를 다시 */
    for (int d = 0; d < ndrives(); d++) disk_save(d);
    settings_save();
    for (int u = 0; u < NHDD; u++) { if (P.hd_close) P.hd_close(u); hpath[u][0] = 0; ini_hdd[u][0] = 0; }
    for (int d = 0; d < NDRV; d++) { dpath[d][0] = 0; ini_disk[d][0] = 0; didx[d] = -1; }
    char err[320] = "";
    for (int pass = 0; pass < 2; pass++) {
        mach_sel = pass ? from : to;
        mach_paths();
        settings_load();
        mach_sel = pass ? from : to;                            /* (설정 파일의 Machine= 줄보다 고른 것을) */
        mach_paths();
        if (!core_load(err, sizeof err)) break;
        if (pass) fe_fatal("Machine setup failed:", err);
        toast("기종을 바꿀 수 없음", err);
    }
    apply_all();
    devs_load();                                                /* 기계 사진 (][+ / //e) */
    for (int d = 0; d < ndrives(); d++) if (ini_disk[d][0] && drive_ok(d)) disk_insert_path(d, ini_disk[d]);
    for (int u = 0; u < hdd_n(); u++) if (ini_hdd[u][0]) hdd_insert_path(u, ini_hdd[u]);
    settings_save();
    core->reset(1);
    screen_redraw();
    if (mach_sel == to) {
        const char *w = force ? (force_msg[0] ? force_msg : "다시 켰음") : "기종을 바꿔 다시 켰음";
        char t[160];
        str_cpy(t, sizeof t, w);
        if (ii_no_auto()) { str_cat(t, sizeof t, " · "); str_cat(t, sizeof t, II_BOOT_HINT); }
        if (is_efam() && !disk_in(0)) str_cat(t, sizeof t, " · " EMPTY_HINT);
        if (core->cpu_type && core->cpu_type() == 0 && (mach_sel == 2 || mach_sel == 3)) str_cat(t, sizeof t, " · 65C02 명령을 쓰는 ROM이라 6502로는 멈출 수 있음");
        toast(mach()->name, t);
    }
}
static void mach_switch(int to) { mach_switch_f(to, 0); }

static void slots_apply(void)
{
    if (pc_mon != po_mon) { monitor = pc_mon; apply_video(); }
    if (pc_joy != po_joy) { joy_mode = pc_joy; kp_l = kp_r = kp_u = kp_d = kp_b0 = kp_b1 = 0; }
    settings_save();
    if (!pc_core_changed()) { dialog = 0; menu_redraw_full(); return; }
    if (slots_write()) { show_msg("machine.ini를 쓸 수 없음 (USB 쓰기 금지?)"); dialog = 0; menu_redraw_full(); return; }
    menu_close();
    machine_reload();
    show_msg("기기 구성을 바꿔 기계를 다시 켰음");
    screen_redraw();
}

static const char *pc_port_label(const PortRow *r, char *b, int max)
{
    if (r->conn == CN_SLOT0 || r->conn == CN_SLOT) { str_cpy(b, max, "슬롯 "); num_cat(b, max, r->slot); }
    else if (r->conn == CN_DRIVE) { str_cpy(b, max, "드라이브 "); num_cat(b, max, r->sub + 1); }
    else str_cpy(b, max, r->conn == CN_VIDEO ? "화면 포트" : "게임 포트");
    return b;
}

/* 2.2.2 CPU·ROM 판 탭의 줄: 실행 메뉴의 항목을 그대로 씀 (숨긴 것·나눔 선 빼고) */
static int pc_tab_rows(int tab, const MenuItem **out)
{
    const Menu *m = tab == 0 ? &m_cpu : &m_romv;
    int n = 0;
    for (int i = 0; i < m->n; i++) if (m->items[i].label && item_state(&m->items[i]) >= 0) out[n++] = &m->items[i];
    return n;
}
static void pc_tab_go(int t)
{
    pc_tab = (t + 3) % 3; pc_note[0] = 0;
    if (pc_tab < 2) {                                               /* 고른 줄 = 지금 쓰는 것 */
        const MenuItem *rows[12];
        int n = pc_tab_rows(pc_tab, rows);
        pc_tsel = 0;
        for (int i = 0; i < n; i++) if (item_state(rows[i]) == 2) { pc_tsel = i; if (pc_tab == 0 || rows[i]->action != A_ROMVA) break; }
    }
}
static void draw_pc_tabs(UiRect b, uint32_t *ly)
{
    uint32_t x = b.x + 12 * S, y = *ly, h = SLH + 14 * S;
    for (int t = 0; t < 3; t++) {
        char lb[40];
        str_cpy(lb, sizeof lb, pc_tab_name[t]);
        if (t == 2 && pc_changed()) str_cat(lb, sizeof lb, " *");
        uint32_t w = ui_sw(lb) + 36 * S;
        int on = t == pc_tab;
        pcg_tab_x[t] = x; pcg_tab_w[t] = w; pcg_tab_y = y; pcg_tab_h = h;   /* 2.4 마우스 */
        ui_rframe(x, y, w, h, 6 * S, on ? C_ACC : C_LINE, on ? C_ACC2 : C_HEAD);
        small_text(x + 18 * S, ui_sty(y, h), lb, on ? U_WHITE : C_MUTED, 0);
        x += w + 8 * S;
    }
    small_text(x + 8 * S, ui_sty(y, h), "Tab · 1 2 3 으로 탭 바꾸기", C_FAINT, 0);
    fe_fill(b.x + 12 * S, y + h + 6 * S, b.w - 24 * S, S, C_LINE);
    *ly = y + h + 14 * S;
}
/* CPU · ROM 판 탭 */
static void draw_pc_choice(UiRect b, uint32_t ly, uint32_t bottom)
{
    const MenuItem *rows[12];
    int n = pc_tab_rows(pc_tab, rows);
    if (pc_tsel >= n) pc_tsel = n - 1;
    uint32_t x = b.x + 12 * S, w = b.w * 58 / 100, y = ly, rh = SLH + 16 * S;
    small_text(x + 4 * S, y, pc_tab == 0 ? "CPU (기종마다 따로 저장)" : is_efam() && mach_sel != 3 ? "ROM 판 (//e는 원판·Enhanced 기종 폴더를 바꿈)" : "ROM 판 (ROM 파일이 없는 판은 흐리게)", C_ACC, 0);
    y += SLH + 10 * S;
    pcg_row_x = x; pcg_row_y = y; pcg_row_w = w; pcg_row_h = rh; pcg_row_n = n;   /* 2.4 마우스 */
    for (int i = 0; i < n && y + rh <= bottom; i++) {
        int st = item_state(rows[i]), sel = i == pc_tsel;
        char tb[160];
        const char *t = item_text(rows[i], tb, sizeof tb);
        ui_list_row_bg(x, y, w, rh, sel, i & 1);
        if (st == 2) small_text(x + 14 * S, ui_sty(y, rh), "\xE2\x97\x8F", sel ? U_WHITE : C_ACC, 0);   /* ● */
        small_ell(x + 40 * S, ui_sty(y, rh), t, sel ? U_WHITE : st == 0 ? C_FAINT : C_TEXT, w - 52 * S);
        y += rh;
    }
    /* 오른쪽: 지금 상태 */
    uint32_t rx = x + w + 20 * S, rw = b.x + b.w - rx - 16 * S, ry = ly;
    fe_fill(rx - 10 * S, ly, S, bottom - ly, C_LINE);
    small_text(rx, ry, "지금", C_ACC, 0); ry += SLH + 8 * S;
    char t[128];
    str_cpy(t, sizeof t, "CPU: ");
    str_cat(t, sizeof t, core && core->cpu_type ? (core->cpu_type() ? "65C02 (CMOS)" : "6502 (NMOS)") : mach()->cpu);
    if (cpu_sel) str_cat(t, sizeof t, " · 바꾼 CPU");
    small_ell(rx, ry, t, C_TEXT, rw); ry += SLH + 8 * S;
    const char *vn = core && core->rom_var_name && core->rom_var ? core->rom_var_name(machine_dir(), core->rom_var()) : 0;
    str_cpy(t, sizeof t, "ROM 판: "); str_cat(t, sizeof t, vn ? vn : "-");
    small_ell(rx, ry, t, C_TEXT, rw); ry += SLH + 8 * S;
    small_ell(rx, ry, core && core->status ? core->status() : "", C_MUTED, rw); ry += SLH + 16 * S;
    small_ell(rx, ry, pc_tab == 0 ? "Enhanced //e · //c ROM은 65C02 명령을 써서" : "고르면 디스크를 저장하고", C_MUTED, rw); ry += SLH + 4 * S;
    small_ell(rx, ry, pc_tab == 0 ? "6502로 바꾸면 멈춥니다 (실기와 같음)" : "기계를 다시 켭니다", C_MUTED, rw);
    if (pc_note[0]) small_ell(rx, bottom - SLH, pc_note, C_WARN, rw);
}

static void draw_slots(void)
{
    UiRect o = dlg_outer();
    char sub[96], mi[80];
    str_cpy(sub, sizeof sub, mach()->name);
    str_cat(sub, sizeof sub, pc_tab == 0 ? " · CPU를 바꿉니다" : pc_tab == 1 ? " · ROM 판(처음 판·개량 판)을 고릅니다" : " · 포트를 고르고 라이브러리에서 기기를 꽂습니다");
    str_cpy(mi, sizeof mi, mdir + 2); str_cat(mi, sizeof mi, "\\machine.ini");
    UiRect b = ui_card(o.x, o.y, o.w, o.h, "기기 구성", sub, pc_changed() ? "바뀜 · Esc로 적용" : mi);
    uint32_t cb = ui_cmdbar_h(), lx = b.x + 12 * S, ly = b.y + 10 * S, lw = b.w * 44 / 100, rh = SLH + 10 * S, isz = SLH + 4 * S;
    uint32_t bottom = b.y + b.h - cb - 6 * S, ind = 16 * S;
    draw_pc_tabs(b, &ly);                                       /* 2.2.2 탭: CPU · ROM 판 · 슬롯카드변경 */
    if (pc_tab < 2) {
        draw_pc_choice(b, ly, bottom);
        ui_cmdbar(b.x, b.y + b.h - cb, b.w, "Tab·←→ 탭  ↑↓ 고르기  Enter 바꾸고 다시 켜기  Esc 닫기");
        return;
    }
    /* 왼쪽: 기계와 포트 (OpenEmulator 기기 창처럼 "확장"·"주변기기" 무리) */
    uint32_t y = ly;
    if (mach_w) draw_rgba_scaled(lx + 4 * S, y + (rh - isz) / 2, isz, isz, mach_px, mach_w, mach_h, 0, 0, C_CARD, 0);
    else draw_icon_hd(lx + 4 * S, y + (rh - isz) / 2, isz, ICON_CPU, C_TEXT, C_ACC, C_CARD);
    text_clip(lx + 12 * S + isz, ui_ty(y, rh), mach()->name, C_TEXT, 0xFF, 0); y += rh;
    int grp = -1;
    pcg_port_n = 0; pcg_port_x = lx; pcg_port_w = lw; pcg_port_h = rh;   /* 2.4 마우스 */
    for (int i = 0; i < pc_nrows && y + rh <= bottom; i++) {
        const PortRow *r = &pc_rows[i];
        int g = (r->conn == CN_VIDEO || r->conn == CN_GAME) ? 1 : 0;
        if (g != grp) { small_text(lx + 4 * S + ind, ui_sty(y, rh), g ? "주변기기" : is_iic() ? "본체에 든 장치 (//c는 슬롯이 없음)" : "확장 슬롯", C_ACC, 0); y += rh; grp = g; if (y + rh > bottom) break; }
        int sel = i == pc_sel, dev = pc_dev_at(r);
        if (pcg_port_n < 24) { pcg_port_y[pcg_port_n] = y; pcg_port_i[pcg_port_n++] = i; }
        uint32_t x = lx + (r->conn == CN_DRIVE ? 3 : 2) * ind;
        if (sel) ui_list_row_bg(lx, y, lw, rh, 1, 0);
        if (sel && pc_focus) ui_rrect(lx, y, 3 * S, rh, S, C_FAINT);
        char pl[32], t[96];
        pc_port_label(r, pl, sizeof pl);
        str_cpy(t, sizeof t, pl);
        str_cat(t, sizeof t, ": ");
        str_cat(t, sizeof t, dev >= 0 ? libdev[dev].name : "비어 있음");
        int changed = (r->conn == CN_SLOT0 || r->conn == CN_SLOT) ? pc_card[r->slot] != po_card[r->slot] : r->conn == CN_DRIVE ? pc_drv[r->slot][r->sub] != po_drv[r->slot][r->sub] : r->conn == CN_VIDEO ? pc_mon != po_mon : pc_joy != po_joy;
        if (changed) str_cat(t, sizeof t, "  *");
        if (is_iic() && (r->conn == CN_SLOT0 || r->conn == CN_SLOT)) {     /* 2.0 //c: 슬롯 자리마다 본체 장치 이름 */
            static const char *const iicn[8] = { "메모리 128K (Language Card 포함)", "직렬 포트 1: 프린터 (→ \\PRINTER)", "직렬 포트 2: 모뎀", "80열 (내장)",
                                                "마우스 (내장, PC 마우스)", "(비어 있음)", "Disk II (내장 드라이브 1 + 바깥 드라이브 2)", "(비어 있음)" };
            str_cpy(t, sizeof t, iicn[r->slot]);
        }
        uint8_t bgc = sel ? C_ACC2 : C_CARD;
        if (dev >= 0) dev_draw(dev, x, y + (rh - isz) / 2, isz, sel ? U_WHITE : C_TEXT, sel ? U_WHITE : C_ACC, bgc);
        small_ell(x + isz + 8 * S, ui_sty(y, rh), t, sel ? U_WHITE : dev >= 0 ? C_TEXT : C_FAINT, lx + lw > x + isz + 16 * S ? lx + lw - x - isz - 16 * S : 0);
        y += rh;
    }
    /* 오른쪽: 포트 · 연결된 기기 · 라이브러리 */
    uint32_t rx = lx + lw + 20 * S, rw = b.x + b.w - rx - 16 * S, ry = ly;
    fe_fill(rx - 10 * S, ly, S, bottom - ly, C_LINE);
    const PortRow *r = &pc_rows[pc_sel];
    int dev = pc_dev_at(r);
    {                                                       /* 포트: 커넥터 그림 + 이름 */
        uint32_t ph = LH * 2 + 8 * S, pw = ph;
        int pi = port_img_of(r->conn);
        ui_rframe(rx, ry, pw, ph, 6 * S, C_LINE, C_HEAD);
        if (port_w[pi]) draw_rgba_scaled(rx + 4 * S, ry + 4 * S, pw - 8 * S, ph - 8 * S, port_px[pi], port_w[pi], port_h[pi], 0, 0, C_HEAD, 0);
        char pl[32];
        pc_port_label(r, pl, sizeof pl);
        uint32_t tx = rx + pw + 14 * S;
        text_clip(tx, ry + 4 * S, pl, C_TEXT, 0xFF, 0);
        small_ell(tx, ry + 8 * S + LH, cn_name[r->conn], C_MUTED, rx + rw - tx);
        ry += ph + 12 * S;
    }
    {                                                       /* 연결된 기기 */
        uint32_t is2 = LH * 4, bh = is2 + SLH + 28 * S;              /* 사진이 잘 보이게 크게 (OpenEmulator 기기 창처럼) */
        ui_rframe(rx, ry, rw, bh, 8 * S, C_LINE, C_HEAD);
        small_text(rx + 12 * S, ry + 8 * S, "연결된 기기", C_ACC, 0);
        uint32_t iy = ry + 14 * S + SLH;
        if (dev >= 0) {
            const LibDev *L = &libdev[dev];
            dev_draw(dev, rx + 12 * S, iy, is2, C_TEXT, C_ACC, C_HEAD);
            uint32_t tx = rx + 24 * S + is2, tw = rx + rw > tx + 10 * S ? rx + rw - tx - 10 * S : 0;
            big_ell(tx, iy, L->name, C_TEXT, tw);
            uint32_t yy = iy + LH + 2 * S;
            if (L->maker[0]) { small_ell(tx, yy, L->maker, C_MUTED, tw); yy += SLH + 2 * S; }
            small_ell(tx, yy, L->d1, C_TEXT, tw); yy += SLH + 2 * S;
            if (L->d2[0] && yy + SLH < ry + bh) small_ell(tx, yy, L->d2, C_MUTED, tw);
        } else small_text(rx + 12 * S, iy + LH / 2, "비어 있음", C_FAINT, 0);
        ry += bh + 12 * S;
    }
    {                                                       /* 라이브러리 */
        int list[NLIB + 1], n = pc_lib_list(r, list);
        if (pc_lib >= n) pc_lib = n - 1;
        small_text(rx + 4 * S, ry, pc_focus ? "라이브러리 · Enter로 꽂기" : "라이브러리 (Enter 또는 →로 고르기)", pc_focus ? C_ACC : C_MUTED, 0);
        ry += SLH + 8 * S;
        uint32_t lrh = SLH + 14 * S;
        int vis = (int)((bottom - SLH - 8 * S - ry) / lrh), top = 0;   /* 1.2: 줄이 많으면 고른 줄이 보이게 밀기 */
        if (vis < 1) vis = 1;
        if (pc_lib >= vis) top = pc_lib - vis + 1;
        pcg_lib_x = rx; pcg_lib_y = ry; pcg_lib_w = rw; pcg_lib_h = lrh; pcg_lib_top = top; pcg_lib_n = n - top < vis ? n - top : vis;   /* 2.4 마우스 */
        for (int i = top; i < n && ry + lrh <= bottom - SLH - 8 * S; i++) {
            int d = list[i], sel = pc_focus && i == pc_lib, cur = d == dev;
            ui_list_row_bg(rx, ry, rw, lrh, sel, i & 1);
            uint8_t bgc = sel ? C_ACC2 : (i & 1) ? C_HEAD : C_CARD;
            if (d >= 0) dev_draw(d, rx + 10 * S, ry + (lrh - isz) / 2, isz, sel ? U_WHITE : C_TEXT, sel ? U_WHITE : C_ACC, bgc);
            small_ell(rx + 18 * S + isz, ui_sty(ry, lrh), d >= 0 ? libdev[d].name : "(비우기 · 기기 빼기)", sel ? U_WHITE : d >= 0 ? C_TEXT : C_MUTED, rw - isz - 80 * S);
            if (cur) small_text(rx + rw - ui_sw("연결됨") - 12 * S, ui_sty(ry, lrh), "연결됨", sel ? U_WHITE : C_ACC, 0);
            ry += lrh;
        }
    }
    if (pc_note[0]) small_ell(rx + 4 * S, bottom - SLH, pc_note, C_WARN, rw);
    else if (pc_core_changed()) small_ell(rx + 4 * S, bottom - SLH, "카드·드라이브를 바꾸면 기계를 다시 켭니다", C_WARN, rw);
    if (pc_confirm) {                                       /* 닫을 때 확인 */
        uint32_t w = 520 * S > b.w - 40 * S ? b.w - 40 * S : 520 * S, h = LH * 2 + SLH + 60 * S;
        UiRect c = ui_card(b.x + (b.w - w) / 2, b.y + (b.h - h) / 2, w, h, "바꾼 구성을 적용할까요?", pc_core_changed() ? "카드·드라이브가 바뀌어 기계를 다시 켭니다" : "화면·게임 포트만 바뀜", "");
        ui_cmdbar(c.x, c.y + c.h - cb, c.w, "Enter 적용  Esc 버리기  Backspace 계속 고치기");
    }
    ui_cmdbar(b.x, b.y + b.h - cb, b.w, pc_focus ? "↑↓ 기기  Enter 꽂기  ← 포트로  Esc 닫기"
                                                  : "Tab·← 탭  ↑↓ 포트  Enter·→ 라이브러리  Del 빼기  Esc 닫기 (적용)");
}

/* 기기 구성 창의 키 */
static void slots_key(int k, int up, int down, int left, int right, int ext)
{
    PortRow *r = &pc_rows[pc_sel];
    int list[NLIB + 1], n = pc_lib_list(r, list);
    pc_note[0] = 0;
    if (pc_confirm) {
        if (k == 0x1C) slots_apply();
        else if (k == 0x01) { dialog = 0; menu_redraw_full(); }               /* 버리기 */
        else if (k == 0x0E) pc_confirm = 0;
        return;
    }
    if (!pc_focus) {                                            /* 2.2.2 탭 바꾸기: Tab / Shift+Tab, 1·2·3 */
        if (k == 0x0F) { pc_tab_go(pc_tab + ((lshift || rshift) ? -1 : 1)); return; }
        if (!ext && k >= 0x02 && k <= 0x04) { pc_tab_go(k - 0x02); return; }
    }
    if (pc_tab < 2) {                                           /* CPU · ROM 판 */
        const MenuItem *rows[12];
        int rn = pc_tab_rows(pc_tab, rows);
        if (up && pc_tsel > 0) pc_tsel--;
        else if (down && pc_tsel + 1 < rn) pc_tsel++;
        else if (left) pc_tab_go(pc_tab - 1);
        else if (right) pc_tab_go(pc_tab + 1);
        else if (k == 0x1C && pc_tsel < rn) {
            int st = item_state(rows[pc_tsel]);
            if (st == 0) str_cpy(pc_note, sizeof pc_note, "이 판의 ROM 파일이 \\SystemROMS에 없음");
            else if (pc_changed()) str_cpy(pc_note, sizeof pc_note, "슬롯카드변경 탭의 바뀐 구성을 먼저 적용하거나 버리세요 (Esc)");
            else if (st == 2 && rows[pc_tsel]->action != A_ROMVA) str_cpy(pc_note, sizeof pc_note, "지금 쓰는 것");
            else do_action(rows[pc_tsel]->action);              /* 실행 메뉴와 같은 동작: 저장하고 다시 켬 */
        } else if (k == 0x01) { if (pc_changed()) pc_confirm = 1; else { dialog = 0; menu_redraw_full(); } }
        return;
    }
    if (pc_focus) {
        if (up && pc_lib > 0) pc_lib--;
        else if (down && pc_lib + 1 < n) pc_lib++;
        else if (left || k == 0x01 || k == 0x0F) pc_focus = 0;
        else if (k == 0x1C) { const char *e = pc_plug(r, list[pc_lib]); if (e) str_cpy(pc_note, sizeof pc_note, e); else pc_focus = 0; }
        return;
    }
    if (up && pc_sel > 0) pc_sel--;
    else if (down && pc_sel + 1 < pc_nrows) pc_sel++;
    else if (left) pc_tab_go(1);
    else if (right || k == 0x1C) {
        pc_focus = 1; pc_lib = 0;
        int d = pc_dev_at(r);
        for (int i = 0; i < n; i++) if (list[i] == d) pc_lib = i;
    } else if ((ext && k == 0x53) || k == 0x0E) { if (r->conn != CN_VIDEO) pc_plug(r, -1); }
    else if (k == 0x01) { if (pc_changed()) pc_confirm = 1; else { dialog = 0; menu_redraw_full(); } }
}

/* ---- 그리기 ---- */
static void menu_draw_if_needed(void)
{
    if (pop_mode && dialog && !pop_dlg) { pop_dlg = 1; menu_redraw_full(); }   /* 2.4.9: 팝업에서 연 창 = 위는 도구 막대 그대로 */
    else if (pop_dlg && !dialog) { menu_close(); return; }      /* 2.4.9: 그 창을 닫으면 (Esc 등) 팝업까지 모두 닫기, F11 메뉴로 가지 않음 */
    if (!menu_dirty) return;
    if (menu_full) { menu_full = 0; screen_redraw(); }
    menu_dirty = 0;
    if (!pop_mode) draw_bar();
    else if (ov_on) { ov_dirty = 1; ov_draw_fwd(); }           /* 2.4.3: 팝업 밑에 막대 */
    if (!dialog) for (int d = 0; d < depth; d++) { layout_menu(d); draw_dropdown(d); }
    if (!dialog) st_icons(1);                                     /* 2.8.5: 메뉴가 보이면 넣은 디스크·하드 아이콘 모두 (오른쪽 아래) */
    if (dialog) {
        fe_fill(0, bar_h(), D.w, D.h - bar_h(), C_BACK);
        if (dialog == 1) draw_chooser();
        else if (dialog == 2) draw_help();
        else if (dialog == 4) draw_slots();
        else if (dialog == 5) draw_states();
        else if (dialog == 6) draw_newdisk();
        else if (dialog == 7) draw_keyed();
        else if (dialog == 8) draw_grow();
        else if (dialog == 9) draw_kit();

        else draw_about();
    }
}

static void menu_redraw_full(void) { menu_full = 1; menu_dirty = 1; }

static void menu_close(void)
{
    menu_open = 0; dialog = 0; depth = 0; pop_mode = 0; pop_dlg = 0; pop_ralign_now = 0;
    screen_redraw();
}

static void open_level(const Menu *m)
{
    if (depth >= 4) return;
    open_menu[depth] = m;
    open_sel[depth] = 0;
    while (open_sel[depth] < m->n - 1 && (!m->items[open_sel[depth]].label || item_state(&m->items[open_sel[depth]]) == 3 || item_state(&m->items[open_sel[depth]]) < 0)) open_sel[depth]++;   /* 2.2: 숨긴 항목도 건너뜀 */
    depth++;
}

static void menu_move(int dir)
{
    const Menu *m = open_menu[depth - 1];
    int s = open_sel[depth - 1];
    for (int k = 0; k < m->n; k++) {
        s = (s + dir + m->n) % m->n;
        int st = m->items[s].label ? item_state(&m->items[s]) : -1;
        if (st == 1 || st == 2) break;
    }
    open_sel[depth - 1] = s;
}

/* 동작. 메뉴를 열어 둔 채로 두면 1 */
static int do_action(int a)
{
    if (act_in(a, A_D_INSERT0)) { ch_start(a - A_D_INSERT0); return 1; }
    if (act_in(a, A_D_NEXT0)) { disk_next(a - A_D_NEXT0); settings_save(); return 0; }
    if (act_in(a, A_D_EJECT0)) { disk_eject(a - A_D_EJECT0); settings_save(); menu_redraw_full(); return 1; }
    if (hact_in(a, A_H_INSERT0)) { ch_start(CH_HDD0 + a - A_H_INSERT0); return 1; }
    if (hact_in(a, A_H_EJECT0)) { hdd_eject(a - A_H_EJECT0); settings_save(); menu_redraw_full(); return 1; }
    if (hact_in(a, A_H_WP0)) {
        int u = a - A_H_WP0;
        hwp[u] = !hwp[u];
        if (core->hdd_set_wp) core->hdd_set_wp(u, hwp[u]);
        settings_save(); menu_redraw_full(); return 1;
    }
    if (act_in(a, A_D_WP0)) {
        int d = a - A_D_WP0;
        wp[d] = !wp[d];
        if (core->set_option) core->set_option(EMU_OPT_WP_BASE + d, wp[d]);
        settings_save(); menu_redraw_full(); return 1;
    }
    if (a >= A_NEWFL0 && a < A_NEWHD0) { nd_open(1, a - A_NEWFL0 + 1); return 1; }   /* 2.8.9 드라이브 n: 새 디스크 (.DSK .PO) */
    if (a >= A_NEWHD0 && a < A_NEWHD_END) { nd_open(2, a - A_NEWHD0 + 1); return 1; }   /* 하드 디스크 n: 새 하드 (.HDV) */
    switch (a) {
    case A_PASTE: ch_start(CH_PASTE); return 1;
    case A_SLOTS: slots_open(); return 1;
    case A_PASTE_STOP: paste_pos = paste_len = 0; show_msg("붙여넣기 멈춤"); return 0;
    case A_REBOOT: diag_save("PC 다시 시작 직전"); for (int d = 0; d < ndrives(); d++) disk_save(d); for (int u = 0; u < NHDD; u++) if (P.hd_close) P.hd_close(u); if (P.reboot) P.reboot(); return 0;
    case A_OFF: diag_save("PC 끄기 직전"); for (int d = 0; d < ndrives(); d++) disk_save(d); for (int u = 0; u < NHDD; u++) if (P.hd_close) P.hd_close(u); if (P.poweroff) P.poweroff(); else if (P.reboot) P.reboot(); return 0;
    case A_RESET: core->reset(0); return 0;
    case A_POWER: core->reset(1); return 0;
    case A_SPEED0: case A_SPEED1: case A_SPEED2: case A_SPEED3: speed_sel = a - A_SPEED0; break;
    case A_TURBO: disk_turbo = !disk_turbo; break;
    case A_PAUSE: menu_close(); act_pause(); return 1;
    case A_INDIC: st_on = !st_on; break;
    case A_CAPS: caps = !caps; break;
    case A_AMOUSE: menu_close(); if (machine_mouse()) capture_set(1); else toast("이 구성에는 Apple 마우스가 없음", "구성 → 기기 구성 → 슬롯카드변경에서 마우스 카드, 또는 조이스틱 = 마우스 (F10)"); return 0;
    case A_MON0: case A_MON1: case A_MON2: case A_MON3: monitor = a - A_MON0; apply_video(); menu_redraw_full(); break;
    case A_SCAN: scanlines = !scanlines; menu_redraw_full(); break;
    case A_VOL_UP: volume += 10; if (volume > 100) volume = 100; break;
    case A_VOL_DOWN: volume -= 10; if (volume < 0) volume = 0; break;
    case A_MUTE: muted = !muted; break;
    case A_JOY0: case A_JOY1: case A_JOY2: case A_JOY3: joy_mode = a - A_JOY0; kp_l = kp_r = kp_u = kp_d = kp_b0 = kp_b1 = 0; break;
    case A_UPPER: upper = !upper; if (core->set_option) core->set_option(EMU_OPT_UPPER, upper); break;
    case A_HELP: dialog = 2; return 1;
    case A_KEYS: ke_open(); return 1;
    case A_GROW: grow_open(); return 1;
    case A_ABOUT: diag_save("정보 창을 엶"); dialog = 3; return 1;
    case A_DIAG: menu_close(); diag_save_toast(); return 1;
    case A_QSAVE: do_quick_save(); return 0;
    case A_QLOAD: menu_close(); do_quick_load(); return 1;
    case A_SSAVE: do_state_save(); return 0;
    case A_SLOAD: st_open(); return 1;
    case A_SHOT: menu_close(); do_screenshot(); return 1;
    case A_NEWDISK: nd_open(0, 0); return 1;
    case A_REMEMBER: remember_disks = !remember_disks; break;
    case A_FLOPPY1ST: floppy_first = !floppy_first; if (core->set_option) core->set_option(EMU_OPT_FLOPPY_FIRST, floppy_first); break;
    case A_MACH1: menu_close(); mach_switch(iie_enh ? 2 : 1); return 1;
    case A_MACH0: case A_MACH2: case A_MACH3: case A_MACH4: menu_close(); mach_switch(a - A_MACH0); return 1;
    case A_KIT: kit_open(); return 1;
    case A_MUSB: m_usb = !m_usb; break;
    case A_TP0: case A_TP1: case A_TP2: m_tp = a - A_TP0; break;
    case A_CAP0: case A_CAP1: case A_CAP2: cap_mode = a - A_CAP0; cap_auto_done = 0; if (!cap_mode && m_capture) capture_set(0); break;
    case A_ROMVA: menu_close(); rom_var_sel = -1; str_cpy(force_msg, sizeof force_msg, "ROM 판을 자동으로 바꿔 다시 켰음"); mach_switch_f(mach_sel, 1); return 1;
    case A_CPU0: case A_CPU1: case A_CPU2:
        menu_close(); cpu_sel = a - A_CPU0;
        str_cpy(force_msg, sizeof force_msg, a == A_CPU1 ? "CPU를 6502로 바꿔 다시 켰음" : a == A_CPU2 ? "CPU를 65C02로 바꿔 다시 켰음" : "CPU를 기종 기본으로 바꿔 다시 켰음");
        mach_switch_f(mach_sel, 1); return 1;
    case A_ENH:                                                 /* //e를 쓰는 중이면 바로 바꿔 켬, 아니면 다음에 //e를 고를 때 */
        iie_enh = !iie_enh;
        if (mach_sel == 1 || mach_sel == 2) { menu_close(); mach_switch(iie_enh ? 2 : 1); return 1; }
        break;
    default:
        if (a >= A_ROMV0 && a <= A_ROMV7) {                     /* 2.2 ROM 판: 다시 켬. //e는 원판·Enhanced 기종 폴더를 바꿈 */
            int v = a - A_ROMV0;
            menu_close();
            if (mach_sel == 1 || mach_sel == 2) { iie_enh = v != 0; if (mach_sel != (v ? 2 : 1)) mach_switch(v ? 2 : 1); }
            else {
                rom_var_sel = v;
                str_cpy(force_msg, sizeof force_msg, "ROM 판을 바꿔 다시 켰음: ");
                str_cat(force_msg, sizeof force_msg, core->rom_var_name ? core->rom_var_name(machine_dir(), v) : "");
                mach_switch_f(mach_sel, 1);
            }
            return 1;
        }
        return 1;
    }
    settings_save();
    menu_redraw_full();
    return 1;
}

static void ch_up(void);
static void ch_enter(void)
{
    if (!ch_n) return;
    ch_remember();                                               /* 2.7.4: 이 폴더에서 고른 것 */
    FeDirEntry *e = &ch_list[ch_sel];
    const char *nm = e->key[0] ? e->key : e->name;
    if (e->is_dir && !strcmp(nm, "..")) { ch_up(); return; }     /* 2.4.7 위 폴더 */
    char p[512];
    if (!ch_path[0]) str_cpy(p, sizeof p, nm);                   /* 드라이브 목록 → "N:" */
    else {
        str_cpy(p, sizeof p, ch_path);
        str_cat(p, sizeof p, "\\");
        str_cat(p, sizeof p, nm);
    }
    if (e->is_dir) { str_cpy(ch_path, sizeof ch_path, p); ch_load(); return; }
    if (ch_kind < CH_PASTE) disk_insert_path(ch_kind, p);
    else if (ch_kind >= CH_HDD0) hdd_insert_path(ch_kind - CH_HDD0, p);
    else paste_start(p);
    menu_close();
}

static void ch_up(void)
{
    int n = (int)strlen(ch_path);
    if (!n) return;
    ch_remember();                                               /* 2.7.4: 떠나는 폴더의 자리 */
    while (n > 0 && ch_path[n - 1] == '\\') ch_path[--n] = 0;    /* 2.7.1: 끝의 \ 는 버림 */
    while (n > 0 && ch_path[n - 1] != '\\') n--;
    char came[256];
    str_cpy(came, sizeof came, ch_path + n);                     /* 2.4.7: 나온 폴더를 위 목록에서 고름 */
    if (n == 0) ch_path[0] = 0;                                  /* "0:" → 드라이브 목록 */
    else {
        ch_path[n - 1] = 0;
        if (n >= 2 && ch_path[n - 2] == ':' && n - 1 < (int)sizeof ch_path) ch_path[n - 1] = 0;   /* "0:" */
    }
    ch_load();
    for (int g = 0; ch_fail && ch_path[0] && g < 16; g++) {     /* 2.7.1: 위 폴더도 못 읽으면 한 단계씩 더 (곧바로 드라이브 목록이 아니라) */
        int m = (int)strlen(ch_path);
        while (m > 0 && ch_path[m - 1] != '\\') m--;
        if (m == 0) ch_path[0] = 0; else ch_path[m - 1] = 0;
        ch_load();
    }
    for (int i = 0; i < ch_n; i++) {
        const char *nm = ch_list[i].key[0] ? ch_list[i].key : ch_list[i].name;
        if (!strcmp(nm, came)) { ch_sel = i; break; }
    }
}

/* 키 (눌림만, 스캔 코드 세트 1). 처리했으면 1 */
static int menu_key(int k, int ext)
{
    if (k == MK_TOGGLE) {                                        /* 메뉴 열기·닫기 (F11, 2.6.0: 바꿀 수 있음) */
        if (menu_open) menu_close();
        else { menu_open = 1; bar_sel = 0; depth = 0; dialog = 0; open_level(bar_menus[0]); menu_redraw_full(); }
        return 1;
    }
    if (!menu_open) return 0;
    menu_dirty = 1;
    int up = ext && k == 0x48, down = ext && k == 0x50, left = ext && k == 0x4B, right = ext && k == 0x4D;
    int enter = k == 0x1C || k == 0x39;
    if (dialog == 1) {
        if (k == 0x01) { ch_remember(); dialog = 0; menu_redraw_full(); return 1; }
        int pg = chg_vis > 1 ? chg_vis - 1 : 10;                 /* 2.7.4: 한 페이지 = 보이는 줄 수 */
        if (up && ch_sel > 0) ch_sel--;
        else if (down && ch_sel + 1 < ch_n) ch_sel++;
        else if ((ext && k == 0x49) || left) { ch_sel -= pg; if (ch_sel < 0) ch_sel = 0; }                              /* PgUp · ← = 한 페이지 위 */
        else if ((ext && k == 0x51) || right) { ch_sel += pg; if (ch_sel >= ch_n) ch_sel = ch_n ? ch_n - 1 : 0; }       /* PgDn · → = 한 페이지 아래 */
        else if (ext && k == 0x47) ch_sel = 0;
        else if (ext && k == 0x4F) ch_sel = ch_n ? ch_n - 1 : 0;
        else if (k == 0x1C) ch_enter();
        else if (k == 0x0E) ch_up();                              /* Backspace = 위 폴더 (2.7.4: ←는 페이지) */
        else if (!ext && k < 0x3A && k != 0x1C && k != 0x39 && key_lo[k] > ' ') {   /* 2.7.4: 글자를 치면 그 글자로 시작하는 다음 항목 */
            char c = (char)lower_ch(key_lo[k]);
            for (int t = 1; t <= ch_n; t++) {
                int i = (ch_sel + t) % ch_n;
                const char *nm = ch_list[i].name;
                if (!strcmp(nm, "..")) continue;
                if (lower_ch(nm[0]) == c) { ch_sel = i; break; }
            }
        }
        else if (ext && k == 0x53 && ch_kind < CH_PASTE) { disk_eject(ch_kind); settings_save(); }
        else if (ext && k == 0x53 && ch_kind >= CH_HDD0) { hdd_eject(ch_kind - CH_HDD0); settings_save(); }
        if (dialog == 1) ch_remember();                          /* 2.7.5: 녹색 줄이 움직일 때마다 이 폴더의 자리로 */
        return 1;
    }
    if (dialog == 7) { keyed_key(k, ext); return 1; }           /* 2.6.0 단축키 바꾸기 */
    if (dialog == 8) { grow_key(k); return 1; }                 /* 2.7.0 USB 전체 용량 */
    if (dialog == 4) { slots_key(k, up, down, left, right, ext); return 1; }   /* 기기 구성 */
    if (dialog == 5) { states_key(k, up, down, ext); return 1; }               /* 상태 목록 */
    if (dialog == 6) { newdisk_key(k, up, down, left, right); return 1; }      /* 새 디스크 */
    if (dialog) {                                                /* 키 안내·정보: Esc/Enter 돌아가기 */
        if (k == 0x01 || enter) { dialog = 0; menu_redraw_full(); }
        return 1;
    }
    if (depth == 0) {
        if (left) bar_sel = (bar_sel + BAR_N - 1) % BAR_N;
        else if (right) bar_sel = (bar_sel + 1) % BAR_N;
        else if (down || enter) open_level(bar_menus[bar_sel]);
        else if (k == 0x01) menu_close();
        return 1;
    }
    const MenuItem *it = &open_menu[depth - 1]->items[open_sel[depth - 1]];
    if (pop_mode && depth == 1 && (left || k == 0x01)) { menu_close(); return 1; }   /* 2.4.3 팝업: 맨 위에서 ←·Esc = 닫기 */
    if (pop_mode && right && !(it->sub && item_state(it) > 0)) return 1;
    if (up) menu_move(-1);
    else if (down) menu_move(1);
    else if (left) {
        if (depth > 1) depth--;
        else { bar_sel = (bar_sel + BAR_N - 1) % BAR_N; depth = 0; open_level(bar_menus[bar_sel]); }
        menu_redraw_full();
    } else if (right) {
        if (it->sub && item_state(it) > 0) open_level(it->sub);
        else { bar_sel = (bar_sel + 1) % BAR_N; depth = 0; open_level(bar_menus[bar_sel]); menu_redraw_full(); }
    } else if (enter) {
        int st = it->label ? item_state(it) : 0;
        if (st == 0 || st == 3) return 1;
        if (it->sub) { open_level(it->sub); return 1; }
        if (!do_action(it->action)) menu_close();
        else if (dialog) { }                                     /* 창이 열림 */
    } else if (k == 0x01) { depth--; menu_redraw_full(); }
    else if (ext && k == 0x53) {                                 /* Del: 드라이브 줄에서 꺼내기 */
        if (drive_of_sub(it->sub) >= 0) disk_eject(drive_of_sub(it->sub));
        if (hdd_of_sub(it->sub) >= 0) hdd_eject(hdd_of_sub(it->sub));
        settings_save();
    }
    return 1;
}
