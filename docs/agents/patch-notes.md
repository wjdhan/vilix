# Check Vilix patch notes

From the repository root, run `bash scripts/check.sh patch-notes`. This offline
stage checks the checkout and runs the CLI and Pi handler tests in temporary
directories. The full check and Linux CI run it too. Install Python 3.11+
(`python3` or `python3.11`) and Node.js 22.18+ (built-in TypeScript support).
No extra packages, Pi installation, login, editor build or grammars are needed.

To check just the working tree, run `python3.11 scripts/check-patch-notes.py`
(or use `python3` on 3.11+). Fix the named file and rerun until it exits zero.

- Use the Vilix source version from the root `[workspace.package]` version:
  `27.1.0` becomes `27.01`; `27.1.2` becomes `27.01.2`.
- For example, start `patch-notes/27.01.md` with `# Vilix 27.01 (2027-01-02)`
  using the release date. Leave a blank line, then describe the changes in
  English, one `- ` bullet per line. Include commands readers can try.
- Under `## Source versions` in README.md add `- [27.01](patch-notes/27.01.md)`.
  Keep one link per page in descending numeric order, current version first.

Review the rendered links, prose and dates against release evidence. The check
does not consult Git or other release records, so review the diff for older
pages and links removed together.

## Preparing a release in Pi

Start Pi from the checkout root. Review the project skill, extension and
checker before granting project trust: the extension runs with your permissions.
Without trust Pi skips these project resources, even if it reads AGENTS.md.
After changes, restart Pi or use `/reload` in a trusted session. Invoke
`/skill:vilix-release` explicitly to load the procedure.

**Preflight.** For direct Pi `write` and `edit` calls to the root Cargo.toml,
the extension previews the version with the checker. Reread the file if a match
isn't exact and unique; combine overlapping edits. For a changed version,
finish the note and README link on disk **before** requesting the bump,
not as parallel calls. Fix the reported problem before retrying. An unchanged
valid version allows dependency work during drafting, even though the strict
check will fail until the release is complete.

**Postflight.** When an ordinary local Pi tool returns, even on failure, the
extension checks the checkout again. It compares overlapping calls in result
order. A newly unreadable version, a changed version that fails the strict
check, or lost coverage of current or older versions makes the result an
error. With the version unchanged you can draft a future page or its link
first. Existing problems alone do not make unrelated calls fail.

The original output remains available. Changes may already have applied;
inspect and repair, don’t blindly rerun. Check the files and recent commits,
restore the version, pages or links as needed, then run the strict check.
The extension does not roll back a tool or prevent a shell command from
committing. With concurrent calls the first result to expose a problem need
not be the tool that caused it.

These checks require a trusted, enabled extension and a working checker.
They are not a sandbox or a Git hook and do not monitor interactive shell
escapes or background work. CI checks the final tree, not each local commit.
Review the diff for historical pages and links removed together.
