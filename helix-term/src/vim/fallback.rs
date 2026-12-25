//! Readers reachable on a mapping miss. Only advance through pending input:
//! never execute a command or mapping RHS to guess which reader it leaves.
use super::{
    advance_count,
    bindings::{ChoiceContext, Recipient},
    cmdline, completion, digraphs, fold, keys, leader, mapping, modifiable, registers, Arg, Engine,
    Forced, Found, Lookup,
};
use helix_view::{document::Mode, input::KeyEvent, keyboard::KeyCode, mappings::MapMode, Editor};

type Rows = Vec<(String, String)>;

/// Higher-priority mapping levels claim their next key even for a no-op.
struct Projection {
    mapped: Vec<KeyEvent>,
    claimed: Vec<KeyEvent>,
    rows: Rows,
}

impl Projection {
    /// The outer menu already tested the whole queue. When it releases a
    /// key, typeahead consults the remaining suffix under its new recipient.
    fn consumed(&mut self, editor: &Editor, mode: MapMode, suffix_len: usize) -> bool {
        if suffix_len == self.mapped.len() {
            return false;
        }
        let suffix = &self.mapped[self.mapped.len() - suffix_len..];
        let (rows, claimed, consumed) = leader::mapping_level(
            &editor.mappings,
            editor.config().info_language,
            mode,
            suffix,
            &self.claimed,
        );
        self.rows.extend(rows);
        self.claimed.extend(claimed);
        consumed
    }
}

impl Engine {
    pub(super) fn on_mapping_miss(
        &self,
        editor: &Editor,
        raw: &mut [KeyEvent],
        shadowed: &[KeyEvent],
    ) -> Rows {
        let mut projection = Projection {
            mapped: raw.iter().copied().map(mapping::mapping_key).collect(),
            rows: Vec::new(),
            claimed: shadowed.to_vec(),
        };
        raw.iter_mut().for_each(keys::canonicalize);
        let ending = if editor.mode == Mode::Insert {
            self.insert_miss_rows(editor, raw, &mut projection)
        } else if let Some((_, context)) = self.choice_context(editor) {
            self.binding_miss_rows(editor, raw, context, &mut projection)
        } else {
            Vec::new()
        };
        projection.rows.extend(ending);
        projection.rows
    }

    fn insert_miss_rows(
        &self,
        editor: &Editor,
        raw: &[KeyEvent],
        projection: &mut Projection,
    ) -> Rows {
        let pending = completion::CtrlX::Pending(None);
        let mut selector = self.state.ctrl_x.as_ref();
        let mut rest = raw;
        while let Some((&key, tail)) = rest.split_first() {
            if projection.consumed(editor, MapMode::Insert, rest.len()) {
                return Vec::new();
            }
            if let Some(mode) = selector {
                match mode.select(key) {
                    completion::Selector::Restart => {
                        selector = Some(&pending);
                        rest = tail;
                        continue;
                    }
                    completion::Selector::Insert => {} // Insert receives this same key
                    _ => return Vec::new(),            // do not project past a completed action
                }
            }
            if key != crate::ctrl!('x') {
                return owned(
                    self.bindings
                        .raw_insert_choices(rest, &projection.claimed, editor),
                );
            }
            if modifiable::is_off(editor) {
                return Vec::new();
            }
            selector = Some(&pending);
            rest = tail;
        }
        leader::reader_rows(
            &editor.mappings,
            editor.config().info_language,
            MapMode::Insert,
            &projection.claimed,
            false,
            |claimed| completion::CtrlX::Pending(None).choices(editor, claimed),
        )
    }

    fn binding_miss_rows(
        &self,
        editor: &Editor,
        mut rest: &[KeyEvent],
        base: ChoiceContext,
        projection: &mut Projection,
    ) -> Rows {
        let mut operator = match base.recipient {
            Recipient::Operator { operator, .. } => operator.to_vec(),
            _ => Vec::new(),
        };
        let mut forced = self.state.pending.forced;
        let mut digits = self.state.pending.digits;
        loop {
            let (mode, recipient) = if operator.is_empty() {
                (Self::map_mode(editor.mode), base.recipient)
            } else {
                (
                    MapMode::OperatorPending,
                    Recipient::Operator {
                        operator: &operator,
                        counting: digits.is_some(),
                        blockwise: forced == Some(Forced::Blockwise),
                    },
                )
            };
            let context = ChoiceContext { recipient, ..base };
            let Some((&key, tail)) = rest.split_first() else {
                if operator.is_empty() {
                    return Vec::new();
                } // no idle root menu
                return leader::reader_rows(
                    &editor.mappings,
                    editor.config().info_language,
                    mode,
                    &projection.claimed,
                    digits.is_some(),
                    |claimed| {
                        self.bindings.choices_except(
                            &[],
                            context,
                            claimed,
                            editor.config().info_language,
                        )
                    },
                );
            };
            if !(digits.is_some() && key.code == KeyCode::Char('0'))
                && projection.consumed(editor, mode, rest.len())
            {
                return Vec::new();
            }
            if advance_count(key, &mut digits) {
                rest = tail;
                continue;
            }
            digits = None;
            if key == crate::key!('"') {
                let Some((name, tail)) = tail.split_first() else {
                    return register_rows(editor, &projection.claimed);
                };
                if !name.unmodified_char().is_some_and(registers::is_register) {
                    return Vec::new();
                }
                rest = tail;
                continue;
            }
            if !operator.is_empty() {
                if let Some(kind) = Forced::by_key(key) {
                    forced = Some(kind);
                    rest = tail;
                    continue;
                }
            } else if key == crate::key!('q')
                && (editor.macro_recording.is_some() || self.state.typeahead.executing())
            {
                return Vec::new();
            }
            match self.raw_binding(editor, rest, context, &projection.claimed) {
                BindingEnd::Rows(rows) => return rows,
                BindingEnd::Operator(path, tail) => {
                    operator.extend(path);
                    rest = tail;
                }
            }
        }
    }

    /// Later keys of one built-in binding (including its argument) are raw.
    /// Only an Operator opens another mappable reader within this binding.
    fn raw_binding<'a>(
        &self,
        editor: &Editor,
        mut rest: &'a [KeyEvent],
        context: ChoiceContext,
        shadowed: &[KeyEvent],
    ) -> BindingEnd<'a> {
        let in_operator = matches!(context.recipient, Recipient::Operator { .. });
        let mut path = Vec::new();
        while let Some((&key, tail)) = rest.split_first() {
            rest = tail;
            if !in_operator && self.bindings.inner_digit(&mut path, key).is_some() {
                continue;
            }
            path.push(key);
            match self.bindings.lookup_for(&path, context.recipient) {
                Lookup::Prefix => continue,
                Lookup::Found(_)
                    if context.cmdwin && cmdline::window_label(&path, Some("")).is_none() =>
                {
                    return BindingEnd::Rows(Vec::new())
                }
                Lookup::Found(Found::Operator(_))
                    if !matches!(context.recipient, Recipient::Visual { .. })
                        && (!fold::requires_manual(&path) || context.manual_folds) =>
                {
                    return BindingEnd::Operator(path, rest)
                }
                Lookup::Found(found)
                    if self.bindings.available(found, context) && !rest.is_empty() =>
                {
                    let arg = found.arg();
                    if matches!(arg, Arg::Digraph | Arg::Literal) {
                        if let Some((key, doc)) =
                            digraphs::Reader::pending_hint(rest, arg == Arg::Literal, editor)
                        {
                            return BindingEnd::Rows(vec![(key.into(), doc.into())]);
                        }
                    }
                    if !in_operator && !arg.forms().is_empty() {
                        continue;
                    } // a longer binding can win before a character argument
                    return BindingEnd::Rows(Vec::new());
                }
                _ if !rest.is_empty() => return BindingEnd::Rows(Vec::new()),
                _ => break,
            }
        }
        BindingEnd::Rows(owned(self.bindings.raw_choices(
            &path,
            context,
            shadowed,
            editor.config().info_language,
        )))
    }
}

enum BindingEnd<'a> {
    Operator(Vec<KeyEvent>, &'a [KeyEvent]),
    Rows(Rows),
}

fn owned(rows: Vec<(String, &'static str)>) -> Rows {
    rows.into_iter().map(|(k, d)| (k, d.to_owned())).collect()
}

fn register_rows(editor: &Editor, shadowed: &[KeyEvent]) -> Rows {
    let available = (' '..='~').any(|name| {
        registers::is_register(name)
            && !shadowed
                .iter()
                .any(|key| key.unmodified_char() == Some(name))
    });
    if available {
        use crate::guidance::{Label, NAME};
        let language = editor.config().info_language;
        vec![(
            NAME.get(language).into(),
            Label::new("Select unmapped register", "매핑되지 않은 레지스터 선택")
                .get(language)
                .into(),
        )]
    } else {
        Vec::new()
    }
}
