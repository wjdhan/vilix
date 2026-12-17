//! The histories of the command line: the Ex lines and the search lines
//! that were entered, each in a table of its own.

/// How many lines a history keeps: the Oracle's default of `history`.
const LIMIT: usize = 10000;

/// One line of a history.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// The number `:history` lists the line under. It is given once and
    /// never again, whatever happens to the lines before it.
    pub index: usize,
    pub line: String,
    /// When the line was entered ([`crate::stamp::now`]).
    pub time: u64,
}

/// The lines entered on one kind of command line, oldest first.
#[derive(Debug, Default)]
pub struct History {
    entries: Vec<Entry>,
    /// The number of the line added last.
    last: usize,
    /// Set while one command runs: the number of the last line that was
    /// there when it began. Of the lines the command adds only the last
    /// one stays.
    group: Option<usize>,
}

impl History {
    /// Takes `line` as the newest one. A line that is there already moves:
    /// no line is in a history twice. An empty line is not kept.
    pub fn add(&mut self, line: &str) {
        self.add_at(line, crate::stamp::now());
    }

    /// As [`History::add`], for a line that was entered at `time`.
    pub fn add_at(&mut self, line: &str, time: u64) {
        if line.is_empty() {
            return;
        }
        // the line the running command added before gives its place up
        if let Some(began) = self.group {
            if self.entries.last().is_some_and(|entry| entry.index > began) {
                self.entries.pop();
                self.last -= 1;
            }
        }
        self.entries.retain(|entry| entry.line != line);
        self.last += 1;
        self.entries.push(Entry {
            index: self.last,
            line: line.to_string(),
            time,
        });
        if self.entries.len() > LIMIT {
            self.entries.remove(0);
        }
    }

    /// A history of `lines`, oldest first, as if they were entered one
    /// after the other.
    pub fn of_lines<'a>(lines: impl IntoIterator<Item = (&'a str, u64)>) -> Self {
        let mut history = History::default();
        for (line, time) in lines {
            history.add_at(line, time);
        }
        history
    }

    /// The lines, oldest first.
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// A command begins: of the lines added until [`History::end_group`]
    /// only the last one stays.
    /// Returns whether it began here: a command that runs in another one
    /// is part of that one, which ends the group.
    pub fn begin_group(&mut self) -> bool {
        if self.group.is_some() {
            return false;
        }
        self.group = Some(self.last);
        true
    }

    pub fn end_group(&mut self) {
        self.group = None;
    }
}

/// Which history a command line has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// The Ex lines, typed after `:`.
    Command,
    /// The search lines, typed after `/` and `?`.
    Search,
}

/// The histories of the command line.
#[derive(Debug, Default)]
pub struct Histories {
    pub command: History,
    pub search: History,
}

impl Histories {
    pub fn of(&self, kind: Kind) -> &History {
        match kind {
            Kind::Command => &self.command,
            Kind::Search => &self.search,
        }
    }

    pub fn of_mut(&mut self, kind: Kind) -> &mut History {
        match kind {
            Kind::Command => &mut self.command,
            Kind::Search => &mut self.search,
        }
    }
}

/// The cmdline window that is open: a window on a buffer of the lines of
/// a history, at the bottom of the layout.
#[derive(Debug)]
pub struct Window {
    /// `:`, `/` or `?`: the command line the lines are for.
    pub kind: char,
    /// An Ex command requested the equivalent of leaving with CTRL-C.
    pub return_to_prompt: bool,
    pub view: crate::ViewId,
    pub doc: crate::DocumentId,
    /// The layout as it was before the window opened.
    pub(crate) saved: crate::tree::Saved,
    /// What every other window showed then.
    pub(crate) offsets: Vec<(crate::ViewId, crate::DocumentId, crate::view::ViewPosition)>,
}

impl Window {
    /// The history the lines of the window are of.
    pub fn history(&self) -> Kind {
        history_of(self.kind)
    }
}

/// The history of the command line that begins with `kind`.
pub fn history_of(kind: char) -> Kind {
    if kind == ':' {
        Kind::Command
    } else {
        Kind::Search
    }
}

/// What the commands that would leave the cmdline window say.
pub const E11: &str = "E11: Invalid in command-line window; <CR> executes, CTRL-C quits";

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(history: &History) -> Vec<(usize, &str)> {
        history
            .entries()
            .iter()
            .map(|entry| (entry.index, entry.line.as_str()))
            .collect()
    }

    #[test]
    fn a_line_entered_again_moves_to_the_end_under_a_new_number() {
        let mut history = History::default();
        for line in ["echo 1", "echo 2", "echo 3", "echo 1", ""] {
            history.add(line);
        }
        assert_eq!(
            lines(&history),
            [(2, "echo 2"), (3, "echo 3"), (4, "echo 1")]
        );
    }

    #[test]
    fn of_the_lines_one_command_adds_the_last_one_stays() {
        let mut history = History::default();
        history.add("fi");
        assert!(history.begin_group());
        assert!(!history.begin_group());
        history.add("six");
        history.add("XX");
        history.end_group();
        history.add("two");
        assert_eq!(lines(&history), [(1, "fi"), (2, "XX"), (3, "two")]);
    }
}
