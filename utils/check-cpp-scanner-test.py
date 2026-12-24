#!/usr/bin/env python3
"""Static, inert-source tests for the vendored C++ scanner lint."""

import importlib.util
from pathlib import Path
import tempfile
import unittest


MODULE = Path(__file__).with_name("check-cpp-scanner.py")
SPEC = importlib.util.spec_from_file_location("check_cpp_scanner", MODULE)
lint = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(lint)


def scanner(symbol: str, body: str) -> str:
    return (
        f"void {symbol}_external_scanner_deserialize"
        "(void *payload, const char *buffer, unsigned length) {\n"
        f"{body}\n}}\n"
    )


class CppScannerTests(unittest.TestCase):
    def test_complete_fixed_body_ignores_comments_and_whitespace(self):
        source = scanner("tree_sitter_mozcpp", lint.FIXED_BODY)
        self.assertEqual(
            lint.deserialize_body("/* unrelated */ " + source, "tree_sitter_mozcpp"),
            lint.tokens(lint.FIXED_BODY),
        )
        decorated = source.replace(
            "reset(scanner);", "reset /* why */ ( scanner ) ; // ok"
        )
        self.assertEqual(
            lint.deserialize_body(decorated, "tree_sitter_mozcpp"),
            lint.tokens(lint.FIXED_BODY),
        )

    def test_guard_perturbations_are_detected(self):
        for replacement in (
            "length > TREE_SITTER_SERIALIZATION_BUFFER_SIZE",
            "length >= sizeof scanner->delimiter",
        ):
            body = lint.FIXED_BODY.replace(
                "length > sizeof scanner->delimiter", replacement
            )
            with self.subTest(replacement=replacement):
                self.assertNotEqual(
                    lint.deserialize_body(
                        scanner("tree_sitter_mozcpp", body), "tree_sitter_mozcpp"
                    ),
                    lint.tokens(lint.FIXED_BODY),
                )

    def test_deleting_a_guard_or_copy_fails_full_check(self):
        for old in (
            "length == 0 ||",
            "length % sizeof(wchar_t) != 0",
            "memcpy(&scanner->delimiter[0], buffer, length);",
        ):
            with self.subTest(old=old):
                altered = lint.FIXED_BODY.replace(old, "")
                self.assertIn(old, lint.FIXED_BODY)
                self.assertNotEqual(
                    lint.deserialize_body(
                        scanner("tree_sitter_mozcpp", altered), "tree_sitter_mozcpp"
                    ),
                    lint.tokens(lint.FIXED_BODY),
                )

    def test_missing_duplicate_and_malformed_functions_fail(self):
        symbol = "tree_sitter_mozcpp"
        source = scanner(symbol, lint.FIXED_BODY)
        for malformed in (
            "",
            source + source,
            source.replace("void *payload", "int *payload"),
        ):
            with (
                self.subTest(malformed=malformed[:24]),
                self.assertRaisesRegex(ValueError, "expected|signature"),
            ):
                lint.deserialize_body(malformed, symbol)

    def test_comments_cannot_hide_code_or_unbalanced_bodies(self):
        symbol = "tree_sitter_mozcpp"
        for source in (
            scanner(symbol, lint.FIXED_BODY) + "/* unterminated",
            scanner(symbol, lint.FIXED_BODY).replace(
                "reset(scanner);", '"unterminated'
            ),
            scanner(symbol, lint.FIXED_BODY).replace(
                "reset(scanner);", "return; // reset(scanner);"
            ),
        ):
            with self.subTest(source=source[-45:]):
                try:
                    body = lint.deserialize_body(source, symbol)
                except ValueError:
                    continue
                self.assertNotEqual(body, lint.tokens(lint.FIXED_BODY))

    def test_stateless_bodies_and_preproc_function(self):
        for path, symbol in lint.SCANNERS.items():
            if path == lint.CPP:
                continue
            with self.subTest(path=path):
                self.assertEqual(
                    lint.deserialize_body(scanner(symbol, "// no state"), symbol), ()
                )
                self.assertNotEqual(
                    lint.deserialize_body(scanner(symbol, "return;"), symbol), ()
                )

    def test_stateless_signatures_accept_different_parameter_names(self):
        source = scanner("tree_sitter_mozjs", "")
        source = source.replace("void *payload", "void *p")
        source = source.replace("const char *buffer", "const char *b")
        source = source.replace("unsigned length", "unsigned n")
        self.assertEqual(lint.deserialize_body(source, "tree_sitter_mozjs"), ())
        with self.assertRaisesRegex(ValueError, "signature"):
            lint.deserialize_body(
                source.replace("unsigned n", "size_t n"), "tree_sitter_mozjs"
            )

    def test_complete_inventory_and_safe_patched_sources(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            for path, symbol in lint.SCANNERS.items():
                target = root / path
                target.parent.mkdir(parents=True, exist_ok=True)
                target.write_text(
                    scanner(symbol, lint.FIXED_BODY if path == lint.CPP else "")
                )
            lint.check_sources(root)
            cpp = root / lint.CPP
            cpp.write_text(
                scanner(
                    lint.SCANNERS[lint.CPP],
                    lint.FIXED_BODY.replace("reset(scanner);", ""),
                )
            )
            with self.assertRaisesRegex(ValueError, "deserialize body differs"):
                lint.check_sources(root)
            cpp.write_text(scanner(lint.SCANNERS[lint.CPP], lint.FIXED_BODY))
            (root / "tree-sitter-preproc/src/scanner.cc").unlink()
            with self.assertRaisesRegex(ValueError, "inventory changed"):
                lint.check_sources(root)
            (root / "tree-sitter-preproc/src/scanner.cc").write_text(
                scanner("tree_sitter_preproc", "")
            )
            extra = root / "tree-sitter-new/src/scanner.cc"
            extra.parent.mkdir(parents=True)
            extra.write_text(scanner("tree_sitter_new", ""))
            with self.assertRaisesRegex(ValueError, "inventory changed"):
                lint.check_sources(root)


if __name__ == "__main__":
    unittest.main()
