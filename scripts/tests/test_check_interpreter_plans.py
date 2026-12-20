"""Coverage accounting for the direct-interpreter vtest check."""
from pathlib import Path
import runpy
import unittest
from unittest.mock import patch

CHECK = runpy.run_path(str(Path(__file__).resolve().parents[1] / "check-interpreter-plans.py"))


class InterpreterPlans(unittest.TestCase):
    def test_extra_sv_preserves_the_manifest_selection(self):
        cases = {"veryl": ["a::one"], "sv": ["b::two", "b::three"]}
        manifest = {"veryl": {"backends": ["interp"]},
                    "sv": {"backends": ["native"], "cases": {"b::two": {"add": ["interpreter"]}}}}
        runner = CHECK["VTEST"]
        with patch.dict(runner, query=lambda executor, cmd, lang: cases[lang],
                        load_manifest=lambda: manifest):
            standard = CHECK["inventory"]("executor", False)
            all_cases = CHECK["inventory"]("executor", True)
            tiered = CHECK["inventory"]("executor", True, tiered=True)
        self.assertEqual(tiered, [dict(p, backend="tiered") for p in all_cases])
        self.assertEqual([runner["pair_id"](p) for p in standard],
                         ["veryl/a::one@interp", "sv/b::two@interpreter"])
        self.assertEqual(all_cases[:-1], standard)
        self.assertTrue(all_cases[-1]["extra"])
        self.assertEqual(runner["pair_id"](all_cases[-1]), "sv/b::three@interpreter")

    def test_one_scheduled_build_counts_even_among_direct_builds(self):
        result = dict(language="sv", case="b::two", backend="interpreter", status="pass",
                      output="".join(f"DEBUG celox::interpreter: interpreter plan direct={flag}\n"
                                     for flag in ["true", "false", "true"]))
        self.assertEqual(CHECK["plans"](result),
                         ("default", "sv/b::two@interpreter", "scheduled", 2, 1, "pass"))

    def test_promotion_cannot_hide_a_second_missed_transition(self):
        prefix = "DEBUG celox::interpreter: "
        plan = prefix + "interpreter plan direct=true\n"
        prepared, requested, installed = (prefix + f"native scheduler {op}\n"
                                          for op in ["prepared", "requested", "installed"])
        good = plan + prepared + requested + installed

        def run(other):
            pair = dict(language="sv", case="b::two", backend="tiered", status="pass")
            results = [dict(pair, output=good), dict(pair, case="b::three", output=other)]
            runner = CHECK["VTEST"]
            args = ["check", "--executor", "executor", "--tiered", "--promote-after", "2"]
            with patch("sys.argv", args), patch("builtins.print"), patch.dict(
                    runner, query=lambda *a: [], load_manifest=lambda: {}, expand=lambda *a: [],
                    run=lambda *a, **kw: results):
                return CHECK["main"]()

        self.assertEqual(run(plan + prepared), 0)  # Finished before the boundary.
        self.assertEqual(run(plan + prepared + requested), 1)
        self.assertEqual(run(good + plan + prepared + requested), 1)
        self.assertEqual(run(good + good), 0)

    def test_rejection_does_not_count_as_a_direct_build(self):
        result = dict(language="sv", case="b::three", backend="interpreter", status="pass",
                      output="expected rejection", extra=True)
        self.assertEqual(CHECK["plans"](result),
                         ("additional-sv", "sv/b::three@interpreter", "no-plan-observed", 0, 0, "pass"))
