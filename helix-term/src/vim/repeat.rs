//! Family `repeat` (ticket 16): the dot command. The undo keys are in
//! [`super::undo`].
//!
//! `.` puts the last Change into the typeahead queue again. A Change made
//! in Visual mode is repeated on as much text from the cursor: as many
//! lines, and as many screen columns of the one line or up to the same
//! screen column of the last one; its count stays, whatever count `.` has.
//! A filter is repeated with what was entered on the command line it
//! opened; the filter of a Visual region for the lines of `<` and `>`.

use helix_view::{
    document::Mode,
    input::KeyEvent,
    keyboard::{KeyCode, KeyModifiers},
};

use super::{text, typeahead::Input, Bindings, Command, Cx};

/// One complete edit as the dot command repeats it.
#[derive(Debug, Clone)]
pub struct Change {
    pub register: Option<char>,
    /// The count of the whole command: the product of the counts typed.
    pub count: Option<usize>,
    /// The keys of the command without count and register, after mapping
    /// resolution.
    pub keys: Vec<KeyEvent>,
    /// What was typed in Insert mode, as text, with the key that left it.
    pub inserted: Vec<Input>,
    /// The Change was made in Visual mode: how much text was selected.
    pub visual: Option<Amount>,
    /// The Change is a filter Operator with its Motion: it opened the
    /// command line, and what is entered there is the rest of it.
    pub filter: bool,
}

/// How much text a Visual-mode Change was made on.
#[derive(Debug, Clone, Copy)]
pub struct Amount {
    shape: super::visual::Shape,
    /// The lines and columns of a block.
    block: Option<(usize, usize)>,
    /// The lines of a charwise or linewise region.
    lines: usize,
    /// Of characters in one line, how many screen columns they are; of
    /// characters in several lines, the screen column the last line was
    /// selected to.
    columns: usize,
    /// The region was made with `$`: it goes to the end of the line.
    to_line_end: bool,
    /// The command takes the lines of the region, whatever was selected.
    linewise: bool,
    /// The cursor was in a line above the one the region was started in.
    upwards: bool,
    /// The cursor was in column 0.
    in_first_column: bool,
}

/// The first and the last screen column of the character at `pos`.
fn columns_of(text: helix_core::RopeSlice, pos: usize, tab_width: usize) -> (usize, usize) {
    let mut end = 0;
    for (at, column, width) in text::cells(text, text::line_of(text, pos), tab_width) {
        if at == pos {
            return (column, column + width.max(1) - 1);
        }
        end = column + width;
    }
    (end, end)
}

impl Amount {
    /// What is selected now, if the editor is in Visual mode.
    pub(super) fn selected(cx: &mut Cx) -> Option<Amount> {
        let mode = cx.helix.editor.mode;
        if !mode.is_visual() {
            return None;
        }
        // selected by the dot command: the Change is repeated again on as
        // much as it was made on, not on what there was of it this time
        if let Some(amount) = cx.state.repeated_amount.take() {
            if cx.state.visual_repeated {
                return Some(amount);
            }
        }
        let block = (mode == Mode::VisualBlock).then(|| super::visual_block::shape(cx));
        let (anchor, head) = (cx.state.visual_anchor, cx.cursor());
        let (first, last) = (anchor.min(head), anchor.max(head));
        let tab_width = helix_view::doc!(cx.helix.editor).tab_width();
        let upwards = cx.with_text(|t| text::line_of(t, head) < text::line_of(t, anchor));
        let in_first_column = cx.with_text(|t| head == text::line_start(t, text::line_of(t, head)));
        let (lines, columns) = cx.with_text(|t| {
            let lines = text::line_of(t, last) - text::line_of(t, first) + 1;
            let to = columns_of(t, last, tab_width).1;
            let from = if lines == 1 {
                columns_of(t, first, tab_width).0
            } else {
                0
            };
            (lines, to + 1 - from.min(to))
        });
        Some(Amount {
            shape: super::visual::shape(cx),
            block,
            lines,
            columns,
            to_line_end: cx.state.want_column == Some(usize::MAX),
            linewise: mode == Mode::VisualLine,
            upwards,
            in_first_column,
        })
    }

    /// Whether the cursor was in column 0 of its line.
    pub(super) fn in_first_column(self) -> bool {
        self.in_first_column
    }

    /// Whether the region was made with `$`.
    pub(super) fn made_to_line_end(self) -> bool {
        self.to_line_end
    }

    /// Whether the region was selected upwards over several lines.
    pub(super) fn upwards(self) -> bool {
        self.upwards
    }

    /// The command was made on the lines of the region: it is repeated on
    /// as many lines.
    pub(super) fn of_lines(&mut self) {
        self.linewise = true;
    }

    /// Selects as much from the cursor.
    fn select(self, cx: &mut Cx) {
        cx.state.visual_shape = Some(self.shape);
        if let Some(block) = self.block {
            super::visual_block::repeat(cx, block);
        } else {
            let start = cx.cursor();
            let tab_width = helix_view::doc!(cx.helix.editor).tab_width();
            let in_fold = {
                let line = cx.with_text(|t| text::line_of(t, start));
                super::fold::closed_at(cx.helix.editor, line).is_some()
            };
            let (end, want) = cx.with_text(|t| {
                let first = text::line_of(t, start);
                let last = (first.saturating_add(self.lines - 1)).min(text::last_line(t));
                // on a tab the cursor is in its last column; in a closed
                // fold it counts as in the first one, as in the Oracle
                let column = match in_fold && !self.linewise {
                    true => 0,
                    false => text::column_of(t, start, tab_width),
                };
                // the character in a screen column, or the line break of
                // a line that does not reach it
                let at = |column: usize| {
                    let end = text::line_end(t, last);
                    if end > text::line_start(t, last)
                        && column > columns_of(t, end - 1, tab_width).1
                    {
                        end
                    } else {
                        text::at_column(t, last, column, tab_width)
                    }
                };
                if self.linewise {
                    // lines: the other end is in the column of the cursor,
                    // after a line that is too short, and after the line
                    // if the region was made with `$`
                    let end = if self.to_line_end {
                        text::line_end(t, last)
                    } else if last > first {
                        at(column)
                    } else {
                        text::at_column(t, last, column, tab_width)
                    };
                    return (end, cx.want_column());
                }
                // the screen column the region ends in is the one vertical
                // Motions aim for afterwards
                match (self.to_line_end, self.lines) {
                    (true, 1) if column < 2 => (text::line_end(t, last), usize::MAX),
                    // the Oracle adds the column of the cursor to the
                    // largest column there is: from the third column on
                    // that is before the line, not after it
                    (true, 1) => (text::line_start(t, last), 0),
                    (true, _) => (text::line_end(t, last), usize::MAX),
                    (false, 1) => (at(column + self.columns - 1), column + self.columns - 1),
                    (false, _) => (at(self.columns - 1), self.columns - 1),
                }
            });
            cx.state.want_column = Some(want);
            cx.state.visual_anchor = start;
            cx.set_mode(if self.linewise {
                Mode::VisualLine
            } else {
                self.shape.mode()
            });
            super::visual::extend(cx.helix.editor, start, end);
            cx.state.repeated_amount = Some(self);
        }
        cx.state.visual_repeated = true;
    }
}

/// Registers the bindings of this family.
pub(super) fn register(bindings: &mut Bindings) {
    bindings.normal(".", Command::new(repeat));
}

/// `.`: puts the last Change into the typeahead queue. A count replaces the
/// count of the Change.
fn repeat(cx: &mut Cx) {
    // a filter is repeated with what was entered on its command line
    if let Some(entered) = cx.helix.editor.ex.filter_entered.take() {
        if let Some(redo) = cx.state.redo.as_mut().filter(|redo| redo.filter) {
            redo.filter = false;
            redo.keys.extend(entered.chars().map(|c| KeyEvent {
                code: KeyCode::Char(c),
                modifiers: KeyModifiers::NONE,
            }));
            redo.keys.push(KeyEvent {
                code: KeyCode::Enter,
                modifiers: KeyModifiers::NONE,
            });
        }
    }
    // typed after Insert-mode `CTRL-O`, it repeats the Change before the insert
    let redo = super::insert::redo_after_ctrl_o(cx.state).unwrap_or_else(|| cx.state.redo.clone());
    let Some(change) = redo else {
        return;
    };
    let mut command = String::new();
    // a register named before `.` goes before that of the Change; the
    // numbered registers are gone through, one further each time
    let register = cx.register.or(match change.register {
        Some(number @ '1'..='8') => Some((number as u8 + 1) as char),
        register => register,
    });
    if cx.register.is_none() && register != change.register {
        if let Some(redo) = cx.state.redo.as_mut() {
            redo.register = register;
        }
    }
    let mut change = change;
    let visual = change.visual.is_some();
    match change.visual {
        // a filter of a Visual region is its Ex command: it is entered
        // again as it was, for the lines of the marks `<` and `>`
        Some(_) if change.keys.first() == Some(&crate::key!('!')) => {
            change.keys.splice(0..0, super::keys::parse(":'<lt>,'>"));
            change.visual = None;
            change.count = None;
        }
        Some(amount) => amount.select(cx),
        None => {}
    }
    if let Some(register) = register {
        command.push('"');
        command.push(register);
    }
    let mut keys = change.keys;
    // a Change made in Visual mode keeps its count: that of `.` is not used
    let count = match visual {
        true => change.count,
        false => cx.count.or(change.count),
    };
    if let Some(count) = count {
        command.push_str(&count.to_string());
        // after the digits of a count `<Del>` takes the last one back: the
        // Change it made is that of `x`
        if let Some(first) = keys.first_mut().filter(|key| key.code == KeyCode::Delete) {
            *first = KeyEvent {
                code: KeyCode::Char('x'),
                modifiers: KeyModifiers::NONE,
            };
        }
    }
    let inputs = command
        .chars()
        .map(|c| KeyEvent {
            code: KeyCode::Char(c),
            modifiers: KeyModifiers::NONE,
        })
        .chain(keys)
        .map(Input::Key)
        .chain(change.inserted);
    cx.state.typeahead.replay(inputs);
}
