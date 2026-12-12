; Two-state Load, Shr, And -> field Load with zero padding.
; A counterexample would have a differing output bit j. Model memory as
; a total bit function and require that the load window is unchanged.
(set-logic QF_UFLIA)
(declare-fun mem (Int) Bool)
(declare-const base Int)
(declare-const n Int) ; source width
(declare-const k Int) ; logical shift
(declare-const t Int) ; intermediate width
(declare-const w Int) ; low ones in mask
(declare-const r Int) ; result width
(declare-const j Int)
(declare-const extension Bool) ; covers both sign and zero extension
(assert (and (<= 0 base) (< 0 n) (<= 0 k) (< 0 t) (< 0 w) (< 0 r)))
(assert (and (<= 0 j) (< j r)))
(define-fun len () Int (ite (< w r) w r))

; Range and truncation guards in BitExtractPeepholePass.
(assert (<= (+ k w) n))
(assert (<= len t))

(define-fun source ((i Int)) Bool (and (< i n) (mem (+ base i))))
(define-fun shifted () Bool (ite (< j t) (source (+ j k)) extension))
(define-fun before () Bool (and shifted (< j w)))
(define-fun after () Bool (and (< j len) (mem (+ (+ base k) j))))
(assert (distinct before after))
(check-sat)
