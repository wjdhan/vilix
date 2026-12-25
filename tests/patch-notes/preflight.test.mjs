import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { copyFileSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import register from "../../.pi/extensions/patch-notes.ts";

const manifest = '[workspace.package]\nversion = "26.12.2"\n';
const bump = manifest.replace("26.12.2", "27.1.0");
const currentPage = "# Vilix 26.12.2 (2026-12-18)\n\n- Try the Korean Tutor.\n";
const nextPage = "# Vilix 27.01 (2027-01-01)\n\n- Open two lessons.\n";
const currentLink = "- [26.12.2](patch-notes/26.12.2.md)\n";
const index = "## Source versions\n\n" + currentLink;
const prepared = index.replace("- [", "- [27.01](patch-notes/27.01.md)\n- [");

function checkout(t) {
    const cwd = mkdtempSync(join(tmpdir(), "vilix-release-"));
    t.after(() => rmSync(cwd, { recursive: true, force: true }));
    const path = (file) => join(cwd, file);
    const put = (file, content) => writeFileSync(path(file), content);
    mkdirSync(path("scripts"));
    copyFileSync(new URL("../../scripts/check-patch-notes.py", import.meta.url), path("scripts/check-patch-notes.py"));
    put("Cargo.toml", manifest);
    put("README.md", index);
    mkdirSync(path("patch-notes"));
    put("patch-notes/26.12.2.md", currentPage);

    const handlers = new Map();
    register({ on: (name, handler) => handlers.set(name, handler) });
    let id = 0;
    const call = (toolName, input) => handlers.get("tool_call")(
        { type: "tool_call", toolCallId: String(++id), toolName, input }, { cwd },
    );
    const start = async (toolName, input) => {
        const preflight = call(toolName, input);
        const toolCallId = String(id);
        assert.equal(await preflight, undefined);
        return (output = {}) => handlers.get("tool_result")({
            type: "tool_result", toolCallId, toolName, input, content: [], isError: false, ...output,
        }, { cwd });
    };
    return { cwd, path, put, call, start };
}

test("a shell bump committed in the same call reports missing coverage without discarding output", async (t) => {
    const { cwd, start, path } = checkout(t);
    const command = `git init -q && printf '%s' '${bump}' > Cargo.toml &&
        git add . && git -c user.name=Test -c user.email=test@example.org commit -qm bump &&
        git status --porcelain`;
    const finish = await start("bash", { command });
    // Don't inherit another repository's index, hooks or commit-signing configuration.
    const env = { PATH: process.env.PATH, GIT_CONFIG_NOSYSTEM: "1", GIT_CONFIG_GLOBAL: "/dev/null" };
    assert.equal(execFileSync("bash", ["-c", command], { cwd, env, encoding: "utf8" }), "");
    const content = [{ type: "text", text: "shell output" }, { type: "image", data: "AA==", mimeType: "image/png" }];
    const structuredContent = { status: "clean" };
    const result = await finish({ content, structuredContent });
    assert.equal(result.isError, true);
    assert.deepEqual(result.content.slice(0, 2), content);
    assert.deepEqual(result.structuredContent, structuredContent);
    const message = result.content.at(-1).text;
    assert.match(message, /README.md.*27\.01/);
    assert.match(message, /vilix-release/);
    assert.ok(message.includes("Changes may already have applied; inspect and repair, don’t blindly rerun."));
    assert.equal(readFileSync(path("Cargo.toml"), "utf8"), bump);
});

test("a sibling can invalidate the successful bump after both preflights", async (t) => {
    const { start, path, put } = checkout(t);
    put("README.md", prepared);
    put("patch-notes/27.01.md", nextPage);
    const [remove, write] = await Promise.all([
        start("bash", { command: "rm patch-notes/27.01.md" }),
        start("write", { path: "Cargo.toml", content: bump }),
    ]);
    put("Cargo.toml", bump);
    assert.equal(await write(), undefined);
    rmSync(path("patch-notes/27.01.md"));
    const result = await remove();
    assert.equal(result.isError, true);
    assert.match(result.content.at(-1).text, /patch-notes\/27\.01.md/);
    const read = await start("read", { path: "Cargo.toml" });
    assert.equal(await read(), undefined);
});

for (const first of ["note", "link"]) {
    test(`drafting the future ${first} first still protects the current page`, async (t) => {
        const { start, put } = checkout(t);
        const write = async (path, content) => {
            const finish = await start("write", { path, content });
            put(path, content);
            return finish();
        };
        const note = () => write("patch-notes/27.01.md", nextPage);
        const link = () => write("README.md", prepared);
        for (const draft of first === "note" ? [note, link] : [link, note]) {
            assert.equal(await draft(), undefined);
        }
        const broken = await write("patch-notes/26.12.2.md", "TODO");
        assert.equal(broken.isError, true);
        assert.match(broken.content.at(-1).text, /26\.12\.2.md/);
        assert.equal(await write("patch-notes/26.12.2.md", currentPage), undefined);
        assert.equal(await write("Cargo.toml", bump), undefined);
    });
}

test("an existing failure neither hides a later historical regression nor penalizes partial repair", async (t) => {
    const { start, put, path } = checkout(t);
    put("Cargo.toml", bump);
    put("README.md", prepared); // 27.01 is already missing.
    const remove = await start("bash", { command: "rm patch-notes/26.12.2.md" });
    rmSync(path("patch-notes/26.12.2.md"));
    const result = await remove();
    assert.equal(result.isError, true);
    assert.match(result.content.at(-1).text, /26\.12\.2.md/);

    const repair = await start("bash", { command: "./restore-current" });
    put("patch-notes/27.01.md", nextPage);
    assert.equal(await repair(), undefined);
    const [restore, undo] = await Promise.all([
        start("bash", { command: "./restore-history" }),
        start("edit", { path: "README.md", edits: [{ oldText: currentLink, newText: "" }] }),
    ]);
    put("patch-notes/26.12.2.md", currentPage);
    assert.equal(await restore(), undefined);
    put("README.md", prepared.replace(currentLink, ""));
    assert.match((await undo()).content.at(-1).text, /26\.12\.2.*README.md/);
});

test("a failed tool that breaks the manifest reports its side effect even across another preflight", async (t) => {
    const { start, put } = checkout(t);
    const fail = await start("bash", { command: "./update && false" });
    put("Cargo.toml", "[workspace");
    const read = await start("read", { path: "Cargo.toml" });
    const content = [{ type: "text", text: "command exited with code 1" }];
    const result = await fail({ content, isError: true });
    assert.equal(result.isError, true);
    assert.deepEqual(result.content[0], content[0]);
    assert.match(result.content.at(-1).text, /Cargo.toml/);
    assert.equal(await read(), undefined);
    const repair = await start("write", { path: "Cargo.toml", content: manifest });
    put("Cargo.toml", manifest);
    assert.equal(await repair(), undefined);
});

test("losing the current link is a regression even when it was out of order", async (t) => {
    const { start, put } = checkout(t);
    put("Cargo.toml", bump);
    put("patch-notes/27.01.md", nextPage);
    put("README.md", index + "- [27.01](patch-notes/27.01.md)\n");
    const remove = await start("write", { path: "README.md", content: index });
    put("README.md", index);
    const result = await remove();
    assert.equal(result?.isError, true);
    assert.match(result.content.at(-1).text, /README.md.*27\.01/);
});

for (const [file, content] of [["README.md", prepared], ["patch-notes/26.12.2.md", currentPage]]) {
    test(`restoring ${file} first when the index heading and older page are missing is progress`, async (t) => {
        const { start, put, path } = checkout(t);
        put("Cargo.toml", bump);
        put("patch-notes/27.01.md", nextPage);
        rmSync(path("patch-notes/26.12.2.md"));
        put("README.md", prepared.replace("## Source versions\n\n", ""));
        const repair = await start("write", { path: file, content });
        put(file, content);
        assert.equal(await repair(), undefined);
    });
}

test("losing first place for the current link still matters when older links are misordered", async (t) => {
    const { start, put } = checkout(t);
    put("Cargo.toml", bump);
    put("patch-notes/27.01.md", nextPage);
    const oldest = "- [26.12](patch-notes/26.12.md)\n";
    put("README.md", prepared.replace(currentLink, oldest + currentLink));
    const content = prepared.replace("- [27.01]", oldest + "- [27.01]");
    const move = await start("write", { path: "README.md", content });
    put("README.md", content);
    const result = await move();
    assert.equal(result?.isError, true);
    assert.match(result.content.at(-1).text, /README.md.*27\.01/);
});

test("restoring the directory while older links are misplaced is progress", async (t) => {
    const { start, put, path } = checkout(t);
    put("Cargo.toml", bump);
    put("README.md", currentLink);
    rmSync(path("patch-notes"), { recursive: true });
    const repair = await start("bash", { command: "mkdir patch-notes" });
    mkdirSync(path("patch-notes"));
    assert.equal(await repair(), undefined);
});

test("an uncovered current version can be repaired page first", async (t) => {
    const { start, put } = checkout(t);
    put("Cargo.toml", bump);
    const page = await start("bash", { command: "./prepare-page" });
    put("patch-notes/27.01.md", nextPage);
    assert.equal(await page(), undefined);
    const link = await start("write", { path: "README.md", content: prepared });
    put("README.md", prepared);
    assert.equal(await link(), undefined);
});

test("recreating a missing directory before restoring its pages is progress", async (t) => {
    const { path, start } = checkout(t);
    rmSync(path("patch-notes"), { recursive: true });
    const finish = await start("bash", { command: "mkdir patch-notes" });
    mkdirSync(path("patch-notes"));
    assert.equal(await finish(), undefined);
});

test("an uncovered write is blocked until the note and README link are on disk", async (t) => {
    const { path, put, call } = checkout(t);
    const write = () => call("write", { path: path("Cargo.toml"), content: bump });
    const blocked = await write();
    assert.equal(blocked.block, true);
    assert.match(blocked.reason, /README.md.*27\.01/);
    assert.match(blocked.reason, /vilix-release/);
    assert.equal(readFileSync(path("Cargo.toml"), "utf8"), manifest);
    put("README.md", prepared);
    assert.match((await write()).reason, /patch-notes\/27\.01.md/);
    put("patch-notes/27.01.md", nextPage);
    assert.equal(await write(), undefined);
});

test("relative direct edits preflight the whole batch against the original manifest", async (t) => {
    const { call, put } = checkout(t);
    put("Cargo.toml", manifest.replaceAll("\n", "\r\n") + '[dependencies]\r\nfoo = "1"\r\n');
    const edit = (edits) => call("edit", { path: "member/../Cargo.toml", edits });
    const dependency = { oldText: 'foo = "1"\n', newText: 'foo = "26.12.2"\n' };
    const version = { oldText: 'version = "26.12.2"\n', newText: 'version = "27.1.0"\r\n' };
    const blocked = await edit([dependency, version]);
    assert.equal(blocked.block, true);
    assert.match(blocked.reason, /README.md.*27\.01/);

    // An incomplete future draft must not prevent dependency edits.
    put("README.md", prepared);
    const comment = { oldText: '"26.12.2"', newText: '"26.12.2" # unchanged' };
    assert.equal(await edit([dependency, comment]), undefined);
    put("patch-notes/27.01.md", nextPage);
    assert.equal(await edit([dependency, version]), undefined);
});

test("ambiguous, overlapping and fuzzy-only previews explain how to make an exact edit", async (t) => {
    const { call, put } = checkout(t);
    put("Cargo.toml", manifest + "# aaa\n");
    for (const [targets, reason] of [
        [["2"], /unique/],
        [["aa"], /unique/],
        [["26.12", "12.2"], /overlap/],
        [["version = “26.12.2”"], /exact/],
        [["26.12.2", "replacement"], /exact/],
        [[""], /nonempty/],
        [[], /nonempty/],
    ]) {
        const edits = targets.map(oldText => ({ oldText, newText: "replacement" }));
        const result = await call("edit", { path: "@Cargo.toml", edits });
        assert.equal(result.block, true);
        assert.match(result.reason, reason);
    }
});

test("without the checker, only direct root writes and edits are blocked", async (t) => {
    const { call, path } = checkout(t);
    rmSync(path("scripts/check-patch-notes.py"));
    const content = manifest + "# comment\n";
    const edits = [{ oldText: "26.12.2", newText: "27.1.0" }];
    assert.equal(await call("write", { path: "member/Cargo.toml", content }), undefined);
    assert.equal(await call("edit", { path: path("other/Cargo.toml"), edits }), undefined);
    assert.equal(await call("read", { path: "Cargo.toml" }), undefined);
    assert.equal(await call("bash", { command: "git status" }), undefined);
    for (const result of [
        await call("write", { path: "./Cargo.toml", content }),
        await call("edit", { path: path("Cargo.toml"), edits }),
    ]) {
        assert.equal(result.block, true);
        assert.match(result.reason, /restore.*check-patch-notes.py/i);
    }
});

test("a proposed version must be valid even when oldText appears as a replacement token", async (t) => {
    const { call } = checkout(t);
    for (const newText of ["$&", "27.13.0", "27.1.0-dev"]) {
        const edits = [{ oldText: "26.12.2", newText }];
        const result = await call("edit", { path: "Cargo.toml", edits });
        assert.equal(result.block, true);
        assert.match(result.reason, /workspace\.package\.version/);
    }
    const missing = await call("write", { path: "Cargo.toml", content: "[workspace]\n" });
    assert.equal(missing.block, true);
    assert.match(missing.reason, /missing workspace\.package\.version/);
});

test("covered repairs work even with a missing manifest or invalid version", async (t) => {
    const { call, path, put } = checkout(t);
    const repair = () => call("write", { path: "Cargo.toml", content: manifest });
    rmSync(path("Cargo.toml"));
    assert.equal(await repair(), undefined);
    put("Cargo.toml", "[workspace.package]\n");
    assert.equal(await repair(), undefined);
    put("Cargo.toml", manifest.replace("26.12.2", "broken"));
    const edits = [{ oldText: "broken", newText: "26.12.2" }];
    assert.equal(await call("edit", { path: "Cargo.toml", edits }), undefined);
    put("README.md", prepared);
    assert.equal((await repair()).block, true);
});

test("a non-regular root manifest cannot be verified as a covered correction", async (t) => {
    const { call, path } = checkout(t);
    rmSync(path("Cargo.toml"));
    mkdirSync(path("Cargo.toml"));
    const blocked = await call("write", { path: "Cargo.toml", content: manifest });
    assert.equal(blocked.block, true);
    assert.match(blocked.reason, /regular file/);
});
