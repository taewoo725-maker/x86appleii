; 만든이: KimTaeWoo
; 도와준이: Lee.J.H
; testboot.s - X86APPLEII 시험 디스크의 부트 섹터 (트랙 0 섹터 0 → $0800, X = 슬롯 x 16 으로 $0801에서 시작)
; ROM에 기대지 않고 화면에 직접 글을 쓰고 삑. Apple P5 ROM과 X86APPLEII 대체 부트 ROM 모두에서 돈다.
        .setcpu "6502"
        .org $0800
        .byte $01               ; 읽을 섹터 수 (P5 관례)
entry:
        bit $C051               ; 텍스트
        bit $C054
        ldy #0
@clr:   lda #$A0                ; 화면 지우기 (페이지 $04~$07)
        sta $0400,y
        sta $0500,y
        sta $0600,y
        sta $0700,y
        iny
        bne @clr
        ldy #0
@m1:    lda msg1,y
        beq @m2s
        ora #$80
        sta $0400 + $80*3 + 5,y        ; 4번째 줄 (줄 3) 왼쪽에서 5칸
        iny
        bne @m1
@m2s:   ldy #0
@m2:    lda msg2,y
        beq @slot
        ora #$80
        sta $0400 + $80*5 + 5,y        ; 6번째 줄
        iny
        bne @m2
@slot:  txa                     ; 슬롯 번호 표시
        lsr
        lsr
        lsr
        lsr
        ora #$B0
        sta $0400 + $80*5 + 5 + 22
        ldy #200                ; 삑
@b:     bit $C030
        ldx #80
@w:     dex
        bne @w
        dey
        bne @b
@end:   jmp @end
msg1:   .byte "X86APPLEII TEST DISK", 0
msg2:   .byte "DISK II BOOT OK, SLOT ", 0
