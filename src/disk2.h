/* 만든이: KimTaeWoo
 * 도와준이: Lee.J.H */
/*
 * disk2.h - Disk II 컨트롤러 + 드라이브 2대 (설계서 §6.1)
 *
 *   $C0n0~$C0n7  스텝 모터 위상 0~3 끔/켬      $C0n8/9  모터 끔/켬 (끔은 약 1초 뒤)
 *   $C0nA/B      드라이브 1/2                   $C0nC/D  Q6 낮음/높음    $C0nE/F  Q7 낮음/높음
 *   (n = 8 + 슬롯, 보통 슬롯 6 → $C0E0~$C0EF)
 *
 * 디스크는 니블 트랙으로 들고 있고 회전은 사이클로 계산한다: 1니블 = 32사이클(4 µs x 8비트).
 * 읽기 래치: 머리가 새 니블에 오면 비트 7이 선 값, 한 번 읽으면 다음 니블까지 비트 7이 내려간 값
 * → RWTS의 "LDA $C08C,X / BPL" 고리가 니블마다 한 번씩만 받는다. 쓰기: 쓰기 모드에서 래치에 넣는 값마다 트랙에 이어 쓴다.
 *
 * 1.0 WOZ (.woz 1·2, 비트 단위 원본 이미지, 복사 방지 디스크): 트랙을 비트열로 들고, 4 µs(WOZ의 비트 시간)마다
 * 한 비트씩 읽기 시프트 레지스터에 넣는다. 비트 7이 서면 데이터 레지스터에 보이고 2비트 동안 유지 (LSS 근사).
 * 0이 3개 넘게 이어지면 MC3470처럼 아무 비트 (약한 비트 보호). 쓰기는 래치를 4 µs마다 한 비트씩 내보냄 (10비트 동기 바이트 그대로).
 * 1/4 트랙 지도(TMAP)는 반트랙 머리 위치 x 2로 찾는다.
 */
#ifndef DISK2_H
#define DISK2_H
#include <stdint.h>
#include "nib.h"

#define WOZ_TRACKS 48                   /* 서로 다른 트랙 (1/4 트랙 지도가 가리키는 것) */
#define WOZ_TRACK_BYTES 8192            /* 트랙당 65,536비트까지 */
typedef struct {
    uint8_t on, ver, bit_time, pad;     /* bit_time: 125 ns 단위 (보통 32 = 4 µs) */
    uint8_t tmap[160];                  /* 1/4 트랙 → 트랙 번호 (0xFF = 없음) */
    uint32_t bits[WOZ_TRACKS];          /* 트랙 비트 수 */
    uint8_t info[60];                   /* INFO 덩어리 (저장할 때 그대로) */
    int ntrk;
} WozMeta;

typedef struct {
    uint8_t nib[NIB_TRACKS][NIB_TRACK_LEN];
    uint8_t woz[WOZ_TRACKS][WOZ_TRACK_BYTES];   /* 1.0 WOZ 비트열 */
    WozMeta wm;
    uint32_t bitpos, frac;              /* WOZ: 트랙 안 비트 위치, 남은 시간 (1/256 사이클) */
    uint8_t acc, reg, hold, wshift, zeros;
    uint32_t rng;
    int loaded, wp, order, is_nib;      /* is_nib: .nib 그대로, 아니면 섹터 이미지 */
    int dirty;                          /* 바뀐 트랙이 있음 */
    uint64_t dirty_tracks;
    int ht;                             /* 머리 위치 (반트랙 0~68) */
    uint32_t pos;                       /* 지금 트랙 안 니블 위치 */
    uint32_t last_read_pos;             /* 비트 7을 이미 준 위치 (+1, 0 = 없음) */
    uint64_t spin_cycle;                /* pos를 맞춘 마지막 사이클 */
    char name[64];
} Drive;

typedef struct {
    Drive d[2];
    int cur;                            /* 고른 드라이브 0/1 */
    int motor;                          /* 모터 켜짐 */
    uint64_t motor_off_at;              /* 0이 아니면 이 사이클에 모터 꺼짐 */
    uint8_t phases;                     /* 켜진 위상 비트 */
    int q6, q7;
    uint8_t latch;                      /* 쓰기 래치 */
    uint32_t wptr;                      /* 쓰기 위치 */
    int writing;
    uint64_t last_io;                   /* 0.8.1: 마지막으로 컨트롤러를 건드린 사이클 (디스크 가속 판정) */
    uint8_t iwm, iwm_mode;              /* 2.1 //c: IWM (모드 레지스터 쓰기 = 모터 끔 + Q6H Q7H, 상태 = Q6H Q7L 읽기) */
} Disk2;

void disk2_init(Disk2 *c);
/* $C0n0~$C0nF 접근 (읽기·쓰기 공통, write면 v가 래치로). 읽은 값 반환 */
uint8_t disk2_io(Disk2 *c, int reg, int write, uint8_t v, uint64_t now);
/* 이미지 넣기: data/size (.dsk .do .po 143,360 / .nib 232,960). order는 섹터 이미지 순서. 성공 0 */
int disk2_insert(Disk2 *c, int drive, const uint8_t *data, uint32_t size, int order, int wp, const char *name);
void disk2_eject(Disk2 *c, int drive);
/* 되돌려 쓸 이미지 만들기 (원래 형식, 크기 반환). 섹터를 못 찾으면 -1 */
int disk2_save(Disk2 *c, int drive, uint8_t *out, uint32_t max);
/* 1.0: WOZ 1/2 파일 넣기 (성공 0, -1 형식 아님, -4 트랙이 너무 많음) */
int disk2_insert_woz(Disk2 *c, int drive, const uint8_t *data, uint32_t size, int wp, const char *name);
/* 모터 켜진 드라이브 비트 (상태 표시) */
unsigned disk2_active(const Disk2 *c, uint64_t now);
/* 0.8.1: 프로그램이 지금 디스크를 읽고 쓰는 중 (모터가 돌고 최근 20 ms 안에 접근). 모터가 멈추기를 기다리는 1초는 빼고 */
int disk2_busy(const Disk2 *c, uint64_t now);
#endif
