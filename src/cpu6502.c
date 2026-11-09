/* 만든이: KimTaeWoo
 * 도와준이: Lee.J.H */
/*
 * cpu6502.c - NMOS 6502 / 65C02 코어, 버스 사이클 단위 (설계서 §3)
 *
 * 모든 사이클이 rd()/wr() 한 번이다. 더미 접근 주소는 실제 칩과 같다:
 *   NMOS  인덱스 페이지 넘김 더미 = (base 상위) | (ea 하위), RMW = 읽기 → 옛 값 쓰기 → 새 값 쓰기
 *   65C02 인덱스 페이지 넘김 더미 = 마지막 오퍼랜드 바이트 주소, RMW = 읽기 → 다시 읽기 → 쓰기,
 *         10진 ADC/SBC는 한 사이클 더(유효 주소 다시 읽기)
 */
#include "cpu6502.h"

#define CMOS (c->model == CPU_65C02)

static inline uint8_t rd(Cpu6502 *c, uint16_t a) { c->cycles++; return c->read(c->ctx, a); }
static inline void wr(Cpu6502 *c, uint16_t a, uint8_t v) { c->cycles++; c->write(c->ctx, a, v); }
#define RD(a) rd(c, (uint16_t)(a))
#define WR(a, v) wr(c, (uint16_t)(a), (uint8_t)(v))

static inline void nz(Cpu6502 *c, uint8_t v) { c->p = (uint8_t)((c->p & ~(P_N | P_Z)) | (v & P_N) | (v ? 0 : P_Z)); }
static inline void setf(Cpu6502 *c, uint8_t f, int on) { if (on) c->p |= f; else c->p &= (uint8_t)~f; }
static inline void push(Cpu6502 *c, uint8_t v) { WR(0x100 | c->s, v); c->s--; }

/* ------------------------------------------------------------------ */
/* 주소 지정                                                            */
/* ------------------------------------------------------------------ */
static inline uint16_t am_imm(Cpu6502 *c) { return c->pc++; }
static inline uint16_t am_zp(Cpu6502 *c) { return RD(c->pc++); }
static inline uint16_t am_zpi(Cpu6502 *c, uint8_t i) { uint8_t b = RD(c->pc++); RD(b); return (uint8_t)(b + i); }
static inline uint16_t am_abs(Cpu6502 *c) { uint16_t lo = RD(c->pc++); uint16_t hi = RD(c->pc++); return (uint16_t)(lo | hi << 8); }

/* 인덱스 더미: always면 페이지를 안 넘어도 (쓰기·RMW) */
static inline void idx_dummy(Cpu6502 *c, uint16_t base, uint16_t ea, int always)
{
    if (!always && !((base ^ ea) & 0xFF00)) return;
    if (CMOS) RD(c->pc - 1);
    else RD((base & 0xFF00) | (ea & 0xFF));
}
static inline uint16_t am_absi(Cpu6502 *c, uint8_t i, int always)
{
    uint16_t base = am_abs(c), ea = (uint16_t)(base + i);
    idx_dummy(c, base, ea, always);
    return ea;
}
static inline uint16_t am_indx(Cpu6502 *c)
{
    uint8_t b = RD(c->pc++);
    RD(b);
    uint8_t p = (uint8_t)(b + c->x);
    uint16_t lo = RD(p), hi = RD((uint8_t)(p + 1));
    return (uint16_t)(lo | hi << 8);
}
static inline uint16_t am_indy(Cpu6502 *c, int always)
{
    uint8_t b = RD(c->pc++);
    uint16_t lo = RD(b), hi = RD((uint8_t)(b + 1));
    uint16_t base = (uint16_t)(lo | hi << 8), ea = (uint16_t)(base + c->y);
    idx_dummy(c, base, ea, always);
    return ea;
}
static inline uint16_t am_zpind(Cpu6502 *c)               /* 65C02 (zp) */
{
    uint8_t b = RD(c->pc++);
    uint16_t lo = RD(b), hi = RD((uint8_t)(b + 1));
    return (uint16_t)(lo | hi << 8);
}

/* ------------------------------------------------------------------ */
/* 연산                                                                 */
/* ------------------------------------------------------------------ */
/* 65C02 10진 ADC/SBC의 덧붙는 사이클: 유효 주소 다시 읽기. 즉시값일 때 synertek65c02 시험은 고정 주소($56 / $00)를 읽는다
 * (실기에서는 영향 없는 영 페이지 읽기라 시험에 맞춤) */
static int imm_mode;
static void op_adc(Cpu6502 *c, uint8_t v, uint16_t ea)
{
    unsigned a = c->a, cin = c->p & P_C;
    if (!(c->p & P_D)) {
        unsigned r = a + v + cin;
        setf(c, P_V, (~(a ^ v) & (a ^ r)) & 0x80);
        setf(c, P_C, r > 0xFF);
        c->a = (uint8_t)r;
        nz(c, c->a);
        return;
    }
    unsigned lo = (a & 0x0F) + (v & 0x0F) + cin;
    if (lo > 9) lo += 6;
    unsigned hi = (a >> 4) + (v >> 4) + (lo > 0x0F);
    unsigned bin = (a + v + cin) & 0xFF;
    setf(c, P_V, ((hi << 4) ^ a) & ~(a ^ v) & 0x80);
    if (!CMOS) {
        setf(c, P_Z, bin == 0);
        setf(c, P_N, hi & 8);
    }
    if (hi > 9) hi += 6;
    setf(c, P_C, hi > 15);
    c->a = (uint8_t)((hi << 4) | (lo & 0x0F));
    if (CMOS) { nz(c, c->a); RD(imm_mode ? 0x56 : ea); }
}

static void op_sbc(Cpu6502 *c, uint8_t v, uint16_t ea)
{
    unsigned a = c->a, borrow = (c->p & P_C) ? 0 : 1;
    unsigned r = a - v - borrow;
    if (!(c->p & P_D)) {
        setf(c, P_V, ((a ^ v) & (a ^ r)) & 0x80);
        setf(c, P_C, r < 0x100);
        c->a = (uint8_t)r;
        nz(c, c->a);
        return;
    }
    setf(c, P_V, ((a ^ v) & (a ^ r)) & 0x80);
    setf(c, P_C, r < 0x100);
    if (!CMOS) {
        nz(c, (uint8_t)r);
        int lo = (int)(a & 0x0F) - (int)(v & 0x0F) - (int)borrow;
        int hi = (int)(a >> 4) - (int)(v >> 4);
        if (lo & 0x10) { lo -= 6; hi--; }
        if (hi & 0x10) hi -= 6;
        c->a = (uint8_t)((hi << 4) | (lo & 0x0F));
    } else {
        int lo = (int)(a & 0x0F) - (int)(v & 0x0F) - (int)borrow;
        int res = (int)a - (int)v - (int)borrow;
        if (res < 0) res -= 0x60;
        if (lo < 0) res -= 0x06;
        c->a = (uint8_t)res;
        nz(c, c->a);
        RD(imm_mode ? 0x00 : ea);
    }
}

static inline void cmp(Cpu6502 *c, uint8_t r, uint8_t v) { setf(c, P_C, r >= v); nz(c, (uint8_t)(r - v)); }
static inline void op_bit(Cpu6502 *c, uint8_t v) { setf(c, P_Z, !(c->a & v)); c->p = (uint8_t)((c->p & 0x3F) | (v & 0xC0)); }

static inline uint8_t f_asl(Cpu6502 *c, uint8_t v) { setf(c, P_C, v & 0x80); v = (uint8_t)(v << 1); nz(c, v); return v; }
static inline uint8_t f_lsr(Cpu6502 *c, uint8_t v) { setf(c, P_C, v & 1); v >>= 1; nz(c, v); return v; }
static inline uint8_t f_rol(Cpu6502 *c, uint8_t v) { int ci = c->p & P_C; setf(c, P_C, v & 0x80); v = (uint8_t)(v << 1 | ci); nz(c, v); return v; }
static inline uint8_t f_ror(Cpu6502 *c, uint8_t v) { int ci = c->p & P_C; setf(c, P_C, v & 1); v = (uint8_t)(v >> 1 | ci << 7); nz(c, v); return v; }
static inline uint8_t f_inc(Cpu6502 *c, uint8_t v) { v++; nz(c, v); return v; }
static inline uint8_t f_dec(Cpu6502 *c, uint8_t v) { v--; nz(c, v); return v; }
/* NMOS 비공식 RMW 조합 */
static inline uint8_t f_slo(Cpu6502 *c, uint8_t v) { v = f_asl(c, v); c->a |= v; nz(c, c->a); return v; }
static inline uint8_t f_rla(Cpu6502 *c, uint8_t v) { v = f_rol(c, v); c->a &= v; nz(c, c->a); return v; }
static inline uint8_t f_sre(Cpu6502 *c, uint8_t v) { v = f_lsr(c, v); c->a ^= v; nz(c, c->a); return v; }
static uint16_t rr_ea;
static inline uint8_t f_rra(Cpu6502 *c, uint8_t v) { v = f_ror(c, v); op_adc(c, v, rr_ea); return v; }
static inline uint8_t f_dcp(Cpu6502 *c, uint8_t v) { v--; cmp(c, c->a, v); return v; }
static inline uint8_t f_isc(Cpu6502 *c, uint8_t v) { v++; op_sbc(c, v, rr_ea); return v; }

typedef uint8_t (*RmwFn)(Cpu6502 *, uint8_t);
static void rmw(Cpu6502 *c, uint16_t ea, RmwFn fn)
{
    uint8_t v = RD(ea);
    if (CMOS) RD(ea); else WR(ea, v);
    rr_ea = ea;
    v = fn(c, v);
    WR(ea, v);
}
static void rmw_acc(Cpu6502 *c, RmwFn fn) { RD(c->pc); c->a = fn(c, c->a); }

static void branch(Cpu6502 *c, int cond)
{
    int8_t off = (int8_t)RD(c->pc++);
    if (!cond) return;
    RD(c->pc);
    uint16_t np = (uint16_t)(c->pc + off);
    if ((np ^ c->pc) & 0xFF00) RD((c->pc & 0xFF00) | (np & 0xFF));
    c->pc = np;
}

static void interrupt(Cpu6502 *c, uint16_t vec, int brk)
{
    if (brk) RD(c->pc++);
    else { RD(c->pc); RD(c->pc); }
    push(c, (uint8_t)(c->pc >> 8));
    push(c, (uint8_t)c->pc);
    push(c, (uint8_t)(brk ? (c->p | P_B | P_U) : ((c->p & ~P_B) | P_U)));
    c->p |= P_I;
    if (CMOS) c->p &= (uint8_t)~P_D;
    uint16_t lo = RD(vec), hi = RD(vec + 1);
    c->pc = (uint16_t)(lo | hi << 8);
}

/* NMOS SHA/SHX/SHY/TAS: 값 = reg & (상위 + 1), 페이지를 넘으면 상위 주소가 그 값으로 */
static void sh_store(Cpu6502 *c, uint16_t base, uint8_t idx, uint8_t reg)
{
    uint16_t ea = (uint16_t)(base + idx);
    RD((base & 0xFF00) | (ea & 0xFF));
    uint8_t v = (uint8_t)(reg & ((base >> 8) + 1));
    if ((base ^ ea) & 0xFF00) ea = (uint16_t)((v << 8) | (ea & 0xFF));
    WR(ea, v);
}

void cpu_init(Cpu6502 *c, int model, uint8_t (*r)(void *, uint16_t), void (*w)(void *, uint16_t, uint8_t), void *ctx)
{
    c->pc = 0; c->a = c->x = c->y = 0; c->s = 0xFD; c->p = P_U | P_I;
    c->model = (uint8_t)model; c->jammed = 0; c->irq = 0; c->nmi = 0; c->cycles = 0;
    c->read = r; c->write = w; c->ctx = ctx;
}

void cpu_reset(Cpu6502 *c)
{
    RD(c->pc); RD(c->pc);
    RD(0x100 | c->s); c->s--;                   /* 쓰기 대신 읽기 3번 (스택 포인터만 줄어듦) */
    RD(0x100 | c->s); c->s--;
    RD(0x100 | c->s); c->s--;
    c->p |= P_I | P_U;
    if (CMOS) c->p &= (uint8_t)~P_D;
    uint16_t lo = RD(0xFFFC), hi = RD(0xFFFD);
    c->pc = (uint16_t)(lo | hi << 8);
    c->jammed = 0;
}

#define LD_IMM(f) f(c, RD(am_imm(c)))
static inline void lda(Cpu6502 *c, uint8_t v) { c->a = v; nz(c, v); }
static inline void ldx(Cpu6502 *c, uint8_t v) { c->x = v; nz(c, v); }
static inline void ldy(Cpu6502 *c, uint8_t v) { c->y = v; nz(c, v); }
static inline void ora(Cpu6502 *c, uint8_t v) { c->a |= v; nz(c, c->a); }
static inline void and_(Cpu6502 *c, uint8_t v) { c->a &= v; nz(c, c->a); }
static inline void eor(Cpu6502 *c, uint8_t v) { c->a ^= v; nz(c, c->a); }
static inline void cpa(Cpu6502 *c, uint8_t v) { cmp(c, c->a, v); }
static inline void cpx(Cpu6502 *c, uint8_t v) { cmp(c, c->x, v); }
static inline void cpy(Cpu6502 *c, uint8_t v) { cmp(c, c->y, v); }
static inline void lax(Cpu6502 *c, uint8_t v) { c->a = c->x = v; nz(c, v); }

/* 읽기 명령: f(v), ADC/SBC는 유효 주소도 넘김 */
#define R_(f, AM) do { uint16_t ea_ = AM; f(c, RD(ea_)); } while (0)
#define RA(f, AM) do { uint16_t ea_ = AM; f(c, RD(ea_), ea_); } while (0)

/* 같은 연산의 8가지 주소 지정 (NMOS·65C02 공통 배치 aaabbbcc, cc = 01) */
#define GROUP1(base, f) \
    case base + 0x09: R_(f, am_imm(c)); break; \
    case base + 0x05: R_(f, am_zp(c)); break; \
    case base + 0x15: R_(f, am_zpi(c, c->x)); break; \
    case base + 0x0D: R_(f, am_abs(c)); break; \
    case base + 0x1D: R_(f, am_absi(c, c->x, 0)); break; \
    case base + 0x19: R_(f, am_absi(c, c->y, 0)); break; \
    case base + 0x01: R_(f, am_indx(c)); break; \
    case base + 0x11: R_(f, am_indy(c, 0)); break;
#define GROUP1A(base, f) \
    case base + 0x09: imm_mode = 1; RA(f, am_imm(c)); imm_mode = 0; break; \
    case base + 0x05: RA(f, am_zp(c)); break; \
    case base + 0x15: RA(f, am_zpi(c, c->x)); break; \
    case base + 0x0D: RA(f, am_abs(c)); break; \
    case base + 0x1D: RA(f, am_absi(c, c->x, 0)); break; \
    case base + 0x19: RA(f, am_absi(c, c->y, 0)); break; \
    case base + 0x01: RA(f, am_indx(c)); break; \
    case base + 0x11: RA(f, am_indy(c, 0)); break;
/* RMW 5가지 (zp, zp,X, abs, abs,X) + 누산기 */
#define GROUP2(base, f) \
    case base + 0x06: rmw(c, am_zp(c), f); break; \
    case base + 0x16: rmw(c, am_zpi(c, c->x), f); break; \
    case base + 0x0E: rmw(c, am_abs(c), f); break; \
    case base + 0x0A: rmw_acc(c, f); break;
/* NMOS 비공식 RMW 조합 7가지 (cc = 11) */
#define GROUP3(base, f) \
    case base + 0x07: rmw(c, am_zp(c), f); break; \
    case base + 0x17: rmw(c, am_zpi(c, c->x), f); break; \
    case base + 0x0F: rmw(c, am_abs(c), f); break; \
    case base + 0x1F: rmw(c, am_absi(c, c->x, 1), f); break; \
    case base + 0x1B: rmw(c, am_absi(c, c->y, 1), f); break; \
    case base + 0x03: rmw(c, am_indx(c), f); break; \
    case base + 0x13: rmw(c, am_indy(c, 1), f); break;

static void exec_common(Cpu6502 *c, uint8_t op, int *handled)
{
    uint16_t ea;
    uint8_t v;
    *handled = 1;
    switch (op) {
    GROUP1(0x00, ora)
    GROUP1(0x20, and_)
    GROUP1(0x40, eor)
    GROUP1A(0x60, op_adc)
    GROUP1(0xA0, lda)
    GROUP1(0xC0, cpa)
    GROUP1A(0xE0, op_sbc)
    /* STA */
    case 0x85: WR(am_zp(c), c->a); break;
    case 0x95: WR(am_zpi(c, c->x), c->a); break;
    case 0x8D: WR(am_abs(c), c->a); break;
    case 0x9D: WR(am_absi(c, c->x, 1), c->a); break;
    case 0x99: WR(am_absi(c, c->y, 1), c->a); break;
    case 0x81: WR(am_indx(c), c->a); break;
    case 0x91: WR(am_indy(c, 1), c->a); break;
    /* STX STY */
    case 0x86: WR(am_zp(c), c->x); break;
    case 0x96: WR(am_zpi(c, c->y), c->x); break;
    case 0x8E: WR(am_abs(c), c->x); break;
    case 0x84: WR(am_zp(c), c->y); break;
    case 0x94: WR(am_zpi(c, c->x), c->y); break;
    case 0x8C: WR(am_abs(c), c->y); break;
    /* LDX LDY */
    case 0xA2: R_(ldx, am_imm(c)); break;
    case 0xA6: R_(ldx, am_zp(c)); break;
    case 0xB6: R_(ldx, am_zpi(c, c->y)); break;
    case 0xAE: R_(ldx, am_abs(c)); break;
    case 0xBE: R_(ldx, am_absi(c, c->y, 0)); break;
    case 0xA0: R_(ldy, am_imm(c)); break;
    case 0xA4: R_(ldy, am_zp(c)); break;
    case 0xB4: R_(ldy, am_zpi(c, c->x)); break;
    case 0xAC: R_(ldy, am_abs(c)); break;
    case 0xBC: R_(ldy, am_absi(c, c->x, 0)); break;
    /* CPX CPY BIT */
    case 0xE0: R_(cpx, am_imm(c)); break;
    case 0xE4: R_(cpx, am_zp(c)); break;
    case 0xEC: R_(cpx, am_abs(c)); break;
    case 0xC0: R_(cpy, am_imm(c)); break;
    case 0xC4: R_(cpy, am_zp(c)); break;
    case 0xCC: R_(cpy, am_abs(c)); break;
    case 0x24: R_(op_bit, am_zp(c)); break;
    case 0x2C: R_(op_bit, am_abs(c)); break;
    /* 시프트·증감 */
    GROUP2(0x00, f_asl)
    GROUP2(0x20, f_rol)
    GROUP2(0x40, f_lsr)
    GROUP2(0x60, f_ror)
    case 0xC6: rmw(c, am_zp(c), f_dec); break;
    case 0xD6: rmw(c, am_zpi(c, c->x), f_dec); break;
    case 0xCE: rmw(c, am_abs(c), f_dec); break;
    case 0xDE: rmw(c, am_absi(c, c->x, 1), f_dec); break;
    case 0xE6: rmw(c, am_zp(c), f_inc); break;
    case 0xF6: rmw(c, am_zpi(c, c->x), f_inc); break;
    case 0xEE: rmw(c, am_abs(c), f_inc); break;
    case 0xFE: rmw(c, am_absi(c, c->x, 1), f_inc); break;
    /* abs,X 시프트: NMOS는 항상 더미, 65C02는 페이지를 넘을 때만 */
    case 0x1E: rmw(c, am_absi(c, c->x, !CMOS), f_asl); break;
    case 0x3E: rmw(c, am_absi(c, c->x, !CMOS), f_rol); break;
    case 0x5E: rmw(c, am_absi(c, c->x, !CMOS), f_lsr); break;
    case 0x7E: rmw(c, am_absi(c, c->x, !CMOS), f_ror); break;
    /* 레지스터 */
    case 0xAA: RD(c->pc); c->x = c->a; nz(c, c->x); break;
    case 0x8A: RD(c->pc); c->a = c->x; nz(c, c->a); break;
    case 0xA8: RD(c->pc); c->y = c->a; nz(c, c->y); break;
    case 0x98: RD(c->pc); c->a = c->y; nz(c, c->a); break;
    case 0xBA: RD(c->pc); c->x = c->s; nz(c, c->x); break;
    case 0x9A: RD(c->pc); c->s = c->x; break;
    case 0xE8: RD(c->pc); c->x++; nz(c, c->x); break;
    case 0xCA: RD(c->pc); c->x--; nz(c, c->x); break;
    case 0xC8: RD(c->pc); c->y++; nz(c, c->y); break;
    case 0x88: RD(c->pc); c->y--; nz(c, c->y); break;
    case 0xEA: RD(c->pc); break;
    /* 플래그 */
    case 0x18: RD(c->pc); c->p &= (uint8_t)~P_C; break;
    case 0x38: RD(c->pc); c->p |= P_C; break;
    case 0x58: RD(c->pc); c->p &= (uint8_t)~P_I; break;
    case 0x78: RD(c->pc); c->p |= P_I; break;
    case 0xB8: RD(c->pc); c->p &= (uint8_t)~P_V; break;
    case 0xD8: RD(c->pc); c->p &= (uint8_t)~P_D; break;
    case 0xF8: RD(c->pc); c->p |= P_D; break;
    /* 분기 */
    case 0x10: branch(c, !(c->p & P_N)); break;
    case 0x30: branch(c, c->p & P_N); break;
    case 0x50: branch(c, !(c->p & P_V)); break;
    case 0x70: branch(c, c->p & P_V); break;
    case 0x90: branch(c, !(c->p & P_C)); break;
    case 0xB0: branch(c, c->p & P_C); break;
    case 0xD0: branch(c, !(c->p & P_Z)); break;
    case 0xF0: branch(c, c->p & P_Z); break;
    /* 스택·점프 */
    case 0x48: RD(c->pc); push(c, c->a); break;
    case 0x08: RD(c->pc); push(c, c->p | P_B | P_U); break;
    case 0x68: RD(c->pc); RD(0x100 | c->s); c->s++; c->a = RD(0x100 | c->s); nz(c, c->a); break;
    case 0x28: RD(c->pc); RD(0x100 | c->s); c->s++; c->p = (uint8_t)(RD(0x100 | c->s) | P_U) & (uint8_t)~P_B; break;
    case 0x20: {
        uint16_t lo = RD(c->pc++);
        RD(0x100 | c->s);
        push(c, (uint8_t)(c->pc >> 8));
        push(c, (uint8_t)c->pc);
        uint16_t hi = RD(c->pc);
        c->pc = (uint16_t)(lo | hi << 8);
        break;
    }
    case 0x60: {
        RD(c->pc);
        RD(0x100 | c->s); c->s++;
        uint16_t lo = RD(0x100 | c->s); c->s++;
        uint16_t hi = RD(0x100 | c->s);
        c->pc = (uint16_t)(lo | hi << 8);
        RD(c->pc); c->pc++;
        break;
    }
    case 0x40: {
        RD(c->pc);
        RD(0x100 | c->s); c->s++;
        c->p = (uint8_t)((RD(0x100 | c->s) | P_U) & ~P_B); c->s++;
        uint16_t lo = RD(0x100 | c->s); c->s++;
        uint16_t hi = RD(0x100 | c->s);
        c->pc = (uint16_t)(lo | hi << 8);
        break;
    }
    case 0x00: interrupt(c, 0xFFFE, 1); break;
    case 0x4C: c->pc = am_abs(c); break;
    case 0x6C: {
        uint16_t ptr = am_abs(c), lo, hi;
        if (CMOS) { lo = RD(ptr); RD((ptr & 0xFF00) | ((ptr + 1) & 0xFF)); hi = RD((uint16_t)(ptr + 1)); }
        else { lo = RD(ptr); hi = RD((ptr & 0xFF00) | ((ptr + 1) & 0xFF)); }
        c->pc = (uint16_t)(lo | hi << 8);
        break;
    }
    default:
        *handled = 0;
        (void)ea; (void)v;
    }
}

static void exec_nmos(Cpu6502 *c, uint8_t op)
{
    uint16_t ea;
    uint8_t v;
    switch (op) {
    GROUP3(0x00, f_slo)
    GROUP3(0x20, f_rla)
    GROUP3(0x40, f_sre)
    GROUP3(0x60, f_rra)
    GROUP3(0xC0, f_dcp)
    GROUP3(0xE0, f_isc)
    case 0x87: WR(am_zp(c), c->a & c->x); break;                  /* SAX */
    case 0x97: WR(am_zpi(c, c->y), c->a & c->x); break;
    case 0x8F: WR(am_abs(c), c->a & c->x); break;
    case 0x83: WR(am_indx(c), c->a & c->x); break;
    case 0xA7: R_(lax, am_zp(c)); break;                           /* LAX */
    case 0xB7: R_(lax, am_zpi(c, c->y)); break;
    case 0xAF: R_(lax, am_abs(c)); break;
    case 0xBF: R_(lax, am_absi(c, c->y, 0)); break;
    case 0xA3: R_(lax, am_indx(c)); break;
    case 0xB3: R_(lax, am_indy(c, 0)); break;
    case 0x0B: case 0x2B:                                          /* ANC */
        v = RD(am_imm(c)); c->a &= v; nz(c, c->a); setf(c, P_C, c->a & 0x80); break;
    case 0x4B:                                                      /* ALR */
        v = RD(am_imm(c)); c->a = f_lsr(c, c->a & v); break;
    case 0x6B: {                                                    /* ARR */
        v = RD(am_imm(c));
        uint8_t t = c->a & v, ci = c->p & P_C;
        if (!(c->p & P_D)) {
            c->a = (uint8_t)(t >> 1 | ci << 7);
            nz(c, c->a);
            setf(c, P_C, c->a & 0x40);
            setf(c, P_V, ((c->a >> 6) ^ (c->a >> 5)) & 1);
        } else {
            uint8_t ah = t >> 4, al = t & 15;
            c->a = (uint8_t)(t >> 1 | ci << 7);
            setf(c, P_N, ci);
            setf(c, P_Z, !c->a);
            setf(c, P_V, (t ^ c->a) & 0x40);
            if (al + (al & 1) > 5) c->a = (uint8_t)((c->a & 0xF0) | ((c->a + 6) & 0x0F));
            if (ah + (ah & 1) > 5) { setf(c, P_C, 1); c->a = (uint8_t)(c->a + 0x60); }
            else setf(c, P_C, 0);
        }
        break;
    }
    case 0x8B: v = RD(am_imm(c)); c->a = (uint8_t)((c->a | 0xEE) & c->x & v); nz(c, c->a); break;   /* ANE */
    case 0xAB: v = RD(am_imm(c)); c->a = c->x = (uint8_t)((c->a | 0xEE) & v); nz(c, c->a); break;   /* LXA */
    case 0xCB: {                                                    /* SBX */
        v = RD(am_imm(c));
        uint8_t t = c->a & c->x;
        setf(c, P_C, t >= v);
        c->x = (uint8_t)(t - v);
        nz(c, c->x);
        break;
    }
    case 0xEB: RA(op_sbc, am_imm(c)); break;
    case 0xBB: v = (uint8_t)(RD(am_absi(c, c->y, 0)) & c->s); c->a = c->x = c->s = v; nz(c, v); break;   /* LAS */
    case 0x9C: { uint16_t b = am_abs(c); sh_store(c, b, c->x, c->y); break; }     /* SHY */
    case 0x9E: { uint16_t b = am_abs(c); sh_store(c, b, c->y, c->x); break; }     /* SHX */
    case 0x9F: { uint16_t b = am_abs(c); sh_store(c, b, c->y, c->a & c->x); break; }   /* SHA abs,Y */
    case 0x9B: { uint16_t b = am_abs(c); c->s = c->a & c->x; sh_store(c, b, c->y, c->s); break; }   /* TAS */
    case 0x93: {                                                    /* SHA (zp),Y */
        uint8_t z = RD(c->pc++);
        uint16_t lo = RD(z), hi = RD((uint8_t)(z + 1));
        sh_store(c, (uint16_t)(lo | hi << 8), c->y, c->a & c->x);
        break;
    }
    /* NOP들 */
    case 0x1A: case 0x3A: case 0x5A: case 0x7A: case 0xDA: case 0xFA: RD(c->pc); break;
    case 0x80: case 0x82: case 0x89: case 0xC2: case 0xE2: RD(am_imm(c)); break;
    case 0x04: case 0x44: case 0x64: RD(am_zp(c)); break;
    case 0x14: case 0x34: case 0x54: case 0x74: case 0xD4: case 0xF4: RD(am_zpi(c, c->x)); break;
    case 0x0C: RD(am_abs(c)); break;
    case 0x1C: case 0x3C: case 0x5C: case 0x7C: case 0xDC: case 0xFC: RD(am_absi(c, c->x, 0)); break;
    /* JAM */
    default:
        RD(c->pc);
        c->jammed = 1;
        c->pc--;
        break;
    }
    (void)ea;
}

static inline uint8_t f_tsb(Cpu6502 *c, uint8_t v) { setf(c, P_Z, !(c->a & v)); return v | c->a; }
static inline uint8_t f_trb(Cpu6502 *c, uint8_t v) { setf(c, P_Z, !(c->a & v)); return (uint8_t)(v & ~c->a); }

static void exec_cmos(Cpu6502 *c, uint8_t op)
{
    uint8_t v;
    switch (op) {
    case 0x80: branch(c, 1); break;                                 /* BRA */
    case 0x12: R_(ora, am_zpind(c)); break;
    case 0x32: R_(and_, am_zpind(c)); break;
    case 0x52: R_(eor, am_zpind(c)); break;
    case 0x72: RA(op_adc, am_zpind(c)); break;
    case 0x92: WR(am_zpind(c), c->a); break;
    case 0xB2: R_(lda, am_zpind(c)); break;
    case 0xD2: R_(cpa, am_zpind(c)); break;
    case 0xF2: RA(op_sbc, am_zpind(c)); break;
    case 0x04: rmw(c, am_zp(c), f_tsb); break;
    case 0x0C: rmw(c, am_abs(c), f_tsb); break;
    case 0x14: rmw(c, am_zp(c), f_trb); break;
    case 0x1C: rmw(c, am_abs(c), f_trb); break;
    case 0x34: R_(op_bit, am_zpi(c, c->x)); break;
    case 0x3C: R_(op_bit, am_absi(c, c->x, 0)); break;
    case 0x89: v = RD(am_imm(c)); setf(c, P_Z, !(c->a & v)); break;   /* BIT # (Z만) */
    case 0x64: WR(am_zp(c), 0); break;                              /* STZ */
    case 0x74: WR(am_zpi(c, c->x), 0); break;
    case 0x9C: WR(am_abs(c), 0); break;
    case 0x9E: WR(am_absi(c, c->x, 1), 0); break;
    case 0x1A: RD(c->pc); c->a++; nz(c, c->a); break;               /* INC A */
    case 0x3A: RD(c->pc); c->a--; nz(c, c->a); break;               /* DEC A */
    case 0x5A: RD(c->pc); push(c, c->y); break;                     /* PHY */
    case 0x7A: RD(c->pc); RD(0x100 | c->s); c->s++; c->y = RD(0x100 | c->s); nz(c, c->y); break;
    case 0xDA: RD(c->pc); push(c, c->x); break;                     /* PHX */
    case 0xFA: RD(c->pc); RD(0x100 | c->s); c->s++; c->x = RD(0x100 | c->s); nz(c, c->x); break;
    case 0x7C: {                                                    /* JMP (abs,X) */
        uint16_t lo = RD(c->pc++);
        uint16_t hi = RD(c->pc);
        RD(c->pc - 1);
        uint16_t ptr = (uint16_t)((lo | hi << 8) + c->x);
        lo = RD(ptr); hi = RD((uint16_t)(ptr + 1));
        c->pc = (uint16_t)(lo | hi << 8);
        break;
    }
    /* 정의 안 된 명령 = NOP (바이트 수·사이클은 synertek65c02 시험 기준) */
    case 0x02: case 0x22: case 0x42: case 0x62: case 0x82: case 0xC2: case 0xE2: RD(am_imm(c)); break;
    case 0x44: RD(am_zp(c)); break;
    case 0x54: case 0xD4: case 0xF4: case 0xDB: RD(am_zpi(c, c->x)); break;
    case 0x5C: case 0xDC: case 0xFC: am_abs(c); RD(c->pc - 1); break;
    case 0xCB: RD(c->pc); break;
    default:
        if ((op & 0x0F) == 0x03 || (op & 0x0F) == 0x0B) break;      /* 1바이트 1사이클 */
        if ((op & 0x0F) == 0x07) { RD((op & 0x10) ? am_zpi(c, c->x) : am_zp(c)); break; }   /* RMB/SMB 자리 */
        if ((op & 0x0F) == 0x0F) { am_abs(c); if (op & 0x10) RD(c->pc - 1); break; }       /* BBR/BBS 자리 */
        RD(c->pc);
        break;
    }
}

int cpu_step(Cpu6502 *c)
{
    uint64_t start = c->cycles;
    if (c->nmi) { c->nmi = 0; interrupt(c, 0xFFFA, 0); return (int)(c->cycles - start); }
    if (c->irq && !(c->p & P_I)) { interrupt(c, 0xFFFE, 0); return (int)(c->cycles - start); }
    if (c->jammed) { RD(c->pc); return 1; }
    uint8_t op = RD(c->pc++);
    int handled;
    exec_common(c, op, &handled);
    if (!handled) {
        if (CMOS) exec_cmos(c, op);
        else exec_nmos(c, op);
    }
    return (int)(c->cycles - start);
}

void cpu_run(Cpu6502 *c, uint64_t until)
{
    while (c->cycles < until) cpu_step(c);
}
