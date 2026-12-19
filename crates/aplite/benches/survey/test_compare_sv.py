import unittest
from pathlib import Path
from types import SimpleNamespace
from tempfile import TemporaryDirectory
import sys

from compare_sv import CASES, check, negative_case, run
from cvc5_verilator import normalize


class ProbeTests(unittest.TestCase):
    def test_whole_objects_only(self):
        self.assertEqual(len(set(CASES)), 26)
        self.assertEqual(sum(negative_case(c) for c in CASES), 9)
        self.assertFalse(any("enable" in c or "first" in c for c in CASES))

    def test_permuted_mask_and_weights(self):
        row = "SV_DRAW 1 0 1 2147483648 "
        self.assertEqual(check("sv_masked_joint_32", 1, row + "2147483648")[0], "ok")
        self.assertEqual(check("sv_masked_joint_32", 1, row + "1")[0], "invalid")
        row = "SV_DRAW 1 0 2000 1500 0 0 0 0 4000 "
        self.assertEqual(check("sv_weighted_exact_8", 1, row + "4000")[0], "ok")
        self.assertEqual(check("sv_weighted_limit_8", 1, row + "4001")[0], "invalid")
        self.assertEqual(check("sv_weighted_limit_8", 1, row + "3999")[0], "ok")
        self.assertTrue(negative_case("sv_weighted_bad_residue_8"))

    def test_legal_routes_and_idle(self):
        idle = "# SV_DRAW 1 0 0 1 2 3\n"
        active = "SV_DRAW 1 1 3 2 1 0\n"
        self.assertEqual(check("sv_crossbar_joint_4", 2, idle + active)[0], "ok")
        self.assertEqual(check("sv_crossbar_active_4", 1, idle)[0], "invalid")
        for bad in ("0 1 2 3", "1 0 0 2", "1 0 3 4"):
            self.assertEqual(check("sv_crossbar_joint_4", 1, "SV_DRAW 1 1 " + bad)[0], "invalid")

    def test_bank_parity_and_both_axes(self):
        for case, valid, invalid in [
            ("sv_banks_tight_4", "0 2 3 1", "0 1 2 3"),
            ("sv_grants_balanced_4", "3 12 3 12", "3 3 3 3"),
            ("sv_grants_balanced_4", "3 12 3 12", "15 15 0 0"),
        ]:
            self.assertEqual(check(case, 1, "SV_DRAW 1 0 " + valid)[0], "ok")
            self.assertEqual(check(case, 1, "SV_DRAW 1 0 " + invalid)[0], "invalid")

    def test_rejection_is_not_a_missing_result(self):
        case = "sv_grants_over_8"
        self.assertEqual(check(case, 1, "SV_DRAW 0 0")[0], "rejected")
        self.assertEqual(check(case, 1, "SV_DRAW 1 0")[0], "unexpected_success")
        self.assertEqual(check(case, 1, "diagnostic only")[0], "incomplete")
        self.assertEqual(check(case, 1, "SV_DRAW x 0")[0], "malformed")
        self.assertEqual(check("sv_banks_tight_4", 1, "SV_DRAW 0 0")[0], "randomize_failed")

    def test_swaps_and_tight_credits(self):
        for y, status in [(1 << 56, "ok"), (1, "invalid")]:
            self.assertEqual(check("sv_swap_64", 1, f"SV_DRAW 1 0 1 {y}")[0], status)
        self.assertEqual(check("sv_swap_bad_parity_64", 1, "SV_DRAW 0 0")[0], "rejected")
        row = "SV_DRAW 1 0" + " 0 65535" * 16
        self.assertEqual(check("sv_ring_tight_32", 1, row)[0], "ok")
        bad = row.replace("0 65535 0 65535", "0 0 65535 65535", 1)
        self.assertEqual(check("sv_ring_tight_32", 1, bad)[0], "invalid")

    def test_process_errors_and_timeout(self):
        with TemporaryDirectory() as tmp:
            args = SimpleNamespace(logs=Path(tmp), timeout=2, draws=1)
            args.command = [sys.executable, "-c", "print('SV_DRAW 0 0'); raise SystemExit(2)"]
            self.assertEqual(run(args, "sv_banks_over_4", 1)[1], "process_error")
            args.command = [sys.executable, "-c", "import time; time.sleep(10)"]
            args.timeout = 0.1
            self.assertEqual(run(args, "sv_banks_over_4", 2)[1], "timeout")

    def test_cvc5_index_spelling(self):
        bits = "#b" + "0" * 28 + "1010"
        self.assertEqual(normalize(f"((select dst {bits}) {bits})"), f"((select dst #x0000000a) {bits})")
        self.assertEqual(normalize("unsat\n"), "unsat\n")


if __name__ == "__main__":
    unittest.main()
