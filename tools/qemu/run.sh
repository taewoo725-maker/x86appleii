#!/bin/sh
# 만든이: KimTaeWoo
# 도와준이: Lee.J.H
# QEMU 무화면 시험 (UEFI 전용, 2.9.9): tools/qemu/run.sh uefi 이미지 [mon.py 인자...]
#   예) tools/qemu/run.sh uefi build/a2.img sleep:6 a b shot:/tmp/s.ppm
mode=$1; img=$2; shift 2
sock=/tmp/qm.sock; rm -f $sock
cp "$img" /tmp/qemu-a2.img
SND="-audiodev wav,id=snd0,path=/tmp/qemu-a2.wav -device intel-hda -device hda-duplex,audiodev=snd0"
qemu-system-x86_64 -m 256 -bios /usr/share/ovmf/OVMF.fd -machine q35 -display none -monitor unix:$sock,server,nowait \
  -drive file=/tmp/qemu-a2.img,format=raw,if=none,id=u -device qemu-xhci -device usb-storage,drive=u -device usb-kbd $SND &
pid=$!
sleep 1
python3 "$(dirname "$0")/mon.py" "$@"
kill $pid 2>/dev/null; wait $pid 2>/dev/null
