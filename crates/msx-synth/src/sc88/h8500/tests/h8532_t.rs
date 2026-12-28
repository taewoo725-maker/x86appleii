// made in Kim.T.W. 수정일 : 2026-12-10
//! H8/532 주변장치 시험 (원본 `test_h8532.cpp`): 칩 설정, 레지스터 영역 배치, 인터럽트 컨트롤러
//! (P1CR 로 여닫는 IRQ0/IRQ1, 자유 실행 타이머 셋), PWM 레지스터 묶음, 포트 9.

use super::{tcase, Board};
use crate::sc88::h8500::adc::*;
use crate::sc88::h8500::frt::TCR_OCIEA;
use crate::sc88::h8500::{make_chip_config, BusClass, ChipModel};

/// 확장 최대 모드 3 의 H8/532: 온칩 RAM 아래 바깥 RAM, H'0100 에 NOP 반복,
/// 모든 인터럽트 벡터(최대 모드는 4 바이트)가 자기 번호를 H'0F00 에 적고 돌아오는 핸들러를 가리킨다.
fn board532() -> Board {
    let mut b = Board::bare(ChipModel::H8_532, 3);
    b.c.map_memory(0x00000, 0xFB80, BusClass::W8S3, 0);
    b
}

fn start532(b: &mut Board) {
    b.poke16(0, 0x0000);
    b.poke16(2, 0x0100);
    b.poke(0x0100, &[0x00, 0x00, 0x20, 0xFC]); // NOP NOP BRA -4
    for v in 32u32..60 {
        let h = (0x0500 + (v - 32) * 8) as u16;
        b.poke16(v * 4, 0x0000);
        b.poke16(v * 4 + 2, h);
        // MOV:I #v,R0 ; MOV.W R0,@H'0F00:16 ; RTE
        b.poke(h as u32, &[0x58, 0x00, v as u8, 0x1D, 0x0F, 0x00, 0x90, 0x0A]);
    }
    b.c.invalidate_all();
    b.c.reset(&mut b.h);
    b.c.cpu.regs.r[7] = 0x0F80;
    b.c.cpu.regs.sr &= !crate::sc88::h8500::cpu::SR_MASK_BITS;
}

fn wait532(b: &mut Board, max: u64) -> u16 {
    b.poke16(0x0F00, 0);
    let mut t = 0;
    while t < max && b.peek16(0x0F00) == 0 {
        b.run(1);
        t += 1;
    }
    b.peek16(0x0F00)
}

// 칩의 모양: 주소선 20 개, 0 번지의 32 KiB 마스크 ROM, H'FF80-H'FFFF 레지스터 영역 아래 1 KiB RAM.
tcase!(chip_config, {
    let c = make_chip_config(ChipModel::H8_532, 3);
    assert!(c.max_mode());
    assert_eq!(c.address_bits(), 20);
    assert_eq!(c.rom_size, 0x8000);
    assert_eq!(c.ram_base, 0xFB80);
    assert_eq!(c.ram_size, 0x400);
    assert_eq!(c.regfield_base, 0xFF80);
    assert_eq!(c.regfield_size, 0x80);
    assert!(!c.external_bus_16bit);
    // 모드 1, 2 는 확장 최소, 7 은 단일 칩.
    assert!(!make_chip_config(ChipModel::H8_532, 1).max_mode());
    assert!(make_chip_config(ChipModel::H8_532, 4).max_mode());
    assert!(!make_chip_config(ChipModel::H8_532, 7).max_mode());
});

// 모든 주변장치는 H8/510 이 아니라 H8/532 주소에서 답한다.
tcase!(register_map, {
    let b = Board::bare(ChipModel::H8_532, 3);
    let owns = |a: u32| b.c.owner_of(a) != 0;
    assert!(owns(0xFF82)); // P1DR
    assert!(owns(0xFF90)); // FRT1 TCR
    assert!(owns(0xFFA0)); // FRT2 TCR
    assert!(owns(0xFFB0)); // FRT3 TCR
    assert!(owns(0xFFC0)); // PWM1 TCR
    assert!(owns(0xFFD0)); // TMR TCR
    assert!(owns(0xFFD8)); // SMR
    assert!(owns(0xFFE0)); // ADDRA H
    assert!(owns(0xFFEC)); // WDT TCSR
    assert!(owns(0xFFF0)); // IPRA
    assert!(owns(0xFFF9)); // RAMCR
    assert!(owns(0xFFFE)); // P9DDR
    assert!(owns(0xFFFF)); // P9DR
    // H8/510 주소는 여기서 해독하지 않는다.
    assert!(!owns(0xFE82));
    assert!(!owns(0xFEA0));
});

// MDCR 은 모드 핀을 알리고, RAMCR 은 RAME 만 지키고, P1CR 이 IRQ0/IRQ1 을 여닫는다.
tcase!(system_registers, {
    let mut b = Board::bare(ChipModel::H8_532, 3);
    b.c.reset(&mut b.h);
    assert_eq!(b.rd8(0xFFFA) & 7, 3); // MDCR = 모드 3
    assert!(b.c.sys532.ram_enabled());
    b.wr8(0xFFF9, 0x00);
    assert!(!b.c.sys532.ram_enabled());
    assert_eq!(b.rd8(0xFFF9), 0x7F); // 예약 비트는 1 로 읽힘
    b.wr8(0xFFF9, 0x80);
    assert!(b.c.sys532.ram_enabled());
    b.wr8(0xFFFC, 0x60); // IRQ0E + IRQ1E
    assert_eq!(b.c.intc.irqcr() & 3, 3);
    b.wr8(0xFFFC, 0x00);
    assert_eq!(b.c.intc.irqcr() & 3, 0);
});

// IRQ0 은 수준 감지, IRQ1 은 모서리 래치이고 둘 다 프로그램이 P1CR 에서 켜기 전에는 받지 않는다 (칩에 IRQCR 이 없다).
tcase!(irq_gating, {
    let mut b = board532();
    start532(&mut b);
    b.wr8(0xFFF0, 0x77); // IPRA: IRQ0 과 IRQ1 수준 7

    b.c.set_irq_pin(0, true);
    assert_eq!(wait532(&mut b, 200), 0); // P1CR 에서 꺼짐
    b.c.set_irq_pin(0, false);

    b.wr8(0xFFFC, 0x20); // IRQ0E
    b.c.set_irq_pin(0, true);
    assert_eq!(wait532(&mut b, 200), 32);
    b.c.set_irq_pin(0, false);

    b.wr8(0xFFFC, 0x40); // IRQ1E 만
    b.c.set_irq_pin(1, true);
    assert_eq!(wait532(&mut b, 200), 33);
});

// 셋째 자유 실행 타이머가 있고 자기 벡터를 올린다.
tcase!(frt3, {
    let mut b = board532();
    start532(&mut b);
    b.wr8(0xFFF2, 0x70); // IPRC 6-4: FRT3 수준 7
    b.wr8(0xFFB0, TCR_OCIEA);
    b.wr8(0xFFB5, 0x00); // OCRA = H'0040
    b.wr8(0xFFB6, 0x40);
    assert_eq!(wait532(&mut b, 2000), 45); // FRT3 OCIA
});

// PWM 은 레지스터 모델: 듀티 바이트가 읽히고 보드가 그것을 본다.
tcase!(pwm_registers, {
    let mut b = Board::bare(ChipModel::H8_532, 3);
    b.c.reset(&mut b.h);
    b.wr8(0xFFC1, 0x40);
    b.wr8(0xFFC5, 0x80);
    b.wr8(0xFFC9, 0xC0);
    assert_eq!(b.rd8(0xFFC1), 0x40);
    assert_eq!(b.c.pwm532.duty(0), 0x40);
    assert_eq!(b.c.pwm532.duty(1), 0x80);
    assert_eq!(b.c.pwm532.duty(2), 0xC0);
});

// 포트 9 는 포트 묶음 밖에 있고, 포트 3 은 확장 모드에서 데이터 버스다.
tcase!(ports, {
    let mut b = Board::bare(ChipModel::H8_532, 3);
    b.c.reset(&mut b.h);
    b.c.ports.set_pins(9, 0x5A);
    assert_eq!(b.rd8(0xFFFF), 0x5A); // 전부 입력: 핀 수준
    b.wr8(0xFFFE, 0xFF); // P9DDR: 전부 출력
    b.wr8(0xFFFF, 0xA5);
    assert_eq!(b.rd8(0xFFFF), 0xA5); // 래치
    assert_eq!(b.rd8(0xFFFE), 0xFF); // DDR 은 전부 1 로 읽힘
    assert_eq!(b.rd8(0xFF86), 0xFF); // P3DR: 데이터 버스
    b.c.ports.set_pins(8, 0x3C);
    assert_eq!(b.rd8(0xFF8F), 0x3C); // P8DR 은 입력 전용
});

// 아날로그 입력 여덟: 채널 7 한 번 변환은 표본기에 채널 7 로 닿고 넷째 결과 레지스터에 앉는다.
tcase!(adc_channels, {
    let mut b = board532();
    start532(&mut b);
    b.h.adc_on = true;
    b.h.adc_value = 0x2A0;
    b.wr8(0xFFE8, ADCSR_ADST | 7); // ADCSR: 한 번 변환, 채널 7
    b.run(400);
    assert_eq!(b.h.adc_seen, 7);
    assert_eq!(b.c.adc.result(3), 0x2A0u16 << 6);
    assert!(b.rd8(0xFFE8) & ADCSR_ADF != 0);
});

// 스캔 중에 ADCSR 을 다른 묶음으로 다시 쓴다 (어떤 펌웨어는 AN0-3 / AN4-7 을 번갈아 하다 AN0-3 인터럽트 스캔으로 바꾼다):
// 새 묶음을 끝내고 ADF 를 올려야 한다, 레지스터 접근 없이도.
tcase!(adc_scan_group_switch, {
    let mut b = board532();
    start532(&mut b);
    b.h.adc_on = true;
    b.h.adc_value = 0x200;
    b.wr8(0xFFE8, ADCSR_ADST | ADCSR_SCAN | 7); // AN4-7 스캔
    b.run(300); // AN5 진행 중
    b.wr8(0xFFE8, ADCSR_ADST | ADCSR_SCAN | 3); // ADF 를 0 으로 씀: AN0-3 스캔
    b.h.adc_low_seen = false;
    b.run(2000); // ADC 레지스터 접근 없음
    assert!(b.h.adc_low_seen);
});
