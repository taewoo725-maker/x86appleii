/* 만든이: KimTaeWoo
 * 도와준이: Lee.J.H */
/*
 * cputest.c - 6502 코어 단위 시험: RESET·IRQ·NMI 순서와 사이클, Apple II 모니터 WAIT($FCA8) 시간 공식
 */
#include "../src/cpu6502.h"
#include <stdio.h>
#include <string.h>

static uint8_t mem[65536];
static uint8_t rd(void *c, uint16_t a) { (void)c; return mem[a]; }
static void wr(void *c, uint16_t a, uint8_t v) { (void)c; mem[a] = v; }
static int fails;
#define CHECK(cond, ...) do { if (!(cond)) { fails++; printf("FAIL: " __VA_ARGS__); printf("\n"); } } while (0)

static void reset_irq_nmi(int model)
{
    Cpu6502 c;
    memset(mem, 0xEA, sizeof mem);                      /* NOP */
    mem[0xFFFC] = 0x00; mem[0xFFFD] = 0x80;             /* RESET → $8000 */
    mem[0xFFFE] = 0x00; mem[0xFFFF] = 0x90;             /* IRQ → $9000 */
    mem[0xFFFA] = 0x00; mem[0xFFFB] = 0xA0;             /* NMI → $A000 */
    cpu_init(&c, model, rd, wr, 0);
    cpu_reset(&c);
    CHECK(c.pc == 0x8000 && c.cycles == 7, "reset pc %04X cycles %llu", c.pc, (unsigned long long)c.cycles);
    CHECK(c.p & P_I, "reset sets I");
    mem[0x8000] = 0x58;                                  /* CLI */
    mem[0x8001] = 0xF8;                                  /* SED */
    cpu_step(&c); cpu_step(&c);
    uint8_t s0 = c.s;
    c.irq = 1;
    uint64_t t = c.cycles;
    cpu_step(&c);
    CHECK(c.pc == 0x9000 && c.cycles - t == 7, "irq pc %04X cycles %llu", c.pc, (unsigned long long)(c.cycles - t));
    CHECK((mem[0x100 + (uint8_t)(s0 - 2)] & P_B) == 0, "irq pushes B=0");
    CHECK(mem[0x100 + s0] == 0x80 && mem[0x100 + (uint8_t)(s0 - 1)] == 0x02, "irq return address $8002");
    CHECK(model == CPU_65C02 ? !(c.p & P_D) : !!(c.p & P_D), "D after irq (65C02 clears)");
    c.irq = 0;
    c.nmi = 1;
    t = c.cycles;
    cpu_step(&c);
    CHECK(c.pc == 0xA000 && c.cycles - t == 7 && !c.nmi, "nmi");
    c.irq = 1;                                           /* I가 서 있으면 IRQ 무시 */
    t = c.cycles;
    cpu_step(&c);
    CHECK(c.pc == 0xA001 && c.cycles - t == 2, "irq masked");
}

/* 모니터 WAIT: JSR 포함 (26 + 27A + 5A^2) / 2 사이클 */
static void wait_formula(int model)
{
    static const uint8_t wait[] = { 0x38, 0x48, 0xE9, 0x01, 0xD0, 0xFC, 0x68, 0xE9, 0x01, 0xD0, 0xF6, 0x60 };
    for (int a = 1; a < 256; a += 17) {
        Cpu6502 c;
        memset(mem, 0, sizeof mem);
        memcpy(mem + 0xFCA8, wait, sizeof wait);
        mem[0x0300] = 0x20; mem[0x0301] = 0xA8; mem[0x0302] = 0xFC;   /* JSR $FCA8 */
        cpu_init(&c, model, rd, wr, 0);
        c.pc = 0x0300; c.a = (uint8_t)a; c.s = 0xFF; c.p = P_U;
        while (c.pc != 0x0303) cpu_step(&c);
        long want = (26 + 27L * a + 5L * a * a) / 2;
        CHECK((long)c.cycles == want, "WAIT A=%d cycles %llu want %ld", a, (unsigned long long)c.cycles, want);
    }
}

int main(void)
{
    for (int m = 0; m < 2; m++) { reset_irq_nmi(m); wait_formula(m); }
    printf("cputest: %s\n", fails ? "FAIL" : "all passed");
    return fails ? 1 : 0;
}
