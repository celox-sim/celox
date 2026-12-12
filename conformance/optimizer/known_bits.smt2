; KnownBits transfer rules common to x86-64 and AArch64.
; A fact (z,o) promises that each set bit in z is zero, and each
; set bit in o is one. The other bits are unconstrained.
(set-logic QF_BV)
(define-sort W () (_ BitVec 64))
(define-fun valid ((x W) (z W) (o W)) Bool
  (and (= (bvand x z) (_ bv0 64)) (= (bvand x o) o)))
(declare-const x W)
(declare-const y W)
(declare-const zx W)
(declare-const ox W)
(declare-const zy W)
(declare-const oy W)
(assert (valid x zx ox))
(assert (valid y zy oy))
(declare-const m W)
(declare-const k W)
(declare-const cond Bool)

; Wrapping addition. Extremal inputs bound the carry into each bit.
(define-fun lo () W (bvadd ox oy))
(define-fun hi () W (bvadd (bvnot zx) (bvnot zy)))
(define-fun carry-lo () W (bvxor lo ox oy))
(define-fun carry-hi () W (bvxor hi (bvnot zx) (bvnot zy)))
(define-fun known () W
  (bvand (bvor zx ox) (bvor zy oy) (bvnot (bvxor carry-lo carry-hi))))

; Signed bounds are computed by XORing the sign bit into the facts.
(define-fun sign () W #x8000000000000000)
(define-fun xor-z ((a W) (b W) (c W) (d W)) W
  (bvor (bvand a c) (bvand b d)))
(define-fun xor-o ((a W) (b W) (c W) (d W)) W
  (bvor (bvand a d) (bvand b c)))
(define-fun biased () W (bvxor x sign))
(define-fun biased-min () W (xor-o zx ox (bvnot sign) sign))
(define-fun biased-max () W (bvnot (xor-z zx ox (bvnot sign) sign)))

; Search for any unsound output fact or comparison bound.
(assert (not (and
  (valid (bvnot x) ox zx)
  (valid (bvand x m) (bvor zx (bvnot m)) (bvand ox m))
  (valid (ite cond x y) (bvand zx zy) (bvand ox oy))
  (valid (bvand x y) (bvor zx zy) (bvand ox oy))
  (valid (bvor x y) (bvand zx zy) (bvor ox oy))
  (valid (bvxor x y) (xor-z zx ox zy oy) (xor-o zx ox zy oy))
  (valid (bvadd x y) (bvand (bvnot lo) known) (bvand lo known))
  (valid (bvshl x k) (bvnot (bvshl (bvnot zx) k)) (bvshl ox k))
  (valid (bvlshr x k) (bvnot (bvlshr (bvnot zx) k)) (bvlshr ox k))
  (bvule ox x) (bvule x (bvnot zx))
  (bvule biased-min biased) (bvule biased biased-max)
  (= (bvslt x y) (bvult biased (bvxor y sign)))
  (=> (distinct (bvor (bvand zx oy) (bvand ox zy)) (_ bv0 64))
      (distinct x y)))))
(check-sat)
