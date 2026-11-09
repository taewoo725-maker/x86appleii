/* 만든이: KimTaeWoo
 * 도와준이: Lee.J.H */
/*
 * nib.h - 5.25인치 디스크 이미지 ↔ 니블 트랙 (설계서 §6.2)
 *
 * 섹터 이미지(.dsk/.do = DOS 3.3 순서, .po = ProDOS 순서, 140 KB)를 DOS 3.3 형식 니블 트랙으로 만들고
 * (6&2 GCR, 주소 필드 D5 AA 96, 데이터 필드 D5 AA AD, 끝 DE AA EB), 고친 트랙을 다시 섹터로 되돌린다.
 */
#ifndef NIB_H
#define NIB_H
#include <stdint.h>

#define NIB_TRACKS     35
#define NIB_TRACK_LEN  6656            /* .nib 파일 트랙 길이 (232,960 / 35) */
#define DSK_SIZE       143360          /* 35 x 16 x 256 */
#define NIB_SIZE       (NIB_TRACKS * NIB_TRACK_LEN)

enum { ORDER_DOS = 0, ORDER_PRODOS = 1 };

/* 섹터 이미지 한 트랙(4 KB) → 니블 트랙 (길이 NIB_TRACK_LEN, 나머지는 동기 FF) */
void nib_encode_track(const uint8_t *img, int order, int track, int volume, uint8_t *out);
/* 물리 섹터 16개 → 니블 트랙 */
void nib_encode_track_phys(const uint8_t *const phys[16], int track, int volume, uint8_t *out);
/* 니블 트랙에서 물리 섹터 하나 (track < 0 = 트랙 번호 안 봄). 성공 0 */
int nib_read_phys(const uint8_t *nib, int len, int track, int sector, uint8_t *out, int *vol);
/* 니블 트랙 → 섹터 이미지 한 트랙. 찾은 섹터 비트맵 반환 (0xFFFF = 16개 모두) */
unsigned nib_decode_track(const uint8_t *nib, int len, int order, int track, uint8_t *img);
/* 6&2 한 섹터: 256바이트 → 343 니블 (마지막 = 체크섬), 그리고 거꾸로 (성공 0) */
void nib_encode_sector(const uint8_t *data, uint8_t *out343);
int nib_decode_sector(const uint8_t *in343, uint8_t *data);

extern const uint8_t nib_write_table[64];
extern const uint8_t nib_dos_skew[16];       /* 물리 섹터 → DOS 3.3 논리 섹터 */
extern const uint8_t nib_prodos_skew[16];    /* 물리 섹터 → ProDOS 순서 (.po) 섹터 */
#endif
