import unittest
from pathlib import Path

from check import check_axioms


class AxiomReportTests(unittest.TestCase):
    source = Path("MirIdentity.lean")
    listed = "'Optimizer.Mir.identities_sound' depends on axioms: [propext, Quot.sound]\n"
    empty = "'Optimizer.Mir.mov32_required' does not depend on any axioms\n"

    def test_mixed_reports(self):
        check_axioms(self.source, self.listed + self.empty)

    def test_missing_report(self):
        with self.assertRaisesRegex(SystemExit, "Missing or unexpected"):
            check_axioms(self.source, self.listed)

    def test_unapproved_axiom(self):
        with self.assertRaisesRegex(SystemExit, "sorryAx"):
            check_axioms(self.source, self.listed.replace("propext", "sorryAx") + self.empty)


if __name__ == "__main__":
    unittest.main()
