/* made in Kim.T.W. 수정일 : 2026-12-26
 * C판 코어(X86APPLEII 2.9.11 src/cpu6502.c)에 무작위 입력을 넣고 명령마다 상태를 적는다.
 * crates/a2-core/examples/cputrace.rs 와 난수·순서·형식이 같아야 한다.
 *   cdrv 0|1(65C02) 명령수 씨앗 결과파일 */
#include "cpu6502.h"
#include <stdio.h>
#include <stdlib.h>

static uint8_t mem[65536];
static uint64_t seed;
static uint32_t hash;
static uint64_t next(void) { seed ^= seed << 13; seed ^= seed >> 7; seed ^= seed << 17; return seed; }
static void mix(uint32_t v) { hash = (hash ^ v) * 16777619u; }
static uint8_t rd(void *c, uint16_t a) { (void)c; mix(a); mix(mem[a]); return mem[a]; }
static void wr(void *c, uint16_t a, uint8_t v) { (void)c; mix(a); mix(v); mix(0x100); mem[a] = v; }

int main(int argc, char **argv)
{
    if (argc != 5) return 2;
    int model = atoi(argv[1]);
    long total = atol(argv[2]), done = 0;
    seed = strtoull(argv[3], 0, 10);
    FILE *f = fopen(argv[4], "wb");
    if (!f) { perror(argv[4]); return 2; }
    for (int i = 0; i < 65536; i++) mem[i] = (uint8_t)next();
    Cpu6502 c;
    cpu_init(&c, model, rd, wr, 0);
    while (done < total) {
        for (int i = 0; i < 256; i++) { uint64_t r = next(); mem[r & 0xFFFF] = (uint8_t)(r >> 16); }
        uint64_t r = next();
        c.pc = (uint16_t)r; c.a = (uint8_t)(r >> 16); c.x = (uint8_t)(r >> 24); c.y = (uint8_t)(r >> 32);
        c.s = (uint8_t)(r >> 40); c.p = (uint8_t)(((r >> 48) & 0xEF) | 0x20); c.jammed = 0; c.irq = 0; c.nmi = 0;
        for (int i = 0; i < 64 && done < total; i++, done++) {
            uint64_t e = next();
            if ((e & 63) == 1) c.irq = (uint8_t)((e >> 8) & 1);
            if ((e & 127) == 2) c.nmi = 1;
            hash = 2166136261u;
            if ((e & 255) == 3) cpu_reset(&c); else cpu_step(&c);
            uint32_t cy = (uint32_t)c.cycles;
            uint8_t rec[16] = { (uint8_t)c.pc, (uint8_t)(c.pc >> 8), c.a, c.x, c.y, c.s, c.p, c.jammed,
                (uint8_t)cy, (uint8_t)(cy >> 8), (uint8_t)(cy >> 16), (uint8_t)(cy >> 24),
                (uint8_t)hash, (uint8_t)(hash >> 8), (uint8_t)(hash >> 16), (uint8_t)(hash >> 24) };
            fwrite(rec, 1, 16, f);
            if (c.jammed && i < 60) i = 60;      /* 멈춘 뒤 몇 번만 보고 다음으로 */
        }
    }
    fclose(f);
    return 0;
}
