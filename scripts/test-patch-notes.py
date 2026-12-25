"""Exercise the patch-notes CLI in a working tree without Git or network access."""

import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

CHECKER = Path(__file__).with_name("check-patch-notes.py").resolve()
LINK = "- [27.01](patch-notes/27.01.md)"
NOTE = "# Vilix 27.01 (2027-01-02)\n\n- Practise motions in the Tutor.\n"


class PatchNotes(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.manifest = self.root / "Cargo.toml"
        self.manifest.write_text(
            '[package]\nversion = "4.3.2"\n[dependencies]\nexample = {version = "2"}\n'
            '[workspace.package]\nversion = "27.1.0" # source version\n'
        )
        self.readme = self.root / "README.md"
        self.readme.write_text(f"## Source versions\n\n{LINK}\n")
        self.notes = self.root / "patch-notes"
        self.notes.mkdir()
        self.page = self.notes / "27.01.md"
        self.page.write_text(NOTE)

    def check(self, problem=None):
        result = subprocess.run(
            [sys.executable, CHECKER], cwd=self.root, capture_output=True, text=True, timeout=10
        )
        if problem is None:
            self.assertEqual(result.returncode, 0, result.stderr)
            return result.stdout
        self.assertNotEqual(result.returncode, 0)
        self.assertIn(problem, result.stderr)
        self.assertNotIn("Traceback", result.stderr)

    def test_vilix_source_version_uses_workspace_month_and_omits_zero_patch(self):
        self.assertIn("27.01", self.check())

    def test_rejects_invalid_workspace_calendar_versions(self):
        for value in (
            '"27.0.0"', '"27.13.1"', '"027.1.0"', '"27.01.0"', '"27.1.00"',
            '"27.1"', '"27.1.0-dev"', '"27.1.1+abc"', '"27.1.-1"', '27', 'false',
        ):
            with self.subTest(value=value):
                self.manifest.write_text(f"workspace.package.version = {value}\n")
                self.check("workspace.package.version")

    def test_missing_or_malformed_manifest_is_not_a_version(self):
        for content in ("", "[workspace", 'workspace = 1', '[package]\nversion = "27.1.0"'):
            with self.subTest(content=content):
                self.manifest.write_text(content)
                self.check("Cargo.toml")
        self.manifest.unlink()
        self.check("Cargo.toml")

    def test_missing_page_fails_until_repaired_without_changing_any_files(self):
        def snapshot():
            return {p: (p.read_bytes(), p.stat().st_mtime_ns)
                    for p in self.root.rglob("*") if p.is_file()}

        self.page.unlink()
        before = snapshot()
        self.check("patch-notes/27.01.md")
        self.assertEqual(snapshot(), before)
        self.page.write_text(NOTE)
        repaired = snapshot()
        self.check()
        self.assertEqual(snapshot(), repaired)

    def test_page_needs_exact_heading_real_date_and_blank_line(self):
        for note in (
            "", NOTE.replace("# ", "## "), NOTE.replace("27.01", "27.1.0"),
            NOTE.replace("2027-01-02", "2027-02-29"), NOTE.replace("01-02", "1-2"),
            NOTE.replace("\n\n", "\n"), "\n" + NOTE,
        ):
            with self.subTest(note=note):
                self.page.write_text(note)
                self.check("patch-notes/27.01.md")

    def test_page_needs_visible_reader_facing_bullets(self):
        for body in (
            "", "Not a bullet", "- ", "- ...", "- **TODO**.", "- TBD\n- Placeholder",
            "- TODO: write patch notes", "- Coming soon!", "- <!-- Try the Tutor. -->",
            "<!--\n- Try the Tutor.\n-->", "```md\n- Try the Tutor.\n```",
            "~~~\n- Try the Tutor.\n~~~", "    - Try the Tutor.", "- TODO <!-- text -->",
        ):
            with self.subTest(body=body):
                self.page.write_text("# Vilix 27.01 (2027-01-02)\n\n" + body)
                self.check("bullet")

    def test_inline_key_names_are_literal_not_html(self):
        self.page.write_text("# Vilix 27.01 (2027-01-02)\n\n- Press `<Esc>` to stop Visual mode.\n")
        self.check()
        self.page.write_text("# Vilix 27.01 (2027-01-02)\n\n- Press `x` <span hidden>to delete.</span>\n")
        self.check("bullet")

    def test_link_must_be_exact_unique_and_under_source_versions(self):
        heading = "## Source versions\n\n"
        for readme in (
            "", LINK, heading + "## Next\n\n" + LINK, heading + LINK + "\n" + LINK,
            heading + LINK + "\n" + heading + LINK, heading + "    " + LINK,
            heading + LINK.replace("27.01]", "v27.01]"), heading + LINK.replace(".md", ".txt"),
            heading + LINK.replace("patch-notes", "./patch-notes"),
            heading + LINK.replace("27.01.md", "27.02.md"), heading + LINK[2:],
        ):
            with self.subTest(readme=readme):
                self.readme.write_text(readme)
                self.check("README.md")
        self.readme.unlink()
        self.check("README.md")

    def test_comments_and_fenced_examples_do_not_supply_headings_or_links(self):
        heading = "## Source versions\n\n"
        for start, end in (("<!--", "-->"), ("````md", "````"), ("  ~~~", "  ~~~")):
            for readme in (
                f"{start}\n{heading}{LINK}\n{end}",
                f"{heading}{start}\n{LINK}\n{end}",
                f"{start}\n{heading}{end}\n{LINK}",
            ):
                with self.subTest(readme=readme):
                    self.readme.write_text(readme)
                    self.check("README.md")
        self.readme.write_text(f"```\n<!--\n{heading}{LINK}\n```\n{heading}{LINK}\n")
        self.check()

    def test_comment_in_fence_info_does_not_expose_example_index(self):
        self.readme.write_text(f"~~~md <!-- example -->\n## Source versions\n\n{LINK}\n~~~\n")
        self.check("README.md")

    def test_fenced_example_splits_the_source_versions_list(self):
        (self.notes / "26.12.md").write_text(NOTE.replace("27.01", "26.12"))
        older = LINK.replace("27.01", "26.12")
        self.readme.write_text(f"## Source versions\n\n{LINK}\n\n~~~\nexample\n~~~\n\n{older}\n")
        self.check("one list")

    def test_current_first_then_descending_numeric_not_lexical_order(self):
        def index(*versions):
            links = [LINK.replace("27.01", version) for version in versions]
            self.readme.write_text("## Source versions\n\n" + "\n".join(links))

        self.manifest.write_text("workspace.package.version = '27.1.10'")
        for version in ("27.01.9", "27.01.10", "26.12"):
            (self.notes / f"{version}.md").write_text(NOTE.replace("27.01", version))
        index("27.01.10", "27.01.9", "27.01", "26.12")
        self.assertIn("27.01.10", self.check())
        index("27.01.9", "27.01.10", "27.01", "26.12")
        self.check("27.01.10")
        index("27.01.10", "27.01", "27.01.9", "26.12")
        self.check("README.md")
        index("27.01.10", "27.01.9", "27.01", "26.12")
        self.manifest.write_text("workspace.package.version = '27.1.9'")
        self.check("27.01.9")

    def test_future_link_after_current_is_not_a_valid_release(self):
        future = LINK.replace("27.01", "27.02")
        self.readme.write_text(f"## Source versions\n\n{LINK}\n{future}\n")
        (self.notes / "27.02.md").write_text(NOTE.replace("27.01", "27.02"))
        self.check("27.02")

    def test_older_links_also_require_canonical_calendar_versions(self):
        for version in ("26.13", "26.00", "26.1", "26.12.0", "26.12.01", "026.12"):
            with self.subTest(version=version):
                page = self.notes / f"{version}.md"
                page.write_text(NOTE.replace("27.01", version))
                self.readme.write_text(
                    f"## Source versions\n\n{LINK}\n" + LINK.replace("27.01", version)
                )
                self.check("README.md")
                page.unlink()

    def test_unlinked_pages_and_extra_links_are_errors(self):
        other = self.notes / "26.12.md"
        other.write_text(NOTE.replace("27.01", "26.12"))
        self.check("26.12.md")
        other.unlink()
        self.readme.write_text(f"## Source versions\n\n{LINK}\n" + LINK.replace("27.01", "26.12"))
        self.check("patch-notes/26.12.md")
        other.write_text(NOTE)
        self.check("patch-notes/26.12.md")

    def test_requires_regular_files_not_directories_or_symlinks(self):
        self.page.unlink()
        self.page.mkdir()
        self.check("27.01.md")
        self.page.rmdir()
        target = self.root / "elsewhere"
        target.write_text(NOTE)
        self.page.symlink_to(target)
        self.check("27.01.md")
        self.page.unlink()
        self.page.write_text(NOTE)
        self.notes.rename(self.root / "elsewhere-dir")
        self.notes.symlink_to(self.root / "elsewhere-dir", target_is_directory=True)
        self.check("patch-notes")

    def test_unreadable_or_indirect_inputs_name_the_file_to_repair(self):
        for path in (self.manifest, self.readme, self.page):
            with self.subTest(path=path.name):
                original = path.read_bytes()
                path.write_bytes(b"\xff")
                self.check(path.name)
                path.unlink()
                target = self.root / "indirect"
                target.write_bytes(original)
                path.symlink_to(target)
                self.check(path.name)
                path.unlink()
                path.write_bytes(original)

    def test_only_a_visible_source_versions_list_counts(self):
        section = f"## Source versions\n\n{LINK}"
        for readme in (
            f"<pre>\n{section}\n</pre>",
            f"## Source versions\n\n<div hidden>\n{LINK}\n</div>",
            f"## Source versions\n\n  ## Other section\n\n{LINK}",
            f"{section}\n\n## Next\n\n{LINK}",
            f"{section}\n{LINK} <!-- duplicate -->",
        ):
            with self.subTest(readme=readme):
                self.readme.write_text(readme)
                self.check("README.md")

    def test_placeholder_phrases_are_not_patch_notes(self):
        for stub in ("N/A", "To be written.", "No changes yet", "T.B.D.", "TODO later", "…", "x"):
            with self.subTest(stub=stub):
                self.page.write_text(f"# Vilix 27.01 (2027-01-02)\n\n- {stub}\n")
                self.check("bullet")

    def test_introductory_labels_do_not_make_a_placeholder_substantive(self):
        for stub in ("Patch notes coming soon.", "Release notes: TBD.", "Details to be announced."):
            with self.subTest(stub=stub):
                self.page.write_text(f"# Vilix 27.01 (2027-01-02)\n\n- {stub}\n")
                self.check("bullet")

    def test_index_is_one_plain_list_not_split_across_prose_or_comments(self):
        self.readme.write_text(f"<!-- note --> <!--\n## Source versions\n\n{LINK}\n-->\n")
        self.check("README.md")
        other = self.notes / "26.12.md"
        other.write_text(NOTE.replace("27.01", "26.12"))
        self.readme.write_text(
            f"## Source versions\n\n{LINK}\n\nAn example:\n\n" + LINK.replace("27.01", "26.12")
        )
        self.check("README.md")


if __name__ == "__main__":
    unittest.main()
