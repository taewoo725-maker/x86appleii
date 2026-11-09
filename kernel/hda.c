/* 만든이: KimTaeWoo
 * 도와준이: Lee.J.H */
/* X86MSX - Copyright (C) 2026 Kim Taewoo. SPDX-License-Identifier: GPL-3.0-or-later (see LICENSE) */
/*
 * hda.c - Intel High Definition Audio 출력 드라이버 (베어메탈, 폴링)
 *
 * 참고: Intel High Definition Audio Specification Rev 1.0a
 *   컨트롤러 레지스터: GCAP 0x00, GCTL 0x08, STATESTS 0x0E, CORB 0x40~, RIRB 0x50~,
 *                     즉시 명령 0x60/0x64/0x68, 스트림 디스크립터 0x80 + n*0x20
 *   코덱 명령: [31:28] 코덱 [27:20] 노드 [19:0] 동사+데이터
 */
#include "hda.h"
#include <string.h>

/* ------------------------------------------------------------------ */
/* 포트, MMIO                                                           */
/* ------------------------------------------------------------------ */
static inline void outl(uint16_t p, uint32_t v) { __asm__ volatile("outl %0, %1" : : "a"(v), "Nd"(p)); }
static inline uint32_t inl(uint16_t p) { uint32_t v; __asm__ volatile("inl %1, %0" : "=a"(v) : "Nd"(p)); return v; }

static volatile uint8_t *bar;
static inline uint8_t  r8(uint32_t o)  { return *(volatile uint8_t *)(bar + o); }
static inline uint16_t r16(uint32_t o) { return *(volatile uint16_t *)(bar + o); }
static inline uint32_t r32(uint32_t o) { return *(volatile uint32_t *)(bar + o); }
static inline void w8(uint32_t o, uint8_t v)   { *(volatile uint8_t *)(bar + o) = v; }
static inline void w16(uint32_t o, uint16_t v) { *(volatile uint16_t *)(bar + o) = v; }
static inline void w32(uint32_t o, uint32_t v) { *(volatile uint32_t *)(bar + o) = v; }

static uint32_t pci_read(int b, int d, int f, int off)
{
    outl(0xCF8, 0x80000000u | (uint32_t)(b << 16) | (uint32_t)(d << 11) | (uint32_t)(f << 8) | (uint32_t)(off & 0xFC));
    return inl(0xCFC);
}
static void pci_write(int b, int d, int f, int off, uint32_t v)
{
    outl(0xCF8, 0x80000000u | (uint32_t)(b << 16) | (uint32_t)(d << 11) | (uint32_t)(f << 8) | (uint32_t)(off & 0xFC));
    outl(0xCFC, v);
}

/* ------------------------------------------------------------------ */
/* DMA 메모리 (UC 페이지)                                               */
/* ------------------------------------------------------------------ */
static uintptr_t dma_base;
#define CORB_ADDR   (dma_base + 0x0000)         /* 256 x 4 */
#define RIRB_ADDR   (dma_base + 0x0400)         /* 256 x 8 */
#define BDL_ADDR    (dma_base + 0x1000)
#define RING_ADDR   (dma_base + 0x2000)
#define RING_FRAMES 4096                        /* 85 ms, 스테레오 16비트 */
#define BDL_ENTRIES 4
#define TARGET_LAT  1600                        /* 목표 지연 33 ms */
#define LOW_LAT     400

static volatile uint32_t *corb;
static volatile uint32_t *rirb;
static volatile int16_t *ring;

static int corb_n, rirb_n, rirb_rp, use_immediate;
/* 소리 진단(2.8.1): 쓰는 코덱·핀과 DAC까지 경로, 마지막에 넣은 소리 크기 */
typedef struct { uint8_t pin, len, nid[8], dev, pd, ctl, muted, cad; } UsedPath;   /* 3.7.2: dev 0 라인 1 스피커 2 헤드폰, pd = 꽂힘 감지 가능 (2 = 감지에 트리거 필요) */
static UsedPath upath[4];
static int nused, used_cad = -1, used_afg = -1, peak_out;
static uint32_t sd;                             /* 출력 스트림 디스크립터 오프셋 */
static int ok, wpos, sd_index;
static int out_pref;                        /* 0 자동, 1 아날로그만, 2 디지털(HDMI)만 */
static int stall_frames, last_raw = -1, recoveries;
static int pos_estimated, est_pos;          /* 장치가 재생 위치를 제대로 알려 주지 않으면 만든 만큼 재생됐다고 추정 */
static int32_t dc_x, dc_y;                      /* 직류 제거 필터 상태 */

int hda_ok(void) { return ok; }

/* ------------------------------------------------------------------ */
/* 코덱 명령                                                            */
/* ------------------------------------------------------------------ */
static int cmd_immediate(uint32_t verb, uint32_t *resp)
{
    for (int i = 0; i < 1000 && (r16(0x68) & 1); i++) delay_ms(1);
    w16(0x68, (uint16_t)(r16(0x68) | 2));          /* IRV 지우기 */
    w32(0x60, verb);
    w16(0x68, (uint16_t)(r16(0x68) | 1));          /* ICB */
    for (int i = 0; i < 100; i++) {
        if ((r16(0x68) & 3) == 2) { *resp = r32(0x64); return 0; }
        delay_ms(1);
    }
    return -1;
}

static int corb_seen_ok;                        /* 4.0.21: 이 컨트롤러에서 CORB/RIRB로 응답을 한 번이라도 받음 */
static int cmd_corb(uint32_t verb, uint32_t *resp)
{
    int wp = (r16(0x48) + 1) % corb_n;
    corb[wp] = verb;
    w16(0x48, (uint16_t)wp);
    for (int i = 0; i < 200; i++) {
        int hw = r16(0x58) % rirb_n;
        if (hw != rirb_rp) {
            rirb_rp = (rirb_rp + 1) % rirb_n;
            *resp = rirb[rirb_rp * 2];
            w8(0x5D, 0x05);                 /* RIRBSTS 지우기 (응답 횟수 도달 상태 해제) */
            corb_seen_ok = 1;
            return 0;
        }
        delay_ms(1);
    }
    return -1;
}

static int ctrl_intel;                          /* 4.0.19: 열린 컨트롤러가 Intel */
static int cmd_failed;                          /* 4.0.17: 마지막 cmd가 응답을 못 받음 */
static uint32_t cmd(int cad, int nid, uint32_t verb_payload)
{
    uint32_t v = ((uint32_t)cad << 28) | ((uint32_t)(nid & 0xFF) << 20) | (verb_payload & 0xFFFFF);
    uint32_t r = 0;
    int bad = 1;
    if (use_immediate) {
        for (int t = 0; t < 3; t++) if (!cmd_immediate(v, &r)) { bad = 0; break; }     /* 응답이 없으면 다시 (AMD 등) */
    } else if (cmd_corb(v, &r)) {
        if (corb_seen_ok) { cmd_failed = 1; return 0; }   /* 4.0.21: CORB가 이미 동작한 컨트롤러에서 응답이 없으면 그 코덱(없는 주소 등)만 응답 없음. 직접 명령으로 바꾸지 않음 (바꾸면 응답 없는 주소를 기다리며 직접 명령이 영구히 멈춤: Arrow Lake 3번 PC) */
        use_immediate = 1;
        if (ctrl_intel) { w8(0x4C, 0); w8(0x5C, 0); for (int i = 0; i < 10 && ((r8(0x4C) | r8(0x5C)) & 2); i++) delay_ms(1); w16(0x68, 2); }   /* 4.0.19: Intel은 직접 명령으로 바꿀 때 CORB/RIRB 엔진을 끔 (켜 둔 채로는 직접 명령이 응답 없이 멈춤: Arrow Lake 3번 PC) */
        for (int t = 0; t < 3; t++) if (!cmd_immediate(v, &r)) { bad = 0; break; }
    } else bad = 0;
    cmd_failed = bad;
    return r;
}
static uint32_t param(int cad, int nid, int p) { return cmd(cad, nid, 0xF0000u | (uint32_t)p); }

/* ------------------------------------------------------------------ */
/* 코덱 위젯 그래프                                                     */
/* ------------------------------------------------------------------ */
#define MAX_NID 128
#define MAX_CONN 16
typedef struct {
    uint32_t caps, pincaps, config, outamp, inamp;
    uint8_t type, nconn;
    uint8_t conn[MAX_CONN];
} Widget;
static Widget w[MAX_NID];
static int w_first, w_last;

static void read_connections(int cad, int nid)
{
    uint32_t len = param(cad, nid, 0x0E);
    int n = len & 0x7F, longform = (len >> 7) & 1;
    int k = 0;
    for (int i = 0; i < n && k < MAX_CONN; ) {
        uint32_t r = cmd(cad, nid, 0xF0200u | (uint32_t)i);
        int per = longform ? 2 : 4;
        for (int j = 0; j < per && i < n && k < MAX_CONN; j++, i++) {
            uint32_t e = longform ? (r >> (16 * j)) & 0xFFFF : (r >> (8 * j)) & 0xFF;
            w[nid].conn[k++] = (uint8_t)(e & (longform ? 0x7FFF : 0x7F));
        }
    }
    w[nid].nconn = (uint8_t)k;
}

/* pin에서 DAC까지 경로 (노드, 선택한 연결 번호) */
typedef struct { uint8_t nid, idx; } Hop;
static Hop path[8];

static int find_dac(int nid, int depth)
{
    if (nid < w_first || nid > w_last) return -1;
    if (w[nid].type == 0) { path[depth].nid = (uint8_t)nid; path[depth].idx = 0; return depth + 1; }
    if (depth >= 6) return -1;
    for (int i = 0; i < w[nid].nconn; i++) {
        int c = w[nid].conn[i];
        if (c < w_first || c > w_last) continue;
        int t = w[c].type;
        if (t != 0 && t != 2 && t != 3) continue;        /* DAC, 믹서, 선택기만 */
        path[depth].nid = (uint8_t)nid;
        path[depth].idx = (uint8_t)i;
        int r = find_dac(c, depth + 1);
        if (r > 0) return r;
    }
    return -1;
}

static void set_amp(int cad, int nid, int output, int index, uint32_t ampcaps)
{
    uint32_t gain = ampcaps & 0x7F;                       /* 0 dB 위치 */
    uint32_t payload = (output ? 0x8000u : 0x4000u) | 0x3000u | ((uint32_t)index << 8) | gain;
    cmd(cad, nid, 0x30000u | payload);
}

static char info[6][64];
static int ninfo;
static char *cur_info;                      /* 지금 시험 중인 컨트롤러의 정보 줄 */

static int strstr_simple(const char *h, const char *n)
{
    for (; *h; h++) {
        int i = 0;
        while (n[i] && h[i] == n[i]) i++;
        if (!n[i]) return 1;
    }
    return 0;
}

static void info_add(const char *t)
{
    if (!cur_info) return;
    int k = 0;
    while (cur_info[k]) k++;
    while (*t && k < 63) cur_info[k++] = *t++;
    cur_info[k] = 0;
}
static void info_hex(uint32_t v, int digits)
{
    char t[9];
    for (int i = 0; i < digits; i++) t[i] = "0123456789ABCDEF"[(v >> (4 * (digits - 1 - i))) & 15];
    t[digits] = 0;
    info_add(t);
}

static int setup_codec(int cad, int analog_only, int *dacs_used)
{
    uint32_t sub = param(cad, 0, 0x04);
    int start = (sub >> 16) & 0xFF, count = sub & 0xFF;
    int afg = -1;
    for (int n = start; n < start + count; n++)
        if ((param(cad, n, 0x05) & 0xFF) == 1) { afg = n; break; }
    if (afg < 0) return 0;
    uint32_t vid = param(cad, 0, 0x00);
    info_add(" codec ");
    info_hex(vid >> 16, 4); info_add(":"); info_hex(vid & 0xFFFF, 4);

    cmd(cad, afg, 0x70500);                               /* D0 */
    delay_ms(10);
    uint32_t afg_out = param(cad, afg, 0x12), afg_in = param(cad, afg, 0x0D);
    sub = param(cad, afg, 0x04);
    w_first = (sub >> 16) & 0xFF;
    w_last = w_first + (int)(sub & 0xFF) - 1;
    if (w_last >= MAX_NID) w_last = MAX_NID - 1;
    memset(w, 0, sizeof w);
    for (int n = w_first; n <= w_last; n++) {
        Widget *x = &w[n];
        x->caps = param(cad, n, 0x09);
        x->type = (uint8_t)((x->caps >> 20) & 0xF);
        x->outamp = (x->caps & (1u << 3)) ? param(cad, n, 0x12) : afg_out;   /* 3 = amp override */
        x->inamp = (x->caps & (1u << 3)) ? param(cad, n, 0x0D) : afg_in;
        if (x->type == 4) {
            x->pincaps = param(cad, n, 0x0C);
            x->config = cmd(cad, n, 0xF1C00);
        }
        if (x->caps & (1u << 8)) read_connections(cad, n);
    }

    int used = 0;
    for (int pass = 0; pass < (analog_only ? 1 : 2) && !used; pass++) {
        for (int n = w_first; n <= w_last; n++) {
            Widget *x = &w[n];
            if (x->type != 4 || !(x->pincaps & (1u << 4))) continue;   /* 출력 가능한 핀 */
            int conn = (x->config >> 30) & 3, dev = (x->config >> 20) & 0xF;
            if (pass == 0 && (conn == 1 || dev > 2)) continue;          /* 연결 없음, 출력 장치 아님 */
            int len = find_dac(n, 0);
            if (len <= 0) continue;
            for (int h = 0; h < len; h++) {
                int nid = path[h].nid, idx = path[h].idx;
                Widget *y = &w[nid];
                cmd(cad, nid, 0x70500);                                 /* D0 */
                if (h < len - 1) {
                    if (y->type == 2) set_amp(cad, nid, 0, idx, y->inamp);       /* 믹서 입력 */
                    else if (y->nconn > 1) cmd(cad, nid, 0x70100u | (uint32_t)idx); /* 연결 선택 */
                }
                if (y->caps & (1u << 2)) set_amp(cad, nid, 1, 0, y->outamp);     /* 출력 앰프 */
            }
            int hp = dev == 2 && (x->pincaps & (1u << 3));
            cmd(cad, n, 0x70700u | 0x40u | (hp ? 0x80u : 0));                   /* 핀 출력 켜기 */
            if (x->pincaps & (1u << 16)) cmd(cad, n, 0x70C02);                   /* EAPD */
            int dac = path[len - 1].nid;
            for (int k = 0; k < len; k++) cmd(cad, path[k].nid, 0x70500);       /* 경로 위 위젯 모두 D0 (일부 Realtek은 필요) */
            info_add(used ? "," : " pins ");
            info_hex((uint32_t)n, 2);
            if (nused < 4) {
                UsedPath *u = &upath[nused++];
                u->pin = (uint8_t)n; u->len = (uint8_t)len;
                u->cad = (uint8_t)cad; u->dev = (uint8_t)dev; u->ctl = (uint8_t)(0x40u | (hp ? 0x80u : 0)); u->muted = 0;
                u->pd = (x->pincaps & (1u << 2)) && conn != 2 ? ((x->pincaps & (1u << 1)) ? 2 : 1) : 0;   /* 고정(내장) 핀은 감지 안 함 */
                for (int k = 0; k < len && k < 8; k++) u->nid[k] = path[k].nid;
                used_cad = cad; used_afg = afg;
            }
            cmd(cad, dac, 0x20000u | 0x0011u);                                  /* 48 kHz, 16비트, 2채널 */
            cmd(cad, dac, 0x70600u | 0x10u);                                    /* 스트림 1, 채널 0 */
            cmd(cad, dac, 0x72D01u);                                            /* 변환기 채널 수 2 (HDMI 변환기용) */
            cmd(cad, dac, 0x70D01u);                                            /* 디지털 변환기 켜기 (HDMI·S/PDIF, 아날로그는 무시) */
            used++;
        }
    }
    if (!used) info_add(analog_only ? " no analog out" : " no output");
    *dacs_used += used;
    return used;
}

/* ------------------------------------------------------------------ */
/* 초기화                                                               */
/* ------------------------------------------------------------------ */
static void copy_status(char *dst, int len, const char *s)
{
    int i = 0;
    for (; s[i] && i < len - 1; i++) dst[i] = s[i];
    dst[i] = 0;
}

#define POSBUF_ADDR (dma_base + 0x1800)
static volatile uint32_t *posbuf;
static int use_posbuf;

/* 컨트롤러 하나 열기: 성공 0 (출력 스트림까지 동작) */
static int open_ctrl(int fb, int fd, int ff, int analog_only, char *status, int len)
{
    uint64_t bar_addr = pci_read(fb, fd, ff, 0x10) & 0xFFFFFFF0u;
    if ((pci_read(fb, fd, ff, 0x10) & 0x6) == 0x4) bar_addr |= (uint64_t)pci_read(fb, fd, ff, 0x14) << 32;
    if (sizeof(void *) < 8 && (bar_addr >> 32)) { copy_status(status, len, "snd: BAR>4GB"); info_add(" BAR>4GB"); return -1; }
    bar = (volatile uint8_t *)(uintptr_t)bar_addr;
    paging_set_uc((uintptr_t)bar_addr);
    uint32_t cmdreg = pci_read(fb, fd, ff, 0x04);
    pci_write(fb, fd, ff, 0x04, (cmdreg & 0xFFFF0000u) | (cmdreg & 0xFFFF) | 0x0006u | 0x0400u);  /* 메모리, 버스 마스터, 인터럽트 끔 */
    if ((pci_read(fb, fd, ff, 0) & 0xFFFF) == 0x8086) {
        uint32_t v = pci_read(fb, fd, ff, 0x44);                  /* TCSEL = TC0 */
        pci_write(fb, fd, ff, 0x44, v & ~0x07u);
    }
    use_immediate = 0;
    corb_seen_ok = 0;
    ctrl_intel = (pci_read(fb, fd, ff, 0) & 0xFFFF) == 0x8086;

    /* 컨트롤러 리셋 */
    w32(0x08, r32(0x08) & ~1u);
    for (int i = 0; i < 100 && (r32(0x08) & 1); i++) delay_ms(1);
    delay_ms(1);
    w32(0x08, r32(0x08) | 1u);
    for (int i = 0; i < 100 && !(r32(0x08) & 1); i++) delay_ms(1);
    if (!(r32(0x08) & 1)) { copy_status(status, len, "snd: reset fail"); info_add(" reset fail"); return -1; }
    uint16_t codecs = 0;
    for (int i = 0; i < 500 && !(codecs = r16(0x0E)); i++) delay_ms(1);   /* 코덱이 나타날 때까지 (최대 0.5초) */
    delay_ms(25);                                                           /* 나타난 뒤 안정 시간 */
    codecs = r16(0x0E);
    if (!codecs) { copy_status(status, len, "snd: no codec"); info_add(" no codec"); return -1; }
    w32(0x20, 0);                                                  /* 인터럽트 끔 */

    /* CORB / RIRB */
    w8(0x4C, 0); w8(0x5C, 0);
    delay_ms(1);
    uint8_t cs = r8(0x4E), rs = r8(0x5E);
    int csel = (cs & 0x40) ? 2 : (cs & 0x20) ? 1 : 0;
    int rsel = (rs & 0x40) ? 2 : (rs & 0x20) ? 1 : 0;
    corb_n = csel == 2 ? 256 : csel == 1 ? 16 : 2;
    rirb_n = rsel == 2 ? 256 : rsel == 1 ? 16 : 2;
    memset((void *)CORB_ADDR, 0, 0x1000);
    w32(0x40, (uint32_t)CORB_ADDR); w32(0x44, 0); w8(0x4E, (uint8_t)((cs & 0xFC) | csel));
    w16(0x4A, 0x8000);
    for (int i = 0; i < 10 && !(r16(0x4A) & 0x8000); i++) delay_ms(1);
    w16(0x4A, 0);
    for (int i = 0; i < 10 && (r16(0x4A) & 0x8000); i++) delay_ms(1);
    w16(0x48, 0);
    w32(0x50, (uint32_t)RIRB_ADDR); w32(0x54, 0); w8(0x5E, (uint8_t)((rs & 0xFC) | rsel));
    w16(0x58, 0x8000);
    w16(0x5A, 0xFF);                    /* RINTCNT */
    rirb_rp = 0;
    w8(0x4C, 0x02);
    w8(0x5C, 0x02);
    delay_ms(1);

    /* 코덱 설정 */
    int dacs = 0;
    nused = 0; used_cad = -1; used_afg = -1;
    for (int cad = 0; cad < 15; cad++)
        if (codecs & (1u << cad)) setup_codec(cad, analog_only, &dacs);
    if (!dacs) { copy_status(status, len, "snd: no output"); return -1; }

    /* 출력 스트림 */
    uint16_t gcap = r16(0x00);
    int iss = (gcap >> 8) & 0xF, oss = (gcap >> 12) & 0xF;
    if (!oss) { copy_status(status, len, "snd: no stream"); info_add(" no stream"); return -1; }
    sd = 0x80u + (uint32_t)iss * 0x20u;
    w32(sd, r32(sd) & ~2u);
    delay_ms(1);
    w32(sd, (r32(sd) & 0x00FFFFFFu) | 1u);
    for (int i = 0; i < 100 && !(r32(sd) & 1); i++) delay_ms(1);
    w32(sd, r32(sd) & 0x00FFFFFEu);
    for (int i = 0; i < 100 && (r32(sd) & 1); i++) delay_ms(1);

    memset((void *)RING_ADDR, 0, RING_FRAMES * 4);
    volatile uint32_t *bdl = (volatile uint32_t *)BDL_ADDR;
    uint32_t chunk = RING_FRAMES * 4 / BDL_ENTRIES;
    for (int i = 0; i < BDL_ENTRIES; i++) {
        bdl[i * 4 + 0] = (uint32_t)RING_ADDR + (uint32_t)i * chunk;
        bdl[i * 4 + 1] = 0;
        bdl[i * 4 + 2] = chunk;
        bdl[i * 4 + 3] = 0;
    }
    /* DMA 위치 버퍼 (AMD 등은 LPIB가 부정확할 수 있음) */
    posbuf = (volatile uint32_t *)POSBUF_ADDR;
    memset((void *)POSBUF_ADDR, 0, 256);
    w32(0x74, 0);
    w32(0x70, (uint32_t)POSBUF_ADDR | 1u);
    w32(sd + 0x08, RING_FRAMES * 4);           /* CBL */
    w16(sd + 0x0C, BDL_ENTRIES - 1);           /* LVI */
    w16(sd + 0x12, 0x0011);                    /* 48 kHz, 16비트, 2채널 */
    w32(sd + 0x18, (uint32_t)BDL_ADDR);
    w32(sd + 0x1C, 0);
    w32(sd, (1u << 20) | 2u);                  /* 스트림 태그 1, RUN */
    /* 스트림이 실제로 도는지 확인 (최대 0.2초): 어느 위치 값도 안 움직이면 시작 실패 → 다시 시도
     * (AMD 등에서 가끔 첫 시작에 DMA가 돌지 않음. 2.4.7까지는 이를 놓쳐 무음으로 부팅되기도 했음) */
    uint32_t l0 = r32(sd + 0x04), p0 = posbuf[(iss) * 2], l1 = l0, p1 = p0;
    for (int t = 0; t < 200 && l1 == l0 && p1 == p0; t++) {
        delay_ms(1);
        l1 = r32(sd + 0x04);
        p1 = posbuf[(iss) * 2];
    }
    if (l1 == l0 && p1 == p0) {
        /* 위치가 안 움직여도 RUN·FIFORDY(SDSTS 비트 5)가 켜져 있으면 DMA는 돌고 위치 보고만 안 되는 장치 (AMD 등)
         * → 추정 위치로 사용. FIFO도 준비되지 않았으면 진짜로 멈춘 것 → 다시 시도 */
        if ((r32(sd) & 2u) && (r8(sd + 3) & 0x20)) {
            pos_estimated = 1;
            est_pos = 0;
            info_add(" est");
        } else {
            w32(sd, r32(sd) & ~2u);                     /* 스트림 멈춤 */
            copy_status(status, len, "snd: stream stuck");
            info_add(" stuck");
            return -1;
        }
    }
    use_posbuf = (l1 == l0) && (p1 != p0);
    sd_index = iss;
    info_add(use_immediate ? " imm" : " corb");
    if (use_posbuf) info_add(" posbuf");
    wpos = TARGET_LAT;
    copy_status(status, len, use_immediate ? "snd: on (imm)" : "snd: on");
    return 0;
}

static void stop_ctrl(void)
{
    if (!bar) return;
    w8(0x4C, 0); w8(0x5C, 0);
    w32(0x08, r32(0x08) & ~1u);                 /* 컨트롤러를 리셋 상태로 */
}



int hda_init(char *status, int len, uintptr_t dma)
{
    dma_base = dma;
    corb = (volatile uint32_t *)CORB_ADDR;
    rirb = (volatile uint32_t *)RIRB_ADDR;
    ring = (volatile int16_t *)RING_ADDR;
    paging_set_uc(dma_base);
    /* 모든 HD Audio 장치 (PCI 04:03) */
    int list[6][3], n = 0;
    for (int b = 0; b < 256; b++)
        for (int d = 0; d < 32; d++)
            for (int f = 0; f < 8 && n < 6; f++) {
                uint32_t id = pci_read(b, d, f, 0);
                if ((id & 0xFFFF) == 0xFFFF) { if (f == 0) break; continue; }
                uint32_t cls = pci_read(b, d, f, 0x08) >> 16;
                /* 04:03 HD Audio. 최신 인텔 칩셋 내장 사운드는 04:01(멀티미디어 오디오)로 보고되기도 함 */
                if (cls == 0x0403 || cls == 0x0401) { list[n][0] = b; list[n][1] = d; list[n][2] = f; n++; }
                if (f == 0 && !(pci_read(b, d, f, 0x0C) & 0x00800000)) break;   /* 단일 기능 */
            }
    ninfo = 0;
    if (!n) { copy_status(status, len, "snd: no HDA"); return -1; }
    for (int i = 0; i < n; i++) {                   /* 정보 줄: 위치와 PCI ID */
        uint32_t id = pci_read(list[i][0], list[i][1], list[i][2], 0);
        cur_info = info[ninfo++];
        cur_info[0] = 0;
        info_add("HDA ");
        info_hex((uint32_t)list[i][0], 2); info_add(":"); info_hex((uint32_t)list[i][1], 2); info_add(".");
        info_hex((uint32_t)list[i][2], 1); info_add(" ");
        info_hex(id & 0xFFFF, 4); info_add(":"); info_hex(id >> 16, 4);
    }
    /* 1차: 스피커·이어폰·라인 출력(아날로그)이 있는 장치, 2차: 아무 출력 (HDMI 등) */
    for (int pass = 0; pass < 2; pass++)
        for (int i = 0; i < n; i++) {
            if (out_pref == 1 && pass == 1) continue;       /* 아날로그만 */
            if (out_pref == 2 && pass == 0) continue;       /* 디지털만: 아날로그가 있는 장치는 건너뜀 */
            if (out_pref == 2) {
                cur_info = info[i];
                if (!open_ctrl(list[i][0], list[i][1], list[i][2], 1, status, len)) { stop_ctrl(); info_add(" (analog: skip)"); continue; }
                stop_ctrl();
            }
            cur_info = info[i];
            if (pass == 1) info_add(" | any:");
            for (int tries = 0; tries < 4; tries++) {
                if (tries) info_add(" retry");
                if (!open_ctrl(list[i][0], list[i][1], list[i][2], pass == 0, status, len)) {
                    info_add(" <- used");
                    cur_info = 0;
                    ok = 1;
                    return 0;
                }
                stop_ctrl();
                if (strstr_simple(cur_info, "no analog") || strstr_simple(cur_info, "no output")) break;   /* 코덱 구성 문제는 다시 해도 같음 */
                delay_ms(50 * (tries + 1));             /* 다시 시도 전 조금 더 기다림 (컨트롤러·코덱 안정) */
            }
        }
    cur_info = 0;
    return -1;
}

int hda_info(char (*lines)[64], int max)
{
    int k = 0;
    for (int i = 0; i < ninfo && k < max; i++, k++) memcpy(lines[k], info[i], 64);
    if (pos_estimated && k < max) {                     /* 재생 위치를 추정으로 바꿨음 */
        const char *t = "HDA position: estimated (device reports no position)";
        int j = 0;
        while (t[j] && j < 63) { lines[k][j] = t[j]; j++; }
        lines[k++][j] = 0;
    }
    if (recoveries && k < max) {                        /* 자동 복구 횟수 */
        char *l = lines[k++];
        const char *t = "HDA auto re-init: ";
        int j = 0;
        while (*t) l[j++] = *t++;
        if (recoveries >= 10) l[j++] = (char)('0' + recoveries / 10);
        l[j++] = (char)('0' + recoveries % 10);
        l[j] = 0;
    }
    return k;
}

/* ------------------------------------------------------------------ */
/* 재생                                                                 */
/* ------------------------------------------------------------------ */
int hda_recoveries(void) { return recoveries; }

static int32_t dc_x2, dc_y2;                    /* 3.3.3: 오른쪽 통로 직류 제거 */
static int hp_cur = -1;                         /* 4.0.34: 헤드폰 꽂힘 (-1 = 아직 모름) */
int hda_headphone(void) { return hp_cur; }
/* 3.7.2: 헤드폰(이어폰)을 꽂으면 스피커·라인 출력을 끄고 헤드폰으로만, 빼면 다시 켬. 약 0.5초마다 핀 감지 (F09) */
static void hp_poll(void)
{
    static int tick, dead;
    if (dead || ++tick < 30 || used_cad < 0) return;
    tick = 0;
    int hp_in = 0;
    for (int i = 0; i < nused; i++) {
        UsedPath *u = &upath[i];
        if (u->dev != 2 || !u->pd) continue;
        if (u->pd == 2) cmd(u->cad, u->pin, 0x70900);              /* 감지 실행 */
        if (cmd_failed) { dead = 1; return; }
        if (cmd(u->cad, u->pin, 0xF0900) >> 31) hp_in = 1;
        if (cmd_failed) { dead = 1; return; }   /* 4.0.17: 코덱이 응답하지 않으면 헤드폰 감지를 끔 (명령마다 수백 ms씩 기다려 화면이 멈췄음) */
    }
    hp_cur = hp_in;
    for (int i = 0; i < nused; i++) {
        UsedPath *u = &upath[i];
        if (u->dev > 1 || u->muted == hp_in) continue;              /* 라인 출력·스피커만 */
        u->muted = (uint8_t)hp_in;
        cmd(u->cad, u->pin, 0x70700u | (hp_in ? 0u : u->ctl));
        if (cmd_failed) { dead = 1; return; }
    }
}

void hda_write2(const int16_t *mono, const int16_t *right, int n, int volume, int mute)
{
    if (!ok) return;
    hp_poll();
    uint32_t raw = use_posbuf ? posbuf[sd_index * 2] : r32(sd + 0x04);
    int pos;
    if (pos_estimated) {                                /* 추정 위치: 이번에 만든 만큼 진행 */
        pos = est_pos;
        est_pos = (est_pos + n) % RING_FRAMES;
    } else {
        if ((int)raw == last_raw) {                     /* 재생 위치가 안 움직임 */
            if (++stall_frames > 120) {                 /* 약 2초 멈춤 */
                stall_frames = 0;
                if (recoveries < 3) {                   /* 먼저 다시 초기화 (스트림이 실제로 멈춘 경우가 대부분) */
                    char st[24];
                    last_raw = -1;
                    recoveries++;
                    hda_select(out_pref, st, sizeof st);
                    return;
                }
                pos_estimated = 1;                      /* 3번 해도 위치가 안 움직이면 마지막 수단: 추정 위치 */
                est_pos = (wpos - TARGET_LAT + RING_FRAMES) % RING_FRAMES;
            }
        } else { stall_frames = 0; last_raw = (int)raw; }
        pos = (int)(raw / 4) % RING_FRAMES;
    }
    int d = (wpos - pos + RING_FRAMES) % RING_FRAMES;
    if (d < LOW_LAT) wpos = (pos + TARGET_LAT) % RING_FRAMES;    /* 모자람: 앞으로 건너뜀 */
    int32_t gain = mute ? 0 : volume;                             /* 0~100, 출력 = 입력 x gain / 50 */
    for (int i = 0; i < n; i++) {
        d = (wpos - pos + RING_FRAMES) % RING_FRAMES;
        if (d > RING_FRAMES - 256) break;                         /* 넘침: 나머지 버림 */
        /* 직류 제거: y = x - x' + 0.996 y' */
        int32_t x = mono[i];
        dc_y = x - dc_x + (dc_y * 255) / 256;
        dc_x = x;
        int32_t s = (dc_y * gain) / 50, s2 = s;
        if (right) {                                              /* 3.3.3 스테레오: mono = 왼쪽 */
            int32_t x2 = right[i];
            dc_y2 = x2 - dc_x2 + (dc_y2 * 255) / 256;
            dc_x2 = x2;
            s2 = (dc_y2 * gain) / 50;
        }
        if (s > 32767) s = 32767;
        if (s < -32768) s = -32768;
        if (s2 > 32767) s2 = 32767;
        if (s2 < -32768) s2 = -32768;
        if ((s < 0 ? -s : s) > peak_out) peak_out = s < 0 ? -s : s;
        ring[wpos * 2] = (int16_t)s;
        ring[wpos * 2 + 1] = (int16_t)s2;
        wpos = (wpos + 1) % RING_FRAMES;
    }
}
/* 3.8.1: 재부팅·끄기 직전 — 재생 버퍼를 비우고 스트림을 멈춰, 다시 켜지는 동안 마지막 소리가 되풀이되지 않게 */
void hda_silence(void)
{
    if (!ok || !ring) return;
    for (int i = 0; i < RING_FRAMES * 2; i++) ring[i] = 0;
    w32(sd, r32(sd) & ~2u);
}
void hda_write(const int16_t *mono, int n, int volume, int mute) { hda_write2(mono, 0, n, volume, mute); }

/* 출력 장치를 다시 고른다 (pref 0 자동, 1 아날로그, 2 디지털). 성공 0 */
int hda_select(int pref, char *status, int len)
{
    if (ok) stop_ctrl();
    ok = 0;
    out_pref = pref;
    pos_estimated = 0; stall_frames = 0; last_raw = -1;
    int r = hda_init(status, len, dma_base);
    return r;
}

/* ------------------------------------------------------------------ */
/* 소리 진단 (2.8.1): 스트림 상태와 출력 경로 위젯을 코덱에서 직접 읽는다 */
/* ------------------------------------------------------------------ */
static char *dl; static int dk;
static void d_str(const char *t) { while (*t && dk < 63) dl[dk++] = *t++; dl[dk] = 0; }
static void d_hex(uint32_t v, int digits) { char t[9]; for (int i = 0; i < digits; i++) t[i] = "0123456789ABCDEF"[(v >> (4 * (digits - 1 - i))) & 15]; t[digits] = 0; d_str(t); }
static void d_dec(uint32_t v) { char t[12]; int n = 0; do { t[n++] = (char)('0' + v % 10); v /= 10; } while (v && n < 11); while (n) { char c[2] = { t[--n], 0 }; d_str(c); } }
static void d_line(char (*lines)[64], int *k, int max) { if (*k < max) { dl = lines[(*k)++]; dk = 0; dl[0] = 0; } else { static char sink[64]; dl = sink; dk = 0; } }

/* 4.0.17: 진단 화면용 명령. 코덱이 한 번이라도 응답하지 않으면 다시는 보내지 않는다 (응답 없는 코덱에 명령 20여 개를 보내면 화면이 수십 초 멈춤) */
static int diag_dead;
static uint32_t dcmd(int cad, int nid, uint32_t verb_payload)
{
    if (diag_dead) return 0;
    uint32_t r = cmd(cad, nid, verb_payload);
    if (cmd_failed) diag_dead = 1;
    return r;
}
int hda_sound_diag(char (*lines)[64], int max)
{
    int k = 0;
    d_line(lines, &k, max);
    if (!ok || !bar) { d_str("HDA: not running"); return k; }
    uint32_t ctl = r32(sd), lpib = r32(sd + 0x04);
    d_str("stream RUN "); d_dec((ctl >> 1) & 1);
    d_str("  FIFORDY "); d_dec((r8(sd + 3) >> 5) & 1);
    d_str("  LPIB "); d_hex(lpib, 5);
    d_str(use_posbuf ? "  posbuf" : ""); d_str("  est "); d_dec((uint32_t)pos_estimated);
    d_line(lines, &k, max);
    d_str("write pos "); d_dec((uint32_t)wpos); d_str("  peak "); d_dec((uint32_t)peak_out);
    d_str("  re-init "); d_dec((uint32_t)recoveries);
    peak_out = 0;
    if (use_immediate) {                                /* 4.0.19: 직접 명령으로 바꾼 장치만 컨트롤러 레지스터를 보임 (원인 분석용, 정상 장치의 화면은 그대로) */
    d_line(lines, &k, max);
    d_str("GCTL "); d_hex(r32(0x08), 4); d_str(" STATESTS "); d_hex(r16(0x0E), 4); d_str(" ICS "); d_hex(r16(0x68), 4);
    d_str(" SDSTS "); d_hex(r8(sd + 3), 2);
    d_line(lines, &k, max);
    d_str("CORB wp "); d_hex(r16(0x48), 4); d_str(" rp "); d_hex(r16(0x4A), 4); d_str(" ctl "); d_hex(r8(0x4C), 2);
    d_str("  RIRB wp "); d_hex(r16(0x58), 4); d_str(" ctl "); d_hex(r8(0x5C), 2);
    }
    if (used_cad < 0) return k;
    int cad = used_cad;
    if (diag_dead) { d_line(lines, &k, max); d_str("codec: no response to commands (skipped)"); return k; }
    d_line(lines, &k, max);
    d_str("codec "); d_dec((uint32_t)cad); d_str(" AFG "); d_hex((uint32_t)used_afg, 2);
    d_str(" pwr "); d_hex(dcmd(cad, used_afg, 0xF0500) & 0xFF, 2);
    d_str("  GPIO en "); d_hex(dcmd(cad, used_afg, 0xF1600) & 0xFF, 2);
    d_str(" dir "); d_hex(dcmd(cad, used_afg, 0xF1700) & 0xFF, 2);
    d_str(" data "); d_hex(dcmd(cad, used_afg, 0xF1500) & 0xFF, 2);
    { int dig = 0; for (int u = 0; u < nused; u++) if (upath[u].dev == 4 || upath[u].dev == 5) dig = 1;
      if (dig) {                                        /* 4.0.21: 디지털 코덱의 모든 핀 = 번호:모니터신호/ELD (모니터가 꽂힌 핀 찾기) */
        d_line(lines, &k, max);
        d_str("all pins:");
        int cnt = 0;
        for (int n = w_first; n <= w_last && n < MAX_NID; n++) {
            if (w[n].type != 4) continue;
            uint32_t sn = dcmd(cad, n, 0xF0900);
            if (cnt && cnt % 6 == 0) d_line(lines, &k, max), d_str("  ");
            d_str(" "); d_hex((uint32_t)n, 2); d_str(":"); d_dec(sn >> 31); d_str("/"); d_dec((sn >> 30) & 1);
            cnt++;
        }
      } }
    for (int u = 0; u < nused; u++) {
        const UsedPath *p = &upath[u];
        int pin = p->pin;
        if (p->dev == 4 || p->dev == 5) {               /* 4.0.22: 디지털(HDMI·DP) 핀은 한 줄로 (화면에 다 들어오게) */
            int cv = p->nid[p->len - 1];
            uint32_t sn = dcmd(cad, pin, 0xF0900);
            d_line(lines, &k, max);
            d_str("pin "); d_hex((uint32_t)pin, 2);
            d_str(" sense "); d_dec(sn >> 31); d_str(" eldv "); d_dec((sn >> 30) & 1);
            d_str(" pctl "); d_hex(dcmd(cad, pin, 0xF0700) & 0xFF, 2);
            d_str(" cvt "); d_hex((uint32_t)cv, 2);
            d_str(" ctrl "); d_hex(dcmd(cad, cv, 0xF0D00) & 0xFF, 2);
            d_str(" ch "); d_hex(dcmd(cad, cv, 0xF2D00) & 0xFF, 2);
            d_str(" strm "); d_hex(dcmd(cad, cv, 0xF0600) & 0xFF, 2);
            continue;
        }
        d_line(lines, &k, max);
        d_str("pin "); d_hex((uint32_t)pin, 2);
        d_str(" ctl "); d_hex(dcmd(cad, pin, 0xF0700) & 0xFF, 2);
        d_str(" eapd "); d_hex(dcmd(cad, pin, 0xF0C00) & 0xFF, 2);
        d_str(" pwr "); d_hex(dcmd(cad, pin, 0xF0500) & 0xFF, 2);
        d_str(" sense "); d_dec(dcmd(cad, pin, 0xF0900) >> 31);
        d_str(" amp "); d_hex(dcmd(cad, pin, 0xBA000) & 0xFF, 2); d_str("/"); d_hex(dcmd(cad, pin, 0xB8000) & 0xFF, 2);
        d_line(lines, &k, max);
        d_str("  path");
        for (int h = 1; h < p->len; h++) {
            int nid = p->nid[h];
            d_str(" "); d_hex((uint32_t)nid, 2); d_str(":");
            d_str("p"); d_hex(dcmd(cad, nid, 0xF0500) & 0x0F, 1);
            if (h == p->len - 1) { d_str(" s"); d_hex(dcmd(cad, nid, 0xF0600) & 0xFF, 2); d_str(" f"); d_hex(dcmd(cad, nid, 0xA0000) & 0xFFFF, 4); d_str(" o"); d_hex(dcmd(cad, nid, 0xBA000) & 0xFF, 2); }
            else { d_str(" i"); d_hex(dcmd(cad, nid, 0xB2000) & 0xFF, 2); d_str(" o"); d_hex(dcmd(cad, nid, 0xBA000) & 0xFF, 2); }
        }
    }
    d_line(lines, &k, max);
    d_str("amp: bit7 = mute. pwr 0 = D0(on). eapd bit1 = amp on");
    return k;
}
