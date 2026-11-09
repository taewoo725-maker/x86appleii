/* 만든이: KimTaeWoo
 * 도와준이: Lee.J.H */
/*
 * uefi/main.c - X86APPLEII (Apple II 에뮬레이터) UEFI 플랫폼 (x86_64, \EFI\BOOT\BOOTX64.EFI)
 *
 * 펌웨어 서비스(부트 서비스)를 끝내지 않고 계속 쓴다:
 *   - 파일: Simple File System으로 모든 FAT 드라이브를 폴더 단위로 탐색, 고른 파일만 읽음
 *   - USB: 펌웨어 USB 스택 위에서 키보드 HID 보고를 직접 받음 (usbkbd.c)
 *   - 노트북 내장 키보드: 펌웨어 PS/2 드라이버를 떼어내고 8042를 직접 폴링
 *   - 화면: GOP 프레임 버퍼. 펌웨어 페이지 테이블에서 프레임 버퍼는 WC, 사운드 DMA는 UC로
 * 화면·메뉴·키 처리는 공통 프런트엔드(kernel/fe.c).
 */
#include "efi.h"
#include "../kernel/fe.h"
#include "../kernel/hda.h"
#include "usbkbd.h"
#include "usbpad.h"
#include "usbmouse.h"
#include "../kernel/hidmouse.h"
#include "../kernel/usbgrow.h"
#include "../kernel/fat.h"
#include <string.h>

static uint8_t *g_back;                    /* 화면 뒤 버퍼 (GOP Blt 갱신) */
static EFI_GRAPHICS_OUTPUT_PROTOCOL *g_gop;
static uint32_t g_w;
static uint32_t g_h;
static void plat_flush(void)
{
    if (g_back) g_gop->Blt(g_gop, g_back, 2, 0, 0, 0, 0, g_w, g_h, (UINTN)g_w * 4);
}
static EFI_SYSTEM_TABLE *ST;
static EFI_BOOT_SERVICES *BS;
static EFI_HANDLE boot_dev;

static inline void outb(uint16_t p, uint8_t v) { __asm__ volatile("outb %0, %1" : : "a"(v), "Nd"(p)); }
static inline uint8_t inb(uint16_t p) { uint8_t v; __asm__ volatile("inb %1, %0" : "=a"(v) : "Nd"(p)); return v; }
static inline uint64_t rdtsc(void) { uint32_t lo, hi; __asm__ volatile("rdtsc" : "=a"(lo), "=d"(hi)); return ((uint64_t)hi << 32) | lo; }
static inline uint64_t rdmsr(uint32_t msr) { uint32_t lo, hi; __asm__ volatile("rdmsr" : "=a"(lo), "=d"(hi) : "c"(msr)); return ((uint64_t)hi << 32) | lo; }
static inline void wrmsr(uint32_t msr, uint64_t v) { __asm__ volatile("wrmsr" : : "c"(msr), "a"((uint32_t)v), "d"((uint32_t)(v >> 32))); }

/* ------------------------------------------------------------------ */
/* 텍스트 출력 (그래픽 전 오류 표시)                                      */
/* ------------------------------------------------------------------ */
static void print(const char *s)
{
    CHAR16 buf[256];
    int k = 0;
    for (; *s && k < 254; s++) {
        if (*s == '\n') buf[k++] = '\r';
        buf[k++] = (CHAR16)(uint8_t)*s;
    }
    buf[k] = 0;
    ST->ConOut->OutputString(ST->ConOut, buf);
}

static void die(const char *msg, const char *path)
{
    print("X86APPLEII (UEFI): ");
    print(msg);
    if (path) { print(" "); print(path); }
    print("\nPress the power button to turn off.\n");
    for (;;) BS->Stall(1000000);
}

/* ------------------------------------------------------------------ */
/* 시간                                                                 */
/* ------------------------------------------------------------------ */
static uint64_t tsc_hz, tsc_per_ms;
static uint64_t ms_tsc0;                    /* 0.8.1: 밀리초 시계 기준 (TSC 주파수를 고쳐도 시계가 뒤로 가지 않게) */
static uint32_t ms_base;
static uint32_t plat_ms(void) { return ms_base + (uint32_t)((rdtsc() - ms_tsc0) / tsc_per_ms); }
static void tsc_set_hz(uint64_t hz)
{
    uint32_t m = plat_ms();
    ms_tsc0 = rdtsc(); ms_base = m;
    tsc_hz = hz; tsc_per_ms = hz / 1000; if (!tsc_per_ms) tsc_per_ms = 1;
}
uint32_t timer_ms(void) { return plat_ms(); }

void delay_ms(uint32_t ms)
{
    uint64_t end = rdtsc() + (uint64_t)ms * tsc_per_ms;
    while (rdtsc() < end) __asm__ volatile("pause");
}

/* ------------------------------------------------------------------ */
/* 문자열 변환: 경로는 UTF-8, UEFI는 UTF-16                              */
/* ------------------------------------------------------------------ */
static int utf16_to_utf8(const CHAR16 *s, char *d, int max)
{
    int k = 0;
    for (; *s; s++) {
        uint32_t c = *s;
        if (c < 0x80) { if (k + 1 >= max) break; d[k++] = (char)c; }
        else if (c < 0x800) { if (k + 2 >= max) break; d[k++] = (char)(0xC0 | (c >> 6)); d[k++] = (char)(0x80 | (c & 0x3F)); }
        else { if (k + 3 >= max) break; d[k++] = (char)(0xE0 | (c >> 12)); d[k++] = (char)(0x80 | ((c >> 6) & 0x3F)); d[k++] = (char)(0x80 | (c & 0x3F)); }
    }
    d[k] = 0;
    return k;
}

static void utf8_to_utf16(const char *s, CHAR16 *d, int max)
{
    int k = 0;
    const uint8_t *p = (const uint8_t *)s;
    while (*p && k < max - 1) {
        uint32_t c = *p++;
        if (c >= 0xE0 && p[0] && p[1]) { c = ((c & 0x0F) << 12) | ((uint32_t)(p[0] & 0x3F) << 6) | (p[1] & 0x3F); p += 2; }
        else if (c >= 0xC0 && p[0]) { c = ((c & 0x1F) << 6) | (p[0] & 0x3F); p += 1; }
        d[k++] = (CHAR16)c;
    }
    d[k] = 0;
}

/* 표시용: ASCII 아닌 글자는 '?' */
/* 표시 이름: UTF-16 → UTF-8 (한글 파일 이름도 Galmuri 글꼴로 보임) */
static void display_name(const CHAR16 *s, char *d, int max)
{
    int k = 0;
    for (; *s && k < max - 4; s++) {
        uint32_t c = *s;
        if (c < 0x20) c = '?';
        if (c < 0x80) d[k++] = (char)c;
        else if (c < 0x800) { d[k++] = (char)(0xC0 | (c >> 6)); d[k++] = (char)(0x80 | (c & 63)); }
        else { d[k++] = (char)(0xE0 | (c >> 12)); d[k++] = (char)(0x80 | ((c >> 6) & 63)); d[k++] = (char)(0x80 | (c & 63)); }
    }
    d[k] = 0;
}

static int lower(int c) { return (c >= 'A' && c <= 'Z') ? c + 32 : c; }

/* ------------------------------------------------------------------ */
/* 드라이브와 파일 (실행 중에도 펌웨어로 읽음)                            */
/* ------------------------------------------------------------------ */
#define MAX_VOLS 32
static EFI_HANDLE vols[MAX_VOLS];
static int nvols;

/* 볼륨에 설정 파일이 있는가 (시스템 USB 찾기) */
static int vol_is_system(EFI_HANDLE h)
{
    EFI_SIMPLE_FILE_SYSTEM_PROTOCOL *fs;
    EFI_FILE_PROTOCOL *root, *f;
    if (BS->HandleProtocol(h, &SIMPLE_FS_GUID, (void **)&fs) != EFI_SUCCESS) return 0;
    if (fs->OpenVolume(fs, &root) != EFI_SUCCESS) return 0;
    int ok = 0;
    static CHAR16 n1[] = { '\\', 'x', '8', '6', 'm', 's', 'x', '.', 'i', 'n', 'i', 0 };
    static CHAR16 n2[] = { '\\', 'm', 's', 'x', 'e', 'm', 'u', 'l', 'a', 't', 'o', 'r', '.', 'i', 'n', 'i', 0 };
    if (root->Open(root, &f, n1, EFI_FILE_MODE_READ, 0) == EFI_SUCCESS || root->Open(root, &f, n2, EFI_FILE_MODE_READ, 0) == EFI_SUCCESS) {
        f->Close(f);
        ok = 1;
    }
    root->Close(root);
    return ok;
}

static void refresh_volumes(void)
{
    EFI_HANDLE *hs = 0;
    UINTN n = 0;
    nvols = 0;
    if (BS->LocateHandleBuffer(ByProtocol, &SIMPLE_FS_GUID, 0, &n, &hs) != EFI_SUCCESS) return;
    int boot_found = 0;
    for (UINTN i = 0; i < n; i++) if (hs[i] == boot_dev) boot_found = 1;
    if (!boot_found)                                    /* 시스템 USB를 뽑았다 다시 꽂음: 설정 파일이 있는 볼륨 */
        for (UINTN i = 0; i < n; i++) if (vol_is_system(hs[i])) { boot_dev = hs[i]; break; }
    for (UINTN i = 0; i < n && nvols < MAX_VOLS; i++) if (hs[i] == boot_dev) vols[nvols++] = hs[i];   /* 시스템 USB 먼저 */
    for (UINTN i = 0; i < n && nvols < MAX_VOLS; i++) if (hs[i] != boot_dev) vols[nvols++] = hs[i];
    BS->FreePool(hs);
}

/* 새로 꽂은 USB 저장장치에 드라이버 연결 (USB 분류 08만: 키보드는 우리 드라이버가 쓰므로 건드리지 않음) */
static void connect_storage(void)
{
    EFI_HANDLE *hs = 0;
    UINTN n = 0;
    if (BS->LocateHandleBuffer(ByProtocol, &USB_IO_GUID, 0, &n, &hs) != EFI_SUCCESS) return;
    for (UINTN i = 0; i < n; i++) {
        EFI_USB_IO_PROTOCOL *io;
        EFI_USB_INTERFACE_DESCRIPTOR ifd;
        if (BS->HandleProtocol(hs[i], &USB_IO_GUID, (void **)&io) != EFI_SUCCESS) continue;
        if (io->UsbGetInterfaceDescriptor(io, &ifd) != EFI_SUCCESS) continue;
        if (ifd.InterfaceClass == 0x08) BS->ConnectController(hs[i], 0, 0, 1);
    }
    BS->FreePool(hs);
}

static void rescan_volumes(void)
{
    connect_storage();
    refresh_volumes();
}

static EFI_FILE_PROTOCOL *open_volume_once(int v)
{
    EFI_SIMPLE_FILE_SYSTEM_PROTOCOL *fs;
    EFI_FILE_PROTOCOL *root;
    if (v < 0 || v >= nvols) return 0;
    if (BS->HandleProtocol(vols[v], &SIMPLE_FS_GUID, (void **)&fs) != EFI_SUCCESS) return 0;
    if (fs->OpenVolume(fs, &root) != EFI_SUCCESS) return 0;
    return root;
}

/* 볼륨을 못 열면(장치가 빠졌거나 다시 꽂혀 핸들이 바뀜) 다시 찾고 한 번 더 */
static EFI_FILE_PROTOCOL *open_volume(int v)
{
    EFI_FILE_PROTOCOL *r = open_volume_once(v);
    if (!r) { rescan_volumes(); r = open_volume_once(v); }
    return r;
}

/* "N:" 또는 "N:\a\b" → 볼륨 번호, UTF-16 하위 경로("\a\b" 또는 "\") */
static int parse_path(const char *path, CHAR16 *sub, int max)
{
    int v = 0, i = 0;
    while (path[i] >= '0' && path[i] <= '9') v = v * 10 + (path[i++] - '0');
    if (!i || path[i] != ':') return -1;
    i++;
    if (!path[i]) { sub[0] = '\\'; sub[1] = 0; return v; }
    utf8_to_utf16(path + i, sub, max);
    return v;
}

static void fmt_size(char *d, uint64_t bytes)
{
    uint64_t v = bytes >> 30;
    const char *u = " GB";
    if (v == 0) { v = bytes >> 20; u = " MB"; }
    char num[24]; int n = 0;
    do { num[n++] = (char)('0' + v % 10); v /= 10; } while (v);
    int k = 0;
    while (n) d[k++] = num[--n];
    while (*u) d[k++] = *u++;
    d[k] = 0;
}

/* 탐색기에 보일 파일: Apple II 디스크·하드 디스크 이미지, 상태 파일, 텍스트 (X86APPLEII) */
static int is_rom_name(const CHAR16 *f)
{
    static const char *const ext[] = { "dsk", "do", "po", "nib", "woz", "hdv", "2mg", "a2s", "txt", "bas", 0 };
    int len = 0;
    while (f[len]) len++;
    int dot = len - 1;
    while (dot > 0 && f[dot] != '.') dot--;
    if (dot <= 0) return 0;
    for (int i = 0; ext[i]; i++) {
        const char *e = ext[i];
        int k = 0;
        while (e[k] && dot + 1 + k < len && lower(f[dot + 1 + k]) == e[k]) k++;
        if (!e[k] && dot + 1 + k == len) return 1;
    }
    return 0;
}

static int hidden_dir(const char *n)
{
    if (n[0] == '.' || n[0] == '$') return 1;                       /* ., .., $RECYCLE.BIN */
    const char *sys = "system volume information";
    int i = 0;
    while (sys[i] && lower(n[i]) == sys[i]) i++;
    return !sys[i] && !n[i];
}


static int list_all;                                            /* 3.0.2: 모든 파일 (디스크 파일 복사) */
static int plat_list(const char *path, FeDirEntry *out, int max)
{
    int n = 0;
    if (!path[0]) {                                                 /* 최상위: 드라이브 목록 (새 USB 확인) */
        rescan_volumes();
        for (int v = 0; v < nvols && n < max; v++) {
            EFI_FILE_PROTOCOL *r = open_volume(v);
            if (!r) continue;
            FeDirEntry *e = &out[n];
            memset(e, 0, sizeof *e);
            char label[40] = "", size[16] = "";
            uint8_t ib[512] __attribute__((aligned(8)));
            UINTN isz = sizeof ib;
            if (r->GetInfo(r, &FS_INFO_GUID, &isz, ib) == EFI_SUCCESS) {
                EFI_FILE_SYSTEM_INFO *fi = (EFI_FILE_SYSTEM_INFO *)ib;
                display_name(fi->VolumeLabel, label, 24);
                fmt_size(size, fi->VolumeSize);
            }
            r->Close(r);
            char *q = e->name;
            const char *t = "Drive ";
            while (*t) *q++ = *t++;
            if (v + 1 >= 10) *q++ = (char)('0' + (v + 1) / 10);
            *q++ = (char)('0' + (v + 1) % 10);
            *q++ = ' ';
            for (int i = 0; label[i] && q < e->name + 40; i++) *q++ = label[i];
            if (label[0]) *q++ = ' ';
            for (int i = 0; size[i] && q < e->name + 52; i++) *q++ = size[i];
            if (vols[v] == boot_dev) { t = " (boot)"; while (*t && q < e->name + 62) *q++ = *t++; }
            *q = 0;
            q = e->key;
            if (v >= 10) *q++ = (char)('0' + v / 10);
            *q++ = (char)('0' + v % 10);
            *q++ = ':';
            *q = 0;
            e->is_dir = 1;
            n++;
        }
        return n;
    }
    CHAR16 sub[512];
    int v = parse_path(path, sub, 512);
    EFI_FILE_PROTOCOL *r = open_volume(v), *dir;
    if (!r) return -1;
    if (r->Open(r, &dir, sub, EFI_FILE_MODE_READ, 0) != EFI_SUCCESS) { r->Close(r); return -1; }
    static uint8_t buf[2048] __attribute__((aligned(8)));
    for (;;) {
        UINTN sz = sizeof buf;
        if (dir->Read(dir, &sz, buf) != EFI_SUCCESS || sz == 0) break;
        EFI_FILE_INFO *fi = (EFI_FILE_INFO *)buf;
        int isdir = (fi->Attribute & EFI_FILE_DIRECTORY) != 0;
        if (n >= max) break;                                        /* 2.7.1: 먼저 확인 (전에는 out[max]에 써서 바로 뒤 변수 = 지금 폴더 경로를 덮었음) */
        FeDirEntry *e = &out[n];
        memset(e, 0, sizeof *e);
        display_name(fi->FileName, e->name, sizeof e->name);
        if (isdir ? hidden_dir(e->name) : !list_all && !is_rom_name(fi->FileName)) continue;
        utf16_to_utf8(fi->FileName, e->key, sizeof e->key);
        e->is_dir = (uint8_t)isdir;
        e->size = fi->FileSize > 0xFFFFFFFFu ? 0xFFFFFFFFu : (uint32_t)fi->FileSize;
        const EFI_TIME *ct = (const EFI_TIME *)fi->CreateTime;
        if (ct->Year >= 1980 && ct->Year < 2200 && ct->Month >= 1 && ct->Month <= 12) {
            e->year = ct->Year; e->mon = ct->Month; e->day = ct->Day; e->hour = ct->Hour; e->min = ct->Minute;
        }
        n++;
    }
    dir->Close(dir);
    r->Close(r);
    return n;
}
static int plat_list_all(const char *path, FeDirEntry *out, int max) { list_all = 1; int n = plat_list(path, out, max); list_all = 0; return n; }

static int plat_write(const char *path, const uint8_t *data, uint32_t len)
{
    CHAR16 sub[512];
    int v = parse_path(path, sub, 512);
    EFI_FILE_PROTOCOL *r = open_volume(v), *f;
    if (!r) return -1;
    if (r->Open(r, &f, sub, EFI_FILE_MODE_READ | EFI_FILE_MODE_WRITE, 0) != EFI_SUCCESS) { r->Close(r); return -1; }
    int rc = -1;
    uint8_t ib[1024] __attribute__((aligned(8)));
    UINTN isz = sizeof ib;
    if (f->GetInfo(f, &FILE_INFO_GUID, &isz, ib) == EFI_SUCCESS && f->SetPosition(f, 0) == EFI_SUCCESS) {
        UINTN n = len;
        EFI_FILE_INFO *fi = (EFI_FILE_INFO *)ib;
        if (f->Write(f, &n, (void *)data) == EFI_SUCCESS && n == len) {
            rc = 0;
            if (fi->FileSize > len) {                       /* 줄어든 파일: 크기 고치기 */
                fi->FileSize = len;
                if (f->SetInfo(f, &FILE_INFO_GUID, isz, fi) != EFI_SUCCESS) rc = -1;
            }
            if (f->Flush(f) != EFI_SUCCESS) rc = -1;
        }
    }
    f->Close(f);
    r->Close(r);
    return rc;
}

static int plat_create(const char *path, int is_dir)
{
    CHAR16 sub[512];
    int v = parse_path(path, sub, 512);
    EFI_FILE_PROTOCOL *r = open_volume(v), *f;
    if (!r) return -1;
    EFI_STATUS st = r->Open(r, &f, sub, EFI_FILE_MODE_READ | EFI_FILE_MODE_WRITE | EFI_FILE_MODE_CREATE, is_dir ? EFI_FILE_DIRECTORY : 0);
    if (st == EFI_SUCCESS) { f->Flush(f); f->Close(f); }
    r->Close(r);
    return st == EFI_SUCCESS ? 0 : -1;
}

/* 3.0.2: 파일 지우기 (디스크 파일 복사 창의 .dsk) */
static int plat_delete(const char *path)
{
    CHAR16 sub[512];
    int v = parse_path(path, sub, 512);
    EFI_FILE_PROTOCOL *r = open_volume(v), *f;
    if (!r) return -1;
    EFI_STATUS st = r->Open(r, &f, sub, EFI_FILE_MODE_READ | EFI_FILE_MODE_WRITE, 0);
    if (st == EFI_SUCCESS) st = f->Delete(f);
    r->Close(r);
    return st == EFI_SUCCESS ? 0 : -1;
}

/* 3.0.2: 큰 파일 만들기 — 앞부분을 쓰고 나머지는 0을 256 KiB씩 (진행 표시) */
static uint8_t zero_chunk[256 * 1024];
static int plat_make_file(const char *path, uint32_t size, const uint8_t *prefix, uint32_t plen, void (*progress)(int pct))
{
    CHAR16 sub[512];
    int v = parse_path(path, sub, 512);
    EFI_FILE_PROTOCOL *r = open_volume(v), *f;
    if (!r) return -1;
    if (r->Open(r, &f, sub, EFI_FILE_MODE_READ, 0) == EFI_SUCCESS) { f->Close(f); r->Close(r); return -1; }   /* 이미 있음 */
    if (r->Open(r, &f, sub, EFI_FILE_MODE_READ | EFI_FILE_MODE_WRITE | EFI_FILE_MODE_CREATE, 0) != EFI_SUCCESS) { r->Close(r); return -1; }
    int rc = 0;
    UINTN n = plen;
    if (plen && (f->Write(f, &n, (void *)prefix) != EFI_SUCCESS || n != plen)) rc = -1;
    uint32_t done = plen;
    while (!rc && done < size) {
        uint32_t k = size - done < sizeof zero_chunk ? size - done : (uint32_t)sizeof zero_chunk;
        n = k;
        if (f->Write(f, &n, zero_chunk) != EFI_SUCCESS || n != k) rc = -1;
        done += k;
        if (progress && (done & ((4u << 20) - 1)) < k) progress((int)((uint64_t)done * 100 / size));
    }
    if (f->Flush(f) != EFI_SUCCESS) rc = -1;
    f->Close(f);
    r->Close(r);
    if (progress) progress(100);
    return rc;
}

static int plat_read(const char *path, uint8_t *buf, uint32_t max, uint32_t *size)
{
    CHAR16 sub[512];
    int v = parse_path(path, sub, 512);
    EFI_FILE_PROTOCOL *r = open_volume(v), *f;
    if (!r) return -1;
    if (r->Open(r, &f, sub, EFI_FILE_MODE_READ, 0) != EFI_SUCCESS) { r->Close(r); return -1; }
    int rc = -1;
    uint8_t ib[1024] __attribute__((aligned(8)));
    UINTN isz = sizeof ib;
    if (f->GetInfo(f, &FILE_INFO_GUID, &isz, ib) == EFI_SUCCESS) {
        uint64_t fs = ((EFI_FILE_INFO *)ib)->FileSize;
        UINTN want = (UINTN)(fs < max ? fs : max);
        UINTN got = want;
        if (fs <= 0xFFFFFFFFu && f->Read(f, &got, buf) == EFI_SUCCESS && got == want) { *size = (uint32_t)fs; rc = 0; }
    }
    f->Close(f);
    r->Close(r);
    return rc;
}

/* ---- 하드 디스크 이미지 (2.8): 파일을 열어 두고 섹터 단위로 ---- */
#define HD_UNITS 2                                  /* 0.9: 하드 디스크 카드 1·2번 */
static EFI_FILE_PROTOCOL *hd_root[HD_UNITS], *hd_file[HD_UNITS];
static uint32_t hd_secs[HD_UNITS];
static int hd_dirty[HD_UNITS];

static void plat_hd_close(int u)
{
    if (u < 0 || u >= HD_UNITS) return;
    if (hd_file[u]) { if (hd_dirty[u]) hd_file[u]->Flush(hd_file[u]); hd_file[u]->Close(hd_file[u]); }
    if (hd_root[u]) hd_root[u]->Close(hd_root[u]);
    hd_file[u] = hd_root[u] = 0; hd_secs[u] = 0; hd_dirty[u] = 0;
}

static int plat_hd_open(int u, const char *path, uint32_t *sectors)
{
    if (u < 0 || u >= HD_UNITS) return -1;
    plat_hd_close(u);
    CHAR16 sub[512];
    int v = parse_path(path, sub, 512);
    EFI_FILE_PROTOCOL *r = open_volume(v), *f;
    if (!r) return -1;
    if (r->Open(r, &f, sub, EFI_FILE_MODE_READ | EFI_FILE_MODE_WRITE, 0) != EFI_SUCCESS) { r->Close(r); return -1; }
    uint8_t ib[1024] __attribute__((aligned(8)));
    UINTN isz = sizeof ib;
    if (f->GetInfo(f, &FILE_INFO_GUID, &isz, ib) != EFI_SUCCESS) { f->Close(f); r->Close(r); return -1; }
    uint64_t fs = ((EFI_FILE_INFO *)ib)->FileSize / 512;
    if (!fs || fs > 0xFFFFFFFFu) { f->Close(f); r->Close(r); return -1; }
    hd_root[u] = r; hd_file[u] = f; hd_secs[u] = (uint32_t)fs;
    *sectors = hd_secs[u];
    return 0;
}

static int plat_hd_read(int u, uint32_t lba, uint8_t *buf)
{
    if (u < 0 || u >= HD_UNITS || !hd_file[u] || lba >= hd_secs[u] || hd_file[u]->SetPosition(hd_file[u], (uint64_t)lba * 512) != EFI_SUCCESS) return -1;
    UINTN n = 512;
    return hd_file[u]->Read(hd_file[u], &n, buf) == EFI_SUCCESS && n == 512 ? 0 : -1;
}

static int plat_hd_write(int u, uint32_t lba, const uint8_t *buf)
{
    if (u < 0 || u >= HD_UNITS || !hd_file[u] || lba >= hd_secs[u] || hd_file[u]->SetPosition(hd_file[u], (uint64_t)lba * 512) != EFI_SUCCESS) return -1;
    UINTN n = 512;
    if (hd_file[u]->Write(hd_file[u], &n, (void *)buf) != EFI_SUCCESS || n != 512) return -1;
    hd_dirty[u] = 1;
    return 0;
}

static void plat_hd_flush(int u) { if (u >= 0 && u < HD_UNITS && hd_file[u] && hd_dirty[u]) { hd_file[u]->Flush(hd_file[u]); hd_dirty[u] = 0; } }

/* ------------------------------------------------------------------ */
/* USB 전체 용량 사용: 부팅 파티션의 부모 디스크 블록 장치                */
/* ------------------------------------------------------------------ */
static void put_line(char *d, const char *s);
static EFI_BLOCK_IO_PROTOCOL *boot_disk;
static uint8_t *bounce;                                     /* 64섹터, 4 KiB 정렬 */

static UINTN dp_size(EFI_DEVICE_PATH *dp)
{
    UINTN n = 0;
    for (int guard = 0; guard < 64; guard++) {
        uint16_t len = (uint16_t)(dp->Length[0] | (dp->Length[1] << 8));
        if (dp->Type == 0x7F && dp->SubType == 0xFF) return n;
        if (len < 4) return 0;
        n += len;
        dp = (EFI_DEVICE_PATH *)((uint8_t *)dp + len);
    }
    return 0;
}

static EFI_BLOCK_IO_PROTOCOL *find_boot_disk(void)
{
    EFI_DEVICE_PATH *pdp;
    if (BS->HandleProtocol(boot_dev, &DEVICE_PATH_GUID, (void **)&pdp) != EFI_SUCCESS) return 0;
    UINTN plen = dp_size(pdp);
    EFI_HANDLE *hs = 0;
    UINTN n = 0;
    if (BS->LocateHandleBuffer(ByProtocol, &BLOCK_IO_GUID, 0, &n, &hs) != EFI_SUCCESS) return 0;
    EFI_BLOCK_IO_PROTOCOL *found = 0;
    for (UINTN i = 0; i < n && !found; i++) {
        EFI_BLOCK_IO_PROTOCOL *b;
        EFI_DEVICE_PATH *dp;
        if (BS->HandleProtocol(hs[i], &BLOCK_IO_GUID, (void **)&b) != EFI_SUCCESS) continue;
        if (!b->Media || b->Media->LogicalPartition || !b->Media->MediaPresent || b->Media->BlockSize != 512) continue;
        if (BS->HandleProtocol(hs[i], &DEVICE_PATH_GUID, (void **)&dp) != EFI_SUCCESS) continue;
        UINTN dlen = dp_size(dp);
        if (dlen && dlen < plen && !memcmp(dp, pdp, dlen)) found = b;     /* 디스크 경로가 파티션 경로의 앞부분 */
    }
    BS->FreePool(hs);
    return found;
}

static int disk_rd(void *ctx, uint64_t lba, uint32_t count, uint8_t *buf)
{
    (void)ctx;
    if (boot_disk->ReadBlocks(boot_disk, boot_disk->Media->MediaId, lba, count * 512, bounce) != EFI_SUCCESS) return -1;
    memcpy(buf, bounce, count * 512);
    return 0;
}

static int disk_wr(void *ctx, uint64_t lba, uint32_t count, const uint8_t *buf)
{
    (void)ctx;
    memcpy(bounce, buf, count * 512);
    return boot_disk->WriteBlocks(boot_disk, boot_disk->Media->MediaId, lba, count * 512, bounce) == EFI_SUCCESS ? 0 : -1;
}

static int plat_grow_query(uint64_t *part, uint64_t *disk)
{
    if (!boot_disk || boot_disk->Media->ReadOnly) return -1;
    GrowIO io = { disk_rd, disk_wr, 0, boot_disk->Media->LastBlock + 1, 0, 0, 0 };
    uint64_t ps = usbgrow_part_sectors(&io);
    if (!ps) return -1;
    *part = ps * 512; *disk = io.disk_sectors * 512;
    return 0;
}

static int plat_grow_run(void (*progress)(int, const char *), char *err, int errlen)
{
    if (!boot_disk) return -1;
    EFI_PHYSICAL_ADDRESS mem = (64ull << 30) - 1;
    if (BS->AllocatePages(AllocateMaxAddress, EfiLoaderData, (80u << 20) / 4096, &mem) != EFI_SUCCESS) {
        put_line(err, "not enough memory"); (void)errlen; return -1;
    }
    GrowIO io = { disk_rd, disk_wr, 0, boot_disk->Media->LastBlock + 1, (uint8_t *)(uintptr_t)mem, 80u << 20, progress };
    int r = usbgrow_run(&io, err, errlen);
    boot_disk->FlushBlocks(boot_disk);
    return r;
}

/* ------------------------------------------------------------------ */
/* 메모리 형식: 펌웨어 페이지 테이블 항목을 고쳐 WC/UC 지정               */
/* PAT 항목 1 = WC (PWT), 항목 3 = UC (PCD|PWT)                         */
/* ------------------------------------------------------------------ */
#define ADDR_MASK 0x000FFFFFFFFFF000ull

static uint64_t *table_of(uint64_t e) { return (uint64_t *)(uintptr_t)(e & ADDR_MASK); }

/* attr: 0x08 = WC, 0x18 = UC. 성공한 페이지 수 반환 */
static int set_mem_type(uint64_t base, uint64_t size, uint64_t attr)
{
    uint64_t cr0, cr3, cr4;
    __asm__ volatile("mov %%cr0, %0" : "=r"(cr0));
    __asm__ volatile("mov %%cr3, %0" : "=r"(cr3));
    __asm__ volatile("mov %%cr4, %0" : "=r"(cr4));
    if (cr4 & (1ull << 12)) return 0;                               /* 5단계 페이징은 미지원 */
    __asm__ volatile("mov %0, %%cr0" : : "r"(cr0 & ~(1ull << 16)));  /* WP 끄기 (페이지 표가 읽기 전용일 수 있음) */
    int count = 0;
    uint64_t *pml4 = table_of(cr3);
    for (uint64_t a = base & ~0xFFFull; a < base + size; ) {
        uint64_t *e4 = &pml4[(a >> 39) & 511];
        if (!(*e4 & 1)) { a = (a | ((1ull << 39) - 1)) + 1; continue; }
        uint64_t *e3 = &table_of(*e4)[(a >> 30) & 511];
        if (!(*e3 & 1)) { a = (a | ((1ull << 30) - 1)) + 1; continue; }
        if (*e3 & 0x80) {                                           /* 1 GiB 페이지 → 2 MiB 페이지로 나눔 */
            EFI_PHYSICAL_ADDRESS pg = 0xFFFFFFFFu;
            if (BS->AllocatePages(AllocateMaxAddress, EfiLoaderData, 1, &pg) != EFI_SUCCESS) break;
            uint64_t *pd = (uint64_t *)(uintptr_t)pg, old = *e3;
            uint64_t gb = old & 0x000FFFFFC0000000ull, keep = old & (0x1FFull | (1ull << 12) | (1ull << 63));
            for (int i = 0; i < 512; i++) pd[i] = (gb + ((uint64_t)i << 21)) | keep;
            *e3 = (uint64_t)pg | (old & 0x7);
        }
        uint64_t *e2 = &table_of(*e3)[(a >> 21) & 511];
        if (!(*e2 & 1)) { a = (a | 0x1FFFFF) + 1; continue; }
        if (*e2 & 0x80) {                                           /* 2 MiB 페이지 */
            *e2 = (*e2 & ~(0x18ull | (1ull << 12))) | attr;
            a = (a | 0x1FFFFF) + 1;
        } else {                                                    /* 4 KiB 페이지 */
            uint64_t *e1 = &table_of(*e2)[(a >> 12) & 511];
            if (*e1 & 1) *e1 = (*e1 & ~(0x18ull | 0x80ull)) | attr;
            a += 0x1000;
        }
        count++;
    }
    __asm__ volatile("mov %0, %%cr0" : : "r"(cr0));
    __asm__ volatile("mov %0, %%cr3" : : "r"(cr3) : "memory");     /* TLB 비우기 */
    __asm__ volatile("wbinvd" ::: "memory");
    return count;
}

static int wc_ready;
static void pat_setup(void)
{
    uint64_t pat = rdmsr(0x277);
    pat = (pat & ~(0xFFull << 8)) | (0x01ull << 8);                 /* 항목 1 = WC */
    __asm__ volatile("wbinvd" ::: "memory");
    wrmsr(0x277, pat);
    wc_ready = 1;
}

void paging_set_uc(uintptr_t addr) { if (wc_ready && addr >= HDA_DMA_MIN) set_mem_type(addr, 1, 0x18); }

/* ------------------------------------------------------------------ */
/* 노트북 내장 키보드 (8042): 펌웨어 PS/2 드라이버를 떼고 직접 폴링        */
/* ------------------------------------------------------------------ */
static int have_8042, ps2_detached;

static void detach_ps2_driver(void)
{
    EFI_HANDLE *hs = 0;
    UINTN n = 0;
    if (BS->LocateHandleBuffer(ByProtocol, &TEXT_IN_GUID, 0, &n, &hs) != EFI_SUCCESS) return;
    for (UINTN i = 0; i < n; i++) {
        EFI_DEVICE_PATH *dp;
        if (BS->HandleProtocol(hs[i], &DEVICE_PATH_GUID, (void **)&dp) != EFI_SUCCESS) continue;
        for (int guard = 0; guard < 32 && !(dp->Type == 0x7F && dp->SubType == 0xFF); guard++) {
            uint16_t len = (uint16_t)(dp->Length[0] | (dp->Length[1] << 8));
            if (dp->Type == 2 && dp->SubType == 1 && len >= 12) {   /* ACPI 장치: PNP0303 / PNP030B */
                uint32_t hid;
                memcpy(&hid, (uint8_t *)dp + 4, 4);
                if (hid == 0x030341D0u || hid == 0x030B41D0u) {
                    if (BS->DisconnectController(hs[i], 0, 0) == EFI_SUCCESS) ps2_detached = 1;
                }
            }
            if (len < 4) break;
            dp = (EFI_DEVICE_PATH *)((uint8_t *)dp + len);
        }
    }
    BS->FreePool(hs);
}

#include "../kernel/ps2aux.inc"

/* 3.0: 펌웨어 PS/2 마우스(터치패드) 드라이버 떼기 — 8042를 직접 읽으므로 */
static const EFI_GUID SIMPLE_POINTER_GUID = { 0x31878c87, 0x0b75, 0x11d5, { 0x9a, 0x4f, 0x00, 0x90, 0x27, 0x3f, 0xc1, 0x4d } };
static void detach_ps2_mouse(void)
{
    EFI_HANDLE *hs = 0;
    UINTN n = 0;
    if (BS->LocateHandleBuffer(ByProtocol, &SIMPLE_POINTER_GUID, 0, &n, &hs) != EFI_SUCCESS) return;
    for (UINTN i = 0; i < n; i++) {
        EFI_DEVICE_PATH *dp;
        if (BS->HandleProtocol(hs[i], &DEVICE_PATH_GUID, (void **)&dp) != EFI_SUCCESS) continue;
        for (int guard = 0; guard < 32 && !(dp->Type == 0x7F && dp->SubType == 0xFF); guard++) {
            uint16_t len = (uint16_t)(dp->Length[0] | (dp->Length[1] << 8));
            if (dp->Type == 2 && dp->SubType == 1 && len >= 12) {   /* ACPI PNP0F03 / PNP0F13 (PS/2 마우스) */
                uint32_t hid;
                memcpy(&hid, (uint8_t *)dp + 4, 4);
                if (hid == 0x0F0341D0u || hid == 0x0F1341D0u) BS->DisconnectController(hs[i], 0, 0);
            }
            if (len < 4) break;
            dp = (EFI_DEVICE_PATH *)((uint8_t *)dp + len);
        }
    }
    BS->FreePool(hs);
}

/* 2.8.2 노트북 내장 키보드: 펌웨어 PS/2 드라이버를 떼면(DisconnectController) 키보드 인터페이스(명령 바이트 비트 4)나
 * 키보드 스캔(F5)이 꺼진 채로 남는 노트북이 있음 (Lenovo IdeaPad 310: 키가 하나도 안 들어옴). 인터페이스 켜기(AE),
 * 명령 바이트 비트 4 지우고 변환(비트 6) 켜기, 키보드에 스캔 켜기(F4). 결과는 진단 줄로. */
static int kbd_cb0 = -1, kbd_cb1 = -1, kbd_ack = -1;
static int kbc_read_kbd(void)                                       /* 키보드 쪽 바이트 하나 (보조 바이트는 마우스로) */
{
    for (int i = 0; i < 400000; i++) {
        uint8_t st = inb(0x64);
        if (st == 0xFF) return -1;
        if (!(st & 1)) { (void)inb(0x80); continue; }
        uint8_t v = inb(0x60);
        if (st & 0x20) { aux_byte(v); continue; }
        return v;
    }
    return -1;
}
static void kbd_enable(void)
{
    if (!have_8042) return;
    aux_wait_write(); outb(0x64, 0xAE);                             /* 키보드 인터페이스 켜기 */
    aux_wait_write(); outb(0x64, 0x20);                             /* 명령 바이트 읽기 */
    kbd_cb0 = kbc_read_kbd();
    if (kbd_cb0 >= 0) {
        kbd_cb1 = (kbd_cb0 & ~0x10) | 0x40;                         /* 키보드 클럭 켜기, 세트 1 변환 */
        aux_wait_write(); outb(0x64, 0x60);
        aux_wait_write(); outb(0x60, (uint8_t)kbd_cb1);
    }
    aux_wait_write(); outb(0x60, 0xF4);                             /* 키보드: 스캔 켜기 */
    kbd_ack = kbc_read_kbd();                                       /* FA = 받음 */
}

static void kbc_init(void)
{
    if (inb(0x64) == 0xFF) return;
    have_8042 = 1;
    for (int i = 0; i < 1000 && (inb(0x64) & 2); i++) delay_ms(0);
    outb(0x64, 0xA7);                                               /* 마우스 끄기 */
    for (int i = 0; i < 64 && (inb(0x64) & 1); i++) (void)inb(0x60);
    detach_ps2_mouse();
    ps2_mouse_init();                                               /* 3.0: PS/2 마우스·터치패드가 있으면 켬 */
    kbd_enable();                                                   /* 2.8.2: 펌웨어 드라이버를 뗀 뒤 꺼진 노트북 키보드를 다시 켬 */
}

static void kbc_poll(void)
{
    if (!have_8042) return;
    for (int i = 0; i < 64; i++) {
        uint8_t st = inb(0x64);
        if (st == 0xFF || !(st & 1)) break;
        uint8_t v = inb(0x60);
        if (st & 0x20) aux_byte(v);                                 /* 3.0: 마우스 묶음 */
        else fe_push_key(v);
    }
}

/* 3.0: USB 마우스 + PS/2 마우스를 합침 */
static int pm_usb = 1, pm_tp = 2;                                   /* 2.9.3 마우스 설정 (fe가 매 프레임 알려 줌) */
static void plat_mouse_use(int usb, int tp) { pm_usb = usb; pm_tp = tp; }
static int plat_mouse_read(int *dx, int *dy, int *dz, int *buttons, char *name, int max)
{
    int ux, uy, uz, ub, px = 0, py = 0, pz = 0, pb = 0;
    char un[24] = "";
    int nu = mouse_usb_read(&ux, &uy, &uz, &ub, un, sizeof un);      /* 쓰지 않아도 읽어서 버림 (쌓이지 않게) */
    int np = have_8042 ? ps2_mouse_take(&px, &py, &pz, &pb, 0, 0) : 0;
    if (!pm_usb) { nu = 0; ux = uy = uz = ub = 0; un[0] = 0; }
    static uint32_t usb_active_ms; static int usb_active;               /* 2.9.6: USB 마우스가 실제로 움직인 때 (키보드 수신기의 마우스 기능은 꽂혀만 있음) */
    if (nu && (ux || uy || uz || ub)) { usb_active = 1; usb_active_ms = plat_ms(); }
    int usb_recent = usb_active && plat_ms() - usb_active_ms < 10000;
    if (!(pm_tp == 1 || (pm_tp == 2 && !usb_recent))) { np = 0; px = py = pz = pb = 0; }   /* 터치패드: 켬, 또는 자동이면 USB 마우스를 10초 안에 움직이지 않았을 때 */
    *dx = ux + px; *dy = uy + py; *dz = uz + pz; *buttons = ub | pb;
    if (name && max > 0) {
        int n = 0;
        const char *t = un;
        while (*t && n < max - 1) name[n++] = *t++;
        if (np) { t = n ? " + PS/2" : "PS/2 mouse"; while (*t && n < max - 1) name[n++] = *t++; }
        name[n] = 0;
    }
    return nu + np;
}

/* ------------------------------------------------------------------ */
/* 기타                                                                 */
/* ------------------------------------------------------------------ */
/* PC 시계 (2.14): 펌웨어 GetTime */
static int efi_now(int t[6])
{
    EFI_TIME tm;
    EFI_STATUS (*get)(EFI_TIME *, void *) = (EFI_STATUS (*)(EFI_TIME *, void *))ST->RuntimeServices->GetTime;
    if (!get || get(&tm, 0) != EFI_SUCCESS || tm.Year < 1980 || !tm.Month || tm.Month > 12) return -1;
    t[0] = tm.Year; t[1] = tm.Month; t[2] = tm.Day; t[3] = tm.Hour; t[4] = tm.Minute; t[5] = tm.Second;
    return 0;
}

/* 0.8.1 TSC 주파수 바로잡기: 켤 때 BS->Stall(0.1초)로 잰 값은 펌웨어에 따라 몇 % 틀릴 수 있다 (그러면 기계가 빠르거나 느림).
 * 켠 뒤 5분 동안 펌웨어 시계(GetTime, 초 단위)의 초가 바뀌는 순간을 잡아 TSC 수를 세고, 10초 이상 모이면
 * 0.3% 넘게 다를 때 그 값을 쓴다 (초 경계를 프레임 하나 안에서 잡으므로 10초에 ±0.2%, 길어질수록 정확). */
static int rtc_last = -1, rtc_s0 = -1, rtc_done;
static uint64_t rtc_t0;
static void tsc_rtc_tick(void)
{
    if (rtc_done) return;
    EFI_TIME tm;
    EFI_STATUS (*get)(EFI_TIME *, void *) = (EFI_STATUS (*)(EFI_TIME *, void *))ST->RuntimeServices->GetTime;
    uint64_t g0 = rdtsc();
    if (!get || get(&tm, 0) != EFI_SUCCESS) { rtc_done = 1; return; }
    uint64_t now = rdtsc();
    static int slow;
    if (now - g0 > tsc_hz / 500 && ++slow >= 3) { rtc_done = 1; return; }   /* 2.7.6: GetTime이 2 ms 넘게 걸리는 펌웨어(RTC 기다림)면 그만 — 프레임마다 멈칫하던 것 */
    int sec = tm.Hour * 3600 + tm.Minute * 60 + tm.Second;
    if (sec == rtc_last) return;
    int first = rtc_last < 0;
    rtc_last = sec;
    if (first) return;                                          /* 첫 값은 초 중간일 수 있음 → 다음 바뀜부터 */
    if (rtc_s0 < 0) { rtc_s0 = sec; rtc_t0 = now; return; }
    int el = sec - rtc_s0;
    if (el < 0) el += 86400;
    if (el < 10) return;
    uint64_t est = (now - rtc_t0) / (uint64_t)el;
    if (est > tsc_hz / 2 && est < tsc_hz * 2) {
        uint64_t d = est > tsc_hz ? est - tsc_hz : tsc_hz - est;
        if (d * 1000 > tsc_hz * 3) tsc_set_hz(est);
    }
    if (el >= 300) rtc_done = 1;
}

static void plat_reboot(void)
{
    hda_silence();                                  /* 2.9.0 (X86MSX 3.8.1): 다시 켜지는 동안 마지막 소리가 남지 않게 */
    ST->RuntimeServices->ResetSystem(0, EFI_SUCCESS, 0, 0);
    outb(0xCF9, 0x02);
    outb(0xCF9, 0x06);
    for (;;) __asm__ volatile("hlt");
}

static void plat_audio(const int16_t *s, int n, int volume, int mute) { hda_write(s, n, volume, mute); }
static int plat_audio_select(int pref, char *status, int len) { return hda_select(pref, status, len); }

static void plat_poweroff(void)
{
    ST->RuntimeServices->ResetSystem(2, EFI_SUCCESS, 0, 0);        /* EfiResetShutdown */
    plat_reboot();
}

static char info_screen[48], info_snd[24], info_wc[24];
/* 2.9.7 마우스 끊김 진단: 주 루프 각 부분이 가장 오래 걸린 ms (켜고 5초 뒤부터) */
static uint32_t lp_max[6], lp_long;
uint32_t ms_start;                                  /* usbmouse.c 끊김 기록 시각의 기준 */                 /* 0 키보드(8042) 1 USB 키보드 2 게임패드 3 마우스 4 fe_frame 5 화면 Blt */

static void put_line(char *d, const char *s) { int i = 0; for (; s[i] && i < 63; i++) d[i] = s[i]; d[i] = 0; }

static int plat_info(char (*lines)[64], int max)
{
    int n = 0;
    if (n < max) put_line(lines[n++], "boot mode: UEFI, 64-bit (firmware services kept)");
    if (n < max) put_line(lines[n++], info_screen);
    if (n < max) put_line(lines[n++], !have_8042 ? "8042 keyboard controller: not present"
                                    : ps2_detached ? "8042 keyboard: present, firmware driver detached"
                                                   : "8042 keyboard: present (polled)");
    if (have_8042 && n < max) {                                     /* 2.8.2 키보드 다시 켜기 결과 */
        static const char hx[] = "0123456789ABCDEF";
        char t[64] = "8042 cmd xx -> xx, kbd F4 ack xx, status xx";
        int v[4] = { kbd_cb0, kbd_cb1, kbd_ack, inb(0x64) }, at[4] = { 9, 15, 30, 41 };
        for (int k = 0; k < 4; k++) { if (v[k] < 0) { t[at[k]] = '-'; t[at[k] + 1] = '-'; } else { t[at[k]] = hx[(v[k] >> 4) & 15]; t[at[k] + 1] = hx[v[k] & 15]; } }
        put_line(lines[n++], t);
    }
    n += hda_info(lines + n, max - n);
    if (n < max) put_line(lines[n++], "");
    n += kbd_usb_info(lines + n, max - n);
    n += pad_usb_info(lines + n, max - n);
    n += mouse_usb_info(lines + n, max - n);
    if (n < max) {
        static const char *nm[6] = { "ps2kbd ", "usbkbd ", "pad ", "mouse ", "frame ", "blt " };
        char t[64]; int k = 0;
        const char *h = "loop max ms: ";
        while (*h) t[k++] = *h++;
        for (int i = 0; i < 6; i++) {
            for (const char *c = nm[i]; *c; c++) t[k++] = *c;
            char b[8]; int j = 0; uint32_t v = lp_max[i] > 99999 ? 99999 : lp_max[i];
            do { b[j++] = (char)('0' + v % 10); v /= 10; } while (v);
            while (j) t[k++] = b[--j];
            if (i < 5) t[k++] = ' ';
        }
        t[k] = 0;
        put_line(lines[n++], t);
        char u[64] = "frames over 100 ms: "; k = 20;
        { char b[8]; int j = 0; uint32_t v = lp_long; do { b[j++] = (char)('0' + v % 10); v /= 10; } while (v && j < 7); while (j) u[k++] = b[--j]; u[k] = 0; }
        put_line(lines[n++], u);
    }
    if (n < max) put_line(lines[n++], ps2_ok ? (ps2m.size == 4 ? "PS/2 mouse: on (wheel)" : "PS/2 mouse: on") : "PS/2 mouse: none");
    return n;
}

/* ------------------------------------------------------------------ */
/* 진입점                                                               */
/* ------------------------------------------------------------------ */
EFI_STATUS efi_main(EFI_HANDLE image, EFI_SYSTEM_TABLE *st)
{
    ST = st;
    BS = st->BootServices;
    BS->SetWatchdogTimer(0, 0, 0, 0);
    st->ConOut->ClearScreen(st->ConOut);
    print("X86APPLEII (UEFI) starting...\n");

    uint64_t t0 = rdtsc();
    BS->Stall(200000);                                          /* 0.8.1: 0.1 → 0.2초 */
    tsc_per_ms = 1;
    tsc_set_hz((rdtsc() - t0) * 5);

    EFI_LOADED_IMAGE_PROTOCOL *li;
    if (BS->HandleProtocol(image, &LOADED_IMAGE_GUID, (void **)&li) != EFI_SUCCESS) die("no loaded image protocol", 0);
    boot_dev = li->DeviceHandle;

    /* 모든 장치 연결 (다른 디스크와 USB도 보이게) */
    EFI_HANDLE *all = 0;
    UINTN nall = 0;
    if (BS->LocateHandleBuffer(AllHandles, 0, 0, &nall, &all) == EFI_SUCCESS) {
        for (UINTN i = 0; i < nall; i++) BS->ConnectController(all[i], 0, 0, 1);
        BS->FreePool(all);
    }
    refresh_volumes();
    if (!nvols || vols[0] != boot_dev) die("boot volume not found", 0);


    /* 사운드 DMA: 4 GiB 아래 2 MiB 정렬 */
    EFI_PHYSICAL_ADDRESS dr = 0xFFFFFFFFu;
    if (BS->AllocatePages(AllocateMaxAddress, EfiLoaderData, 1024, &dr) != EFI_SUCCESS) die("cannot allocate DMA memory", 0);
    uintptr_t dma = ((uintptr_t)dr + 0x1FFFFF) & ~(uintptr_t)0x1FFFFF;
    memset((void *)dma, 0, 0x10000);

    /* GOP */
    EFI_GRAPHICS_OUTPUT_PROTOCOL *gop;
    if (BS->LocateProtocol(&GOP_GUID, 0, (void **)&gop) != EFI_SUCCESS) die("no graphics output (GOP)", 0);
    uint32_t best = gop->Mode->Mode, best_area = 0;
    for (uint32_t i = 0; i < gop->Mode->MaxMode; i++) {
        EFI_GRAPHICS_OUTPUT_MODE_INFORMATION *info;
        UINTN isz;
        if (gop->QueryMode(gop, i, &isz, &info) != EFI_SUCCESS) continue;
        if (info->PixelFormat > PixelBlueGreenRedReserved8BitPerColor) continue;
        uint32_t w = info->HorizontalResolution, h = info->VerticalResolution;
        if (w > 1920 || h > 1200 || w < 640 || h < 480) continue;
        if (w * h > best_area) { best_area = w * h; best = i; }
    }
    if (best != gop->Mode->Mode) gop->SetMode(gop, best);
    EFI_GRAPHICS_OUTPUT_MODE_INFORMATION *gi = gop->Mode->Info;
    FeDisplay d;
    memset(&d, 0, sizeof d);
    d.fb = (uint8_t *)(uintptr_t)gop->Mode->FrameBufferBase;
    d.w = gi->HorizontalResolution;
    d.h = gi->VerticalResolution;
    d.pitch = gi->PixelsPerScanLine * 4;
    {   /* 뒤 버퍼에 그리고 바뀐 줄만 GOP Blt로 화면에 (일부 AMD 펌웨어에서 직접 쓰면 줄이 지나가는 현상 방지) */
        EFI_PHYSICAL_ADDRESS bb = 0;
        UINTN bytes = (UINTN)d.w * 4 * d.h, pages = (bytes + 4095) / 4096;
        if (gop->Blt && BS->AllocatePages(AllocateAnyPages, EfiLoaderData, pages, &bb) == EFI_SUCCESS && bb) {
            g_back = (uint8_t *)(uintptr_t)bb;
            memset(g_back, 0, bytes);
            d.fb = g_back;
            d.pitch = d.w * 4;
            g_gop = gop;
            g_w = d.w;
            g_h = d.h;
        }
    }
    d.bpp = 4;
    d.bgr = gi->PixelFormat == PixelBlueGreenRedReserved8BitPerColor;
    uint32_t s = d.w / 280 < d.h / 192 ? d.w / 280 : d.h / 192;
    if (s < 1) s = 1;
    d.scale_x = d.scale_y = s;
    {   /* EDID에서 화면 세로 실제 크기(mm): 상세 타이밍 블록, 없으면 기본 블록의 cm */
        static EFI_GUID EDID_ACTIVE_GUID = { 0xbd8c1056, 0x9f36, 0x44ec, { 0x92, 0xa8, 0xa6, 0x33, 0x7f, 0x81, 0x79, 0x86 } };
        struct { uint32_t size; uint8_t *edid; } *ed = 0;
        if (BS->LocateProtocol(&EDID_ACTIVE_GUID, 0, (void **)&ed) == EFI_SUCCESS && ed && ed->edid && ed->size >= 128) {
            const uint8_t *e = ed->edid;
            uint32_t mm = (uint32_t)e[0x36 + 13] | ((uint32_t)(e[0x36 + 14] & 0x0F) << 8);
            if (!mm || mm > 2000) mm = (uint32_t)e[0x16] * 10;
            if (mm >= 80 && mm <= 2000) d.mm_h = mm;
        }
    }

    /* 메모리 형식: 프레임 버퍼 WC, 사운드 DMA UC */
    pat_setup();
    int wcn = set_mem_type(gop->Mode->FrameBufferBase, gop->Mode->FrameBufferSize, 0x08);
    put_line(info_wc, wcn ? "WC: on (PAT)" : "WC: off");
    set_mem_type(dma, 0x200000, 0x18);

    boot_disk = find_boot_disk();
    {
        EFI_PHYSICAL_ADDRESS bb = 0xFFFFFFFFu;
        if (BS->AllocatePages(AllocateMaxAddress, EfiLoaderData, 8, &bb) == EFI_SUCCESS) bounce = (uint8_t *)(uintptr_t)bb;
        else boot_disk = 0;
    }
    EFI_PHYSICAL_ADDRESS scr = 0xFFFFFFFFu;               /* 상태 저장·디스크 이미지 작업 메모리 16 MiB */
    if (BS->AllocatePages(AllocateMaxAddress, EfiLoaderData, (16u << 20) / 4096, &scr) != EFI_SUCCESS) scr = 0;
    FePlatform p = { .ms = plat_ms, .mouse_use = plat_mouse_use, .hp_state = hda_headphone, .reboot = plat_reboot, .poweroff = plat_poweroff, .audio = plat_audio, .audio_select = plat_audio_select, .flush = plat_flush,
                     .info = plat_info, .sound_diag = hda_sound_diag, .pad_read = pad_usb_read, .mouse_read = plat_mouse_read, .make_file = plat_make_file, .now = efi_now, .list_dir = plat_list, .list_dir_all = plat_list_all, .read_file = plat_read, .write_file = plat_write, .create = plat_create, .delete_file = plat_delete,
                     .scratch = (uint8_t *)(uintptr_t)scr, .scratch_size = scr ? 16u << 20 : 0,
                     .hd_open = plat_hd_open, .hd_close = plat_hd_close, .hd_read = plat_hd_read, .hd_write = plat_hd_write, .hd_flush = plat_hd_flush,
                     .grow_query = boot_disk ? plat_grow_query : 0, .grow_run = boot_disk ? plat_grow_run : 0 };
    fe_init(&d, &p);
    {
        char *q = info_screen;
        const char *t = "screen ";
        while (*t) *q++ = *t++;
        uint32_t v[3] = { d.w, d.h, d.scale_x };
        for (int k = 0; k < 3; k++) {
            char num[8]; int nn = 0; uint32_t x = v[k];
            do { num[nn++] = (char)('0' + x % 10); x /= 10; } while (x);
            while (nn) *q++ = num[--nn];
            if (k == 0) *q++ = 'x';
            if (k == 1) { t = " scale x"; while (*t) *q++ = *t++; }
        }
        *q = 0;
    }

    /* 키보드: 펌웨어 PS/2·USB 키보드 드라이버를 떼고 직접 받음 */
    detach_ps2_driver();
    kbc_init();
    int nk = kbd_usb_init(BS);
    pad_usb_init(BS);
    mouse_usb_init(BS);
    char usb_line[24] = "usb: kbd 0", snd[24];
    usb_line[9] = (char)('0' + nk);
    hda_init(snd, sizeof snd, dma);
    put_line(info_snd, snd);
    fe_set_status_text(info_wc, snd);
    fe_start();
    fe_set_usb_text(usb_line);

    uint64_t frame_tsc = tsc_hz * fe_frame_ns() / 1000000000ull;
    uint64_t target = rdtsc(), sec_start = target, busy = 0;
    int frames = 0, last_nk = nk;
    ms_start = plat_ms();
    for (;;) {
        uint64_t f0 = rdtsc();
        uint32_t lt[7];
        lt[0] = plat_ms();
        kbc_poll();       lt[1] = plat_ms();
        kbd_usb_poll();   lt[2] = plat_ms();
        pad_usb_poll();   lt[3] = plat_ms();
        mouse_usb_poll(); lt[4] = plat_ms();
        fe_frame();       lt[5] = plat_ms();
        if (g_back) {                                   /* 바뀐 줄만 화면으로 */
            uint32_t y0, y1;
            fe_take_dirty(&y0, &y1);
            if (y1 > y0) g_gop->Blt(g_gop, g_back, 2, 0, y0, 0, y0, g_w, y1 - y0, (UINTN)g_w * 4);
        }
        lt[6] = plat_ms();
        if (lt[0] - ms_start > 5000) {                  /* 2.9.7 마우스 끊김 진단 */
            for (int i = 0; i < 6; i++) if (lt[i + 1] - lt[i] > lp_max[i]) lp_max[i] = lt[i + 1] - lt[i];
            if (lt[6] - lt[0] > 100) lp_long++;
        }
        busy += rdtsc() - f0;
        frames++;
        int sp = fe_speed_pct();                    /* 속도 %, 0 = 최대 속도 */
        if (sp == 0) target = rdtsc();
        else {
            frame_tsc = tsc_hz * fe_frame_ns() / 1000000000ull;
            target += frame_tsc * 100 / (uint64_t)sp;
            while (rdtsc() < target) {
                kbc_poll();
                kbd_usb_poll();
                __asm__ volatile("pause");
            }
        }
        tsc_rtc_tick();
        uint64_t now = rdtsc();
        if (now > target + frame_tsc * 4) target = now;
        if (now - sec_start >= tsc_hz) {
            uint64_t el = now - sec_start;
            fe_set_speed((int)((uint64_t)frames * fe_frame_ns() / 10000ull * tsc_hz / (el * 1000ull)), (int)(busy * 100 / el));
            sec_start = now; busy = 0; frames = 0;
            nk = kbd_usb_count();
            if (nk != last_nk) { usb_line[9] = (char)('0' + nk); fe_set_usb_text(usb_line); last_nk = nk; }
        }
    }
}
