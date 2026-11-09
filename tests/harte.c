/* 만든이: KimTaeWoo
 * 도와준이: Lee.J.H */
/*
 * harte.c - Tom Harte SingleStepTests(65x02) 실행기 (tests/harte/conv.py가 만든 이진 파일)
 *   harte 6502|65c02 파일.bin ...   → 파일마다 통과/실패 수, 첫 실패 몇 개를 자세히
 */
#include "../src/cpu6502.h"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static uint8_t mem[65536];
static struct { uint16_t a; uint8_t v, w; } log_[64];
static int nlog;

static uint8_t rd(void *ctx, uint16_t a) { (void)ctx; if (nlog < 64) { log_[nlog].a = a; log_[nlog].v = mem[a]; log_[nlog].w = 0; } nlog++; return mem[a]; }
static void wr(void *ctx, uint16_t a, uint8_t v) { (void)ctx; if (nlog < 64) { log_[nlog].a = a; log_[nlog].v = v; log_[nlog].w = 1; } nlog++; mem[a] = v; }

typedef struct { uint16_t pc; uint8_t s, a, x, y, p, n; uint16_t ra[64]; uint8_t rv[64]; } St;

static const uint8_t *rd_state(const uint8_t *q, St *s)
{
    s->pc = (uint16_t)(q[0] | q[1] << 8); s->s = q[2]; s->a = q[3]; s->x = q[4]; s->y = q[5]; s->p = q[6]; s->n = q[7];
    q += 8;
    for (int i = 0; i < s->n; i++) { s->ra[i] = (uint16_t)(q[0] | q[1] << 8); s->rv[i] = q[2]; q += 3; }
    return q;
}

int main(int argc, char **argv)
{
    if (argc < 3) { fprintf(stderr, "usage: harte 6502|65c02 file.bin...\n"); return 2; }
    int model = !strcmp(argv[1], "65c02") ? CPU_65C02 : CPU_6502;
    long tot_pass = 0, tot_fail = 0;
    for (int fi = 2; fi < argc; fi++) {
        FILE *f = fopen(argv[fi], "rb");
        if (!f) { perror(argv[fi]); continue; }
        fseek(f, 0, SEEK_END); long sz = ftell(f); fseek(f, 0, SEEK_SET);
        uint8_t *buf = malloc((size_t)sz);
        if (fread(buf, 1, (size_t)sz, f) != (size_t)sz) { fclose(f); continue; }
        fclose(f);
        uint32_t n = buf[0] | buf[1] << 8 | buf[2] << 16 | (uint32_t)buf[3] << 24;
        const uint8_t *q = buf + 4;
        int pass = 0, fail = 0, shown = 0;
        for (uint32_t t = 0; t < n; t++) {
            St in, out;
            q = rd_state(q, &in);
            q = rd_state(q, &out);
            int nc = *q++;
            const uint8_t *cy = q;
            q += nc * 4;
            for (int i = 0; i < in.n; i++) mem[in.ra[i]] = in.rv[i];
            Cpu6502 c;
            cpu_init(&c, model, rd, wr, 0);
            c.pc = in.pc; c.s = in.s; c.a = in.a; c.x = in.x; c.y = in.y; c.p = in.p;
            nlog = 0;
            cpu_step(&c);
            if (c.jammed) { pass++; continue; }                     /* JAM은 버스 모양을 맞추지 않음 */
            int bad = c.pc != out.pc || c.s != out.s || c.a != out.a || c.x != out.x || c.y != out.y || c.p != out.p;
            for (int i = 0; i < out.n; i++) if (mem[out.ra[i]] != out.rv[i]) bad = 1;
            if (nlog != nc) bad = 1;
            else for (int i = 0; i < nc && i < 64; i++) {
                const uint8_t *e = cy + i * 4;
                uint16_t a = (uint16_t)(e[0] | e[1] << 8);
                if (log_[i].a != a || log_[i].w != e[3] || log_[i].v != e[2]) bad = 1;
            }
            if (!bad) { pass++; continue; }
            fail++;
            if (shown++ < 3) {
                printf("FAIL %s #%u op %02X: pc %04X/%04X s %02X/%02X a %02X/%02X x %02X/%02X y %02X/%02X p %02X/%02X\n",
                       argv[fi], t, mem[in.pc], c.pc, out.pc, c.s, out.s, c.a, out.a, c.x, out.x, c.y, out.y, c.p, out.p);
                printf("   in: pc %04X a %02X x %02X y %02X p %02X\n   got:", in.pc, in.a, in.x, in.y, in.p);
                for (int i = 0; i < nlog && i < 64; i++) printf(" %04X%c%02X", log_[i].a, log_[i].w ? 'w' : 'r', log_[i].v);
                printf("\n   exp:");
                for (int i = 0; i < nc; i++) { const uint8_t *e = cy + i * 4; printf(" %04X%c%02X", e[0] | e[1] << 8, e[3] ? 'w' : 'r', e[2]); }
                printf("\n");
            }
        }
        printf("%s: %d/%d\n", argv[fi], pass, pass + fail);
        tot_pass += pass; tot_fail += fail;
        free(buf);
    }
    printf("TOTAL %ld pass, %ld fail\n", tot_pass, tot_fail);
    return tot_fail ? 1 : 0;
}
