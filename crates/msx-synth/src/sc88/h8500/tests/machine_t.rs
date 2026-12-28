// made in Kim.T.W. 수정일 : 2026-12-10
//! 칩 전체 시험 (원본 `test_machine.cpp`): 버스 장치, 사건 순서, 사건으로 걸리는 인터럽트.
//!
//! 원본의 `emu::Scheduler` 대신 칩 안의 고정 사건표(호스트 칸 4개)로 같은 일을 본다.
//! 원본의 `Bus` 단독 시험(안 맞춘 영역은 0xFF) 은 버스 객체가 따로 없으므로 옮기지 않았다 (호스트가 정한다).

use super::{tcase, Board, DevMode, SlotAct};
use crate::sc88::h8500::cpu::*;
use crate::sc88::h8500::{BusClass, ChipModel};

tcase!(scheduler_order_and_cancel, {
    let mut b = Board::std();
    b.start(0x0100, 0xF000);
    b.c.schedule_host_event(2, 300);
    b.c.schedule_host_event(0, 100);
    b.c.schedule_host_event(1, 200);
    assert_eq!(b.c.next_event_time(), 100);
    b.c.cancel_host_event(2);
    b.c.cpu.cycles = 250;
    b.c.run_due(&mut b.h);
    assert_eq!(b.h.events.len(), 2);
    assert_eq!(b.h.events[0].0, 0);
    assert_eq!(b.h.events[1].0, 1);
    assert_eq!(b.c.next_event_time(), u64::MAX);
});

tcase!(mmio_device, {
    let mut b = Board::std();
    b.c.map_device(0xFE80, 0x80, BusClass::W8S3, 0);
    b.h.dev = Some((0xFE80, 0x80));
    b.poke(
        0x0100,
        &[
            0x15, 0xFE, 0x80, 0x80, // MOV.B @H'FE80:16,R0
            0x15, 0xFE, 0x81, 0x90, // MOV.B R0,@H'FE81:16
        ],
    );
    b.start(0x0100, 0xF000);
    // 6 (@aa:16) + 1 (짝수 시작, 표 2-9b) + 1 (I=1 바이트, 8비트 3상태) = 8 상태
    assert_eq!(b.step(), 8);
    assert_eq!(b.c.cpu.regs.r[0] & 0xFF, 0x5A);
    assert_eq!(b.h.dev_reads.len(), 1);
    assert_eq!(b.h.dev_reads[0], 0xFE80);
    b.c.cpu.regs.r[0] = 0x00A5;
    assert_eq!(b.step(), 8);
    assert_eq!(b.h.dev_writes.len(), 1);
    assert_eq!(b.h.dev_value, 0xA5);
    // ROM 은 쓰기를 무시한다.
    b.c.map_memory(0xFF00, 0x80, BusClass::W16S2, 0);
    b.h.rom = Some((0xFF00, 0x80));
    b.h.mem[0xFF00] = 0x12;
    b.wr8(0xFF00, 0x34);
    assert_eq!(b.rd8(0xFF00), 0x12);
});

// 상태 1001 에 타이머 사건이 IRQ0 을 올린다. CPU 는 진행 중인 명령 끝에서 받아야 하고 사건 시각은 정확해야 한다.
// 핸들러는 장치 레지스터에 써서 요청을 내린다.
tcase!(timed_interrupt, {
    let mut b = Board::std();
    b.c.map_device(0xFE80, 0x80, BusClass::W8S3, 0);
    b.h.dev = Some((0xFE80, 0x80));
    b.h.dev_mode = DevMode::IrqAck;
    b.h.slot_act[0] = SlotAct::Irq;
    b.poke16(0x0040, 0x0500); // IRQ0 벡터
    b.poke(0x0100, &[0x00, 0x00, 0x00, 0x00, 0x20, 0xFA]); // NOP x4 ; BRA -6 (한 바퀴 2*4 + 7 = 15 상태)
    b.poke(0x0500, &[0x15, 0xFE, 0x80, 0x90, 0x0A]); // MOV.B R0,@H'FE80:16 (확인) ; RTE
    b.start(0x0100, 0xF000);
    b.c.cpu.regs.sr &= !SR_MASK_BITS;
    b.c.schedule_host_event(0, 1001);

    let used = b.run(2000);
    assert!(used >= 2000);
    assert_eq!(b.h.seen_when, 1001);
    // 상태 1001 을 걸친 명령이 끝난 뒤에 사건이 불린다: 1001 이상, 한 명령(7 상태) 이내.
    assert!(b.h.seen_now >= 1001 && b.h.seen_now <= 1001 + 7);
    // 같은 경계에서 인터럽트도 받는다: 확인(핸들러 첫 명령)은 인터럽트 진입 한 번 뒤에 시작하고,
    // 명령 도중 시계를 읽는 장치는 그 명령의 시작 시각을 본다.
    assert_eq!(b.h.accepted_at, b.h.seen_now + IRQ_STATES_MIN as u64);
    assert_eq!(b.c.cpu.exc_count, 1);
    assert!(!b.c.cpu.sleeping);
    let before = b.c.cpu.exc_count;
    b.run(1000);
    assert_eq!(b.c.cpu.exc_count, before);
});

// run() 한 번에 사건 여럿, 각자 제 시각에 보인다.
tcase!(event_slicing, {
    let mut b = Board::std();
    b.poke(0x0100, &[0x00, 0x20, 0xFD]); // NOP ; BRA -3
    b.start(0x0100, 0xF000);
    let mut i = 0u64;
    while i < 10 {
        let first = i;
        let mut k = 0usize;
        while k < 4 && i < 10 {
            b.c.schedule_host_event(k, 50 * (i + 1));
            k += 1;
            i += 1;
        }
        let stop = 50 * i + 10;
        while b.now() < stop {
            b.run(10);
        }
        let _ = first;
    }
    assert_eq!(b.h.events.len(), 10);
    for (n, e) in b.h.events.iter().enumerate() {
        let want = 50 * (n as u64 + 1);
        assert!(e.2 >= want && e.2 < want + 7, "event {} at {}", n, e.2);
    }
});

tcase!(run_until, {
    let mut b = Board::std();
    b.poke(0x0100, &[0x00, 0x00, 0x00, 0x00, 0x20, 0xFA]);
    b.start(0x0100, 0xF000);
    assert_eq!(b.c.run_until(&mut b.h, 1000, 0x0104), 8);
    assert_eq!(b.c.cpu.regs.pc, 0x0104);
    assert_eq!(b.c.cpu.insn_count, 4);
    assert_eq!(b.c.run_until(&mut b.h, 1000, 0x0104), 0);
    assert_eq!(b.c.cpu.regs.pc, 0x0104);
    // 멈춤을 없애면 진짜 명령이 돌아온다 (식은 칸 포함).
    b.run(1);
    assert_eq!(b.c.cpu.regs.pc, 0x0100);
    b.c.invalidate_all();
    assert_eq!(b.c.run_until(&mut b.h, 1000, 0x0104), 8);
    b.run(1);
    assert_eq!(b.c.run_until(&mut b.h, 3, 0x0104), 4); // 보통 예산이 먼저 멈춘다.
    assert_eq!(b.c.cpu.regs.pc, 0x0102);

    // CPU 가 도는 중에 쓰기 호출이 무장한 칸을 버릴 수 있다.
    b.c.map_device(0xFE80, 0x80, BusClass::W8S3, 0);
    b.h.dev = Some((0xFE80, 0x80));
    b.h.dev_mode = DevMode::Invalidate;
    b.poke(0x0100, &[0x15, 0xFE, 0x80, 0x90, 0x00]);
    b.h.mem[0x0104..=0x0120].fill(0);
    b.start(0x0100, 0xF000);
    b.c.run_until(&mut b.h, 100, 0x0120);
    assert_eq!(b.c.cpu.regs.pc, 0x0120);
    b.run(1);
    assert_eq!(b.c.cpu.regs.pc, 0x0121);

    let mut paged = Board::with(ChipModel::H8_510, 3);
    paged.c.map_memory(0x010000, 0x10000, BusClass::W8S3, 0);
    paged.poke(0x010100, &[0x00, 0x00, 0x00]);
    paged.c.cpu.regs.cp = 1;
    paged.c.cpu.regs.pc = 0x0100;
    paged.c.run_until(&mut paged.h, 100, 0x010102);
    assert_eq!(paged.c.cpu.regs.cp, 1);
    assert_eq!(paged.c.cpu.regs.pc, 0x0102);
    paged.run(1);
    assert_eq!(paged.c.cpu.regs.pc, 0x0103);

    // 명령 하나씩 돌린 것과 비교: 사건으로 오는 IRQ 와, 멈춤이 무장된 동안 주변장치 호출에서 캐시 전체를 버리는 일.
    let mut stepped = Board::std();
    let mut batched = Board::std();
    for board in [&mut stepped, &mut batched] {
        board.c.map_device(0xFE80, 0x80, BusClass::W8S3, 0);
        board.h.dev = Some((0xFE80, 0x80));
        board.h.dev_mode = DevMode::IrqAck;
        board.h.slot_act[0] = SlotAct::Irq;
        board.h.slot_act[1] = SlotAct::InvalAll;
        board.poke16(0x0040, 0x0500);
        board.poke(0x0100, &[0x00, 0x20, 0xFD]);
        board.poke(0x0500, &[0x15, 0xFE, 0x80, 0x90, 0x00, 0x0A]);
        board.start(0x0100, 0xF000);
        board.c.cpu.regs.sr &= !SR_MASK_BITS;
        board.c.schedule_host_event(0, 1001);
        board.c.schedule_host_event(1, 100);
    }
    while stepped.c.cpu.regs.pc != 0x0504 {
        stepped.run(1);
    }
    batched.c.run_until(&mut batched.h, 2000, 0x0504);
    assert_eq!(stepped.now(), batched.now());
    assert_eq!(stepped.c.cpu.regs.pc, batched.c.cpu.regs.pc);
    assert_eq!(stepped.c.cpu.regs.r[7], batched.c.cpu.regs.r[7]);
    assert_eq!(stepped.c.cpu.insn_count, batched.c.cpu.insn_count);
    assert_eq!(stepped.h.accepted_at, batched.h.accepted_at);
    stepped.run(100);
    batched.run(100);
    assert_eq!(stepped.now(), batched.now());
    assert_eq!(stepped.c.cpu.regs.pc, batched.c.cpu.regs.pc);
});
