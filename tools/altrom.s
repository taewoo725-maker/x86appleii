; 만든이: KimTaeWoo
; 도와준이: Lee.J.H
; =====================================================================
; altrom.s - X86APPLEII 대체 ROM ($D000~$FFFF, 12 KB). Apple ROM이 없을 때 쓴다 (자체 제작, 배포 가능)
;
;   화면·키보드·스피커·화면 모드를 실기에서 확인하는 작은 프로그램:
;     1 텍스트, 2 LoRes 색 막대, 3 HiRes 색 막대, 4 HiRes + 아래 4줄 글(혼합), 5 슬롯 6 디스크 부팅,
;     그 밖의 키는 글로 찍고 삑
;   ca65 tools/altrom.s && ld65 -t none -S 0xD000 → tools/mkaltrom.py가 src/altrom.c로
; =====================================================================
        .setcpu "6502"

KBD     = $C000
KBDSTRB = $C010
SPKR    = $C030
TXTCLR  = $C050
TXTSET  = $C051
MIXCLR  = $C052
MIXSET  = $C053
LOWSCR  = $C054
LORES   = $C056
HIRES   = $C057

; 영 페이지
CH      = $24           ; 커서 열
CV      = $25           ; 커서 줄
BASL    = $28           ; 줄 주소
BASH    = $29
PTR     = $06
PTRH    = $07
TMP     = $08

        .org $D000

reset:  cld
        ldx #$FF
        txs
        bit TXTSET
        bit MIXCLR
        bit LOWSCR
        bit LORES
        jsr home
        jsr banner
main:   lda KBD
        bpl main
        bit KBDSTRB
        and #$7F
        cmp #'1'
        beq k_text
        cmp #'2'
        beq k_lores
        cmp #'3'
        beq k_hires
        cmp #'4'
        beq k_mixed
        cmp #'5'
        bne @other
        jmp $C600               ; 슬롯 6 디스크로 부팅
@other:
        pha
        jsr beep
        pla
        jsr cout
        jmp main

k_text: bit TXTSET
        bit LORES
        jsr home
        jsr banner
        jmp main

k_lores:
        jsr lofill
        bit LORES
        bit MIXCLR
        bit TXTCLR
        jmp main

k_hires:
        jsr hifill
        bit HIRES
        bit MIXCLR
        bit TXTCLR
        jmp main

k_mixed:
        jsr hifill
        jsr home
        jsr banner
        bit HIRES
        bit MIXSET
        bit TXTCLR
        jmp main

; ---------------------------------------------------------------------
; 글: home, cout, puts, banner
; ---------------------------------------------------------------------
home:   ldx #0
@row:   stx CV
        jsr bascalc
        ldy #39
        lda #$A0
@col:   sta (BASL),y
        dey
        bpl @col
        inx
        cpx #24
        bne @row
        lda #0
        sta CH
        sta CV
        jmp bascalc

bascalc:                        ; CV → BASL/BASH
        ldy CV
        lda rowlo,y
        sta BASL
        lda rowhi,y
        sta BASH
        rts

cout:   cmp #$0D
        beq newline
        cmp #$60                ; 소문자 → 대문자
        bcc @up
        and #$DF
@up:    ora #$80
        ldy CH
        sta (BASL),y
        iny
        sty CH
        cpy #40
        bcc cout_done
newline:
        lda #0
        sta CH
        inc CV
        lda CV
        cmp #24
        bcc @nl
        lda #12                 ; 화면 끝: 12줄로 돌아감 (위 안내는 남김)
        sta CV
        jsr clear_low
@nl:    jsr bascalc
cout_done:
        rts

clear_low:                      ; 12~23줄 지우기
        lda CV
        pha
        ldx #12
@r:     stx CV
        jsr bascalc
        ldy #39
        lda #$A0
@c:     sta (BASL),y
        dey
        bpl @c
        inx
        cpx #24
        bne @r
        pla
        sta CV
        rts

puts:                           ; PTR = 0으로 끝나는 글
        ldy #0
@l:     lda (PTR),y
        beq @e
        sty TMP
        jsr cout
        ldy TMP
        iny
        bne @l
@e:     rts

banner: ldx #0
@b:     lda msgs_lo,x
        sta PTR
        lda msgs_hi,x
        sta PTRH
        ora PTR
        beq @end
        txa
        pha
        jsr puts
        pla
        tax
        inx
        bne @b
@end:   rts

; 삑: 1 kHz 쯤 0.1초 (스피커 $C030 토글)
beep:   ldy #100
@t:     bit SPKR
        ldx #96
@w:     dex
        bne @w
        dey
        bne @t
        rts

; ---------------------------------------------------------------------
; LoRes 페이지 1: 열마다 색 (col & 15), 위아래 반 칸 같은 색
; ---------------------------------------------------------------------
lofill: ldx #0
@row:   stx CV
        jsr bascalc
        ldy #39
@col:   tya
        and #$0F
        sta TMP
        asl
        asl
        asl
        asl
        ora TMP
        sta (BASL),y
        dey
        bpl @col
        inx
        cpx #24
        bne @row
        rts

; ---------------------------------------------------------------------
; HiRes 페이지 1 ($2000~$3FFF): 5열씩 보라·초록·파랑·주황·흰·검 막대
; ---------------------------------------------------------------------
hifill: lda #$00
        sta PTR
        lda #$20
        sta PTRH
@page:  ldy #0
@byte:  tya                     ; 열 = (주소 하위 & $7F) mod $28 (줄 배치가 $80마다 40바이트 x 3)
        and #$7F
@mod:   cmp #$28
        bcc @ok
        sbc #$28
        bcs @mod
@ok:    tax
        lda colpat,x
        sta (PTR),y
        iny
        bne @byte
        inc PTRH
        lda PTRH
        cmp #$40
        bne @page
        rts

; 열 0~39의 바이트: 6열(= 42 HiRes 점)씩 보라·초록·파랑·주황·흰·검, 끝 4열 흰(팔레트 1).
; 색 위상은 바이트마다 7점씩 바뀌므로 짝수 열/홀수 열 바이트가 다르다 (보라 $55/$2A, 초록 $2A/$55, 파랑 $D5/$AA, 주황 $AA/$D5)
colpat: .byte $55,$2A,$55,$2A,$55,$2A
        .byte $2A,$55,$2A,$55,$2A,$55
        .byte $D5,$AA,$D5,$AA,$D5,$AA
        .byte $AA,$D5,$AA,$D5,$AA,$D5
        .byte $7F,$7F,$7F,$7F,$7F,$7F
        .byte $00,$00,$00,$00,$00,$00
        .byte $FF,$FF,$FF,$FF

; ---------------------------------------------------------------------
; 표와 글
; ---------------------------------------------------------------------
rowlo:  .repeat 24, R
        .byte <($0400 + (R .mod 8) * $80 + (R / 8) * $28)
        .endrep
rowhi:  .repeat 24, R
        .byte >($0400 + (R .mod 8) * $80 + (R / 8) * $28)
        .endrep

m0:     .byte "X86APPLEII ALTERNATE ROM", $0D, $0D, 0
m1:     .byte "APPLE II ROM NOT FOUND ON THE USB.", $0D, 0
m2:     .byte "COPY APPLE2P.ROM (12 KB) TO THE", $0D, 0
m3:     .byte "SYSTEMROMS FOLDER FOR APPLESOFT BASIC.", $0D, $0D, 0
m4:     .byte "KEYS: 1 TEXT  2 LORES  3 HIRES  4 MIXED", $0D
        .byte "      5 BOOT THE DISK IN DRIVE 1 (F3)", $0D, 0
m5:     .byte "OTHER KEYS ARE TYPED HERE WITH A BEEP.", $0D, $0D, 0
m6:     .byte "]", 0
msgs_lo: .byte <m0, <m1, <m2, <m3, <m4, <m5, <m6, 0
msgs_hi: .byte >m0, >m1, >m2, >m3, >m4, >m5, >m6, 0

nmi:
irq:    rti

        .res $FFFA - *, $00
        .word nmi
        .word reset
        .word irq
