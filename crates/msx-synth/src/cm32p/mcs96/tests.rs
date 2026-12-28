// made in Kim.T.W. 수정일 : 2026-12-10
//! MCS-96 시험. 원본 `cpu/mcs96/tests/test_cpu.cpp`, `test_periph.cpp` 를 그대로 옮겼고
//! (레지스터 파일, 종류별 상태 수, 플래그, 호출, 인터럽트, 주소 방식, 부호 있는 곱셈, 시프트, 블록 이동,
//! KB 보조 PSW, 정의 안 된 명령, 코드 무효화, 타이머, 포트, A/D, PWM, HSI/HSO, 직렬, 전원 끄기, 감시 타이머),
//! 장치 창과 직렬 송신 전달, 속도 측정을 더했다.

use super::periph::IrqSrc;
use super::*;

/// 장치 창 읽기·쓰기와 직렬 송신 바이트를 기록하는 시험용 호스트.
#[derive(Default)]
struct TestHost {
    tx: Vec<u8>,
    writes: Vec<(u16, u8)>,
    reads: Vec<u16>,
    read_value: u8,
}

impl Host for TestHost {
    fn read8(&mut self, addr: u16) -> u8 {
        self.reads.push(addr);
        self.read_value
    }
    fn write8(&mut self, addr: u16, v: u8) {
        self.writes.push((addr, v));
    }
    fn serial_tx(&mut self, byte: u8) {
        self.tx.push(byte);
    }
}

struct System {
    m: Box<Mcs96>,
    h: TestHost,
}

impl System {
    fn new(v: Variant) -> Self {
        let mut m = Box::new(Mcs96::new(v));
        m.map_ram(0x0000, 0x10000);
        m.reset();
        System { m, h: TestHost::default() }
    }
    fn kb() -> Self {
        Self::new(Variant::Kb80C196)
    }
    fn step(&mut self) -> u32 {
        self.m.step(&mut self.h)
    }
    fn run(&mut self, states: u64) {
        self.m.run(states, &mut self.h);
    }
    fn mem(&mut self) -> &mut [u8; 65536] {
        &mut self.m.mem
    }
    fn code_at(&mut self, at: u16, bytes: &[u8]) {
        let mut a = at;
        for &b in bytes {
            self.m.mem[a as usize] = b;
            a = a.wrapping_add(1);
        }
        self.m.invalidate_range(at as u32, bytes.len() as u32);
    }
    fn code(&mut self, bytes: &[u8]) {
        let pc = self.m.cpu.pc;
        self.code_at(pc, bytes);
    }
    fn nops(&mut self, n: usize) {
        let pc = self.m.cpu.pc;
        for i in 0..n {
            self.m.mem[pc.wrapping_add(i as u16) as usize] = 0xFD;
        }
        self.m.invalidate_range(pc as u32, n as u32);
    }
    fn pc(&self) -> u16 {
        self.m.cpu.pc
    }
    fn psw(&self) -> u16 {
        self.m.cpu.psw
    }
    fn sfr(&mut self, a: u8) -> u8 {
        self.m.reg8(a)
    }
    fn set_sfr(&mut self, a: u8, v: u8) {
        self.m.set_reg8(a, v);
    }
}

// ---------------------------------------------------------------------------
// CPU

#[test]
fn reset_and_register_file() {
    let mut s = System::kb();
    assert_eq!(s.pc(), RESET_PC);
    assert_eq!(s.psw(), 0);
    assert_eq!(s.m.now(), 0);
    assert_eq!(s.m.reg8(0x20), 0xFF);
    s.m.set_reg16(0x20, 0x1234);
    assert_eq!(s.m.reg8(0x20), 0x34);
    assert_eq!(s.m.reg8(0x21), 0x12);
    assert_eq!(s.m.reg16(0x20), 0x1234);
    s.m.set_reg16(0x21, 0xABCD);
    assert_eq!(s.m.reg16(0x20), 0xABCD);
    assert_eq!(s.m.reg16(0x21), 0xABCD);
    s.m.set_reg16(0x00, 0xFFFF);
    assert_eq!(s.m.reg16(0x00), 0);
    s.m.set_psw(PSW_Z | 0x005A);
    assert_eq!(s.m.reg8(0x08), 0x5A);
    s.m.set_reg8(0x08, 0xA5);
    assert_eq!(s.psw(), PSW_Z | 0x00A5);
}

#[test]
fn variant_fixed_timing() {
    let mut kb = System::kb();
    let mut x9x = System::new(Variant::I8x9x);
    kb.code(&[0xFD, 0x00, 0xAA]);
    x9x.code(&[0xFD, 0x00, 0xAA]);
    assert_eq!(kb.step(), 2);
    assert_eq!(x9x.step(), 4);
    assert_eq!(kb.pc(), RESET_PC + 1);
    assert_eq!(kb.step(), 3); // SKIP
    assert_eq!(x9x.step(), 4);
    assert_eq!(kb.pc(), RESET_PC + 3);
    assert_eq!(x9x.pc(), RESET_PC + 3);
}

#[test]
fn flags_and_conditional_branch() {
    let mut s = System::kb();
    s.code(&[0xF9, 0xF8, 0xDF, 0x02]);
    assert_eq!(s.step(), 2);
    assert_ne!(s.psw() & PSW_C, 0);
    assert_eq!(s.step(), 2);
    assert_eq!(s.psw() & PSW_C, 0);
    s.m.set_psw(PSW_Z);
    assert_eq!(s.step(), 8);
    assert_eq!(s.pc(), RESET_PC + 6);
}

fn call_and_return(v: Variant, call_states: u32, ret_states: u32) {
    let mut s = System::new(v);
    s.m.set_sp(0x0080);
    let pc = s.pc();
    s.code(&[0x28, 0x02, 0x00, 0x00, 0xF0]);
    assert_eq!(s.step(), call_states);
    assert_eq!(s.pc(), pc + 4);
    assert_eq!(s.m.sp(), 0x007E);
    assert_eq!(s.m.reg16(0x7E), pc + 2);
    assert_eq!(s.step(), ret_states);
    assert_eq!(s.pc(), pc + 2);
    assert_eq!(s.m.sp(), 0x0080);
}

#[test]
fn call_and_return_both_variants() {
    call_and_return(Variant::Kb80C196, 11, 11);
    call_and_return(Variant::I8x9x, 13, 12);
}

#[test]
fn interrupt_entry() {
    let mut s = System::kb();
    s.m.set_sp(0x0080);
    s.mem()[0x2000] = 0x34;
    s.mem()[0x2001] = 0x12;
    s.m.set_psw(PSW_I | 0x01); // TIMER 허용
    s.m.request_interrupt(IrqSrc::Timer);
    assert_eq!(s.step(), 16);
    assert_eq!(s.pc(), 0x1234);
    assert_eq!(s.m.sp(), 0x007E);
    assert_eq!(s.m.reg16(0x7E), RESET_PC);
    assert_eq!(s.m.interrupt_pending_low(), 0);
    // 서비스의 첫 명령은 다른 요청을 받기 전에 실행된다.
    s.mem()[0x1234] = 0xFD;
    s.mem()[0x1235] = 0xFD;
    s.m.request_interrupt(IrqSrc::Timer);
    assert_eq!(s.step(), 2);
    assert_eq!(s.pc(), 0x1235);
    assert_eq!(s.step(), 16);
}

#[test]
fn arithmetic_and_addressing_modes() {
    let mut s = System::kb();
    let pc = s.pc();
    s.m.set_reg16(0x20, 0x7FFF);
    s.m.set_reg16(0x22, 1);
    s.code(&[0x44, 0x20, 0x22, 0x24]); // ADD 24,22,20
    assert_eq!(s.step(), 5);
    assert_eq!(s.m.reg16(0x24), 0x8000);
    assert_ne!(s.psw() & PSW_V, 0);
    assert_ne!(s.psw() & PSW_VT, 0);
    assert_eq!(s.psw() & PSW_N, 0);

    s.m.set_reg16(0x20, 0x0300);
    s.mem()[0x0300] = 0x34;
    s.mem()[0x0301] = 0x12;
    s.code_at(pc + 4, &[0xA2, 0x21, 0x22]); // LD 22,[20]+
    assert_eq!(s.step(), 8);
    assert_eq!(s.m.reg16(0x22), 0x1234);
    assert_eq!(s.m.reg16(0x20), 0x0302);

    s.m.set_reg16(0x20, 0x0400);
    s.mem()[0x0410] = 0x78;
    s.mem()[0x0411] = 0x56;
    s.code_at(pc + 7, &[0xA3, 0x21, 0x10, 0x00, 0x24]); // LD 24,10h[20] (긴 색인)
    assert_eq!(s.step(), 10);
    assert_eq!(s.m.reg16(0x24), 0x5678);
}

#[test]
fn signed_math_shift_and_block_move() {
    let mut s = System::kb();
    let pc = s.pc();
    s.m.set_reg16(0x24, 0xFFFD);
    s.code(&[0xFE, 0x6D, 0xFE, 0xFF, 0x24]); // MUL 24,#-2 (부호 있음)
    assert_eq!(s.step(), 17);
    assert_eq!(s.m.reg16(0x24), 6);
    assert_eq!(s.m.reg16(0x26), 0);

    s.m.set_reg16(0x20, 0x4000);
    s.code_at(pc + 5, &[0x09, 1, 0x20]); // SHL 20,#1
    assert_eq!(s.step(), 7);
    assert_eq!(s.m.reg16(0x20), 0x8000);
    assert_ne!(s.psw() & PSW_V, 0);

    s.m.set_reg16(0x20, 2);
    s.m.set_reg16(0x24, 0x0300);
    s.m.set_reg16(0x26, 0x0400);
    for i in 0..4u8 {
        s.mem()[0x0300 + i as usize] = 0x11 * (i + 1);
    }
    s.code_at(pc + 8, &[0xC1, 0x20, 0x24]); // BMOV
    assert_eq!(s.step(), 34);
    assert_eq!(s.mem()[0x0400], 0x11);
    assert_eq!(s.mem()[0x0403], 0x44);
    assert_eq!(s.m.reg16(0x24), 0x0304);
    assert_eq!(s.m.reg16(0x26), 0x0404);
}

#[test]
fn kb_auxiliary_psw_and_illegal_opcode() {
    let mut s = System::kb();
    s.m.set_sp(0x0080);
    s.m.set_psw(PSW_I | PSW_C | 0x35);
    s.m.set_reg8(0x13, 0x22);
    s.m.set_reg8(0x14, 0xAF);
    s.code(&[0xF4, 0xF5]);
    assert_eq!(s.step(), 12);
    assert_eq!(s.m.sp(), 0x007C);
    assert_eq!(s.psw(), 0);
    assert_eq!(s.m.reg8(0x13), 0);
    assert_eq!(s.m.reg8(0x14), 0);
    assert_eq!(s.step(), 12);
    assert_eq!(s.m.sp(), 0x0080);
    assert_eq!(s.psw(), PSW_I | PSW_C | 0x35);
    assert_eq!(s.m.reg8(0x14), 0xAF);
    s.m.set_reg8(0x14, 0);
    assert_eq!(s.m.reg8(0x13), 0x22);

    s.m.reset();
    s.m.set_sp(0x0080);
    s.code_at(RESET_PC, &[0x04]);
    s.mem()[UNIMPLEMENTED_OPCODE_VECTOR as usize] = 0x78;
    s.mem()[UNIMPLEMENTED_OPCODE_VECTOR as usize + 1] = 0x56;
    s.m.invalidate_all();
    assert_eq!(s.step(), 16);
    assert_eq!(s.pc(), 0x5678);
    assert_eq!(s.m.reg16(0x7E), RESET_PC + 1);
    assert_eq!(s.m.cpu.illegal_count, 1);
}

#[test]
fn code_invalidation() {
    let mut s = System::kb();
    s.code(&[0xB1, 0x01, 0x20, 0x27, 0xFB]); // LDB 20,#1 ; SJMP $-5
    s.step();
    assert_eq!(s.m.reg8(0x20), 1);
    s.step();
    s.m.bus_write8(&mut s.h, RESET_PC + 1, 0x02);
    s.step();
    assert_eq!(s.m.reg8(0x20), 2);
}

#[test]
fn store_into_own_code_line() {
    // 자기 명령을 해독해 둔 줄에 쓰면 그 칸이 실행 도중 지워진다. 그래도 명령은 자기 길이와
    // 피연산자로 끝나야 한다(어떤 펌웨어는 루틴 사이의 플래그 바이트를 STB 0,0A04 로 쓴다).
    let mut s = System::new(Variant::I8x9x);
    let pc = s.pc();
    s.code(&[
        0xC7,
        0x01,
        (pc + 0x10) as u8,
        ((pc + 0x10) >> 8) as u8,
        0x00, // STB 0,pc+10h
        0xB1,
        0x01,
        0x20, // LDB 20,#1
    ]);
    s.mem()[(pc + 0x10) as usize] = 0x55;
    s.step();
    assert_eq!(s.mem()[(pc + 0x10) as usize], 0x00);
    assert_eq!(s.pc(), pc + 5);
    s.m.set_reg8(0x22, 0x00);
    s.m.set_reg16(0x24, pc + 0x12);
    s.step();
    assert_eq!(s.m.reg8(0x20), 1);
    // 자동 증가 간접: 포인터 레지스터는 그래도 올라간다.
    s.code_at(pc + 8, &[0xC6, 0x25, 0x22]); // STB 22,[24]+
    s.step();
    assert_eq!(s.pc(), pc + 11);
    assert_eq!(s.m.reg16(0x24), pc + 0x13);
}

#[test]
fn carry_zero_research_mode() {
    // 어떤 펌웨어의 곱셈 넘침 검사는 0 이 아닌 낮은 낱말 뒤 0 인 높은 낱말의 Z 를 본다.
    for sticky in [true, false] {
        let mut s = System::kb();
        s.m.set_sticky_carry_zero(sticky);
        s.m.set_reg16(0x20, 0);
        s.m.set_psw(0);
        s.code(&[0xA5, 0, 0, 0x20]); // ADDC 20,#0
        s.step();
        assert_eq!(s.psw() & PSW_Z != 0, !sticky);
        s.m.cpu.pc = RESET_PC;
        s.code(&[0xB9, 0, 0x20]); // SUBCB 20,#0, 빌림 없음
        s.m.set_psw(PSW_C);
        s.step();
        assert_eq!(s.psw() & PSW_Z != 0, !sticky);
        s.m.cpu.pc = RESET_PC;
        s.code(&[0xA5, 1, 0, 0x20]);
        s.m.set_psw(PSW_Z);
        s.step();
        assert_eq!(s.m.reg16(0x20), 1);
        assert_eq!(s.psw() & PSW_Z, 0);
    }
}

// ---------------------------------------------------------------------------
// 주변장치

#[test]
fn timer1_state_clock() {
    let mut kb = System::kb();
    let mut x9x = System::new(Variant::I8x9x);
    kb.nops(4);
    x9x.nops(2);
    kb.run(8);
    x9x.run(8);
    assert_eq!(kb.m.timer1(), 1);
    assert_eq!(x9x.m.timer1(), 1);
}

#[test]
fn kb_timer_registers_and_interrupts() {
    let mut s = System::kb();
    s.set_sfr(0x14, 15);
    s.m.set_reg16(0x0A, 0xFFFF);
    assert_eq!(s.m.timer1(), 0xFFFF);
    s.set_sfr(0x14, 0);
    s.set_sfr(0x16, 0x0C);
    s.nops(8);
    s.run(8);
    assert_eq!(s.m.timer1(), 0);
    assert_ne!(s.m.interrupt_pending_low() & 0x01, 0);
    assert_ne!(s.sfr(0x16) & 0x20, 0);
    assert_eq!(s.sfr(0x16) & 0x20, 0);

    s.m.set_reg16(0x0C, 0xFFFF);
    s.m.timer2_clock_transition();
    assert_eq!(s.m.timer2(), 0);
    assert_ne!(s.m.interrupt_pending_high() & 0x10, 0);

    s.m.set_port_input(2, 0x7F);
    s.m.set_port_input(2, 0xFF);
    assert_eq!(s.m.timer2_capture(), 0);
    assert_ne!(s.m.interrupt_pending_high() & 0x08, 0);

    s.set_sfr(0x0B, 0x02);
    s.m.set_port_input(2, 0xFF);
    s.m.timer2_clock_transition();
    assert_eq!(s.m.timer2(), 0xFFFF);
}

#[test]
fn port_output_latches() {
    // 원본은 포트 출력 훅으로 확인했다. 여기서는 래치 값으로 같은 것을 확인한다.
    let mut s = System::kb();
    s.m.reset();
    assert_eq!(s.m.port_output(1), 0xFF);
    assert_eq!(s.m.port_output(2), 0xC1);
    s.set_sfr(0x0F, 0x5A);
    s.set_sfr(0x10, 0xFF);
    assert_eq!(s.m.port_output(1), 0x5A);
    assert_eq!(s.m.port_output(2), 0xE1);
}

#[test]
fn adc_timing_and_result_format() {
    let mut s = System::kb();
    s.set_sfr(0x0B, 0x10);
    s.m.set_analog_input(3, 0x02AB);
    s.set_sfr(0x02, 0x0B);
    s.nops(64);
    s.run(8);
    assert_ne!(s.sfr(0x02) & 0x08, 0);
    assert!(s.m.adc_busy());
    s.run(80); // 88 상태 지남: 91 상태짜리 변환은 아직 진행 중
    assert!(s.m.adc_busy());
    s.run(4);
    assert!(!s.m.adc_busy());
    assert_eq!(s.sfr(0x03), 0xAA);
    assert_eq!(s.sfr(0x02), 0xC3);
    assert_ne!(s.m.interrupt_pending_low() & 0x02, 0);
}

#[test]
fn x8x9x_peripheral_profile() {
    let mut s = System::new(Variant::I8x9x);
    s.m.set_analog_input(1, 0x0155);
    s.set_sfr(0x02, 0x09);
    s.nops(32);
    s.run(84);
    assert!(s.m.adc_busy());
    s.run(4);
    assert!(!s.m.adc_busy());
    assert_eq!(s.sfr(0x03), 0x55);
    assert_eq!(s.sfr(0x02), 0x41);
    assert_ne!(s.m.interrupt_pending_low() & 0x02, 0);

    s.m.reset();
    s.set_sfr(0x16, 0x08);
    for _ in 0..0x10000 {
        s.m.timer2_clock_transition();
    }
    assert_eq!(s.m.timer2(), 0);
    assert_ne!(s.m.interrupt_pending_low() & 0x01, 0);
    assert_ne!(s.sfr(0x16) & 0x10, 0);

    s.m.set_port_input(0, 0x5A);
    s.m.set_port_input(1, 0xF0);
    s.set_sfr(0x0F, 0x3C);
    assert_eq!(s.sfr(0x0E), 0x5A);
    assert_eq!(s.sfr(0x0F), 0x30);
    assert_eq!(s.m.port_output(1), 0x3C);
}

#[test]
fn pwm_double_buffering() {
    let mut s = System::kb();
    s.set_sfr(0x16, 0x01);
    s.set_sfr(0x17, 0x20);
    s.nops(160);
    s.run(254);
    assert_eq!(s.m.pwm_duty(), 0);
    assert!(!s.m.pwm_output());
    s.run(2);
    assert_eq!(s.m.pwm_counter(), 0);
    assert_eq!(s.m.pwm_duty(), 0x20);
    assert!(s.m.pwm_output());
    s.run(32);
    assert_eq!(s.m.pwm_counter(), 0x20);
    assert!(!s.m.pwm_output());
}

#[test]
fn device_interrupt_vectors() {
    let mut kb = System::kb();
    kb.m.set_sp(0x0080);
    kb.m.set_psw(PSW_I);
    kb.set_sfr(0x13, 0x10);
    kb.m.request_interrupt(IrqSrc::Timer2Overflow);
    kb.mem()[0x2038] = 0x34;
    kb.mem()[0x2039] = 0x12;
    assert_eq!(kb.step(), 16);
    assert_eq!(kb.pc(), 0x1234);
    assert_eq!(kb.m.interrupt_pending_high() & 0x10, 0);

    let mut x9x = System::new(Variant::I8x9x);
    x9x.m.set_sp(0x0080);
    x9x.m.set_nmi_input(true);
    assert_eq!(x9x.step(), 21);
    assert_eq!(x9x.pc(), 0);
    assert_eq!(x9x.m.reg16(0x7E), RESET_PC);
}

#[test]
fn hsi_and_hso_event_units() {
    let mut s = System::kb();
    s.set_sfr(0x15, 0x01);
    s.set_sfr(0x03, 0x01);
    s.m.set_hsi_input(0, true);
    assert_eq!(s.m.hsi_fifo_count(), 1);
    assert_eq!(s.sfr(0x06) & 0x03, 0x03);
    assert_eq!(s.m.reg16(0x04), 0);
    assert_eq!(s.m.hsi_fifo_count(), 0);
    assert_eq!(s.m.interrupt_pending_low() & 0x14, 0x14);

    // HSO: TIMER1 = 1 일 때 HSO.0 을 켜고 인터럽트.
    s.set_sfr(0x06, 0x30);
    s.m.set_reg16(0x04, 1);
    s.nops(8);
    s.run(8);
    assert_eq!(s.m.timer1(), 1);
    assert_ne!(s.m.hso_output() & 0x01, 0);
    assert_ne!(s.m.interrupt_pending_low() & 0x08, 0);
    assert_ne!(s.sfr(0x17) & 0x01, 0);
}

#[test]
fn serial_and_power_management() {
    let mut s = System::kb();
    s.set_sfr(0x0E, 0x00);
    s.set_sfr(0x0E, 0x80); // 보오율: 나눔 1, 비동기 -> 비트당 16 상태
    s.set_sfr(0x07, 0xA5);
    s.nops(200);
    s.run(160); // 10 비트
    assert_ne!(s.m.interrupt_pending_low() & 0x40, 0);
    assert_ne!(s.m.interrupt_pending_high() & 0x01, 0);
    assert_ne!(s.sfr(0x11) & 0x20, 0);
    assert_eq!(s.h.tx, vec![0xA5]);
    s.run(16);
    assert!(!s.m.serial_tx_active());

    s.m.receive_serial_frame(0x01AB);
    assert_ne!(s.m.interrupt_pending_high() & 0x02, 0);
    assert_eq!(s.sfr(0x07), 0xAB);

    s.m.reset();
    s.set_sfr(0x16, 0x02);
    s.mem()[RESET_PC as usize] = 0xF6;
    s.mem()[RESET_PC as usize + 1] = 2;
    s.m.invalidate_all();
    assert_eq!(s.step(), 8);
    assert!(s.m.power_down());
    assert_eq!(s.step(), 1);
    let frozen = s.m.timer1();
    s.run(64);
    assert_eq!(s.m.timer1(), frozen);
    s.m.set_external_interrupt_input(0, true);
    assert!(!s.m.power_down());
    assert_ne!(s.m.interrupt_pending_low() & 0x80, 0);
}

#[test]
fn legacy_external_interrupt_port_readback() {
    let mut s = System::new(Variant::I8x9x);
    s.m.set_port_input(2, 0xFF);
    assert_eq!(s.sfr(0x10) & 0x04, 0);
    s.m.set_external_interrupt_input(0, true);
    assert_ne!(s.sfr(0x10) & 0x04, 0);
    s.m.set_external_interrupt_input(0, false);
    assert_eq!(s.sfr(0x10) & 0x04, 0);
}

#[test]
fn watchdog_reset() {
    let mut s = System::kb();
    s.set_sfr(0x0A, 0x1E);
    s.set_sfr(0x0A, 0xE1);
    assert!(s.m.watchdog_enabled());
    s.m.set_reg16(0x20, 0x1234);
    s.nops(256);
    s.run(0x10000);
    assert_eq!(s.pc(), RESET_PC);
    assert!(!s.m.watchdog_enabled());
    assert_eq!(s.m.reg8(0x20), 0xFF);
    assert_eq!(s.m.resets(), 2);
}

// ---------------------------------------------------------------------------
// 더한 시험: 버스 창, 직렬 송신 전달, 메모리 배치, 속도

#[test]
fn device_window_goes_to_host() {
    let mut m = Box::new(Mcs96::new(Variant::I8x9x));
    let mut h = TestHost { read_value: 0x5A, ..Default::default() };
    m.map_ram(0x2100, 0x1f00);
    m.map_rom(0x2000, 0x100);
    m.map_device(0x1080, 0x80);
    m.reset();
    assert_eq!(m.bus_read8(&mut h, 0x1090), 0x5A);
    m.bus_write8(&mut h, 0x1091, 0x77);
    assert_eq!(h.reads, vec![0x1090]);
    assert_eq!(h.writes, vec![(0x1091, 0x77)]);
    // 롬은 쓰기를 무시하고, 안 붙은 곳은 0xFF.
    m.load(0x2000, &[1, 2, 3]);
    m.bus_write8(&mut h, 0x2000, 9);
    assert_eq!(m.bus_read8(&mut h, 0x2000), 1);
    assert_eq!(m.bus_read8(&mut h, 0x0F00), 0xFF);
    // 16비트 읽기는 낮은 바이트 먼저, 128바이트 줄 경계도 넘는다.
    m.bus_write16(&mut h, 0x217F, 0xABCD);
    assert_eq!(m.bus_read8(&mut h, 0x217F), 0xCD);
    assert_eq!(m.bus_read8(&mut h, 0x2180), 0xAB);
    assert_eq!(m.bus_read16(&mut h, 0x217F), 0xABCD);
    // 보드가 램을 지우는 조각.
    m.ram_slice_mut(0x2100, 0x100).fill(0);
    assert_eq!(m.bus_read16(&mut h, 0x217F), 0);
}

#[test]
fn init_in_place_matches_new() {
    let mut a = Box::new(Mcs96::new(Variant::I8x9x));
    a.map_ram(0, 0x10000);
    a.mem[5] = 3;
    a.init(Variant::Kb80C196);
    assert_eq!(a.variant(), Variant::Kb80C196);
    assert_eq!(a.mem[5], 0xFF);
    assert_eq!(a.cpu.pc, RESET_PC);
    assert_eq!(a.now(), 0);
}

/// 빈 루프를 돌려 상태/초 를 잰다(`--nocapture` 로 값이 보인다). 값이 너무 낮으면 실패.
#[test]
fn speed_of_tight_loop() {
    let mut s = System::new(Variant::I8x9x);
    // 산술 + 바깥 메모리 쓰기 + 짧은 분기를 섞은 반복 루프(2080h 부터).
    s.code(&[
        0xA5, 0x01, 0x00, 0x20, // ADDC 20,#1
        0x65, 0x01, 0x00, 0x22, // ADD 22,#1 (낱말)
        0xC3, 0x31, 0x40, 0x00, 0x22, // ST 22,40h[30] (긴 색인, 바깥 메모리 4040h)
        0xE0, 0x24, 0xF0, // DJNZ 24,처음으로(-16)
        0x27, 0xEE, // SJMP 처음으로(-18)
    ]);
    s.m.set_reg16(0x30, 0x4000);
    s.m.set_reg8(0x24, 3);
    let t = std::time::Instant::now();
    let states: u64 = 40_000_000;
    s.run(states);
    let secs = t.elapsed().as_secs_f64();
    let rate = s.m.now() as f64 / secs;
    eprintln!("mcs96 tight loop: {:.1} M states/s ({:.1}x real time at 4 MHz)", rate / 1e6, rate / 4e6);
    assert!(s.m.now() >= states);
    assert!(rate > 8.0e6, "too slow: {rate}");
}
