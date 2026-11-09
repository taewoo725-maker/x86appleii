/* 만든이: KimTaeWoo
 * 도와준이: Lee.J.H */
/*
 * usbmouse.c - USB 마우스 (3.0, UEFI USB I/O 프로토콜 위)
 *
 * 키보드·게임패드처럼 펌웨어 USB 스택(허브 포함)은 그대로 쓰고, HID 마우스 인터페이스
 * (부트 마우스 03/01/02, 또는 보고 디스크립터에 Generic Desktop/Mouse 모음이 있는 03/00/00 — 무선 수신기)를 찾아
 * 펌웨어 마우스 드라이버를 떼고 인터럽트 IN 보고를 직접 받는다. 보고 디스크립터를 읽을 수 있으면 보고 프로토콜
 * (휠 포함), 아니면 부트 프로토콜. 해석은 kernel/hidmouse.c. 콜백은 이동량을 쌓기만 한다.
 * 뽑고 꽂기: 2초마다 USB 핸들 구성이 바뀌었을 때만 다시 찾는다 (2.16 방식).
 */
#include "efi.h"
#include "usbmouse.h"
#include "../kernel/hidmouse.h"
#include <string.h>

uint32_t timer_ms(void);
extern uint32_t ms_start;                           /* main.c: 주 루프 시작 시각 */
static EFI_BOOT_SERVICES *BS;

#define MAX_MOUSE 4
typedef struct {
    int used;
    EFI_HANDLE handle;
    EFI_USB_IO_PROTOCOL *io;
    uint8_t ep, iface;
    UINTN interval, len;
    HidMouse hm;
    volatile int dx, dy, dz, btn, error;
    volatile uint32_t reports;
    volatile uint32_t last_t, avg;                      /* 2.9.7 끊김 진단: 마지막 움직임 보고 시각, 평균 이동량 x16 */
} Mouse;
static Mouse mice[MAX_MOUSE];
static uint32_t last_scan;
static UINTN last_n;
static uintptr_t last_sig;
#define MAX_SKIP 32
static EFI_HANDLE skip[MAX_SKIP];
static int nskip;
static uint8_t desc[1024];
/* 2.9.7 마우스 끊김 진단 (콜백 = 펌웨어 타이머에서 잼).
 * 움직이던 보고 사이가 100 ms~3초 비었을 때, 다시 온 보고의 이동량이 평소보다 크면 "튐"
 * (마우스는 계속 움직였는데 보고가 안 들어옴 = 무선·수신기·펌웨어 USB 쪽),
 * 작으면 "쉼" (손을 멈췄다 다시 움직임 = 정상). 에뮬 프레임이 멈춘 것과는 따로 센다. */
static volatile uint32_t g_jump, g_pause, g_jump_max, g_err;
#define GLOG 6
static volatile struct { uint32_t t, gap; uint16_t mag, avg; uint8_t jump; } glog[GLOG];
static volatile int glog_n;
/* 3.0.2 진단: 본 HID 인터페이스 (무선 수신기가 보이는지 확인용) */
#define MAX_SEEN 12
static struct { uint16_t vid, pid; uint8_t iface, sub, proto, result; } seen[MAX_SEEN];   /* result 0 키보드, 1 마우스, 2 마우스 아님 */
static int nseen;
static void seen_add(EFI_USB_IO_PROTOCOL *io, const EFI_USB_INTERFACE_DESCRIPTOR *ifd, int result)
{
    EFI_USB_DEVICE_DESCRIPTOR dd;
    memset(&dd, 0, sizeof dd);
    if (io->UsbGetDeviceDescriptor) io->UsbGetDeviceDescriptor(io, &dd);
    for (int i = 0; i < nseen; i++)
        if (seen[i].vid == dd.IdVendor && seen[i].pid == dd.IdProduct && seen[i].iface == ifd->InterfaceNumber && seen[i].proto == ifd->InterfaceProtocol) { seen[i].result = (uint8_t)result; return; }
    if (nseen >= MAX_SEEN) return;
    seen[nseen].vid = dd.IdVendor; seen[nseen].pid = dd.IdProduct; seen[nseen].iface = ifd->InterfaceNumber;
    seen[nseen].sub = ifd->InterfaceSubClass; seen[nseen].proto = ifd->InterfaceProtocol; seen[nseen].result = (uint8_t)result;
    nseen++;
}

static EFI_STATUS callback(void *data, UINTN len, void *ctx, uint32_t status)
{
    Mouse *m = ctx;
    if (status) { m->error = 1; g_err++; return EFI_SUCCESS; }
    if (!data || !len) return EFI_SUCCESS;
    int dx, dy, dz, b;
    if (!hidmouse_decode(&m->hm, data, (int)len, &dx, &dy, &dz, &b)) {
        m->dx += dx; m->dy += dy; m->dz += dz; m->btn = b; m->reports++;
        if (dx || dy) {
            uint32_t t = timer_ms(), mag = (uint32_t)((dx < 0 ? -dx : dx) + (dy < 0 ? -dy : dy));
            if (m->last_t) {
                uint32_t gap = t - m->last_t, av = m->avg / 16;
                if (gap >= 100 && gap < 3000) {
                    int jump = mag >= av * 4 + 12;
                    if (jump) { g_jump++; if (gap > g_jump_max) g_jump_max = gap; } else g_pause++;
                    int k = glog_n % GLOG;
                    glog[k].t = t; glog[k].gap = gap; glog[k].mag = (uint16_t)(mag > 65535 ? 65535 : mag); glog[k].avg = (uint16_t)av; glog[k].jump = (uint8_t)jump;
                    glog_n++;
                }
                else if (gap < 100) m->avg = m->avg - m->avg / 16 + mag;   /* 이어서 움직일 때만 평균 */
            }
            m->last_t = t;
        }
    }
    return EFI_SUCCESS;
}

static int start_mouse(EFI_HANDLE h, EFI_USB_IO_PROTOCOL *io, const EFI_USB_INTERFACE_DESCRIPTOR *ifd)
{
    Mouse *m = 0;
    for (int i = 0; i < MAX_MOUSE; i++) if (!mice[i].used) { m = &mice[i]; break; }
    if (!m) return -1;
    uint32_t st;
    HidMouse hm;
    int parsed = 0;
    memset(desc, 0, sizeof desc);
    EFI_USB_DEVICE_REQUEST rq = { 0x81, 6, 0x2200, ifd->InterfaceNumber, (uint16_t)sizeof desc };   /* 보고 디스크립터 */
    if (io->UsbControlTransfer(io, &rq, EfiUsbDataIn, 1000, desc, sizeof desc, &st) == EFI_SUCCESS) {
        int n = (int)sizeof desc;
        while (n > 0 && !desc[n - 1]) n--;
        parsed = !hidmouse_parse(&hm, desc, n);
    }
    int bootm = ifd->InterfaceSubClass == 1 && ifd->InterfaceProtocol == 2;
    if (!parsed && !bootm) return -1;                   /* 마우스가 아님 */
    uint8_t ep = 0;
    UINTN interval = 8, mps = 8;
    for (uint8_t i = 0; i < ifd->NumEndpoints; i++) {
        EFI_USB_ENDPOINT_DESCRIPTOR epd;
        if (io->UsbGetEndpointDescriptor(io, i, &epd) != EFI_SUCCESS) continue;
        if ((epd.EndpointAddress & 0x80) && (epd.Attributes & 3) == 3) {
            ep = epd.EndpointAddress;
            interval = epd.Interval ? epd.Interval : 8;
            if (interval > 32) interval = 8;
            mps = epd.MaxPacketSize & 0x7FF;
            if (!mps || mps > 64) mps = 64;
            break;
        }
    }
    if (!ep) return -1;
    BS->DisconnectController(h, 0, 0);                  /* 펌웨어 마우스 드라이버 떼어내기 */
    if (!parsed) hidmouse_boot(&hm);
    if (bootm) {                                        /* 부트 마우스: 보고(1)·부트(0) 프로토콜 정하기 */
        EFI_USB_DEVICE_REQUEST pr = { 0x21, 0x0B, (uint16_t)(parsed ? 1 : 0), ifd->InterfaceNumber, 0 };
        io->UsbControlTransfer(io, &pr, EfiUsbNoData, 1000, 0, 0, &st);
    }
    EFI_USB_DEVICE_REQUEST idle = { 0x21, 0x0A, 0, ifd->InterfaceNumber, 0 };   /* SET_IDLE(0) */
    io->UsbControlTransfer(io, &idle, EfiUsbNoData, 1000, 0, 0, &st);
    memset(m, 0, sizeof *m);
    m->handle = h; m->io = io; m->ep = ep; m->iface = ifd->InterfaceNumber; m->interval = interval; m->len = mps; m->hm = hm;
    if (io->UsbAsyncInterruptTransfer(io, ep, 1, interval, mps, callback, m) != EFI_SUCCESS) {
        BS->ConnectController(h, 0, 0, 1);
        return -1;
    }
    m->used = 1;
    return 0;
}

static void scan(void)
{
    EFI_HANDLE *hs = 0;
    UINTN n = 0;
    if (BS->LocateHandleBuffer(ByProtocol, &USB_IO_GUID, 0, &n, &hs) != EFI_SUCCESS) n = 0;
    uintptr_t sig = 0;
    for (UINTN j = 0; j < n; j++) sig = sig * 31 + (uintptr_t)hs[j];
    if (n == last_n && sig == last_sig) { if (hs) BS->FreePool(hs); return; }
    last_n = n; last_sig = sig;
    for (int i = 0; i < nskip; i++) {
        int found = 0;
        for (UINTN j = 0; j < n; j++) if (hs[j] == skip[i]) found = 1;
        if (!found) skip[i--] = skip[--nskip];
    }
    for (int i = 0; i < MAX_MOUSE; i++) {               /* 뽑힌 마우스 정리 */
        if (!mice[i].used) continue;
        int found = 0;
        for (UINTN j = 0; j < n; j++) if (hs[j] == mice[i].handle) found = 1;
        if (!found) { mice[i].used = 0; mice[i].btn = 0; }
    }
    for (UINTN j = 0; j < n; j++) {
        int known = 0;
        for (int i = 0; i < MAX_MOUSE; i++) if (mice[i].used && mice[i].handle == hs[j]) known = 1;
        for (int i = 0; i < nskip; i++) if (skip[i] == hs[j]) known = 1;
        if (known) continue;
        EFI_USB_IO_PROTOCOL *io;
        if (BS->HandleProtocol(hs[j], &USB_IO_GUID, (void **)&io) != EFI_SUCCESS) continue;
        EFI_USB_INTERFACE_DESCRIPTOR ifd;
        if (io->UsbGetInterfaceDescriptor(io, &ifd) != EFI_SUCCESS) continue;
        int cand = ifd.InterfaceClass == 3 && !(ifd.InterfaceSubClass == 1 && ifd.InterfaceProtocol == 1);   /* 키보드가 아닌 HID */
        int ok = cand && !start_mouse(hs[j], io, &ifd);
        if (ifd.InterfaceClass == 3) seen_add(io, &ifd, !cand ? 0 : ok ? 1 : 2);
        if (!ok && nskip < MAX_SKIP) skip[nskip++] = hs[j];
    }
    if (hs) BS->FreePool(hs);
}

int mouse_usb_init(EFI_BOOT_SERVICES *bs)
{
    BS = bs;
    scan();
    last_scan = timer_ms();
    return mouse_usb_count();
}

int mouse_usb_count(void)
{
    int c = 0;
    for (int i = 0; i < MAX_MOUSE; i++) if (mice[i].used) c++;
    return c;
}

void mouse_usb_poll(void)
{
    for (int i = 0; i < MAX_MOUSE; i++) {
        Mouse *m = &mice[i];
        if (!m->used || !m->error) continue;
        m->error = 0;
        m->io->UsbAsyncInterruptTransfer(m->io, m->ep, 0, 0, 0, 0, 0);
        m->io->UsbAsyncInterruptTransfer(m->io, m->ep, 1, m->interval, m->len, callback, m);
    }
    uint32_t now = timer_ms();
    if (now - last_scan >= 2000) { last_scan = now; scan(); }
}

int mouse_usb_read(int *dx, int *dy, int *dz, int *buttons, char *name, int max)
{
    int c = 0, b = 0, x = 0, y = 0, z = 0;
    for (int i = 0; i < MAX_MOUSE; i++) {
        Mouse *m = &mice[i];
        if (!m->used) continue;
        c++;
        int a = m->dx, bb = m->dy, cc = m->dz;          /* 읽은 만큼만 빼서 콜백이 그사이 더한 것은 남김 */
        m->dx -= a; m->dy -= bb; m->dz -= cc;
        x += a; y += bb; z += cc; b |= m->btn;
    }
    *dx = x; *dy = y; *dz = z; *buttons = b;
    if (name && max > 0) {
        const char *t = c ? "USB mouse" : "";
        int n = 0;
        while (t[n] && n < max - 1) { name[n] = t[n]; n++; }
        if (c > 1 && n < max - 4) { name[n++] = ' '; name[n++] = 'x'; name[n++] = (char)('0' + c); }
        name[n] = 0;
    }
    return c;
}

static char *cat(char *q, const char *t) { while (*t) *q++ = *t++; return q; }
static char *num(char *q, uint32_t r) { char b[12]; int k = 0; do { b[k++] = (char)('0' + r % 10); r /= 10; } while (r && k < 11); while (k) *q++ = b[--k]; return q; }

int mouse_usb_info(char (*lines)[64], int max)
{
    int n = 0;
    for (int i = 0; i < MAX_MOUSE && n < max; i++) {
        if (!mice[i].used) continue;
        char *q = lines[n++];
        const char *t = mice[i].hm.boot ? "USB mouse (boot): iface " : "USB mouse: iface ";
        while (*t) *q++ = *t++;
        *q++ = (char)('0' + mice[i].iface % 10);
        t = mice[i].hm.wheel.size ? ", wheel" : "";
        while (*t) *q++ = *t++;
        t = ", reports ";
        while (*t) *q++ = *t++;
        char num[12]; int k = 0; uint32_t r = mice[i].reports;
        do { num[k++] = (char)('0' + r % 10); r /= 10; } while (r && k < 11);
        while (k) *q++ = num[--k];
        *q = 0;
    }
    static const char hx[] = "0123456789ABCDEF";
    for (int i = 0; i < nseen && n < max; i++) {        /* USB HID 인터페이스 목록: VID:PID iface 하위/규약 → 결과 */
        char *q = lines[n++];
        const char *t = "HID ";
        while (*t) *q++ = *t++;
        for (int s2 = 12; s2 >= 0; s2 -= 4) *q++ = hx[(seen[i].vid >> s2) & 15];
        *q++ = ':';
        for (int s2 = 12; s2 >= 0; s2 -= 4) *q++ = hx[(seen[i].pid >> s2) & 15];
        t = " iface "; while (*t) *q++ = *t++;
        *q++ = (char)('0' + seen[i].iface % 10);
        *q++ = ' '; *q++ = hx[seen[i].sub & 15]; *q++ = '/'; *q++ = hx[seen[i].proto & 15];
        t = seen[i].result == 1 ? " -> mouse" : seen[i].result == 0 ? " -> keyboard" : " -> not a mouse";
        while (*t) *q++ = *t++;
        if (seen[i].vid == 0x046D) { t = " (Logitech)"; while (*t) *q++ = *t++; }
        *q = 0;
    }
    if (n < max) {                                      /* 2.9.7 끊김 진단 */
        char *q = lines[n++];
        q = cat(q, "USB mouse gaps: jump "); q = num(q, g_jump); q = cat(q, " (max "); q = num(q, g_jump_max);
        q = cat(q, " ms), pause "); q = num(q, g_pause); q = cat(q, ", errors "); q = num(q, g_err); *q = 0;
    }
    for (int i = glog_n > GLOG ? glog_n - GLOG : 0; i < glog_n && n < max; i++) {
        int k = i % GLOG;
        char *q = lines[n++];
        q = cat(q, "  "); q = cat(q, glog[k].jump ? "JUMP" : "pause"); q = cat(q, " at "); q = num(q, (glog[k].t - ms_start) / 1000);
        q = cat(q, "s gap "); q = num(q, glog[k].gap); q = cat(q, " ms, move "); q = num(q, glog[k].mag);
        q = cat(q, " (avg "); q = num(q, glog[k].avg); q = cat(q, ")"); *q = 0;
    }
    if (n < max) {
        char *q = lines[n++];
        const char *t = "USB mice: ";
        while (*t) *q++ = *t++;
        *q++ = (char)('0' + mouse_usb_count());
        *q = 0;
    }
    return n;
}
