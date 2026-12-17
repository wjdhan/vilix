//! The typeahead queue: the one way input reaches the editor.
//!
//! Typed keys are appended at the back. Whatever is run again goes to the
//! front, so it runs before anything typed after it: the right-hand side of
//! a mapping, the expansion of an abbreviation, the contents of an executed
//! register ([`Typeahead::execute`], [`Typeahead::execute_register`]), and
//! what the engine replays for the
//! dot command and the repeats of a counted insert ([`Typeahead::replay`]).
//!
//! The keys of `:normal` go to the front too ([`Typeahead::normal`]), with
//! the end of them after them: there the command they did not finish is
//! given up ([`Next::End`]), and a command of them that fails drops what
//! waits up to there only.
//!
//! Mappings and abbreviations are resolved where [`Typeahead::next`] hands
//! an input out. Which mappings apply depends on who takes the input, which
//! the caller says with a [`Focus`]. The queue is emptied by
//! `Compositor::handle_event`: every key of the application passes through
//! it, whether the editor, the command line or a picker takes it.

use std::{collections::VecDeque, rc::Rc, time::Instant};

use helix_view::{
    input::KeyEvent,
    keyboard::{KeyCode, KeyModifiers},
    mappings::{Found, MapMode, Mapped},
};

use super::abbrev;

/// One input the engine takes from the queue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Input {
    /// A key, interpreted by the mode the engine is in.
    Key(KeyEvent),
    /// A character of text that was inserted before and is replayed: in
    /// Insert mode it is inserted as it is, never read as a command.
    Text(char),
}

/// Who takes the next key, as far as mappings and abbreviations go.
#[derive(Debug, Default)]
pub struct Focus {
    /// The mode whose mappings apply. `None` when none do: the key is the
    /// argument or a later key of a command, or it goes to a component that
    /// knows no mappings.
    pub mode: Option<MapMode>,
    /// A count is being typed, so `0` is a digit of it and not mapped.
    pub count_pending: bool,
    /// The text before the cursor that an abbreviation can be the end of.
    /// `None` when the mode has no abbreviations.
    pub before: Option<String>,
}

/// What [`Typeahead::next`] hands out.
#[derive(Debug, PartialEq, Eq)]
pub enum Next {
    Input(Input),
    /// The Ex command line of a `<Cmd>…<CR>`.
    Cmd(String),
    /// The Ex command line `@:` repeats: it runs as if it was entered again,
    /// so a backwards range asks.
    Again(String),
    /// The keys of `:normal` that follow are typed at this line, from 1:
    /// the cursor goes to its start.
    Line(usize),
    /// The keys of a `:normal` are over: a command they did not finish is
    /// given up.
    End,
    /// The keys a command of a `:global` had typed are over: the `:global`
    /// goes on with its next line.
    Resume,
    /// The keys that wait begin a mapping: more keys or the timeout decide.
    Wait,
    /// The editor sleeps until then (`gs`): nothing is handed out before.
    Asleep(Instant),
    Empty,
    /// A mapping could not be applied. What waited is dropped.
    Failed(&'static str),
}

#[derive(Debug)]
enum What {
    Input(Input),
    Cmd(String),
    /// The Ex command line of the register `:`.
    Repeated(String),
    /// What an executed register types, still to be typed `left` times
    /// more, for its count: it takes the place of this when it is its
    /// turn. A count is no reason to hold its every key at once.
    Again {
        run: Run,
        left: usize,
    },
    /// The keys of a `:normal` that are still to be typed at each of the
    /// lines `next..=last`: those of a line take the place of this when it
    /// is their turn.
    Lines {
        keys: Rc<[KeyEvent]>,
        remap: bool,
        next: usize,
        last: usize,
    },
    Line(usize),
    End,
    Resume,
}

/// What an executed register types.
#[derive(Debug, Clone)]
enum Run {
    /// Its text, as keys.
    Keys(Rc<[KeyEvent]>),
    /// The register `:`: the Ex command line entered last.
    Cmd(Rc<str>),
}

impl Run {
    fn len(&self) -> usize {
        match self {
            Run::Keys(keys) => keys.len(),
            Run::Cmd(_) => 1,
        }
    }
}

#[derive(Debug)]
struct Queued {
    what: What,
    /// The key may begin or continue a mapping.
    remap: bool,
    /// The key may end an abbreviation.
    abbreviate: bool,
    /// The engine replays it. The window does not scroll before the replay
    /// is over.
    replayed: bool,
    /// It is part of the text of a register that `CTRL-R` types.
    register: bool,
    /// The user typed it, and nothing put it here for them. A command that
    /// fails does not take it along: see [`Typeahead::clear`].
    typed: bool,
    /// Number of mapping expansions producing this input.
    depth: usize,
    /// How many executed registers deep the input is: 0 if none typed it.
    executed: usize,
    /// How many `:normal` commands deep the input is.
    normal: usize,
    /// The input comes from a mapping or an executed register, or the
    /// engine replays it for a command that does.
    scripted: bool,
}

pub(crate) const CTRL_RSB: KeyEvent = KeyEvent {
    code: KeyCode::Char(']'),
    modifiers: KeyModifiers::CONTROL,
};

/// The key that interrupts.
const CTRL_C: KeyEvent = KeyEvent {
    code: KeyCode::Char('c'),
    modifiers: KeyModifiers::CONTROL,
};

#[derive(Debug, Default)]
pub struct Typeahead {
    queue: VecDeque<Queued>,
    /// When the sleep the editor is in ends.
    asleep: Option<Instant>,
    /// The input handed out last was one the engine replays.
    replaying: bool,
    /// The input handed out last was part of the text of a register.
    from_register: bool,
    /// How many executed registers deep the input handed out last was.
    executed: usize,
    /// How many `:normal` commands deep the input handed out last was.
    normal: usize,
    /// The input handed out last was a scripted one.
    scripted: bool,
    /// How many keys the user typed were used up for the input handed out
    /// last: itself, or the left-hand side of the mapping it is the first
    /// key of.
    typed_for_last: usize,
    /// How many typed keys mappings used up since an input was handed out.
    typed_for_next: usize,
    /// The input handed out last came from a mapping or a `:normal` command.
    mapped: bool,
    /// A mapping of keys that came from no mapping was used since
    /// [`Typeahead::mapping_began`] was asked.
    mapping_began: bool,
}

impl Queued {
    /// A key that is read as if it were typed, and was not.
    fn executed(key: KeyEvent) -> Queued {
        Queued {
            what: What::Input(Input::Key(key)),
            remap: true,
            abbreviate: true,
            replayed: false,
            register: false,
            typed: false,
            depth: 0,
            executed: 0,
            normal: 0,
            scripted: true,
        }
    }

    /// Something that is no key and stands among the keys of `like`.
    fn marker(what: What, like: &Queued) -> Queued {
        Queued {
            what,
            executed: like.executed,
            normal: like.normal,
            ..Queued::executed(CTRL_C)
        }
    }
}

impl Typeahead {
    /// Appends a key the user typed.
    pub fn typed(&mut self, key: KeyEvent) {
        self.queue.push_back(Queued {
            what: What::Input(Input::Key(key)),
            remap: true,
            abbreviate: true,
            replayed: false,
            register: false,
            typed: true,
            depth: 0,
            executed: 0,
            normal: 0,
            scripted: false,
        });
    }

    /// Puts `keys` in front of everything that waits, to be read as if they
    /// were typed: mappings and abbreviations apply. This is how the
    /// contents of a register are executed.
    pub fn execute(&mut self, keys: impl IntoIterator<Item = KeyEvent>) {
        let (executed, normal, scripted) = (self.executed, self.normal, self.scripted);
        self.put_first(keys.into_iter().map(|key| Queued {
            executed,
            normal,
            scripted,
            ..Queued::executed(key)
        }));
    }

    /// Executes a register: puts its `keys` in front of everything that
    /// waits, `count` times over, to be read as if they were typed. The
    /// command that asks is the one whose last key was handed out last; a
    /// register it was typed by is one level further out. False, and
    /// nothing is put, if that makes more than `bound` levels: a register
    /// that executes itself and never fails would not end.
    pub fn execute_register(&mut self, keys: Vec<KeyEvent>, count: usize, bound: usize) -> bool {
        if keys.is_empty() {
            return self.executed < bound;
        }
        self.run_register(Run::Keys(keys.into()), count, bound)
    }

    /// Executes the register `:`: the Ex command line `line` runs `count`
    /// times, as [`Typeahead::execute_register`] types the keys of another
    /// register.
    pub fn execute_line(&mut self, line: &str, count: usize, bound: usize) -> bool {
        self.run_register(Run::Cmd(line.into()), count, bound)
    }

    fn run_register(&mut self, run: Run, count: usize, bound: usize) -> bool {
        let executed = self.executed + 1;
        if executed > bound {
            return false;
        }
        if count > 0 {
            self.put_first(std::iter::once(Queued {
                what: What::Again { run, left: count },
                executed,
                normal: self.normal,
                ..Queued::executed(CTRL_C)
            }));
        }
        true
    }

    /// `:normal`: puts `keys` in front of everything that waits, to be
    /// read as if they were typed, with mappings if `remap`. With `lines`
    /// they are typed once at each of those lines, from 1, as far as the
    /// buffer has them then. What follows the keys waits until they are
    /// over. False, and nothing is put, if that makes more than `bound`
    /// `:normal` commands, one in the keys of another.
    pub fn normal(
        &mut self,
        keys: Vec<KeyEvent>,
        lines: Option<(usize, usize)>,
        remap: bool,
        bound: usize,
    ) -> bool {
        let normal = self.normal + 1;
        if normal > bound {
            return false;
        }
        let like = Queued {
            executed: self.executed,
            normal,
            ..Queued::executed(CTRL_C)
        };
        let keys: Rc<[KeyEvent]> = keys.into();
        match lines {
            Some((next, last)) => {
                let lines = What::Lines {
                    keys,
                    remap,
                    next,
                    last,
                };
                self.put_first(std::iter::once(Queued::marker(lines, &like)));
            }
            None => {
                let typed = Self::typed_by_normal(&keys, remap, &like);
                self.put_first(typed.into_iter());
            }
        }
        true
    }

    /// Puts the place where a `:global` goes on in front of everything that
    /// waits: the keys its command has typed go before it.
    pub fn resume(&mut self) {
        let like = Queued {
            executed: self.executed,
            normal: self.normal,
            ..Queued::executed(CTRL_C)
        };
        self.put_first(std::iter::once(Queued::marker(What::Resume, &like)));
    }

    /// The keys of a `:normal` and their end, as they wait.
    fn typed_by_normal(keys: &[KeyEvent], remap: bool, like: &Queued) -> Vec<Queued> {
        let key = |key: &KeyEvent| Queued {
            remap,
            abbreviate: remap,
            ..Queued::marker(What::Input(Input::Key(*key)), like)
        };
        let end = Queued::marker(What::End, like);
        keys.iter().map(key).chain([end]).collect()
    }

    /// Puts what an executed register or a `:normal` types that is in the
    /// first `within` of what waits in its place, with what is left of its
    /// count or its lines after it.
    fn unroll(&mut self, within: usize) {
        loop {
            let rolled =
                self.queue.iter().take(within.max(1)).position(|queued| {
                    matches!(queued.what, What::Again { .. } | What::Lines { .. })
                });
            let Some(at) = rolled else {
                return;
            };
            let mut after = self.queue.split_off(at);
            let Some(rolled) = after.pop_front() else {
                unreachable!("what is rolled up is at {at}")
            };
            match &rolled.what {
                What::Again { run, left } if *left > 0 => {
                    match run {
                        Run::Keys(keys) => self.queue.extend(
                            keys.iter()
                                .map(|key| Queued::marker(What::Input(Input::Key(*key)), &rolled)),
                        ),
                        Run::Cmd(line) => self
                            .queue
                            .push_back(Queued::marker(What::Repeated(line.to_string()), &rolled)),
                    }
                    let again = What::Again {
                        run: run.clone(),
                        left: left - 1,
                    };
                    self.queue.push_back(Queued::marker(again, &rolled));
                }
                What::Lines {
                    keys,
                    remap,
                    next,
                    last,
                } if next <= last => {
                    self.queue
                        .push_back(Queued::marker(What::Line(*next), &rolled));
                    self.queue
                        .extend(Self::typed_by_normal(keys, *remap, &rolled));
                    let lines = What::Lines {
                        keys: keys.clone(),
                        remap: *remap,
                        next: next + 1,
                        last: *last,
                    };
                    self.queue.push_back(Queued::marker(lines, &rolled));
                }
                _ => {}
            }
            self.queue.append(&mut after);
        }
    }

    /// Puts `inputs` in front of everything that waits, in their order. They
    /// were resolved when they were first typed: no mapping and no
    /// abbreviation applies to them again.
    pub fn replay(&mut self, inputs: impl IntoIterator<Item = Input>) {
        let (executed, normal, scripted) = (self.executed, self.normal, self.scripted);
        self.put_first(inputs.into_iter().map(|input| Queued {
            what: What::Input(input),
            remap: false,
            abbreviate: false,
            replayed: true,
            register: false,
            typed: false,
            depth: 0,
            executed,
            normal,
            scripted,
        }));
    }

    /// Puts the text of a register in front of everything that waits, as
    /// the keys that type it: see [`Typeahead::replay`].
    pub fn replay_register(&mut self, inputs: impl IntoIterator<Item = Input>) {
        let before = self.queue.len();
        self.replay(inputs);
        let added = self.queue.len() - before;
        for queued in self.queue.iter_mut().take(added) {
            queued.register = true;
        }
    }

    /// Whether the input handed out last was part of the text of a register
    /// that `CTRL-R` types.
    pub fn from_register(&self) -> bool {
        self.from_register
    }

    fn put_first(&mut self, first: impl Iterator<Item = Queued>) {
        let waiting = std::mem::take(&mut self.queue);
        self.queue.extend(first);
        self.queue.extend(waiting);
    }

    /// Hands nothing out until `until`. What is typed meanwhile waits,
    /// except `CTRL-C`: it ends the sleep, and what waited before it is
    /// dropped as after any interrupt.
    pub fn sleep(&mut self, until: Instant) {
        self.asleep = Some(until);
    }

    /// Whether the sleep goes on. An interrupt and the time end it.
    fn sleeps(&mut self) -> Option<Instant> {
        let until = self.asleep?;
        let interrupt = self.queue.iter().position(
            |queued| matches!(queued.what, What::Input(Input::Key(key)) if key == CTRL_C),
        );
        if let Some(interrupt) = interrupt {
            self.queue.drain(..=interrupt);
        } else if Instant::now() < until {
            return Some(until);
        }
        self.asleep = None;
        None
    }

    /// Drops what waits, as a failed command does: the rest of a mapping,
    /// of an executed register and of what the engine replays. Keys the
    /// user typed stay. They wait here only for the rest of a mapping that
    /// they turned out not to be, and the Oracle goes on with the keys
    /// typed after one that failed: with the Leader menu defined, the `x` of
    /// `\x` is still `x`.
    ///
    /// A command that fails among the keys of a `:normal` ends those keys
    /// only: what waits after their end stays, the keys for the next line
    /// and whatever ran the `:normal`. So does the place where a `:global`
    /// goes on.
    pub fn clear(&mut self) {
        let end = self
            .queue
            .iter()
            .position(|queued| matches!(queued.what, What::End | What::Resume));
        let after = end.map(|end| self.queue.split_off(end));
        self.queue.retain(|queued| queued.typed);
        self.queue.extend(after.into_iter().flatten());
    }

    /// Drops everything that waits and was not typed.
    pub fn clear_all(&mut self) {
        self.queue.retain(|queued| queued.typed);
    }

    /// How many inputs wait.
    pub fn len(&self) -> usize {
        let inputs = |queued: &Queued| match &queued.what {
            What::Again { run, left } => run.len().saturating_mul(*left),
            What::Lines {
                keys, next, last, ..
            } => (keys.len() + 2).saturating_mul((last + 1).saturating_sub(*next)),
            _ => 1,
        };
        self.queue
            .iter()
            .fold(0, |sum: usize, queued| sum.saturating_add(inputs(queued)))
    }

    /// How many of the keys the user typed were not handed out before the
    /// input that was handed out last: those used up for it, and those
    /// that wait.
    pub fn typed_since_last(&self) -> usize {
        self.typed_for_last
            + self.typed_for_next
            + self.queue.iter().filter(|queued| queued.typed).count()
    }

    /// Whether the input handed out last came from an executed register.
    pub fn executing(&self) -> bool {
        self.executed > 0
    }

    /// How many executed registers and how many `:normal` commands deep the
    /// input handed out last was.
    pub fn depth(&self) -> (usize, usize) {
        (self.executed, self.normal)
    }

    /// Whether what is next was typed by an executed register or a
    /// `:normal` command that began after an input of the depth `depth`.
    pub fn deeper_waits(&self, depth: (usize, usize)) -> bool {
        self.queue
            .front()
            .is_some_and(|queued| queued.executed > depth.0 || queued.normal > depth.1)
    }

    /// Whether the input handed out last came from a `:normal` command.
    pub fn in_normal(&self) -> bool {
        self.normal > 0
    }

    /// Whether the input handed out last came from a mapping or a `:normal`
    /// command.
    pub fn mapped(&self) -> bool {
        self.mapped
    }

    /// Whether a mapping of keys that came from no mapping was used since
    /// this was asked last: the input of another mapping begins.
    pub fn mapping_began(&mut self) -> bool {
        std::mem::take(&mut self.mapping_began)
    }

    /// Whether the input handed out last was scripted: it came from a
    /// mapping or an executed register, or the engine replays it for a
    /// command that did.
    pub fn scripted(&self) -> bool {
        self.scripted
    }

    /// The keys the user typed that wait.
    pub fn typed_waiting(&self) -> impl Iterator<Item = KeyEvent> + '_ {
        self.queue.iter().filter_map(|queued| match queued.what {
            What::Input(Input::Key(key)) if queued.typed => Some(key),
            _ => None,
        })
    }

    pub fn is_empty(&self) -> bool {
        self.queue.is_empty()
    }

    /// Whether the next input is one the engine replays.
    pub fn replay_waits(&self) -> bool {
        self.queue.front().is_some_and(|queued| queued.replayed)
    }

    /// The keys that wait, for the pending-key display.
    pub fn waiting_keys(&self) -> impl Iterator<Item = &KeyEvent> {
        self.queue.iter().filter_map(|queued| match &queued.what {
            What::Input(Input::Key(key)) => Some(key),
            _ => None,
        })
    }

    /// Hands out the next input, after the mappings and abbreviations that
    /// apply under `focus`.
    ///
    /// `timed_out` says that the wait for more keys is over: keys that only
    /// begin a mapping are no longer waited for. `maxmapdepth` is the option.
    pub fn next(
        &mut self,
        editor: &helix_view::Editor,
        focus: &Focus,
        maxmapdepth: usize,
        mut timed_out: bool,
    ) -> Next {
        if self.asleep.is_some() {
            if let Some(until) = self.sleeps() {
                return Next::Asleep(until);
            }
            // the end of the sleep is not the end of the wait for a mapping
            timed_out = false;
        }
        let mappings = &editor.mappings;
        loop {
            // a mapping can begin in a register executed with a count and
            // end where it is executed again
            self.unroll(focus.mode.map_or(1, |mode| mappings.longest_lhs(mode)));
            let Some(front) = self.queue.front() else {
                return Next::Empty;
            };
            let (key, mode) = match (&front.what, focus.mode) {
                (What::Input(Input::Key(key)), Some(mode)) => (*key, mode),
                _ => return self.take(),
            };

            let (remap, abbreviate) = (front.remap, front.abbreviate);
            let (executed, normal, scripted) = (front.executed, front.normal, front.scripted);

            let digit_of_count = focus.count_pending && key.code == KeyCode::Char('0');
            if remap && !digit_of_count {
                // a mapping needs every one of its keys to be mappable
                let max_lhs = mappings.longest_lhs(mode);
                let keys: Vec<KeyEvent> = self
                    .queue
                    .iter()
                    .take(max_lhs)
                    .map_while(|queued| match &queued.what {
                        What::Input(Input::Key(key)) if queued.remap => {
                            Some(super::mapping::mapping_key(*key))
                        }
                        _ => None,
                    })
                    .collect();
                let interrupted = keys.len() < max_lhs && keys.len() < self.queue.len();
                match mappings.find(mode, &keys, std::mem::take(&mut timed_out) || interrupted) {
                    Found::Partial => return Next::Wait,
                    Found::Mapping(mapping) => {
                        let depth = front.depth + 1;
                        self.mapping_began |= front.depth == 0;
                        if depth >= maxmapdepth {
                            self.clear();
                            return Next::Failed("E223: Recursive mapping");
                        }
                        let typed = self.queue.drain(..mapping.lhs.len());
                        self.typed_for_next += typed.filter(|queued| queued.typed).count();
                        // A right-hand side that begins with its left-hand
                        // side is not mapped again at its first key.
                        let begins_with_itself = mapping.rhs.len() >= mapping.lhs.len()
                            && mapping
                                .lhs
                                .iter()
                                .zip(&mapping.rhs)
                                .all(|(key, mapped)| *mapped == Mapped::Key(*key));
                        let remap = !mapping.noremap;
                        self.put_first(mapping.rhs.iter().enumerate().map(|(index, mapped)| {
                            let remap = remap && !(index == 0 && begins_with_itself);
                            Queued {
                                what: match mapped {
                                    Mapped::Key(key) => What::Input(Input::Key(*key)),
                                    Mapped::Cmd(line) => What::Cmd(line.clone()),
                                },
                                remap,
                                // no remapping implies no abbreviation
                                abbreviate: abbreviate
                                    && (remap || *mapped == Mapped::Key(CTRL_RSB)),
                                replayed: false,
                                register: false,
                                typed: false,
                                depth,
                                executed,
                                normal,
                                scripted: true,
                            }
                        }));
                        continue;
                    }
                    Found::None => {}
                }
            }

            if !matches!(mode, MapMode::Insert | MapMode::Cmdline) {
                return self.take();
            }
            let expansion = focus
                .before
                .as_deref()
                .filter(|_| abbreviate && (remap || key == CTRL_RSB))
                .and_then(|before| {
                    abbrev::expansion(mappings, mode, key, before, &abbrev::keyword_option(editor))
                });
            if let Some(expansion) = expansion {
                let trigger = self.queue.pop_front().filter(|_| key != CTRL_RSB);
                self.expand(
                    &expansion,
                    trigger.map(|trigger| trigger.what),
                    (executed, normal, scripted),
                );
                continue;
            }
            if key == CTRL_RSB && mode == MapMode::Cmdline {
                // In Insert mode the key also interrupts a batch of typed text.
                self.queue.pop_front();
                continue;
            }
            return self.take();
        }
    }

    /// Puts the keys that expand an abbreviation first: the abbreviation is
    /// rubbed out, its right-hand side typed, and then what ended it.
    /// `executed`, `normal` and `scripted` are those of the input that ended
    /// it.
    fn expand(
        &mut self,
        expansion: &abbrev::Expansion,
        trigger: impl IntoIterator<Item = What>,
        (executed, normal, scripted): (usize, usize, bool),
    ) {
        let rubout = KeyEvent {
            code: KeyCode::Char('h'),
            modifiers: KeyModifiers::CONTROL,
        };
        let resolved = |what| Queued {
            what,
            remap: false,
            abbreviate: false,
            replayed: false,
            register: false,
            typed: false,
            depth: 0,
            executed,
            normal,
            scripted,
        };
        let remap = !expansion.abbreviation.noremap;
        let typed: Vec<Queued> = std::iter::repeat_n(rubout, expansion.delete)
            .map(|key| resolved(What::Input(Input::Key(key))))
            .chain(expansion.abbreviation.rhs.iter().map(|mapped| Queued {
                remap,
                ..resolved(match mapped {
                    Mapped::Key(key) => What::Input(Input::Key(*key)),
                    Mapped::Cmd(line) => What::Cmd(line.clone()),
                })
            }))
            .chain(trigger.into_iter().map(resolved))
            .collect();
        self.put_first(typed.into_iter());
    }

    /// The character `c` is typed in Insert mode after `before`, by other
    /// means than its key: as a digraph. If it ends an abbreviation there,
    /// the keys that expand it are put first, with `c` as text after them.
    /// Returns whether it did.
    pub fn expand_before(&mut self, editor: &helix_view::Editor, before: &str, c: char) -> bool {
        let key = KeyEvent {
            code: KeyCode::Char(c),
            modifiers: KeyModifiers::NONE,
        };
        let option = abbrev::keyword_option(editor);
        let Some(expansion) =
            abbrev::expansion(&editor.mappings, MapMode::Insert, key, before, &option)
        else {
            return false;
        };
        // the Oracle types a character of Latin-1 after `CTRL-V` then
        let literally = ('\u{80}'..='\u{ff}')
            .contains(&c)
            .then_some(Input::Key(KeyEvent {
                code: KeyCode::Char('v'),
                modifiers: KeyModifiers::CONTROL,
            }));
        let typed = literally.into_iter().chain([Input::Text(c)]);
        self.expand(
            &expansion,
            typed.map(What::Input),
            (self.executed, self.normal, self.scripted),
        );
        true
    }

    /// Whether the input handed out last was one the engine replays, and
    /// not a key that was typed, mapped or executed.
    pub fn replaying(&self) -> bool {
        self.replaying
    }

    /// Hands out the input at the front as it is.
    fn take(&mut self) -> Next {
        self.unroll(1);
        self.replaying = self.queue.front().is_some_and(|queued| queued.replayed);
        self.from_register = self.queue.front().is_some_and(|queued| queued.register);
        if let Some(front) = self.queue.front() {
            self.executed = front.executed;
            self.normal = front.normal;
            self.scripted = front.scripted;
            self.mapped = front.depth > 0 || front.normal > 0;
            self.typed_for_last =
                std::mem::take(&mut self.typed_for_next) + usize::from(front.typed);
        }
        match self.queue.pop_front() {
            Some(Queued {
                what: What::Input(input),
                ..
            }) => Next::Input(input),
            Some(Queued {
                what: What::Cmd(line),
                ..
            }) => Next::Cmd(line),
            Some(Queued {
                what: What::Repeated(line),
                ..
            }) => Next::Again(line),
            Some(Queued {
                what: What::Line(line),
                ..
            }) => Next::Line(line),
            Some(Queued {
                what: What::End, ..
            }) => Next::End,
            Some(Queued {
                what: What::Resume, ..
            }) => Next::Resume,
            Some(Queued {
                what: What::Again { .. } | What::Lines { .. },
                ..
            })
            | None => Next::Empty,
        }
    }
}
