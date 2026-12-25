---
status: accepted
---

# Product defaults may differ from the Oracle's starting options

Vilix favours useful first-session settings over identical starting values. Compatibility means the same keys behave the same way under equivalent settings. The approved Vim differences are `number` (already on), `relativenumber`, `expandtab`, `shiftwidth`, `tabstop` and `scrolloff`. Auto-pairs also starts on, but is an Inherited feature, not a Vim option.

Conformance cases keep auto-pairs off and use the Oracle's Vim defaults for startup, resets, difference lists and matrix coverage. A case can override startup without redefining those defaults. Test Product defaults separately rather than changing Goldens to match them.
