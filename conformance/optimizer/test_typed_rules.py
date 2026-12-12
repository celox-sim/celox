import unittest

from typed_rules import blocks, check_inputs, dispatch, match


class TypedRuleTests(unittest.TestCase):
    edge = "$test = %cmp(move $w, const %n); switchInt(move $test) -> [0: @no, otherwise: @yes];"
    code = "_57 = Ge(move _54, const 3_usize); switchInt(move _57) -> [0: bb12, otherwise: bb10];"

    def test_local_and_successor_bindings(self):
        self.assertEqual(
            match(self.code, self.edge, w="_54", no="bb12"),
            {"test": "_57", "cmp": "Ge", "n": "3_usize", "yes": "bb10"},
        )

    def test_unexpected_operations_and_wrong_edges_are_rejected(self):
        for bad in (
            self.code.replace("move _57", "move _58"),
            self.code.replace("move _54", "move _55"),
            self.code.replace("bb12", "bb11"),
            "_54 = const 0_usize; " + self.code,
            self.code + " return;",
        ):
            with self.subTest(bad=bad), self.assertRaisesRegex(ValueError, "unsupported rustc MIR"):
                match(bad, self.edge, w="_54", no="bb12")

    def test_discriminant_must_drive_switch(self):
        prefix = "$disc = discriminant($value);"
        code = "_7 = discriminant(_9); switchInt(move _7) -> [0: bb11, 1: bb8, otherwise: bb9];"
        self.assertEqual(dispatch(code, prefix)[1], ["bb11", "bb8", "bb9"])
        with self.assertRaises(ValueError):
            dispatch(code.replace("move _7", "move _8"), prefix)

    def test_inputs_are_scoped_to_one_function(self):
        text = """fn guard(_1: usize) -> () {
    debug w => _1;
    bb0: {
        return;
    }
}
"""
        self.assertEqual(blocks(text, "guard"), {"bb0": "return;"})
        with self.assertRaisesRegex(ValueError, "expected one guard"):
            blocks(text + text, "guard")
        other = text.replace("guard", "other").replace("_1", "_2")
        with self.assertRaisesRegex(ValueError, "expected w"):
            check_inputs(text + other, "guard", w="_2")
