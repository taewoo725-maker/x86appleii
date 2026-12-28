#!/bin/sh
# made in Kim.T.W. 수정일 : 2026-12-26
# WSL 에서: UEFI 앱을 QEMU(OVMF)로 부팅한다. 부팅 USB(xHCI)·USB 키보드·USB 랜·HDA 를 붙이고 usb\DRV 를 함께 넣는다.
# 글자를 치고 화면을 저장한 뒤 F11 메뉴의 "PC 끄기". 소리는 wav 로 받는다.
# 사용법: sh tools/qemu_boot.sh 결과폴더 [코어수]
#   결과폴더: screen.ppm (친 뒤 화면), sound.wav
#   앱이 적는 X86APPLE.LOG 는 QEMU 의 가짜 FAT(vvfat) 안에만 남아 여기서는 꺼낼 수 없다
set -e
cd "$(dirname "$0")/.."
OUT="$1"; SMP="${2:-4}"
mkdir -p "$OUT"
W=$(mktemp -d)
mkdir -p "$W/esp/EFI/BOOT"
cp target/x86_64-unknown-uefi/release/x86apple2.efi "$W/esp/EFI/BOOT/BOOTX64.EFI"
cp -r usb/DRV "$W/esp/DRV"
cp /usr/share/OVMF/OVMF_VARS_4M.fd "$W/vars.fd"
FW="-drive if=pflash,format=raw,readonly=on,file=/usr/share/OVMF/OVMF_CODE_4M.fd -drive if=pflash,format=raw,file=$W/vars.fd"
KVM=""
[ -w /dev/kvm ] && KVM="-enable-kvm -cpu host"
# USB 부팅이 느려 75 초를 기다린다
( sleep 75; for k in h e l l o shift-1; do echo "sendkey $k"; sleep 1; done; sleep 3
  echo "screendump $W/shot.ppm"; sleep 3; echo "sendkey f11"; sleep 1; echo "sendkey up"; sleep 1; echo "sendkey ret"; sleep 20; echo quit ) |
    qemu-system-x86_64 -machine q35 $KVM -smp "$SMP" -m 512 $FW \
        -device qemu-xhci,id=xhci \
        -drive if=none,id=stick,format=raw,file=fat:rw:"$W/esp" -device usb-storage,bus=xhci.0,drive=stick,bootindex=1 \
        -device usb-kbd,bus=xhci.0 \
        -netdev user,id=n0 -device usb-net,bus=xhci.0,netdev=n0 \
        -audiodev wav,id=a0,path="$W/sound.wav" -device intel-hda -device hda-output,audiodev=a0 \
        -net none -display none -monitor stdio >/dev/null 2>"$W/err.txt" || true
cp "$W/shot.ppm" "$OUT/screen.ppm"
cp "$W/sound.wav" "$OUT/sound.wav" 2>/dev/null || echo "no sound.wav"
grep -v '^$' "$W/err.txt" | head -5
rm -rf "$W"
