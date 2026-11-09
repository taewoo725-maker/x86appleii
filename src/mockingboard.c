/* 만든이: KimTaeWoo
 * 도와준이: Lee.J.H */
/*
 * mockingboard.c - Mockingboard: 6522 VIA 2개 + AY-3-8910 2개 (mockingboard.h 참고)
 *
 * 참고한 열린 소스 (GPL v2 이상):
 *   AppleWin (github.com/AppleWin/AppleWin) source/6522.cpp — 6522 타이머: 불러온 뒤 latch+2 사이클에 IRQ,
 *       자유 실행 주기 latch+2, IRB/IRA 읽기 = 출력 | (~DDR), 켤 때 T1 latch = $FFFF, 리셋 때 IER·IFR 지움
 *   Fuse ZX Spectrum 에뮬레이터의 sound.c (AppleWin source/AY8910.cpp) — AY 음량 표(실측), 잡음 17비트 RNG,
 *       엔벨로프 끝 처리(CONT·HOLD·ALT·ATTACK)
 * PSG 시계 = Apple II 시계 (1.0227 MHz). 분주는 시계/8 단위로 센다:
 *   톤: 주기 TP x 8 시계마다 출력 뒤집기 → f = 시계 / (16 x TP)
 *   잡음: 2 x NP 단위마다 17비트 LFSR 한 칸 → f = 시계 / (16 x NP)
 *   엔벨로프: 2 x EP 단위마다 한 단계 (16단계) → 한 바퀴 f = 시계 / (256 x EP)
 */
#include "mockingboard.h"
#include <string.h>

#define SAMP_FX  1393298LL                  /* 1,020,484.32 / 48,000 x 65536 (apple2.c와 같음) */
#define TICK_FX  (8LL << 16)                /* PSG 한 단위 = 8사이클 */

/* Fuse sound.c의 AY-3-8912 음량 (0x0000~0xFFFF 실측값) >> 8 */
static const uint16_t vol_tab[16] = { 0x00, 0x03, 0x05, 0x07, 0x0A, 0x0F, 0x15, 0x23, 0x2B, 0x43, 0x5A, 0x73, 0x92, 0xAF, 0xD9, 0xFF };

/* ------------------------------------------------------------------ */
/* AY-3-8910                                                            */
/* ------------------------------------------------------------------ */
static void ay_reset(Ay8910 *a)
{
    memset(a, 0, sizeof *a);
    a->lfsr = 1;
    a->reg[7] = 0xFF;                                       /* 모두 끔 */
}

/* 엔벨로프 (Fuse 방식): env_step = 지금 음량 0~15, env_dir = 거꾸로 가는 중(ALT), env_alt = 첫 바퀴 */
static void ay_env_restart(Ay8910 *a)
{
    a->env_step = (a->reg[13] & 4) ? 0 : 15;                /* ATTACK이면 0부터 올라감 */
    a->env_hold = 0;                                        /* 이번 바퀴 안의 단계 (0~15) */
    a->env_dir = 0;
    a->env_alt = 1;
    a->env_hold_done = 0;
    a->ecnt = 0;
}

static void ay_write(Ay8910 *a, uint8_t r, uint8_t v)
{
    static const uint8_t mask[16] = { 0xFF,0x0F,0xFF,0x0F,0xFF,0x0F,0x1F,0xFF,0x1F,0x1F,0x1F,0xFF,0xFF,0x0F,0xFF,0xFF };
    r &= 15;
    a->reg[r] = v & mask[r];
    if (r == 13) ay_env_restart(a);
}

static inline uint32_t ay_period(const Ay8910 *a, int ch)
{
    uint32_t p = a->reg[ch * 2] | (uint32_t)(a->reg[ch * 2 + 1] & 15) << 8;
    return p ? p : 1;
}

/* 한 단위 (8사이클) 진행 */
static void ay_tick(Ay8910 *a)
{
    for (int ch = 0; ch < 3; ch++)
        if (++a->tcnt[ch] >= ay_period(a, ch)) { a->tcnt[ch] = 0; a->tout[ch] ^= 1; }
    uint32_t np = a->reg[6] & 31;
    if (!np) np = 1;
    if (++a->ncnt >= np * 2) {                              /* 잡음 (Fuse): 17비트 RNG, 출력 = 비트 0 xor 비트 1이 바뀔 때 뒤집기 */
        a->ncnt = 0;
        if ((a->lfsr & 1) ^ ((a->lfsr >> 1) & 1)) a->nout ^= 1;
        a->lfsr |= ((a->lfsr & 1) ^ ((a->lfsr >> 2) & 1)) ? 0x20000 : 0;
        a->lfsr >>= 1;
    }
    uint32_t ep = a->reg[11] | (uint32_t)a->reg[12] << 8;
    if (!ep) ep = 1;
    if (++a->ecnt >= ep * 2) {                              /* 엔벨로프 한 단계 (Fuse) */
        uint8_t sh = a->reg[13];
        a->ecnt = 0;
        if (!a->env_hold_done) {
            int up = (sh & 4) ? 1 : -1;
            a->env_step += a->env_dir ? -up : up;
            if (a->env_step < 0) a->env_step = 0;
            if (a->env_step > 15) a->env_step = 15;
        }
        if (++a->env_hold >= 16) {                          /* 한 바퀴 끝 */
            a->env_hold = 0;
            if (!(sh & 8)) { a->env_step = 0; a->env_hold_done = 1; }          /* CONT 아님: 0에서 멈춤 */
            else if (sh & 1) {                                                  /* HOLD */
                if (a->env_alt && (sh & 2)) a->env_step = a->env_step ? 0 : 15;
                a->env_hold_done = 1;
            } else if (sh & 2) a->env_dir = !a->env_dir;                       /* ALT: 방향 바꿈 */
            else a->env_step = (sh & 4) ? 0 : 15;                              /* 되풀이 */
            a->env_alt = 0;
        }
    }
}

/* 지금 세 채널 합 (0 ~ 765) */
static uint32_t ay_out(const Ay8910 *a)
{
    uint32_t s = 0;
    uint8_t mix = a->reg[7];
    for (int ch = 0; ch < 3; ch++) {
        int t = a->tout[ch] | ((mix >> ch) & 1), n = a->nout | ((mix >> (ch + 3)) & 1);
        if (!(t && n)) continue;
        uint8_t amp = a->reg[8 + ch];
        int lv = (amp & 0x10) ? (a->env_step & 15) : (amp & 15);
        s += vol_tab[lv];
    }
    return s;
}

/* ------------------------------------------------------------------ */
/* 표본 그리기                                                          */
/* ------------------------------------------------------------------ */
static void render_to(Mockingboard *mb, int64_t t_fx)
{
    while (mb->samp_t + SAMP_FX <= t_fx && mb->nbuf < MB_MAX_SAMPLES) {
        uint32_t sum = 0, n = 0;
        mb->tick_acc += SAMP_FX;
        while (mb->tick_acc >= TICK_FX) {
            mb->tick_acc -= TICK_FX;
            ay_tick(&mb->ay[0]); ay_tick(&mb->ay[1]);
            sum += ay_out(&mb->ay[0]) + ay_out(&mb->ay[1]);
            n++;
        }
        int32_t x = (int32_t)(n ? sum / n : ay_out(&mb->ay[0]) + ay_out(&mb->ay[1])) * 16;  /* 0 ~ 24480 (채널 하나 최대 4080) */
        if (x) mb->active = 1;
        int32_t y = x - mb->dc_x + mb->dc_y - (mb->dc_y >> 8);  /* 직류 걸러내기 */
        mb->dc_x = x; mb->dc_y = y;
        if (y > 16000) y = 16000;
        if (y < -16000) y = -16000;
        mb->buf[mb->nbuf++] = (int16_t)y;
        mb->samp_t += SAMP_FX;
    }
}

void mb_frame_begin(Mockingboard *mb, int64_t first_sample_fx)
{
    mb->samp_t = first_sample_fx;
    mb->nbuf = 0;
}

void mb_mix(Mockingboard *mb, uint64_t now, uint64_t frame_start, int16_t *out, int n)
{
    render_to(mb, (int64_t)(now - frame_start) << 16);
    for (int i = 0; i < n && i < mb->nbuf; i++) {
        int32_t v = out[i] + mb->buf[i];
        out[i] = (int16_t)(v > 32767 ? 32767 : v < -32768 ? -32768 : v);
    }
}

/* ------------------------------------------------------------------ */
/* 6522 VIA                                                             */
/* ------------------------------------------------------------------ */
static void via_reset(Via6522 *v, uint64_t now)
{
    memset(v, 0, sizeof *v);
    v->t1_latch = 0xFFFF;                                   /* AppleWin: 켤 때 $FFFF (Mockingboard 찾는 프로그램이 셈) */
    v->t1_left = v->t2_left = 0x10000;
    v->last = now;
}

static void via_advance(Via6522 *v, uint64_t now)
{
    int64_t dt = (int64_t)(now - v->last);
    v->last = now;
    if (dt <= 0) return;
    v->t1_left -= dt;
    while (v->t1_left <= 0) {
        if (v->t1_armed) v->ifr |= 0x40;
        if (v->acr & 0x40) v->t1_left += (int64_t)v->t1_latch + 2;        /* 계속 (자유 실행) */
        else { v->t1_armed = 0; v->t1_left += 0x10000; }
    }
    v->t2_left -= dt;
    while (v->t2_left <= 0) {
        if (v->t2_armed) { v->ifr |= 0x20; v->t2_armed = 0; }
        v->t2_left += 0x10000;
    }
}

static int via_irq(const Via6522 *v) { return (v->ifr & v->ier & 0x7F) != 0; }

void mb_reset(Mockingboard *mb, uint64_t now)
{
    for (int i = 0; i < 2; i++) { via_reset(&mb->via[i], now); ay_reset(&mb->ay[i]); }
    mb->dc_x = mb->dc_y = 0;
}

int mb_advance(Mockingboard *mb, uint64_t now)
{
    via_advance(&mb->via[0], now);
    via_advance(&mb->via[1], now);
    return via_irq(&mb->via[0]) || via_irq(&mb->via[1]);
}

uint64_t mb_next_event(const Mockingboard *mb, uint64_t now)
{
    uint64_t best = ~0ull;
    for (int i = 0; i < 2; i++) {
        const Via6522 *v = &mb->via[i];
        int64_t left;
        if ((v->ier & 0x40) && (v->t1_armed || (v->acr & 0x40))) {
            left = v->t1_left - (int64_t)(now - v->last);
            if (left < 1) left = 1;
            if ((uint64_t)left < best) best = (uint64_t)left;
        }
        if ((v->ier & 0x20) && v->t2_armed) {
            left = v->t2_left - (int64_t)(now - v->last);
            if (left < 1) left = 1;
            if ((uint64_t)left < best) best = (uint64_t)left;
        }
    }
    return best;
}

/* 포트 B를 쓰면 PSG 제어 (PB0 BC1, PB1 BDIR, PB2 /RESET) */
static void psg_control(Mockingboard *mb, int n, uint8_t pb, uint64_t now, uint64_t frame_start)
{
    Ay8910 *a = &mb->ay[n];
    uint8_t data = mb->via[n].ora;
    render_to(mb, (int64_t)(now - frame_start) << 16);      /* 바뀌기 전 소리를 이 시각까지 */
    if (!(pb & 4)) { ay_reset(a); return; }
    switch (pb & 3) {
    case 2: ay_write(a, a->addr, data); break;              /* 쓰기 */
    case 3: a->addr = data & 15; break;                     /* 주소 고르기 */
    default: break;                                         /* 쉼 / 읽기 */
    }
}

uint8_t mb_read(Mockingboard *mb, uint8_t lo, uint64_t now, uint64_t frame_start)
{
    (void)frame_start;
    Via6522 *v = &mb->via[(lo >> 7) & 1];
    via_advance(v, now);
    switch (lo & 15) {
    case 0x0: return (uint8_t)(v->orb | (v->ddrb ^ 0xFF));  /* 입력 핀은 1 (AppleWin GH#1260) */
    case 0x1: case 0xF: {
        int n = (lo >> 7) & 1;
        if ((v->orb & 7) == 5) return mb->ay[n].reg[mb->ay[n].addr];   /* PSG 읽기: AY가 버스를 몲 */
        return (uint8_t)(v->ora | (v->ddra ^ 0xFF));
    }
    case 0x2: return v->ddrb;
    case 0x3: return v->ddra;
    case 0x4: v->ifr &= (uint8_t)~0x40; return (uint8_t)((v->t1_left - 2) & 0xFF);
    case 0x5: return (uint8_t)(((v->t1_left - 2) >> 8) & 0xFF);
    case 0x6: return (uint8_t)(v->t1_latch & 0xFF);
    case 0x7: return (uint8_t)(v->t1_latch >> 8);
    case 0x8: v->ifr &= (uint8_t)~0x20; return (uint8_t)((v->t2_left - 2) & 0xFF);
    case 0x9: return (uint8_t)(((v->t2_left - 2) >> 8) & 0xFF);
    case 0xA: return v->sr;
    case 0xB: return v->acr;
    case 0xC: return v->pcr;
    case 0xD: return (uint8_t)((v->ifr & 0x7F) | (via_irq(v) ? 0x80 : 0));
    case 0xE: return (uint8_t)(v->ier | 0x80);
    }
    return 0;
}

void mb_write(Mockingboard *mb, uint8_t lo, uint8_t val, uint64_t now, uint64_t frame_start)
{
    int n = (lo >> 7) & 1;
    Via6522 *v = &mb->via[n];
    via_advance(v, now);
    switch (lo & 15) {
    case 0x0: v->orb = val; psg_control(mb, n, val, now, frame_start); break;
    case 0x1: case 0xF: v->ora = val; break;
    case 0x2: v->ddrb = val; break;
    case 0x3: v->ddra = val; break;
    case 0x4: case 0x6: v->t1_latch = (uint16_t)((v->t1_latch & 0xFF00) | val); break;
    case 0x5:
        v->t1_latch = (uint16_t)((v->t1_latch & 0x00FF) | val << 8);
        v->t1_left = (int64_t)v->t1_latch + 2;               /* AppleWin: latch + 2사이클 뒤 IRQ */
        v->ifr &= (uint8_t)~0x40;
        v->t1_armed = 1;
        break;
    case 0x7: v->t1_latch = (uint16_t)((v->t1_latch & 0x00FF) | val << 8); v->ifr &= (uint8_t)~0x40; break;
    case 0x8: v->t2_latch = (uint16_t)((v->t2_latch & 0xFF00) | val); break;
    case 0x9:
        v->t2_latch = (uint16_t)((v->t2_latch & 0x00FF) | val << 8);
        v->t2_left = (int64_t)v->t2_latch + 2;
        v->ifr &= (uint8_t)~0x20;
        v->t2_armed = 1;
        break;
    case 0xA: v->sr = val; break;
    case 0xB: v->acr = val; break;
    case 0xC: v->pcr = val; break;
    case 0xD: v->ifr &= (uint8_t)~(val & 0x7F); break;
    case 0xE: if (val & 0x80) v->ier |= val & 0x7F; else v->ier &= (uint8_t)~(val & 0x7F); break;
    }
}
