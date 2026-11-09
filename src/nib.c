/* 만든이: KimTaeWoo
 * 도와준이: Lee.J.H */
/*
 * nib.c - 6&2 GCR 니블 변환 (설계서 §6.2). DOS 3.3 RWTS(PRENIBL/WRITE16/READ16/POSTNIBL)와 같은 배치:
 *
 *   보조 버퍼 aux[0..85]: aux[x]의 비트 5-4, 3-2, 1-0 = 데이터 바이트 (257-x), (171-x), (85-x)의 아래 2비트를
 *                          거꾸로(비트 0 → 위, 비트 1 → 아래). (257-x)는 x = 0, 1일 때 1, 0
 *   주 버퍼  prim[y] = data[y] >> 2
 *   디스크에 쓰는 342값 순서 = aux[85], aux[84] ... aux[0], prim[0] ... prim[255],
 *   각 값은 앞 값과 XOR, 마지막에 prim[255](체크섬) 하나 더 → 343 니블 (nib_write_table로 바꿈)
 */
#include "nib.h"
#include <string.h>

const uint8_t nib_write_table[64] = {
    0x96, 0x97, 0x9A, 0x9B, 0x9D, 0x9E, 0x9F, 0xA6, 0xA7, 0xAB, 0xAC, 0xAD, 0xAE, 0xAF, 0xB2, 0xB3,
    0xB4, 0xB5, 0xB6, 0xB7, 0xB9, 0xBA, 0xBB, 0xBC, 0xBD, 0xBE, 0xBF, 0xCB, 0xCD, 0xCE, 0xCF, 0xD3,
    0xD6, 0xD7, 0xD9, 0xDA, 0xDB, 0xDC, 0xDD, 0xDE, 0xDF, 0xE5, 0xE6, 0xE7, 0xE9, 0xEA, 0xEB, 0xEC,
    0xED, 0xEE, 0xEF, 0xF2, 0xF3, 0xF4, 0xF5, 0xF6, 0xF7, 0xF9, 0xFA, 0xFB, 0xFC, 0xFD, 0xFE, 0xFF,
};
const uint8_t nib_dos_skew[16] = { 0, 7, 14, 6, 13, 5, 12, 4, 11, 3, 10, 2, 9, 1, 8, 15 };
const uint8_t nib_prodos_skew[16] = { 0, 8, 1, 9, 2, 10, 3, 11, 4, 12, 5, 13, 6, 14, 7, 15 };

static inline uint8_t rev2(uint8_t b) { return (uint8_t)(((b & 1) << 1) | ((b >> 1) & 1)); }

void nib_encode_sector(const uint8_t *data, uint8_t *out)
{
    uint8_t v[342];
    for (int x = 0; x < 86; x++) {
        int y1 = (257 - x) & 0xFF, y2 = 171 - x, y3 = 85 - x;
        v[85 - x] = (uint8_t)((rev2(data[y1]) << 4) | (rev2(data[y2]) << 2) | rev2(data[y3]));
    }
    for (int y = 0; y < 256; y++) v[86 + y] = data[y] >> 2;
    uint8_t prev = 0;
    for (int i = 0; i < 342; i++) { out[i] = nib_write_table[v[i] ^ prev]; prev = v[i]; }
    out[342] = nib_write_table[prev];
}

static uint8_t read_table[256];
static int read_table_ok;
static void make_read_table(void)
{
    memset(read_table, 0xFF, sizeof read_table);
    for (int i = 0; i < 64; i++) read_table[nib_write_table[i]] = (uint8_t)i;
    read_table_ok = 1;
}

/* 343 니블 → 256바이트 (POSTNIBL과 같이: 바이트 y의 아래 2비트 = aux[85 - (y mod 86)]의 (y / 86)번째 2비트 묶음).
 * 성공 0, 모르는 니블 -1, 체크섬 틀림 -2 */
int nib_decode_sector(const uint8_t *in, uint8_t *data)
{
    if (!read_table_ok) make_read_table();
    uint8_t v[342], prev = 0;
    for (int i = 0; i < 343; i++) {
        uint8_t t = read_table[in[i]];
        if (t == 0xFF) return -1;
        if (i == 342) { if (t != prev) return -2; break; }
        prev ^= t;
        v[i] = prev;
    }
    for (int y = 0; y < 256; y++) {
        uint8_t a = v[y % 86];                                  /* = aux[85 - (y mod 86)] */
        data[y] = (uint8_t)((v[86 + y] << 2) | rev2((a >> (2 * (y / 86))) & 3));
    }
    return 0;
}

static int put44(uint8_t *o, int n, uint8_t v) { o[n] = (uint8_t)((v >> 1) | 0xAA); o[n + 1] = (uint8_t)(v | 0xAA); return n + 2; }

/* 물리 섹터 16개(phys[p] = 물리 섹터 p의 256바이트)로 니블 트랙 만들기 */
void nib_encode_track_phys(const uint8_t *const phys[16], int track, int volume, uint8_t *out)
{
    int n = 0;
    memset(out, 0xFF, NIB_TRACK_LEN);
    n += 48;                                                    /* 앞 틈 */
    for (int ps = 0; ps < 16; ps++) {
        out[n++] = 0xD5; out[n++] = 0xAA; out[n++] = 0x96;
        n = put44(out, n, (uint8_t)volume);
        n = put44(out, n, (uint8_t)track);
        n = put44(out, n, (uint8_t)ps);
        n = put44(out, n, (uint8_t)(volume ^ track ^ ps));
        out[n++] = 0xDE; out[n++] = 0xAA; out[n++] = 0xEB;
        n += 6;                                                 /* 틈 2 */
        out[n++] = 0xD5; out[n++] = 0xAA; out[n++] = 0xAD;
        nib_encode_sector(phys[ps], out + n);
        n += 343;
        out[n++] = 0xDE; out[n++] = 0xAA; out[n++] = 0xEB;
        n += 27;                                                /* 틈 3 */
    }
}

void nib_encode_track(const uint8_t *img, int order, int track, int volume, uint8_t *out)
{
    const uint8_t *skew = order == ORDER_PRODOS ? nib_prodos_skew : nib_dos_skew;
    const uint8_t *phys[16];
    for (int ps = 0; ps < 16; ps++) phys[ps] = img + (track * 16 + skew[ps]) * 256;
    nib_encode_track_phys(phys, track, volume, out);
}

static uint8_t g44(const uint8_t *p) { return (uint8_t)(((p[0] << 1) | 1) & p[1]); }

/* 물리 섹터 하나 찾아 복호 (track < 0이면 주소 필드의 트랙을 안 봄). 성공 0, 볼륨을 *vol에 */
int nib_read_phys(const uint8_t *nib, int len, int track, int sector, uint8_t *out, int *vol)
{
    uint8_t buf[343];
    for (int i = 0; i < len; i++) {
        #define AT(k) nib[(i + (k)) % len]
        if (AT(0) != 0xD5 || AT(1) != 0xAA || AT(2) != 0x96) continue;
        uint8_t h[8];
        for (int k = 0; k < 8; k++) h[k] = AT(3 + k);
        int v = g44(h), trk = g44(h + 2), sec = g44(h + 4), chk = g44(h + 6);
        if ((v ^ trk ^ sec) != chk || sec != sector || (track >= 0 && trk != track)) continue;
        for (int j = 11; j < 11 + 40; j++) {
            if (AT(j) == 0xD5 && AT(j + 1) == 0xAA && AT(j + 2) == 0xAD) {
                for (int k = 0; k < 343; k++) buf[k] = AT(j + 3 + k);
                if (nib_decode_sector(buf, out)) return -2;
                if (vol) *vol = v;
                return 0;
            }
        }
        #undef AT
    }
    return -1;
}

unsigned nib_decode_track(const uint8_t *nib, int len, int order, int track, uint8_t *img)
{
    const uint8_t *skew = order == ORDER_PRODOS ? nib_prodos_skew : nib_dos_skew;
    unsigned found = 0;
    uint8_t buf[512];
    for (int i = 0; i < len; i++) {                             /* 트랙을 한 바퀴 (끝에서 처음으로 이어 읽음) */
        #define AT(k) nib[(i + (k)) % len]
        if (AT(0) != 0xD5 || AT(1) != 0xAA || AT(2) != 0x96) continue;
        uint8_t h[8];
        for (int k = 0; k < 8; k++) h[k] = AT(3 + k);
        int vol = g44(h), trk = g44(h + 2), sec = g44(h + 4), chk = g44(h + 6);
        if ((vol ^ trk ^ sec) != chk || trk != track || sec > 15) continue;
        for (int j = 11; j < 11 + 40; j++) {                    /* 데이터 필드 찾기 */
            if (AT(j) == 0xD5 && AT(j + 1) == 0xAA && AT(j + 2) == 0xAD) {
                for (int k = 0; k < 343; k++) buf[k] = AT(j + 3 + k);
                uint8_t data[256];
                if (!nib_decode_sector(buf, data)) {
                    memcpy(img + (track * 16 + skew[sec]) * 256, data, 256);
                    found |= 1u << sec;
                }
                break;
            }
        }
        #undef AT
    }
    return found;
}
