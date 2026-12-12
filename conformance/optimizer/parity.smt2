; Algebra for induction over XOR trees and reduction over the source bits.
; Each value is (mask,payload). The AND with a known selector clears
; unselected bits and maps Z to X on selected bits.
(set-logic QF_BV)
(define-sort V () (_ BitVec 2))
(define-fun unknown ((a V)) Bool (= ((_ extract 1 1) a) #b1))
(define-fun plus ((a V) (b V)) V
  (ite (or (unknown a) (unknown b)) #b11 (bvxor a b)))
(define-fun pick ((a V) (s Bool)) V
  (ite s (ite (unknown a) #b11 a) #b00))
(declare-const a V)
(declare-const b V)
(declare-const c V)
(declare-const l Bool)
(declare-const r Bool)

; Child masks combine by XOR. In four-state mode disjointness is
; required at each source position, since X plus X is X.
(assert (not (and
  (= (plus a b) (plus b a))
  (= (plus a (plus b c)) (plus (plus a b) c))
  (= (plus #b00 a) (pick a true))
  (= (plus (pick a true) (pick b true)) (plus a b))
  (=> (or (not (unknown a)) (not (and l r)))
      (= (plus (pick a l) (pick a r)) (pick a (xor l r)))))))
(check-sat)
