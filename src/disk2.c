/* 만든이: KimTaeWoo
 * 도와준이: Lee.J.H */
/*
 * disk2.c - Disk II 컨트롤러 (설계서 §6.1). 설명은 disk2.h
 */
#include "disk2.h"
#include <string.h>

#define CYC_PER_NIB 32u
#define MOTOR_DELAY 1020484u                    /* 모터 끔 지연 약 1초 */

void disk2_init(Disk2 *c)
{
    memset(c, 0, sizeof *c);
}

static void woz_spin(Disk2 *c, Drive *d, uint64_t now);
static int woz_save(const Drive *d, uint8_t *out, uint32_t max);

static int motor_on(Disk2 *c, uint64_t now)
{
    if (c->motor && c->motor_off_at && now >= c->motor_off_at) { c->motor = 0; c->motor_off_at = 0; }
    return c->motor;
}

/* 회전: 마지막으로 맞춘 뒤 흐른 사이클만큼 위치를 옮김 (모터가 돌 때만) */
static void spin(Disk2 *c, uint64_t now)
{
    Drive *d = &c->d[c->cur];
    if (d->wm.on) { woz_spin(c, d, now); return; }
    if (!motor_on(c, now)) { d->spin_cycle = now; return; }
    uint64_t el = now - d->spin_cycle;
    if (el < CYC_PER_NIB) return;
    uint64_t steps = el / CYC_PER_NIB;
    d->pos = (uint32_t)((d->pos + steps) % NIB_TRACK_LEN);
    d->spin_cycle += steps * CYC_PER_NIB;
}

static int track_of(const Drive *d) { int t = (d->ht + 1) / 2; return t >= NIB_TRACKS ? NIB_TRACKS - 1 : t; }

/* ------------------------------------------------------------------ */
/* 1.0 WOZ: 비트 단위 회전·읽기·쓰기                                        */
/* ------------------------------------------------------------------ */
static int woz_trk(const Drive *d) { int q = d->ht * 2; if (q > 159) q = 159; return d->wm.tmap[q] == 0xFF ? -1 : d->wm.tmap[q]; }
static uint32_t woz_cpb256(const Drive *d) { uint32_t bt = d->wm.bit_time ? d->wm.bit_time : 32; return bt * 1020484u / 31250u; }   /* 비트 하나 = 사이클 x 256 */
static int woz_rand(Drive *d) { uint32_t x = d->rng ? d->rng : 0x1234567u; x ^= x << 13; x ^= x >> 17; x ^= x << 5; d->rng = x; return (x & 31) < 9; }   /* 약 30% 1 */
static void woz_spin(Disk2 *c, Drive *d, uint64_t now)
{
    if (!motor_on(c, now)) { d->spin_cycle = now; return; }
    uint64_t el = now - d->spin_cycle;
    d->spin_cycle = now;
    if (el > 400000u) el = 400000u;                             /* 오래 안 봤으면 몇 바퀴째인지는 상관없음 */
    int t = woz_trk(d);
    int writing = c->q7 && c->writing && d->loaded && !d->wp;
    /* 읽기는 디스크의 비트 시간(WOZ, 보통 4 µs = 4.08사이클), 쓰기는 컨트롤러 시계(Q3 2 MHz x 8 = 정확히 4사이클) */
    uint32_t cpb = writing ? 1024u : woz_cpb256(d), t256 = (uint32_t)el * 256u + d->frac, n = t256 / cpb;
    d->frac = t256 % cpb;
    if (writing && t < 0 && d->wm.ntrk < WOZ_TRACKS) {          /* 빈 1/4 트랙에 쓰기: 새 트랙 (51,200비트) */
        t = d->wm.ntrk++;
        d->wm.tmap[d->ht * 2 > 159 ? 159 : d->ht * 2] = (uint8_t)t;
        d->wm.bits[t] = 51200; memset(d->woz[t], 0, WOZ_TRACK_BYTES);
        d->bitpos = 0;
    }
    uint32_t len = t >= 0 ? d->wm.bits[t] : 51200;
    if (!len) len = 51200;
    if (d->bitpos >= len) d->bitpos %= len;
    uint8_t *trk = t >= 0 ? d->woz[t] : 0;
    for (uint32_t i = 0; i < n; i++) {
        uint32_t p = d->bitpos;
        if (writing) {
            int b = (d->wshift >> 7) & 1;
            d->wshift = (uint8_t)(d->wshift << 1);
            if (trk) { if (b) trk[p >> 3] |= (uint8_t)(0x80 >> (p & 7)); else trk[p >> 3] &= (uint8_t)~(0x80 >> (p & 7)); }
        } else {
            int b = trk ? (trk[p >> 3] >> (7 - (p & 7))) & 1 : 0;
            if (b) d->zeros = 0;
            else if (++d->zeros > 3) b = woz_rand(d);           /* MC3470: 1이 오래 없으면 잡음 */
            d->acc = (uint8_t)((d->acc << 1) | b);
            if (d->acc & 0x80) { d->reg = d->acc; d->acc = 0; d->hold = 2; }
            else if (d->hold && !--d->hold) d->reg = d->acc;
        }
        if (++d->bitpos >= len) d->bitpos = 0;
    }
    if (writing && n) { d->dirty = 1; if (t >= 0) d->dirty_tracks |= 1ull << (t & 63); }
}
/* 머리가 다른 트랙으로: 위치를 길이 비율로 옮김 */
static void woz_retrack(Drive *d, int old_t)
{
    int t = woz_trk(d);
    if (t == old_t) return;
    uint32_t ol = old_t >= 0 ? d->wm.bits[old_t] : 51200, nl = t >= 0 ? d->wm.bits[t] : 51200;
    if (ol >= 16 && nl >= 16) d->bitpos = d->bitpos * (nl >> 4) / (ol >> 4);   /* 32비트 나눗셈 (본체에 64비트 나눗셈 없음) */
    if (nl && d->bitpos >= nl) d->bitpos = 0;
}

/* 위상 p를 켤 때 머리 옮기기: p = (ht+1)&3이면 반트랙 +1, (ht-1)&3이면 -1 (위상 하나 = 반트랙, 네 위상 = 2트랙) */
static void step_on(Disk2 *c, int p)
{
    Drive *d = &c->d[c->cur];
    int old = d->wm.on ? woz_trk(d) : 0;
    if (p == ((d->ht + 1) & 3) && d->ht < 68) d->ht++;
    else if (p == ((d->ht + 3) & 3) && d->ht > 0) d->ht--;
    if (d->wm.on) woz_retrack(d, old);
}

uint8_t disk2_io(Disk2 *c, int reg, int write, uint8_t v, uint64_t now)
{
    c->last_io = now;
    spin(c, now);
    Drive *d = &c->d[c->cur];
    reg &= 15;
    if (reg < 8) {
        int ph = reg >> 1;
        if (reg & 1) { c->phases |= (uint8_t)(1 << ph); if (motor_on(c, now)) step_on(c, ph); }
        else c->phases &= (uint8_t)~(1 << ph);
    } else switch (reg) {
    case 8:
        if (c->motor && !c->motor_off_at) c->motor_off_at = now + MOTOR_DELAY;
        break;
    case 9: c->motor = 1; c->motor_off_at = 0; d->spin_cycle = now; break;
    case 10: case 11:
        if (c->cur != (reg & 1)) { c->cur = reg & 1; c->d[c->cur].spin_cycle = now; }
        d = &c->d[c->cur];
        break;
    case 12: c->q6 = 0; break;
    case 13: c->q6 = 1; break;
    case 14: c->q7 = 0; c->writing = 0; break;
    case 15:
        c->q7 = 1;
        if (!c->writing) { c->writing = 1; c->wptr = d->pos; }
        break;
    }
    /* 2.1 IWM (//c): 모터를 끄라고 한 뒤(또는 꺼짐) Q6H Q7H에서 쓰면 모드 레지스터 (비트 0~4) */
    if (c->iwm && write && (reg & 1) && c->q7 && c->q6 && (!c->motor || c->motor_off_at)) { c->iwm_mode = v & 0x1F; return 0; }
    /* 쓰기: Q7 높음 + Q6 높음에서 홀수 주소로 쓴 값 = 래치 적재 → 트랙에 이어 씀 */
    if (write && (reg & 1) && c->q7 && c->q6) {
        c->latch = v;
        if (d->wm.on) { d->wshift = v; return 0; }              /* WOZ: 4 µs마다 한 비트씩 나감 (woz_spin) */
        if (d->loaded && !d->wp && motor_on(c, now)) {
            int t = track_of(d);
            d->nib[t][c->wptr] = v;
            c->wptr = (c->wptr + 1) % NIB_TRACK_LEN;
            d->pos = c->wptr;                               /* 쓰는 동안 회전 위치 = 쓰기 위치 */
            d->spin_cycle = now;
            d->dirty = 1;
            d->dirty_tracks |= 1ull << t;
        }
        return 0;
    }
    if (c->iwm && !write && c->q6 && !c->q7)                /* IWM 상태: 비트 7 쓰기 금지, 5 모터 켜짐, 0~4 모드 */
        return (uint8_t)((d->wp ? 0x80 : 0) | (c->motor && !c->motor_off_at ? 0x20 : 0) | c->iwm_mode);
    if (write || (reg & 1)) {
        if (c->q6 && !c->q7) return d->wp ? 0x80 : 0x00;    /* 쓰기 금지 감지 (Q6H 뒤 Q7L 읽기) */
        return 0;
    }
    if (c->q6 || c->q7) return c->q6 && !c->q7 ? (d->wp ? 0x80 : 0) : 0;
    /* 읽기 래치 */
    if (!d->loaded || !motor_on(c, now)) return 0;
    if (d->wm.on) return d->reg;
    uint8_t n = d->nib[track_of(d)][d->pos];
    if (d->last_read_pos == d->pos + 1) return n & 0x7F;    /* 이 니블은 이미 받았음 */
    d->last_read_pos = d->pos + 1;
    return n;
}

int disk2_insert(Disk2 *c, int drive, const uint8_t *data, uint32_t size, int order, int wp, const char *name)
{
    Drive *d = &c->d[drive & 1];
    int ht = d->ht;
    if (size == DSK_SIZE) {
        for (int t = 0; t < NIB_TRACKS; t++) nib_encode_track(data, order, t, 254, d->nib[t]);
        d->is_nib = 0;
    } else if (size == NIB_SIZE) {
        for (int t = 0; t < NIB_TRACKS; t++) memcpy(d->nib[t], data + t * NIB_TRACK_LEN, NIB_TRACK_LEN);
        d->is_nib = 1;
    } else return -1;
    d->wm.on = 0;
    d->order = order;
    d->wp = wp;
    d->loaded = 1;
    d->dirty = 0;
    d->dirty_tracks = 0;
    d->ht = ht;
    d->pos = 0;
    d->last_read_pos = 0;
    int i = 0;
    for (; name && name[i] && i < 63; i++) d->name[i] = name[i];
    d->name[i] = 0;
    return 0;
}

void disk2_eject(Disk2 *c, int drive)
{
    Drive *d = &c->d[drive & 1];
    d->loaded = 0;
    d->dirty = 0;
    d->name[0] = 0;
}

int disk2_save(Disk2 *c, int drive, uint8_t *out, uint32_t max)
{
    Drive *d = &c->d[drive & 1];
    if (!d->loaded) return -1;
    if (d->wm.on) return woz_save(d, out, max);
    if (d->is_nib) {
        if (max < NIB_SIZE) return -1;
        for (int t = 0; t < NIB_TRACKS; t++) memcpy(out + t * NIB_TRACK_LEN, d->nib[t], NIB_TRACK_LEN);
        return NIB_SIZE;
    }
    if (max < DSK_SIZE) return -1;
    memset(out, 0, DSK_SIZE);
    for (int t = 0; t < NIB_TRACKS; t++)
        if (nib_decode_track(d->nib[t], NIB_TRACK_LEN, d->order, t, out) != 0xFFFF) return -1;
    return DSK_SIZE;
}

/* ------------------------------------------------------------------ */
/* WOZ 파일 (https://applesaucefdc.com/woz/reference2/)                   */
/* ------------------------------------------------------------------ */
static uint32_t rd32(const uint8_t *p) { return (uint32_t)p[0] | (uint32_t)p[1] << 8 | (uint32_t)p[2] << 16 | (uint32_t)p[3] << 24; }
static uint32_t crc32_woz(const uint8_t *p, uint32_t n)
{
    uint32_t c = 0xFFFFFFFFu;
    while (n--) { c ^= *p++; for (int k = 0; k < 8; k++) c = c & 1 ? 0xEDB88320u ^ (c >> 1) : c >> 1; }
    return ~c;
}
int disk2_insert_woz(Disk2 *c, int drive, const uint8_t *data, uint32_t size, int wp, const char *name)
{
    Drive *d = &c->d[drive & 1];
    if (size < 12 || data[0] != 'W' || data[1] != 'O' || data[2] != 'Z' || (data[3] != '1' && data[3] != '2') || data[4] != 0xFF) return -1;
    int ver = data[3] - '0';
    const uint8_t *info = 0, *tmap = 0, *trks = 0;
    uint32_t trks_len = 0;
    for (uint32_t o = 12; o + 8 <= size; ) {
        uint32_t id = rd32(data + o), len = rd32(data + o + 4);
        if (o + 8 + len > size) break;
        if (id == 0x4F464E49u) info = data + o + 8;             /* INFO */
        else if (id == 0x50414D54u) tmap = data + o + 8;        /* TMAP */
        else if (id == 0x534B5254u) { trks = data + o + 8; trks_len = len; }   /* TRKS */
        o += 8 + len;
    }
    if (!info || !tmap || !trks || info[1] != 1) return -1;     /* 5.25인치만 */
    WozMeta m;
    memset(&m, 0, sizeof m);
    m.on = 1; m.ver = (uint8_t)ver;
    memcpy(m.info, info, 60);
    m.bit_time = ver >= 2 && info[0] >= 2 && info[39] ? info[39] : 32;
    memcpy(m.tmap, tmap, 160);
    int maxt = -1;
    for (int q = 0; q < 160; q++) if (m.tmap[q] != 0xFF && m.tmap[q] > maxt) maxt = m.tmap[q];
    if (maxt >= WOZ_TRACKS) return -4;
    m.ntrk = maxt + 1;
    memset(d->woz, 0, sizeof d->woz);
    for (int t = 0; t <= maxt; t++) {
        if (ver == 1) {                                         /* TRK 6656바이트: 비트 6646, 쓴 바이트 2, 비트 수 2 */
            if ((uint32_t)(t + 1) * 6656 > trks_len) return -1;
            const uint8_t *e = trks + t * 6656;
            uint32_t bits = (uint32_t)(e[6648] | e[6649] << 8);
            if (bits > 6646 * 8) bits = 6646 * 8;
            memcpy(d->woz[t], e, (bits + 7) / 8);
            m.bits[t] = bits;
        } else {                                                /* TRK 8바이트: 시작 블록, 블록 수, 비트 수 */
            const uint8_t *e = trks + t * 8;
            uint32_t start = (uint32_t)(e[0] | e[1] << 8) * 512, blocks = (uint32_t)(e[2] | e[3] << 8), bits = rd32(e + 4);
            if (!blocks) continue;
            if (bits > WOZ_TRACK_BYTES * 8u) return -4;
            if (start + (bits + 7) / 8 > size) return -1;
            memcpy(d->woz[t], data + start, (bits + 7) / 8);
            m.bits[t] = bits;
        }
    }
    int ht = d->ht;
    d->wm = m;
    d->wp = wp || info[2];
    d->loaded = 1; d->dirty = 0; d->dirty_tracks = 0; d->is_nib = 0; d->order = ORDER_DOS;
    d->ht = ht; d->pos = 0; d->bitpos = 0; d->frac = 0; d->acc = d->reg = d->hold = d->zeros = 0; d->last_read_pos = 0;
    int i = 0;
    for (; name && name[i] && i < 63; i++) d->name[i] = name[i];
    d->name[i] = 0;
    return 0;
}
/* WOZ2로 다시 만들기: 머리 1536바이트(INFO·TMAP·TRKS 표) + 트랙마다 512바이트 블록 */
static int woz_save(const Drive *d, uint8_t *out, uint32_t max)
{
    uint32_t total = 1536;
    for (int t = 0; t < d->wm.ntrk; t++) total += (d->wm.bits[t] + 4095) / 4096 * 512;
    if (max < total) return -1;
    memset(out, 0, total);
    memcpy(out, "WOZ2\xFF\n\r\n", 8);
    uint8_t *p = out + 12;
    memcpy(p, "INFO", 4); p[4] = 60; memcpy(p + 8, d->wm.info, 60);
    uint8_t *inf = p + 8;
    if (inf[0] < 2) { inf[0] = 2; inf[37] = 1; inf[38] = 0; inf[39] = d->wm.bit_time ? d->wm.bit_time : 32; inf[40] = inf[41] = inf[42] = inf[43] = 0; }
    uint32_t largest = 0;
    for (int t = 0; t < d->wm.ntrk; t++) { uint32_t b = (d->wm.bits[t] + 4095) / 4096; if (b > largest) largest = b; }
    inf[44] = (uint8_t)largest; inf[45] = (uint8_t)(largest >> 8);
    inf[2] = 0;                                                 /* 쓰기 금지는 설정이 정함 */
    p += 68;
    memcpy(p, "TMAP", 4); p[4] = 160; memcpy(p + 8, d->wm.tmap, 160);
    p += 168;
    memcpy(p, "TRKS", 4);
    uint32_t tl = total - 1536 + 1280;
    p[4] = (uint8_t)tl; p[5] = (uint8_t)(tl >> 8); p[6] = (uint8_t)(tl >> 16); p[7] = (uint8_t)(tl >> 24);
    uint8_t *ent = p + 8;
    uint32_t blk = 3;
    for (int t = 0; t < d->wm.ntrk; t++) {
        uint32_t nb = (d->wm.bits[t] + 4095) / 4096, bits = d->wm.bits[t];
        if (!bits) continue;
        ent[t * 8] = (uint8_t)blk; ent[t * 8 + 1] = (uint8_t)(blk >> 8); ent[t * 8 + 2] = (uint8_t)nb; ent[t * 8 + 3] = (uint8_t)(nb >> 8);
        ent[t * 8 + 4] = (uint8_t)bits; ent[t * 8 + 5] = (uint8_t)(bits >> 8); ent[t * 8 + 6] = (uint8_t)(bits >> 16); ent[t * 8 + 7] = (uint8_t)(bits >> 24);
        memcpy(out + blk * 512, d->woz[t], (bits + 7) / 8);
        blk += nb;
    }
    uint32_t crc = crc32_woz(out + 12, total - 12);
    out[8] = (uint8_t)crc; out[9] = (uint8_t)(crc >> 8); out[10] = (uint8_t)(crc >> 16); out[11] = (uint8_t)(crc >> 24);
    return (int)total;
}

int disk2_busy(const Disk2 *c, uint64_t now)
{
    return disk2_active(c, now) && now - c->last_io < 20408u;      /* 20 ms */
}

unsigned disk2_active(const Disk2 *c, uint64_t now)
{
    if (!c->motor || (c->motor_off_at && now >= c->motor_off_at)) return 0;
    return 1u << c->cur;
}
