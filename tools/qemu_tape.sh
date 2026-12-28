# made in Kim.T.W. 수정일 : 2026-12-27
# 테이프 시험용 가상 PC (WSL 에서). R_work/tools/qemu.sh 와 같되 USB 이미지와 소리를 남기고, 남긴 이미지로 다시 켤 수 있다.
# sh qemu_tape.sh <앱폴더> <기종ID> <키파일> <출력폴더> [이어서 쓸 usb.img] [넣을 테이프 폴더]
#   키파일: 한 줄에 하나 "f10", "wait 5", "shot 이름", "text 글" (글 = 그대로 치기, 끝에 Enter 없음)
set -e
B=$1; OUT=$4; mkdir -p "$OUT"; W=$(mktemp -d); trap 'rm -rf "$W"' EXIT
if [ -n "$5" ]; then cp "$5" "$W/usb.img"; else
truncate -s 256M "$W/usb.img"; mformat -i "$W/usb.img" -F ::; mcopy -s -i "$W/usb.img" "$B"/시험USB/* ::/
printf "Machine=$2\n" > "$W/ini"; mcopy -o -i "$W/usb.img" "$W/ini" ::/X86APPLE.INI; fi
[ -z "$6" ] || { mmd -i "$W/usb.img" "::/Storage Device" 2>/dev/null; mcopy -s -i "$W/usb.img" "$6" "::/Storage Device/CAS"; }
mcopy -o -i "$W/usb.img" "$B/target/x86_64-unknown-uefi/release/x86apple2.efi" ::/EFI/BOOT/BOOTX64.EFI
cp /usr/share/OVMF/OVMF_VARS_4M.fd "$W/vars.fd"
python3 - "$3" > "$W/keys" <<'PY'
import sys
M={' ':'spc','"':'shift-apostrophe','=':'equal','-':'minus',':':'shift-semicolon',';':'semicolon','*':'shift-8','.':'dot',',':'comma','+':'shift-equal'}
for l in open(sys.argv[1]):
    l=l.rstrip('\n')
    if l.startswith('text '):
        for c in l[5:]: print(M.get(c,c.lower()))
    else: print(l)
PY
( sleep 32; while read -r a b; do case "$a" in wait) sleep "$b";; shot) sleep 0.5; echo "screendump $W/$b.ppm"; sleep 0.7;; "") ;; *) echo "sendkey $a $b"; sleep 0.25;; esac; done < "$W/keys"; echo quit ) | \
timeout 400 qemu-system-x86_64 -machine q35 -enable-kvm -cpu host -smp 4 -m 512 \
  -drive if=pflash,format=raw,readonly=on,file=/usr/share/OVMF/OVMF_CODE_4M.fd -drive if=pflash,format=raw,file="$W/vars.fd" \
  -device qemu-xhci,id=xhci -drive if=none,id=stick,format=raw,file="$W/usb.img" -device usb-storage,bus=xhci.0,drive=stick,bootindex=1 \
  -device usb-kbd,bus=xhci.0 -device usb-mouse,bus=xhci.0 -audiodev wav,id=snd,path="$W/sound.wav" -device ich9-intel-hda -device hda-output,audiodev=snd \
  -net none -display none -monitor stdio > "$W/mon" 2> "$W/err" || cat "$W/err"
python3 - "$W" "$OUT" <<'PY'
import sys,glob,os
from PIL import Image
for f in glob.glob(sys.argv[1]+'/*.ppm'): Image.open(f).save(sys.argv[2]+'/'+os.path.basename(f)[:-3]+'png')
PY
cp "$W/usb.img" "$W/sound.wav" "$OUT/" || true
mdir -i "$W/usb.img" "::/Storage Device/CAS" || true
mcopy -n -o -i "$W/usb.img" ::/X86APPLE.LOG "$OUT/log.txt" 2>/dev/null || true
grep tape "$OUT/log.txt" || true
ls "$OUT"
