# Vilix

Vilix is a hard fork of the Helix editor whose editing model and key bindings are those of Vim, as realised by Neovim. This glossary fixes the words used when deciding what vilix must do and how that is checked.

## Language

### Product

**Vilix**:
The editor built in this repository, started as `vx`. It has one editing model, the vim one.
_Avoid_: helix (for the product), vim mode, evil mode

**Product default**:
The value Vilix supplies for a setting when no configuration or more specific rule supplies one. It can differ from the Oracle’s starting value or apply to an Inherited feature with no Oracle counterpart.
_Avoid_: Oracle default (for the value Vilix supplies)

**Vilix source version**:
The calendar version that identifies a snapshot of Vilix, such as `26.12` or `26.12.2`. It identifies the source, not a binary release or an upstream Helix version.

**Helix**:
The upstream editor this repository was forked from. Used only for provenance and for features inherited from it.
_Avoid_: upstream mode, helix mode

**Inherited feature**:
A capability that comes from Helix and has no counterpart in the Oracle, such as pickers, the debugger client or tree-sitter text objects.
_Avoid_: helix feature, extra

**Tutor**:
Vilix’s hands-on lesson, opened as a fresh, unnamed copy to edit. Its English and Korean editions teach the same commands on the same practice text.

**Leader menu**:
The key menu, opened with the leader key, through which Inherited features without an Oracle binding are reached.
_Avoid_: space menu, space mode

**Next-input hint**:
A passive explanation of what may follow an unfinished command or mapping: the available keys and their meanings, or the kind of argument expected. The Leader menu is one use of a next-input hint, not its limit.
_Avoid_: key picker, Leader menu (for hints outside Leader mappings)

**Infobox guidance**:
The explanations, titles and labels Vilix shows in Next-input hints, in help while typing an Ex line, and around completion matches and command results. The keys to type, matches and results themselves are not guidance.

### Conformance

**Oracle**:
The single reference whose behaviour defines "correct": Neovim 0.11 started with `nvim --clean`.
_Avoid_: vim (when the reference is meant), reference editor

**Conformance matrix**:
The checked-in list of every Oracle key binding in scope, each classified as Supported or Excluded.
_Avoid_: compatibility table, checklist

**Supported**:
The classification of a Conformance matrix entry that vilix implements and that at least one Conformance case pins.

**Excluded**:
The classification of a Conformance matrix entry that vilix deliberately does not implement, carrying a written reason.
_Avoid_: unsupported, todo, missing

**Conformance case**:
An initial buffer, a cursor position and a key sequence whose outcome in vilix must equal its outcome in the Oracle.
_Avoid_: scenario, fixture

**Hand-written test**:
The test that pins a Supported entry whose effect no Golden can capture, such as a message, the clipboard or a language server reply.

**Golden**:
The recorded outcome of one Conformance case in the Oracle: buffer text, cursor position, mode, touched registers, marks set, top visible line, window layout, tab pages and closed folds.
_Avoid_: snapshot, expected file

### Helix parity

**Pinned editor**:
The Helix build, at one fixed commit and started as `hx`, against which vilix is compared for what an Inherited feature or a Helix workflow gives the user. It answers "what did Helix do"; the Oracle answers "what is correct Vim".
_Avoid_: baseline (for the binary), upstream, reference editor

**Parity outcome**:
One thing the Pinned editor lets a user do: a command, a setting, a key of a prompt or a pinned test, listed once and judged once.
_Avoid_: feature, row, item

**Parity ledger**:
A document that records, for the Parity outcomes of one piece of work, the route in each editor, what was seen and the Parity verdict.
_Avoid_: report, notes

**Closing row**:
The one row of a Parity ledger that carries the Parity verdict of an outcome. Any other row that mentions the outcome describes a part of it or points to the Closing row.

**Parity verdict**:
What is recorded about one Parity outcome: its parity (Verified, Relocated, Degraded or Removed), its Disposition and its Observation. It is written down by whoever judged the evidence, never inferred from prose.
_Avoid_: status, classification, result

**Verified**:
The parity of an outcome whose every default key or name in the Pinned editor works in a clean vilix with the same observed effect.
_Avoid_: existing, passing, same (when another key or another effect is meant)

**Relocated**:
The parity of an outcome whose effect vilix gives by another key, name, key order or option, or by only some of the Pinned editor's keys.
_Avoid_: remapped, moved

**Degraded**:
The parity of an outcome that vilix gives only in part or with a different effect, by a decision of the owner that its Closing row names.
_Avoid_: partial, broken

**Removed**:
The parity of an outcome that vilix does not give, by a decision of the owner that its Closing row names.
_Avoid_: missing, unsupported, Excluded (which belongs to the Conformance matrix)

**Disposition**:
Where vilix's route to a Parity outcome comes from: it existed before the work, it was implemented by it, it is behind an option, or the outcome is inert in both editors. It says nothing about parity.
_Avoid_: status, verdict

**Observation**:
How a Parity outcome was seen: by a Paired run, or by tests of the application alone with the reason no Paired run was made. It says nothing about parity.
_Avoid_: evidence (for the kind), verification

**Paired run**:
The same task typed into the Pinned editor and into production vilix, each in a real terminal, with the result of each recorded.
_Avoid_: comparison, replay (which is every Paired run made again)

**Deliberate difference**:
A stated way in which vilix does not do what the Pinned editor does, kept on purpose: every Degraded or Removed outcome with its decision, and every key of the Pinned editor that a Relocated outcome lost to a Vim meaning.
_Avoid_: gap, regression, incompatibility

### Editing model

**Operator**:
A command that waits for a Motion or Text object and then acts on the text it covers, such as `d`, `c`, `y` or `gq`.
_Avoid_: verb, action

**Motion**:
A command that moves the cursor and, after an Operator, defines the text acted on; it is charwise (exclusive or inclusive) or linewise.
_Avoid_: movement

**Text object**:
A command, valid only after an Operator or in Visual mode, that names a region around the cursor, such as `iw` or `a(`.

**Change**:
One complete edit as the dot command repeats it: its count, register, Operator, Motion or Text object and any text typed in Insert mode.
_Avoid_: edit, action, transaction

**Range session**:
An explicitly opened editing task over a set of visible ranges in one document. One range is primary; only an operation chosen for the session applies to all targets, never ordinary Vim typing.
_Avoid_: Helix mode, multi-cursor mode

**Visual mode**:
The mode in which a region is extended by Motions before an Operator is given; it is charwise, linewise or blockwise.
_Avoid_: select mode, selection mode

**Register**:
A named store of text together with its type: charwise, linewise or blockwise. Macros are Register contents executed as keys.

**Ex line**:
The command line opened with `:`, taking an optional range, a command name and arguments.
_Avoid_: typed command, command mode, prompt
