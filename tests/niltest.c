/* 만든이: KimTaeWoo
 * 도와준이: Lee.J.H */
/* niltest.c - 6&2 섹터·트랙 왕복: 무작위 이미지 → 니블 → 섹터가 같은지 (DOS·ProDOS 순서) */
#include "../src/nib.h"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
static uint8_t img[DSK_SIZE], back[DSK_SIZE], trk[NIB_TRACK_LEN];
int main(void)
{
    int fails = 0;
    srand(1);
    for (int order = 0; order < 2; order++) {
        for (int i = 0; i < DSK_SIZE; i++) img[i] = (uint8_t)rand();
        memset(back, 0, sizeof back);
        for (int t = 0; t < NIB_TRACKS; t++) {
            nib_encode_track(img, order, t, 254, trk);
            unsigned f = nib_decode_track(trk, NIB_TRACK_LEN, order, t, back);
            if (f != 0xFFFF) { printf("track %d sectors %04X\n", t, f); fails++; }
        }
        if (memcmp(img, back, sizeof img)) { printf("order %d: data differs\n", order); fails++; }
    }
    /* 알려진 값: 모두 0인 섹터 = 342개 0x96 + 체크섬 0x96 */
    uint8_t z[256] = { 0 }, o[343];
    nib_encode_sector(z, o);
    for (int i = 0; i < 343; i++) if (o[i] != 0x96) { fails++; printf("zero sector nibble %d = %02X\n", i, o[i]); break; }
    /* 바이트 하나의 아래 2비트가 들어가는 자리: data[0]=1 → aux[85]=2(거꾸로) → 첫 니블 = table[2] = 0x9A */
    z[0] = 1; nib_encode_sector(z, o);
    if (o[0] != 0x9A || o[1] != 0x9A) { fails++; printf("byte0 bit0 placement %02X %02X\n", o[0], o[1]); }
    printf("niltest: %s\n", fails ? "FAIL" : "all passed");
    return fails != 0;
}
