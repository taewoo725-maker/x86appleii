/* 만든이: KimTaeWoo
 * 도와준이: Lee.J.H */
/*
 * cpu6502.h - NMOS 6502 / 65C02 코어 (설계서 §3)
 *
 * 버스 사이클 단위로 정확하다: 명령이 쓰는 모든 사이클(더미 읽기·쓰기 포함)에서 read/write를 한 번씩 부르고
 * cycles를 1 늘린다. 그래서 소프트 스위치가 더미 접근에 반응하는 것(예: STA $C0xx,X의 이중 접근,
 * Language Card $C08x 두 번 읽기)과 디스크·스피커 타이밍이 실제 기계와 같다.
 *
 * 65C02는 Apple IIe Enhanced(NCR/GTE 65C02)와 같은 "Rockwell 비트 명령 없는" 판이다 (BBR/BBS/RMB/SMB, WAI/STP = NOP).
 * 검증: Klaus Dormann 기능 시험, Tom Harte SingleStepTests 6502 / synertek65c02 (tests/).
 */
#ifndef CPU6502_H
#define CPU6502_H
#include <stdint.h>

enum { CPU_6502 = 0, CPU_65C02 = 1 };

enum {
    P_C = 0x01, P_Z = 0x02, P_I = 0x04, P_D = 0x08, P_B = 0x10, P_U = 0x20, P_V = 0x40, P_N = 0x80
};

typedef struct Cpu6502 {
    uint16_t pc;
    uint8_t a, x, y, s, p;
    uint8_t model;              /* CPU_6502 / CPU_65C02 */
    uint8_t jammed;             /* NMOS JAM(KIL) 명령으로 멈춤 */
    uint8_t irq;                /* IRQ 선 (장치들이 비트로 올림, 0이 아니면 요청) */
    uint8_t nmi;                /* NMI 요청 (에지: 1로 두면 다음 명령 앞에서 처리하고 0으로) */
    uint64_t cycles;            /* 누적 사이클 = 버스 접근 수 */
    uint8_t (*read)(void *ctx, uint16_t addr);
    void (*write)(void *ctx, uint16_t addr, uint8_t v);
    void *ctx;
} Cpu6502;

void cpu_init(Cpu6502 *c, int model, uint8_t (*rd)(void *, uint16_t), void (*wr)(void *, uint16_t, uint8_t), void *ctx);
/* RESET: 7사이클, $FFFC 벡터 */
void cpu_reset(Cpu6502 *c);
/* 명령 하나 (먼저 NMI/IRQ 확인). 쓴 사이클 수 */
int cpu_step(Cpu6502 *c);
/* c->cycles가 until 이상이 될 때까지 */
void cpu_run(Cpu6502 *c, uint64_t until);
#endif
