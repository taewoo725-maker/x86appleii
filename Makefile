# 만든이: KimTaeWoo
# 도와준이: Lee.J.H
# X86APPLEII - Apple II 에뮬레이터 (USB 단독 부팅). 설계서 §8.5
#
#   make            호스트 빌드 (build/a2run) + 단위 시험 실행 파일
#   make test       호스트 시험
#   make image      build/a2.img (64 MiB, USB 메모리에 그대로 기록) = UEFI 전용 (2.9.9: 레거시 BIOS 부팅 없앰)
#   make qemu-uefi  QEMU OVMF(UEFI)로 이미지 부팅
#   make dist       build/dist/: BOOTX64.EFI, 이미지 zip, 소스 zip

CC      ?= gcc
CFLAGS  ?= -O2 -std=c11 -Wall -Wextra
CORE    = src/testcore.c src/cpu6502.c src/apple2.c src/video.c src/a2font.c src/altrom.c src/bootrom.c src/nib.c src/disk2.c src/mockingboard.c src/hdd.c

all: build/a2run build/cputest build/dormann build/harte build/niltest build/disktest build/mbtest build/sttest build/hddtest build/iietest build/iictest build/growtest

build:
	mkdir -p build

FEHOST_SRC = host/fehost.c kernel/fe.c kernel/font_data.c kernel/icons.c kernel/icons_hd.c kernel/png.c src/tinf_all.c kernel/zipx.c
build/fehost: $(CORE) $(FEHOST_SRC) kernel/*.inc | build
	$(CC) -O1 -w -Isrc -Ikernel -o $@ $(FEHOST_SRC) $(CORE)

build/a2run: $(CORE) host/a2run.c src/*.h | build
	$(CC) $(CFLAGS) -o $@ $(CORE) host/a2run.c

build/cputest: tests/cputest.c src/cpu6502.c src/cpu6502.h | build
	$(CC) $(CFLAGS) -o $@ tests/cputest.c src/cpu6502.c
build/dormann: tests/dormann.c src/cpu6502.c src/cpu6502.h | build
	$(CC) $(CFLAGS) -o $@ tests/dormann.c src/cpu6502.c
build/harte: tests/harte.c src/cpu6502.c src/cpu6502.h | build
	$(CC) $(CFLAGS) -o $@ tests/harte.c src/cpu6502.c

build/niltest: tests/niltest.c src/nib.c src/nib.h | build
	$(CC) $(CFLAGS) -o $@ tests/niltest.c src/nib.c
build/diskio.bin: tests/diskio.s | build
	ca65 -o build/diskio.o tests/diskio.s && ld65 -t none -S 0x0800 -o $@ build/diskio.o
build/X86A2TEST.DSK: tools/testboot.s tools/mktestdisk.py | build
	python3 tools/mktestdisk.py $@
build/mbtest: tests/mbtest.c $(CORE) src/*.h | build
	$(CC) $(CFLAGS) -o $@ tests/mbtest.c $(filter-out src/testcore.c,$(CORE))

build/iietest: tests/iietest.c $(CORE) src/*.h | build
	$(CC) $(CFLAGS) -o $@ tests/iietest.c $(filter-out src/testcore.c,$(CORE))
build/growtest: kernel/usbgrow.c kernel/fat.c tests/growtest.c kernel/*.h | build
	$(CC) $(CFLAGS) -D_FILE_OFFSET_BITS=64 -D_POSIX_C_SOURCE=200809L -o $@ kernel/usbgrow.c kernel/fat.c tests/growtest.c

build/iictest: tests/iictest.c $(CORE) src/*.h | build
	$(CC) $(CFLAGS) -o $@ tests/iictest.c $(filter-out src/testcore.c,$(CORE))

build/hddtest: tests/hddtest.c $(CORE) src/*.h | build
	$(CC) $(CFLAGS) -o $@ tests/hddtest.c $(filter-out src/testcore.c,$(CORE))

build/sttest: tests/sttest.c $(CORE) src/*.h build/X86A2TEST.DSK | build
	$(CC) $(CFLAGS) -o $@ tests/sttest.c $(filter-out src/testcore.c,$(CORE))

build/disktest: tests/disktest.c $(CORE) src/*.h build/diskio.bin build/X86A2TEST.DSK | build
	$(CC) $(CFLAGS) -o $@ tests/disktest.c $(filter-out src/testcore.c,$(CORE))
# 대체 ROM 다시 만들기 (ca65 필요): src/altrom.c, src/bootrom.c
altrom: tools/altrom.s tools/mkaltrom.py
	python3 tools/mkaltrom.py

# 빠른 시험. 전체 Harte 시험(명령마다 1만 개)은 make harte-full HARTE_DIR=...
test: all
	./build/cputest
	./build/dormann 6502
	./build/dormann 65c02
	./build/harte 6502 tests/data/harte_6502.bin | tail -1
	./build/harte 65c02 tests/data/harte_65c02.bin | tail -1
	./build/niltest
	./build/disktest | tail -2
	./build/mbtest
	./build/sttest
	./build/hddtest
	./build/iietest
	./build/iictest
	./build/a2run 120 --test-core | tail -1
	./build/a2run 60 --text | head -8

HARTE_DIR ?= ../a2tests/h
harte-full: build/harte
	./build/harte 6502 $(HARTE_DIR)/6502/*.bin | tail -1
	./build/harte 65c02 $(HARTE_DIR)/65c02/*.bin | tail -1

# ---------------------------------------------------------------------
# UEFI 본체: \EFI\BOOT\BOOTX64.EFI (x86_64, clang + lld-link, 외부 라이브러리 없음)
# ---------------------------------------------------------------------
UCC     = clang
UFLAGS  = -target x86_64-unknown-windows -O2 -std=c11 -Wall -Wextra -ffreestanding -fshort-wchar \
          -mno-red-zone -fno-stack-protector -mno-stack-arg-probe -fno-builtin-memset \
          -nostdinc -isystem $(shell $(UCC) -print-resource-dir)/include -Ikernel/include
USRC    = $(CORE) kernel/fe.c kernel/hda.c kernel/usbgrow.c kernel/fat.c kernel/font_data.c kernel/hidmouse.c kernel/hidpad.c \
          kernel/libc.c kernel/icons.c kernel/icons_hd.c kernel/png.c src/tinf_all.c kernel/zipx.c uefi/main.c uefi/usbkbd.c uefi/usbpad.c uefi/usbmouse.c
UOBJ    = $(patsubst %.c,build/u/%.o,$(USRC))

build/u/%.o: %.c src/*.h kernel/*.h kernel/*.inc uefi/*.h
	@mkdir -p $(dir $@)
	$(UCC) $(UFLAGS) -c $< -o $@

build/BOOTX64.EFI: $(UOBJ)
	lld-link /subsystem:efi_application /entry:efi_main /nodefaultlib /out:$@ $(UOBJ)

efi: build/BOOTX64.EFI

# ---------------------------------------------------------------------
# USB 이미지
# ---------------------------------------------------------------------
ROMDIR  ?=
DISKDIR ?=
build/a2.img: build/BOOTX64.EFI tools/mkimage.py build/X86A2TEST.DSK assets/icons/*.png assets/icons_readme.txt
	rm -rf build/disks && mkdir -p build/disks && cp build/X86A2TEST.DSK build/disks/
	$(if $(DISKDIR),cp $(DISKDIR)/* build/disks/)
	python3 tools/mkimage.py $@ --efi build/BOOTX64.EFI \
	    $(if $(ROMDIR),--roms $(ROMDIR)) --disks build/disks

image: build/a2.img

OVMF    ?= /usr/share/ovmf/OVMF.fd
QEMUSND = -audiodev none,id=snd0 -device intel-hda -device hda-duplex,audiodev=snd0
qemu-uefi: build/a2.img
	qemu-system-x86_64 -m 256 -bios $(OVMF) -machine q35 -drive file=build/a2.img,format=raw,if=none,id=u \
	    -device qemu-xhci -device usb-storage,drive=u -device usb-kbd $(QEMUSND)

VERSION = $(shell sed -n 's/^#define VERSION "\(.*\)"/\1/p' kernel/fe.c)
dist: build/a2.img
	rm -rf build/dist && mkdir -p build/dist
	cp build/BOOTX64.EFI build/dist/
	cd build && zip -q dist/X86APPLEII_v$(VERSION).img.zip a2.img
	zip -qr build/dist/X86APPLEII_src_v$(VERSION).zip Makefile kernel uefi src host tests tools docs ini third_party assets -x '*.o'
	cp docs/*.md build/dist/
	ls -la build/dist

clean:
	rm -rf build

.PHONY: all test harte-full altrom efi image qemu-uefi dist clean
