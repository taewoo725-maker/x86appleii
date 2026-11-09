; 만든이: KimTaeWoo
; 도와준이: Lee.J.H
; =====================================================================
; diskio.s - Disk II 컨트롤러 시험 프로그램 ($0800, 슬롯 6). tests/disktest.c가 돌린다.
;
;  1. 트랙 0, 1, 17, 34, 3 순서로 찾아가(위상 스텝) 물리 섹터 16개의 데이터 필드 니블 343개씩을
;     $4000 + 섹터 x $200 에 날것으로 받아 둔다 (트랙마다 C가 검사: 결과 칸 $0300+n = 찾은 섹터 비트 하위/상위)
;     → C가 끝날 때마다 비교할 수 있게 트랙 하나 끝날 때 $FE = 트랙 번호, BRK 대신 $FD 를 1로 하고 기다림
;  2. 트랙 20의 물리 섹터 5 데이터 필드를 $3000의 343 니블로 다시 쓴다 (쓰기 모드)
;  끝: $FF = $AA
; =====================================================================
        .setcpu "6502"
SLOT    = $60
PHOFF   = $C080
PHON    = $C081
MOTORON = $C089
DRV1    = $C08A
Q6L     = $C08C
Q6H     = $C08D
Q7L     = $C08E
Q7H     = $C08F

CURHT   = $10           ; 지금 반트랙
TGTHT   = $11
TRK     = $12
SECT    = $13
FOUNDL  = $14
FOUNDH  = $15
PTR     = $16
PTRH    = $17
HDR     = $18           ; 주소 필드 8바이트 $18~$1F
TIDX    = $20
WAIT    = $FD
TRKOUT  = $FE
DONE    = $FF

        .org $0800
start:  ldx #SLOT
        lda MOTORON,x
        lda DRV1,x
        lda Q7L,x
        lda Q6L,x
        lda #0
        sta CURHT
        sta TIDX
nexttrk:
        ldy TIDX
        lda tracks,y
        cmp #$FF
        beq dowrite
        sta TRK
        jsr seek
        jsr readtrack
        lda TRK
        sta TRKOUT
        lda #1
        sta WAIT
@w:     lda WAIT                ; C가 검사하고 0으로 만들 때까지
        bne @w
        inc TIDX
        jmp nexttrk

; ---------------------------------------------------------------------
; 트랙 20, 물리 섹터 5에 $3000의 343 니블을 데이터 필드로 쓰기
; ---------------------------------------------------------------------
dowrite:
        lda #20
        sta TRK
        jsr seek
@find:  jsr findaddr
        lda SECT
        cmp #5
        bne @find
        jsr rdn                 ; 주소 끝 DE AA EB
        jsr rdn
        jsr rdn
        lda Q6H,x               ; 쓰기 금지 감지
        lda Q7L,x
        bmi wp_err
        lda #$FF
        sta Q7H,x               ; 쓰기 모드 + 첫 바이트
        ora Q6L,x
        ldy #4
@sync:  lda #$FF
        sta Q6H,x
        ora Q6L,x
        dey
        bne @sync
        lda #$D5
        jsr wrn
        lda #$AA
        jsr wrn
        lda #$AD
        jsr wrn
        lda #$00
        sta PTR
        lda #$30
        sta PTRH
        ldy #0
@w1:    lda (PTR),y
        jsr wrn
        iny
        bne @w1
        inc PTRH
        ldy #0
@w2:    lda (PTR),y
        jsr wrn
        iny
        cpy #87
        bne @w2
        lda #$DE
        jsr wrn
        lda #$AA
        jsr wrn
        lda #$EB
        jsr wrn
        lda Q7L,x
        lda Q6L,x
        lda #$AA
        sta DONE
@end:   jmp @end
wp_err: lda #$EE
        sta DONE
        jmp wp_err

wrn:    sta Q6H,x
        ora Q6L,x
        rts

; ---------------------------------------------------------------------
; seek: CURHT → TRK*2, 반트랙마다 다음 위상을 켜고 앞 위상을 끔
; ---------------------------------------------------------------------
seek:   lda TRK
        asl
        sta TGTHT
@loop:  lda CURHT
        cmp TGTHT
        beq @done
        bcc @up
        dec CURHT
        jmp @move
@up:    inc CURHT
@move:  lda CURHT               ; 새 위상 켜기
        and #3
        asl
        tay
        txa
        pha
        clc
        tya
        adc #SLOT
        tax
        lda PHON,x
        jsr delay
        pla
        tax
        ; 모든 다른 위상 끄기
        ldy #0
@off:   tya
        pha
        lda CURHT
        and #3
        sta HDR
        pla
        pha
        cmp HDR
        beq @skip
        asl
        clc
        adc #SLOT
        stx HDR+1
        tax
        lda PHOFF,x
        ldx HDR+1
@skip:  pla
        tay
        iny
        cpy #4
        bne @off
        jmp @loop
@done:  rts

delay:  ldy #0
@d:     dey
        bne @d
        rts

; ---------------------------------------------------------------------
; readtrack: 16 섹터 모두 받을 때까지
; ---------------------------------------------------------------------
readtrack:
        lda #0
        sta FOUNDL
        sta FOUNDH
@next:  jsr findaddr
        lda HDR+2               ; 트랙 확인
        sec
        rol
        and HDR+3
        cmp TRK
        bne @next
        ; 데이터 필드 D5 AA AD (최대 32 니블 안)
        ldy #32
@fd:    dey
        beq @next
        jsr rdn
        cmp #$D5
        bne @fd
        jsr rdn
        cmp #$AA
        bne @fd
        jsr rdn
        cmp #$AD
        bne @fd
        lda #0
        sta PTR
        lda SECT
        asl
        clc
        adc #$40
        sta PTRH
        ldy #0
@r1:    lda Q6L,x
        bpl @r1
        sta (PTR),y
        iny
        bne @r1
        inc PTRH
@r2:    lda Q6L,x
        bpl @r2
        sta (PTR),y
        iny
        cpy #87
        bne @r2
        ; 찾은 섹터 표시
        lda SECT
        cmp #8
        bcs @hi
        tay
        lda bits,y
        ora FOUNDL
        sta FOUNDL
        jmp @chk
@hi:    sec
        sbc #8
        tay
        lda bits,y
        ora FOUNDH
        sta FOUNDH
@chk:   lda FOUNDL
        and FOUNDH
        cmp #$FF
        bne @next
        rts

; 주소 필드 찾기 → HDR+0..7, SEC
findaddr:
@a:     jsr rdn
        cmp #$D5
        bne @a
        jsr rdn
        cmp #$AA
        bne @a
        jsr rdn
        cmp #$96
        bne @a
        ldy #0
@h:     jsr rdn
        sta HDR,y
        iny
        cpy #8
        bne @h
        lda HDR+4
        sec
        rol
        and HDR+5
        sta SECT
        rts

rdn:    lda Q6L,x
        bpl rdn
        rts

bits:   .byte $01,$02,$04,$08,$10,$20,$40,$80
tracks: .byte 0, 1, 17, 34, 3, $FF
