// made in Kim.T.W. 수정일 : 2026-12-10
//! LSP 시험. 원본에는 LSP 시험이 없어 손으로 따져 만든 값을 쓴다.

use super::*;

fn put(chip: &mut Lsp, pc: u16, word: u32) {
    chip.host_write(host_reg::DATA_LO, word as u8);
    chip.host_write(host_reg::DATA_MID, (word >> 8) as u8);
    chip.host_write(host_reg::DATA_HI, (word >> 16) as u8);
    let a = 0x80 + pc;
    chip.host_write(host_reg::ADDR_HI, (a >> 8) as u8);
    chip.host_write(host_reg::ADDR_LO, a as u8);
}

fn start(chip: &mut Lsp) {
    chip.host_write(host_reg::DATA_LO, 0x01);
    chip.host_write(host_reg::DATA_MID, 0x00);
    chip.host_write(host_reg::CONFIG, 0);
}

fn halt(chip: &mut Lsp) {
    chip.host_write(host_reg::DATA_LO, 0x21);
    chip.host_write(host_reg::DATA_MID, 0x10);
    chip.host_write(host_reg::CONFIG, 0);
}

fn boxed() -> std::boxed::Box<Lsp> {
    std::boxed::Box::new(Lsp::new())
}

// 소리 들이기 -> MAC(x*64>>7) -> 소리 내보내기
fn passthrough(chip: &mut Lsp) {
    put(chip, 0, 0xc05e00);
    put(chip, 1, 0x207e40);
    put(chip, 4, 0xc85800);
    start(chip);
}

#[test]
fn quantize_values() {
    assert_eq!(eram_quantize(0x1fff), 0x1fff);
    assert_eq!(eram_quantize(0x2001), 0x2000);
    assert_eq!(eram_quantize(-0x2001), -0x2004);
    assert_eq!(eram_quantize(0x8001), 0x8003);
    assert_eq!(eram_quantize(0x8000), 0x8000);
    assert_eq!(eram_quantize(0x20001), 0x20000);
    assert_eq!(eram_quantize(0x2003f), 0x20000);
}

#[test]
fn clamp_and_extend() {
    assert_eq!(clamp24(0x80_0000), 0x7f_ffff);
    assert_eq!(clamp24(-0x80_0001), -0x80_0000);
    assert_eq!(clamp24(-5), -5);
    assert_eq!(sign_extend24(0x80_0000), -0x80_0000);
    assert_eq!(sign_extend24(0x7f_ffff), 0x7f_ffff);
    assert_eq!(sign_extend24(0x1ff_ffff), -1);
}

#[test]
fn host_registers_round_trip() {
    let mut c = boxed();
    // 링 칸
    c.host_write(host_reg::DATA_LO, 0x56);
    c.host_write(host_reg::DATA_MID, 0x34);
    c.host_write(host_reg::DATA_HI, 0x12);
    c.host_write(host_reg::ADDR_HI, 0x00);
    c.host_write(host_reg::ADDR_LO, 0x10);
    assert_eq!(c.runtime().iram[0x10], 0x123456);
    assert_eq!(c.host_read(host_reg::ADDR_LO), 0x56);
    assert_eq!(c.host_read(host_reg::ADDR_HI), 0x34);
    assert_eq!(c.host_read(host_reg::DATA_LO), 0x12);
    assert_eq!(c.host_read(host_reg::DATA_MID), 0x00);
    // 프로그램 칸(24비트로 자름)
    put(&mut c, 3, 0xabcdef);
    c.host_write(host_reg::READ_HI, 0x00);
    c.host_write(host_reg::READ_LO, 0x83);
    assert_eq!(c.read_iram(0x83), 0xabcdefu32 as i32);
    assert_eq!(c.host_read(host_reg::DATA_LO), 0xab);
    assert!(c.has_program());
    assert!(c.program_tainted());
}

#[test]
fn silent_when_halted_or_empty() {
    let mut c = boxed();
    assert_eq!(c.process((100, 200)), (0, 0));
    passthrough(&mut c);
    assert!(c.running());
    assert_eq!(c.process((0, 1000)), (500, 500));
    halt(&mut c);
    assert!(!c.running());
    assert_eq!(c.config(), 0x1021);
    assert_eq!(c.process((0, 1000)), (0, 0));
    c.clear();
    assert!(!c.has_program());
    assert_eq!(c.process((0, 1000)), (0, 0));
}

#[test]
fn passthrough_and_cc_patch() {
    let mut c = boxed();
    passthrough(&mut c);
    assert_eq!(c.process((0, 1000)), (500, 500));
    assert!(!c.program_tainted());
    // 계수만 바꾸면 다시 해독하지 않는다.
    put(&mut c, 1, 0x207e20);
    assert!(!c.program_tainted());
    assert_eq!(c.program().taint() & program::TAINT_CRAM, program::TAINT_CRAM);
    assert_eq!(c.process((0, 1000)), (250, 250));
    // 구조를 바꾸면 다시 해독한다.
    put(&mut c, 1, 0x207d40);
    assert!(c.program_tainted());
    assert_eq!(c.process((0, 1000)), (0, 0));
}

#[test]
fn second_half_is_left_channel() {
    let mut c = boxed();
    put(&mut c, 192, 0xc05e00);
    put(&mut c, 193, 0x207e40);
    put(&mut c, 196, 0xc85800);
    start(&mut c);
    // 뒤쪽 반은 왼쪽 입력을 읽고 왼쪽 출력만 만든다.
    assert_eq!(c.process((2000, 7)), (1000, 0));
}

#[test]
fn jump_always_skips_to_second_half() {
    let mut c = boxed();
    put(&mut c, 0, 0xc04fa0); // 항상 점프, 목적지 192
    put(&mut c, 2, 0x200140); // 건너뛰어야 함: A = 64
    put(&mut c, 5, 0xc85800); // 건너뛰어야 함
    put(&mut c, 192, 0x200240); // A = (64<<12)>>7 = 2048
    put(&mut c, 195, 0xc85800);
    start(&mut c);
    assert_eq!(c.process((0, 0)), (2048, 0));
    assert_eq!(c.runtime().jump_pending, 0);
}

#[test]
fn eram_delay_by_one_sample() {
    let mut c = boxed();
    put(&mut c, 0, 0xc65e00); // 소리 들이기 + 쓰기 명령(주소 0, 8칸 뒤)
    put(&mut c, 1, 0x207e40);
    put(&mut c, 4, 0xc85000); // 쓰기 래치 = A
    put(&mut c, 6, 0x020000); // 읽기 명령(12칸 뒤)
    put(&mut c, 7, 0x010000); // 읽기 주소 +1
    put(&mut c, 18, 0xc05a00); // 바깥 RAM 읽기 값을 링에
    put(&mut c, 19, 0x207a40);
    put(&mut c, 22, 0xc85800);
    start(&mut c);
    let xs = [0x100000, 0x200000, 0x300000, 0x100000];
    let mut out = [0i32; 4];
    for (k, x) in xs.iter().enumerate() {
        out[k] = c.process((0, *x)).1;
    }
    assert_eq!(out, [0, 0x40000, 0x80000, 0xc0000]);
    c.clear_eram();
    assert_eq!(c.runtime().eram[0xffff], 0);
}

#[test]
fn struct_size_report() {
    // 보드가 값으로 품는 크기. 힙은 쓰지 않는다.
    let n = core::mem::size_of::<Lsp>();
    assert!(n < 400 * 1024, "size {n}");
}

#[test]
#[ignore]
fn speed() {
    let mut c = boxed();
    put(&mut c, 0, 0xc65e00);
    put(&mut c, 1, 0x207e40);
    put(&mut c, 4, 0xc85000);
    put(&mut c, 6, 0x020000);
    put(&mut c, 7, 0x010000);
    put(&mut c, 18, 0xc05a00);
    put(&mut c, 19, 0x207a40);
    put(&mut c, 22, 0xc85800);
    start(&mut c);
    let t = std::time::Instant::now();
    let n = 200_000;
    let mut s = 0i64;
    for k in 0..n {
        s += c.process((k, k)).1 as i64;
    }
    let el = t.elapsed();
    std::println!(
        "size={} bytes, {} ns/sample (s={s})",
        core::mem::size_of::<Lsp>(),
        el.as_nanos() / n as u128
    );
}
