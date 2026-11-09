/* 만든이: KimTaeWoo
 * 도와준이: Lee.J.H */
/*
 * dormann.c - Klaus Dormann 6502 기능 시험 (tests/data/6502_functional_test.bin, GPL-3, 시험용으로만 동봉)
 *   dormann 6502|65c02 [bin] [성공주소16진]
 * $0400에서 시작해 PC가 한 자리에서 맴돌면 멈춘다. 그 자리가 성공 주소($3469)면 통과.
 */
#include "../src/cpu6502.h"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static uint8_t mem[65536];
static uint8_t rd(void *c, uint16_t a) { (void)c; return mem[a]; }
static void wr(void *c, uint16_t a, uint8_t v) { (void)c; mem[a] = v; }

int main(int argc, char **argv)
{
    int model = argc > 1 && !strcmp(argv[1], "65c02") ? CPU_65C02 : CPU_6502;
    const char *bin = argc > 2 ? argv[2] : "tests/data/6502_functional_test.bin";
    unsigned ok_pc = argc > 3 ? (unsigned)strtoul(argv[3], 0, 16) : 0x3469;
    FILE *f = fopen(bin, "rb");
    if (!f || fread(mem, 1, 65536, f) != 65536) { perror(bin); return 2; }
    fclose(f);
    Cpu6502 c;
    cpu_init(&c, model, rd, wr, 0);
    c.pc = 0x0400;
    uint16_t last = 0xFFFF;
    int same = 0;
    while (c.cycles < 200000000ull) {
        uint16_t pc = c.pc;
        cpu_step(&c);
        if (c.pc == pc || c.pc == last) { if (++same > 4) break; } else same = 0;
        last = pc;
    }
    int pass = c.pc == ok_pc;
    printf("dormann %s: stopped at $%04X after %llu cycles: %s\n", model ? "65C02" : "6502", c.pc,
           (unsigned long long)c.cycles, pass ? "PASS" : "FAIL");
    return pass ? 0 : 1;
}
