import type { ExtensionAPI } from "@earendil-works/pi-coding-agent";
import { spawnSync } from "node:child_process";
import { lstatSync, readFileSync, realpathSync } from "node:fs";
import { homedir } from "node:os";
import { resolve } from "node:path";
import { fileURLToPath } from "node:url";

function targetsManifest(cwd: string, path: string, manifest: string) {
    // Pi's local tools accept @ paths, ~/ and file URLs.
    path = path.replace(/^@/, "");
    if (path.startsWith("file://")) path = fileURLToPath(path);
    else if (path.startsWith("~/")) path = homedir() + path.slice(1);
    const target = resolve(cwd, path);
    if (target === manifest) return true;
    try {
        return realpathSync(target) === realpathSync(manifest);
    } catch {
        return false; // New file at a different path.
    }
}

function lf(text: string) {
    return text.replace(/\r\n?/g, "\n");
}

function preview(path: string, edits: unknown) {
    if (!Array.isArray(edits) || !edits.length) throw new Error("Expected a nonempty edits array");
    if (!lstatSync(path).isFile()) throw new Error("Expected a regular Cargo.toml");
    const original = lf(readFileSync(path, "utf8"));
    const replacements = edits.map(({ oldText, newText }) => {
        if (!oldText || typeof oldText !== "string" || typeof newText !== "string") {
            throw new Error("Provide nonempty oldText and a string newText");
        }
        const match = lf(oldText);
        const start = original.indexOf(match);
        if (start < 0 || original.lastIndexOf(match) !== start) {
            throw new Error("Reread Cargo.toml and use exact, unique oldText for each edit");
        }
        return { start, end: start + match.length, text: lf(newText) };
    });
    let result = "";
    let cursor = 0;
    for (const { start, end, text } of replacements.sort((a, b) => a.start - b.start)) {
        if (start < cursor) throw new Error("Merge overlapping replacements into one edit");
        result += original.slice(cursor, start) + text;
        cursor = end;
    }
    return result + original.slice(cursor);
}

function check(cwd: string, mode: "--preview" | "--observe", manifest = "") {
    for (const python of ["python3.11", "python3"]) {
        const result = spawnSync(python, ["-I", "scripts/check-patch-notes.py", mode], {
            cwd, input: manifest, encoding: "utf8", timeout: 5000,
        });
        if (result.error && "code" in result.error && result.error.code === "ENOENT") continue;
        if (result.status === 0 && (mode === "--observe" || result.stdout.trim() === "Preview verified")) {
            return result.stdout;
        }
        const cause = result.error?.message || result.stderr?.trim() || "Preview not verified";
        if (result.status === 1 && !cause.startsWith("Traceback")) throw new Error(cause);
        throw new Error(`${cause}. Restore scripts/check-patch-notes.py and check Python 3.11+`);
    }
    throw new Error("Install Python 3.11+ (python3 or python3.11)");
}

type Observation = { version: string | null; problem: string | null; coverage: Record<string, string> };

function observe(cwd: string): Observation | undefined {
    try {
        return JSON.parse(check(cwd, "--observe"));
    } catch {
        // Missing verification only blocks direct operations on the manifest.
        return undefined;
    }
}

export default function (pi: ExtensionAPI) {
    // Overlapping calls share one checkout. Compare each result to the last
    // result, not a stale sibling preview. Start fresh when no tools are in flight.
    const pending = new Set<string>();
    let previous: Observation | undefined;
    pi.on("tool_execution_end", (event) => {
        pending.delete(event.toolCallId); // Blocked or aborted calls skip tool_result.
    });
    pi.on("tool_result", (event, ctx) => {
        pending.delete(event.toolCallId);
        const before = previous;
        const after = observe(ctx.cwd);
        previous = after;
        if (!before || !after?.problem) return;
        const problem = before.version !== after.version
            ? after.problem
            : Object.entries(after.coverage).find(([key]) => !(key in before.coverage))?.[1];
        if (!problem) return;
        return {
            isError: true,
            structuredContent: event.structuredContent,
            content: [...event.content, {
                type: "text",
                text: `Vilix patch notes: ${problem}. Changes may already have applied; inspect and repair, don’t blindly rerun. `
                    + "Use /skill:vilix-release to restore coverage and run bash scripts/check.sh patch-notes.",
            }],
        };
    });

    pi.on("tool_call", (event, ctx) => {
        if (!pending.size) previous = observe(ctx.cwd);
        pending.add(event.toolCallId);
        if (event.toolName !== "write" && event.toolName !== "edit") return;
        const input: Record<string, unknown> = event.input;
        const manifest = resolve(ctx.cwd, "Cargo.toml");
        if (typeof input.path !== "string" || !targetsManifest(ctx.cwd, input.path, manifest)) return;
        try {
            const content = event.toolName === "edit" ? preview(manifest, input.edits) : input.content;
            if (typeof content !== "string") throw new Error("Missing write content");
            check(ctx.cwd, "--preview", content);
        } catch (error) {
            return {
                block: true,
                reason: `Cargo.toml blocked: ${error}. Use /skill:vilix-release to prepare the patch note and README link before changing the version.`,
            };
        }
    });
}
