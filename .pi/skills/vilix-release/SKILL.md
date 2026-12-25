---
name: vilix-release
description: Prepare a Vilix source version and verify its patch notes. Use for release preparation, workspace version bumps or patch-note updates.
---

# Prepare a Vilix source version

Work from the checkout root with Git, Cargo and the tools in
`docs/agents/patch-notes.md`. Read that file for project trust, Pi reload,
preflight and postflight limits, and the exact page and link formats. Stop
at the requested scope: a notes-only request does not authorize a bump.
Never tag, push or publish as part of preparation.

1. **Establish the range.** Confirm the target Cargo version and actual release
   date. Identify the preceding Vilix source version in README.md and verify
   its tag or release commit against the root Cargo.toml at that revision.
   Use `git log <previous>..HEAD`, `git diff <previous> --` and `git status
   --short` to account for committed, pending and untracked work. Resolve
   uncertain scope or dates with the maintainer before writing.
2. **Prepare both files first.** Write `patch-notes/<display-version>.md` in
   English. Describe evidenced additions, changes and fixes from the reader's
   perspective, with commands to try. Add its direct link under README's
   Source versions, newest first. Preserve all earlier notes and links and
   the source-only context. Ensure both changes are on disk before the bump.
   If Pi reports a problem after execution, inspect the files and recent
   commits before repairing it. Do not blindly repeat a failed tool call.
3. **Update release records.** Change only the root `[workspace.package]`
   version for the bump. Refresh Cargo.lock with `cargo metadata --format-version 1`
   and check for unrelated dependency churn. Prepend matching entries to
   CHANGELOG.md and the releases in `contrib/Vilix.appdata.xml`, following
   their existing display versions and dates. Keep older entries intact.
4. **Verify and review.** Run `bash scripts/check.sh patch-notes`. Fix errors
   in scope; for a draft, report any remaining failures instead of bumping.
   Inspect the complete release diff again, including staged changes
   and new files. Check links in the rendered README, verify every claim,
   example and date against the evidence, and look for deleted historical
   pairs the checker cannot detect. Report the changes and verification
   results for maintainer review.
