// made in Kim.T.W. 수정일 : 2026-12-10
//! 속도 재기 (시험 기본 목록에서는 뺀다): `cargo test --release -p msx-synth --lib sc88::h8500::tests::speed_t -- --ignored --nocapture`

use super::Board;
use crate::sc88::h8500::cpu::SR_MASK_BITS;

#[test]
#[ignore]
fn speed_tight_loop() {
    super::run_big(|| {
    let mut b = Board::std();
    // 섞인 반복: 메모리 읽기·쓰기, 덧셈, 시프트, 분기.
    b.poke(
        0x0100,
        &[
            0xA9, 0x08, // ADD:Q.W #1,R1
            0xD8, 0x80, // MOV.W @R0,R0 ... (R0 = 0x0300)
            0xA8, 0x1A, // SHLL.W R0
            0xA8, 0x1B, // SHLR.W R0
            0xD8, 0x91, // MOV.W R1,@R0
            0xA9, 0x30, // SUB.W R1,R0 (레지스터 EA)
            0xA9, 0xA0, // ADDX.W R1,R0
            0x20, 0xEE, // BRA -18
        ],
    );
    b.start(0x0100, 0xF000);
    b.c.cpu.regs.sr &= !SR_MASK_BITS;
    b.c.cpu.regs.r[0] = 0x0300;
    let n = 200_000_000u64;
    let t = std::time::Instant::now();
    let used = b.run(n);
    let secs = t.elapsed().as_secs_f64();
    println!("H8/500: {} states in {:.3} s = {:.1} M states/s ({} insns, {:.1} M insn/s)", used, secs, used as f64 / secs / 1e6, b.c.cpu.insn_count, b.c.cpu.insn_count as f64 / secs / 1e6);
    });
}
