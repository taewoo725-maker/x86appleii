# made in Kim.T.W. 수정일 : 2026-12-27
# 시험 PC 용 USB 내용을 만든다: 앱을 빌드해 `시험USB` 폴더에 EFI\BOOT\BOOTX64.EFI 와 DRV 를 담는다.
# 폴더 안의 것을 USB(FAT32) 맨 위에 그대로 복사해서 쓴다. USB 드라이브에는 이 도구가 직접 쓰지 않는다.
#   powershell -NoProfile -ExecutionPolicy Bypass -File tools\make_usb.ps1
# Apple ][+ ROM (-Rom, -CharRom)과 //e·//c ROM (-IIeRoms 폴더)이 이 PC 에 있으면 SystemROMS 에 담는다. Apple 저작물이라 이 폴더는 남에게 주지 않는다.
param(
    [string]$Rom = (Join-Path $PSScriptRoot '..\..\X86APPLEII 0.6.0\SystemROMS\APPLE2P.ROM'),
    [string]$CharRom = (Join-Path $PSScriptRoot '..\..\X86APPLEII 2.2.1\SystemROMS\341-0036.bin'),
    [string]$IIeRoms = (Join-Path $PSScriptRoot '..\..\X86APPLEII 2.2.1\SystemROMS'),
    # 시험 디스크: X86APPLEII 시험 디스크와, 하드 이미지에서 뽑아 만드는 ProDOS 플로피
    [string]$TestDisk = (Join-Path $PSScriptRoot '..\..\X86APPLEII 0.6.0\DISKS\X86A2TEST.DSK'),
    [string]$Hdv = (Join-Path $PSScriptRoot '..\..\X86APPLEII 0.9.0\HARDDISK\PRODOS20.HDV'),
    # IIgs: ROM 01 (128 KB) 과 GS/OS 800 KB 디스크
    [string]$GsRom = (Join-Path $PSScriptRoot '..\..\testdata\iigs-rom\rom01.bin'),
    [string]$GsDisk = (Join-Path $PSScriptRoot '..\..\Apple_IIGS_System\Apple_IIGS_System_6.0.4\PO Disk Images\System.Disk.po'),
    # Laser 128 계열 (VTech 저작물)
    [string]$LaserRoms = (Join-Path $PSScriptRoot '..\..\Appleii romS\apple2c'),
    [string]$MidiSound = 'H:\msx\NEWmsx\newmsx v1.0.0\v1.0.0\개인판\MidiSound'
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$out = Join-Path $root '시험USB'

Push-Location $root
try {
    & cargo build --release --offline -p a2-shell --bin x86apple2 --target x86_64-unknown-uefi
    if ($LASTEXITCODE -ne 0) { throw 'cargo build failed' }
} finally {
    Pop-Location
}

New-Item -ItemType Directory -Force (Join-Path $out 'EFI\BOOT') | Out-Null
Copy-Item (Join-Path $root 'target\x86_64-unknown-uefi\release\x86apple2.efi') (Join-Path $out 'EFI\BOOT\BOOTX64.EFI') -Force
# DRV 는 usb\DRV 와 똑같게 (예전에 담은 것이 남지 않게 새로 담는다)
$drv = Join-Path $out 'DRV'
if (Test-Path $drv) { Remove-Item -Recurse -Force $drv }
Copy-Item -Recurse (Join-Path $root 'usb\DRV') $drv
$roms = Join-Path $out 'SystemROMS'
if (Test-Path $roms) { Remove-Item -Recurse -Force $roms }
New-Item -ItemType Directory -Force $roms | Out-Null
if (Test-Path -LiteralPath $Rom) { Copy-Item -LiteralPath $Rom (Join-Path $roms 'APPLE2P.ROM') }
if (Test-Path -LiteralPath $CharRom) { Copy-Item -LiteralPath $CharRom (Join-Path $roms '341-0036.bin') }
# //e 원판·Enhanced·//c 의 ROM 과 문자 ROM
foreach ($n in 'APPLE2E.ROM', 'APPLE2EU.ROM', 'APPLE2C.ROM', '342-0133-A.bin', '342-0265-A.bin') {
    $f = Join-Path $IIeRoms $n
    if (Test-Path -LiteralPath $f) { Copy-Item -LiteralPath $f (Join-Path $roms $n) }
}
# ][+ 80칸 카드 (Videx Videoterm)
$videx = Join-Path $PSScriptRoot '..\..\Appleii romS\apple2_roms\videx'
foreach ($n in @(@('Videx Videoterm ROM 2.4.bin', 'VIDEX.ROM'), @('Videx Videoterm Character ROM Normal.bin', 'VIDEXCHR.ROM'))) {
    $f = Join-Path $videx $n[0]
    if (Test-Path -LiteralPath $f) { Copy-Item -LiteralPath $f (Join-Path $roms $n[1]) }
}
if (Test-Path -LiteralPath $GsRom) { Copy-Item -LiteralPath $GsRom (Join-Path $roms 'APPLE2GS.ROM') }
$laser = [ordered]@{
    'LASER128.ROM'       = 'laser128\laser 128 v4.3 871222.bin'
    'LASER128EX.ROM'     = 'las128ex\las128ex.256'
    'LASER128EX2.ROM'    = 'las128e2\laser 128ex2 rom version 6.1.bin'
    'LASER128_VIDEO.ROM' = 'las128e2\laser 128 video rom vt27-0706-0.bin'
}
foreach ($n in $laser.Keys) {
    $f = Join-Path $LaserRoms $laser[$n]
    if (Test-Path -LiteralPath $f) { Copy-Item -LiteralPath $f (Join-Path $roms $n) }
}
# MIDI 음원: X86MSX 개인판의 롬 폴더와 작은 SoundFont 하나 (롬은 제작사 저작물. 이미 있는 것은 덮어쓰지 않는다)
# MIDI 전면창의 전면판 그림, 곡을 두는 폴더
$panel = Join-Path (Split-Path $MidiSound) 'Icons\MidiPanel'
if (Test-Path -LiteralPath $panel) {
    New-Item -ItemType Directory -Force (Join-Path $out 'Icons\MidiPanel') | Out-Null
    Copy-Item -Path (Join-Path $panel '*.png') -Destination (Join-Path $out 'Icons\MidiPanel') -Force
}
New-Item -ItemType Directory -Force (Join-Path $out 'Storage Device\MIDI') | Out-Null
$midi = Join-Path $out 'MidiSound'
if (Test-Path -LiteralPath $MidiSound) {
    New-Item -ItemType Directory -Force (Join-Path $midi 'SoundFont') | Out-Null
    foreach ($d in Get-ChildItem -LiteralPath $MidiSound -Directory | Where-Object Name -ne 'SoundFont') {
        if (-not (Test-Path (Join-Path $midi $d.Name))) { Copy-Item -Recurse -LiteralPath $d.FullName (Join-Path $midi $d.Name) }
    }
    foreach ($f in Get-ChildItem -LiteralPath (Join-Path $MidiSound 'SoundFont') -File -Filter 'TimGM6mb*') {
        Copy-Item -LiteralPath $f.FullName (Join-Path $midi "SoundFont\$($f.Name)") -Force
    }
}
# 디스크: 이미 있는 것은 덮어쓰지 않는다 (시험하며 저장한 내용이 남게)
$disks = Join-Path $out 'Storage Device\DISK'
New-Item -ItemType Directory -Force $disks | Out-Null
$test = Join-Path $disks 'X86A2TEST.DSK'
if ((Test-Path -LiteralPath $TestDisk) -and -not (Test-Path $test)) { Copy-Item -LiteralPath $TestDisk $test }
$pro = Join-Path $disks 'PRODOS.po'
if ((Test-Path -LiteralPath $Hdv) -and -not (Test-Path $pro)) {
    python -I (Join-Path $PSScriptRoot 'a2_compare\mkprodos.py') $Hdv $pro
    if ($LASTEXITCODE -ne 0) { throw 'ProDOS 시험 디스크 만들기 실패' }
}
# 하드 디스크 시험 이미지 (이미 있으면 그대로: 시험하며 저장한 내용이 남게)
$hard = Join-Path $out 'Storage Device\HARDDISK'
New-Item -ItemType Directory -Force $hard | Out-Null
$hdd = Join-Path $hard 'PRODOS20.HDV'
if ((Test-Path -LiteralPath $Hdv) -and -not (Test-Path $hdd)) { Copy-Item -LiteralPath $Hdv $hdd }
# GS/OS 는 켤 때 디스크에 쓰므로 원본이 아니라 복사본을 (이미 있으면 그대로)
$gsos = Join-Path $hard 'GSOS.po'
if ((Test-Path -LiteralPath $GsDisk) -and -not (Test-Path $gsos)) { Copy-Item -LiteralPath $GsDisk $gsos }
# 카세트 테이프 폴더
New-Item -ItemType Directory -Force (Join-Path $out 'Storage Device\CAS') | Out-Null
# 붙여넣기 시험 글 (이미 있으면 그대로)
$text = Join-Path $out 'TEXT'
New-Item -ItemType Directory -Force $text | Out-Null
$hello = Join-Path $text 'HELLO.BAS'
if (-not (Test-Path $hello)) { [IO.File]::WriteAllText($hello, "NEW`r`n10 FOR I=1 TO 5`r`n20 PRINT `"HELLO `";I`r`n30 NEXT`r`nRUN`r`n") }
# 앱에 넣은 글꼴의 라이선스 글
$lic = Join-Path $out 'LICENSES'
New-Item -ItemType Directory -Force $lic | Out-Null
Copy-Item (Join-Path $root 'crates\a2-shell\data\uifont\LICENSE-*.txt') $lic -Force

$files = Get-ChildItem -Recurse -File $out
$sha = (Get-FileHash -Algorithm SHA256 (Join-Path $out 'EFI\BOOT\BOOTX64.EFI')).Hash.ToLower()
Write-Output ('{0}: files {1}, {2:N1} MB, BOOTX64.EFI sha256 {3}' -f $out, $files.Count, (($files | Measure-Object Length -Sum).Sum / 1MB), $sha.Substring(0, 16))
