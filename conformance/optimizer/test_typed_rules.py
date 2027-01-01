import unittest

from x86_facts_rules import BASE, Parser
from typed_rules import PathReader, blocks, check_inputs, declaration, dispatch, integer_constant, match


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

    def test_declarations_require_unique_top_level_lines(self):
        row = "const pass::LIMIT: u64 = const 127_u64;"
        text = f"  {row}\nabc{row}\n{row}"
        self.assertEqual(integer_constant(text, "pass::LIMIT", "u64"), "127")
        self.assertEqual(integer_constant(row + "\n", "pass::LIMIT", "u64"), "127")
        with self.assertRaisesRegex(ValueError, "found 2"):
            integer_constant(row + "\n" + text, "pass::LIMIT", "u64")
        for bad in ("  " + row, row + " extra", row.replace("u64;", "usize;")):
            with self.subTest(bad=bad), self.assertRaisesRegex(ValueError, "found 0"):
                integer_constant(bad, "pass::LIMIT", "u64")

    def test_nested_match_cannot_hide_a_duplicate_declaration(self):
        head = "const A: &X = {\n"
        row = head + "  bb0: {\n  }\n}\n"
        pattern = r"const A: &X = \{((?s:.*?))^\}"
        self.assertEqual(declaration(row, pattern, "A"), "\n  bb0: {\n  }\n")
        with self.assertRaisesRegex(ValueError, "found 2"):
            declaration(head + row, pattern, "A")

    def test_declaration_checks_each_dump_and_both_header_kinds(self):
        pattern = r"fn (guard)\(_1: u32\)"
        text = "const SIZE: usize = const 1_usize;\nfn guard(_1: u32) -> () {\n}\n"
        self.assertEqual(declaration(text, pattern, "guard"), "guard")
        with self.assertRaisesRegex(ValueError, "found 0"):
            declaration(text.replace("u32", "u64"), pattern, "guard")
        with self.assertRaisesRegex(ValueError, "found 2"):
            declaration(text + text, pattern, "guard")

    def test_promoted_constant_stops_at_its_own_closing_brace(self):
        row = "const A: &X = {\n  bb0: {\n  }\n}\nconst B: &X = {\n}\n"
        self.assertEqual(declaration(row, r"const A: &X = \{((?s:.*?))^\}", "A"), "\n  bb0: {\n  }\n")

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

    def test_previous_function_check_cannot_hide_a_changed_dump(self):
        text = "fn guard() {\n    debug w => _1;\n}\n"
        check_inputs(text, "guard", w="_1")
        with self.assertRaisesRegex(ValueError, "expected w"):
            check_inputs(text, "guard", w="_2")
        with self.assertRaisesRegex(ValueError, "expected w"):
            check_inputs(text.replace("_1", "_2"), "guard", w="_1")
        with self.assertRaisesRegex(ValueError, "unterminated MIR body"):
            check_inputs(text.replace("}", "fn next() {\n}"), "guard", w="_1")

    def test_input_names_are_exact(self):
        text = "fn guard() {\n    debug width => _1;\n    debug w => _11;\n}"
        with self.assertRaisesRegex(ValueError, "expected w"):
            check_inputs(text, "guard", w="_1")

    def test_unterminated_function_does_not_capture_next_function(self):
        text = "fn guard() {\nfn other() {\n    debug w => _2;\n}"
        with self.assertRaisesRegex(ValueError, "unterminated"):
            check_inputs(text, "guard", w="_2")

    def test_invalid_graphs_are_rejected(self):
        block = "    bb0: {\n        return;\n    }\n"
        for invalid in ("", block + block, block.replace("    }", "") + block.replace("bb0", "bb1")):
            with self.subTest(invalid=invalid), self.assertRaisesRegex(ValueError, "basic block"):
                blocks("fn guard() {\n" + invalid + "}", "guard")


    def test_path_changes_preserve_bindings_only_for_named_locals(self):
        blocks = {
            "bb0": "_3 = copy _1; _2 = f(move _3) -> [return: bb4, unwind continue];",
            "bb4": "_9 = copy _2; switchInt(move _9) -> [0: bb7, otherwise: bb5];",
            "bb5": "_0 = copy _2; goto -> bb7;",
            "bb7": "return;",
        }
        reader = PathReader(blocks)
        reader.normal("$_tmp = copy _1; $value = f(move $_tmp)")
        reader.branch("done", prefix="$_tmp = copy $value; ", flag="_tmp")
        reader.block("_0 = copy $value; goto -> @done;")
        reader.at("done").block("return;")
        self.assertEqual(reader.seen, set(blocks))
        with self.assertRaises(ValueError):
            reader.at("done").block("return;", value="_3")
        for wrong in ("_0 = copy _3; goto -> bb7;", "_0 = copy _2; goto -> bb4;"):
            blocks["bb5"] = wrong
            with self.subTest(wrong=wrong), self.assertRaises(ValueError):
                reader.label = "bb5"
                reader.block("_0 = copy $value; goto -> @done;")

    def test_known_bits_precedence_and_parentheses(self):
        x = ("zero", "a")
        y = ("one", "b")
        self.assertEqual(
            Parser("!self.zero&other.one^value|mask", BASE).parse(),
            ("|", ("^", ("&", ("!", x), y), "x"), "m"),
        )
        self.assertEqual(
            Parser("!(self.zero&other.one).trailing_zeros()", BASE).parse(),
            ("!", ("trailing_zeros", ("&", x, y))),
        )
        for bad in ("!()", "0|value)", "(self.zero", "value&", "mask/64"):
            with self.subTest(bad=bad), self.assertRaises((ValueError, KeyError)):
                Parser(bad, BASE).parse()
