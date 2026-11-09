/* 만든이: KimTaeWoo
 * 도와준이: Lee.J.H */
/*
 * mockingboard.h - Mockingboard 소리 카드 (0.6, 설계서 §18): 6522 VIA 2개 + AY-3-8910 PSG 2개
 *
 *   $Cn00~$Cn7F  VIA 1 (레지스터 = 주소 & 15) → PSG 1 (왼쪽)
 *   $Cn80~$CnFF  VIA 2                        → PSG 2 (오른쪽)
 *   PSG 제어: VIA 포트 B  PB0 = BC1, PB1 = BDIR, PB2 = /RESET  (BDIR BC1: 00 쉼, 01 읽기, 10 쓰기, 11 주소 고르기)
 *             VIA 포트 A = 데이터 버스
 *   IRQ: VIA 타이머 1 (음악 재생기가 보통 1/60초 주기로 씀)
 * 소리는 48 kHz 표본 단위로, 레지스터를 쓸 때마다 그 사이클까지 미리 그려 둔다 (프레임 안 시각이 맞음).
 * 본체는 실수 연산을 안 쓰므로 전부 정수. 동작은 AppleWin(6522)·Fuse(AY) 열린 소스를 따랐다 (GPL v2 이상, mockingboard.c 머리말).
 */
#ifndef MOCKINGBOARD_H
#define MOCKINGBOARD_H
#include <stdint.h>

typedef struct {
    uint8_t ora, orb, ddra, ddrb, acr, pcr, ifr, ier, sr;
    uint16_t t1_latch, t2_latch;
    int64_t t1_left, t2_left;           /* 다음 0 지남까지 남은 사이클 */
    int t1_armed, t2_armed;             /* 한 번만(one-shot) 타이머: 아직 울릴 수 있음 */
    uint64_t last;                      /* 타이머를 맞춘 사이클 */
} Via6522;

typedef struct {
    uint8_t reg[16], addr;
    uint32_t tcnt[3], ncnt, ecnt;       /* 분주 카운터 */
    uint8_t tout[3], nout;
    uint32_t lfsr;
    int env_step, env_hold, env_alt, env_dir, env_hold_done;   /* 엔벨로프 (Fuse): 음량 0~15, 바퀴 안 단계, 첫 바퀴, 거꾸로, 멈춤 */
} Ay8910;

#define MB_MAX_SAMPLES 1024
typedef struct {
    Via6522 via[2];
    Ay8910 ay[2];
    int64_t samp_t;                     /* 다음 표본의 시작 (프레임 시작 기준, 사이클 x 65536) */
    int64_t tick_acc;                   /* PSG 분주 (사이클 x 65536 누적) */
    int16_t buf[MB_MAX_SAMPLES];        /* 이번 프레임에 그린 표본 */
    int nbuf;
    int32_t dc_x, dc_y;                 /* 직류 걸러내기 */
    uint32_t active;                    /* 이번 프레임에 소리를 냈으면 1 (상태 표시) */
} Mockingboard;

void mb_reset(Mockingboard *mb, uint64_t now);
uint8_t mb_read(Mockingboard *mb, uint8_t lo, uint64_t now, uint64_t frame_start);
void mb_write(Mockingboard *mb, uint8_t lo, uint8_t v, uint64_t now, uint64_t frame_start);
/* 타이머를 now까지 진행. IRQ 선 상태(0/1) 반환 */
int mb_advance(Mockingboard *mb, uint64_t now);
/* 다음 타이머 사건까지 남은 사이클 (없으면 큰 값) */
uint64_t mb_next_event(const Mockingboard *mb, uint64_t now);
/* 프레임 시작: 표본 시작 위치 (스피커와 같은 경계) */
void mb_frame_begin(Mockingboard *mb, int64_t first_sample_fx);
/* 프레임 끝까지 그리고 out[0..n)에 더함 */
void mb_mix(Mockingboard *mb, uint64_t now, uint64_t frame_start, int16_t *out, int n);
#endif
