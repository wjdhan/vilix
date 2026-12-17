use crate::{ChangeSet, Rope, Selection, Transaction};
use regex::Regex;
use std::collections::BTreeMap;
use std::sync::LazyLock;
use std::time::{Duration, Instant};

#[derive(Debug, Clone)]
pub struct State {
    pub doc: Rope,
    pub selection: Selection,
}

/// Stores the history of changes to a buffer.
///
/// Currently the history is represented as a vector of revisions. The vector
/// always has at least one element: the empty root revision. Each revision
/// with the exception of the root has a parent revision, a [Transaction]
/// that can be applied to its parent to transition from the parent to itself,
/// and an inversion of that transaction to transition from the parent to its
/// latest child.
///
/// When using `u` to undo a change, an inverse of the stored transaction will
/// be applied which will transition the buffer to the parent state.
///
/// Each revision with the exception of the last in the vector also has a
/// last child revision. When using `U` to redo a change, the last child transaction
/// will be applied to the current state of the buffer.
///
/// The current revision is the one currently displayed in the buffer.
///
/// Committing a new revision to the history will update the last child of the
/// current revision, and push a new revision to the end of the vector.
///
/// Revisions are committed with a timestamp. :earlier and :later can be used
/// to jump to the closest revision to a moment in time relative to the timestamp
/// of the current revision plus (:later) or minus (:earlier) the duration
/// given to the command. If a single integer is given, the editor will instead
/// jump the given number of revisions in the vector.
///
/// Limitations:
///  * Changes in selections currently don't commit history changes. The selection
///    will only be updated to the state after a committed buffer change.
///  * The vector of history revisions is currently unbounded. This might
///    cause the memory consumption to grow significantly large during long
///    editing sessions.
///  * Because delete transactions currently don't store the text that they
///    delete, we also store an inversion of the transaction.
///
/// Using time to navigate the history: <https://github.com/helix-editor/helix/pull/194>
#[derive(Debug)]
pub struct History {
    revisions: Vec<Revision>,
    current: usize,
    /// The oldest revision an undo still reaches: what is older was given
    /// up to keep no more undo steps than `undolevels` allows.
    floor: usize,
    /// Vim change number -> stable revision ID. Forgetting a change can
    /// release its number; its ID (also used for marks and writes) is never reused.
    kept: BTreeMap<usize, usize>,
    last_number: usize,
    /// The last walk through the history was an undo. Where `undolevels`
    /// is not positive, the next `u` then is a redo.
    undone_last: bool,
}

/// A single point in history. See [History] for more information.
#[derive(Debug, Clone)]
struct Revision {
    number: usize,
    parent: usize,
    /// Surviving branches, least recently followed first. Redo uses the last.
    children: Vec<usize>,
    transaction: Transaction,
    // We need an inversion for undos because delete transactions don't store
    // the deleted text.
    inversion: Transaction,
    timestamp: Instant,
}

impl Default for History {
    fn default() -> Self {
        // Add a dummy root revision with empty transaction
        Self {
            revisions: vec![Revision {
                number: 0,
                parent: 0,
                children: Vec::new(),
                transaction: Transaction::from(ChangeSet::new("".into())),
                inversion: Transaction::from(ChangeSet::new("".into())),
                timestamp: Instant::now(),
            }],
            current: 0,
            floor: 0,
            kept: BTreeMap::new(),
            last_number: 0,
            undone_last: false,
        }
    }
}

/// One step of a walk through the history.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Step {
    Undo,
    Redo,
}

impl History {
    /// The newest reachable revision (the floor if there is no change left).
    pub fn newest_revision(&self) -> usize {
        self.kept.last_key_value().map_or(self.floor, |(_, &id)| id)
    }

    /// Translate a number from `:undo {N}` into a stable revision ID.
    pub fn numbered_revision(&self, number: usize) -> Option<usize> {
        if number == 0 {
            Some(self.floor)
        } else {
            self.kept.get(&number).copied()
        }
    }

    fn reachable(&self, id: usize) -> bool {
        id == self.floor
            || self
                .revisions
                .get(id)
                .is_some_and(|r| self.kept.get(&r.number) == Some(&id))
    }

    /// Whether an undo has a revision to go back to.
    pub fn can_undo(&self) -> bool {
        self.current != self.floor
    }

    /// Whether the last walk through the history was an undo.
    pub fn undone_last(&self) -> bool {
        self.undone_last
    }

    /// Keeps no more undo steps than `undolevels` allows, counted back
    /// from the current revision: `levels + 1` of them, and none where
    /// `levels` is negative.
    pub fn limit(&mut self, levels: i64) {
        let kept = usize::try_from(levels.saturating_add(1)).unwrap_or(0);
        while self.kept.len() > kept {
            // At the oldest fork discard an alternate branch as a whole,
            // not individual changes interleaved by revision number.
            let roots = &self.revisions[self.floor].children;
            let first = roots[0];
            if roots.len() > 1 {
                self.remove_branch(first);
            } else {
                self.revisions[self.floor].children.clear();
                self.kept.remove(&self.revisions[first].number);
                self.floor = first;
            }
        }
    }

    /// The step that leads from the current revision towards `revision`,
    /// if there is one to take: an undo up to their common ancestor, then
    /// redos, which this makes follow the branch of `revision`. Revision 0
    /// stands for all that can be undone on the current branch.
    pub fn step_towards(&mut self, revision: usize) -> Option<Step> {
        let revision = if revision == 0 { self.floor } else { revision };
        if revision == self.current || !self.reachable(revision) {
            return None;
        }
        let mut below = revision;
        while self.revisions[below].parent > self.current {
            below = self.revisions[below].parent;
        }
        if below > self.current && self.revisions[below].parent == self.current {
            self.prefer_child(below);
            Some(Step::Redo)
        } else {
            self.can_undo().then_some(Step::Undo)
        }
    }

    /// Whether `revision` is the current revision or one it came from.
    pub fn is_ancestor(&self, revision: usize) -> bool {
        let mut up = self.current;
        while up > revision {
            up = self.revisions[up].parent;
        }
        up == revision
    }

    /// The changes that undo the revision `revision`, or that redo it.
    pub fn changes_of(&self, revision: usize, undo: bool) -> Option<&ChangeSet> {
        let revision = self.revisions.get(revision)?;
        Some(if undo {
            revision.inversion.changes()
        } else {
            revision.transaction.changes()
        })
    }

    /// Removes a branch including every fork below it. The parent can
    /// still redo down a surviving sibling.
    fn remove_branch(&mut self, root: usize) {
        let parent = self.revisions[root].parent;
        self.revisions[parent]
            .children
            .retain(|&child| child != root);
        let mut pending = vec![root];
        while let Some(revision) = pending.pop() {
            self.kept.remove(&self.revisions[revision].number);
            pending.append(&mut self.revisions[revision].children);
        }
    }

    fn prefer_child(&mut self, child: usize) {
        let parent = self.revisions[child].parent;
        let branches = &mut self.revisions[parent].children;
        if branches.last() != Some(&child) {
            branches.retain(|&r| r != child);
            branches.push(child);
        }
    }

    pub fn can_redo(&self) -> bool {
        !self.revisions[self.current].children.is_empty()
    }

    /// Forget the branch just undone. Only removing the single last
    /// numbered change releases its number for reuse.
    pub fn forget_newer(&mut self) {
        if let Some(&child) = self.revisions[self.current].children.last() {
            self.remove_branch(child);
            if self.revisions[child].number == self.last_number {
                self.last_number -= 1;
            }
        }
    }

    /// Closest surviving change in the requested direction. A missing
    /// number on an earlier walk selects the state *before* that change.
    pub fn relative_revision(&self, count: usize, earlier: bool) -> usize {
        let current = if self.current == self.floor {
            0
        } else {
            self.revisions[self.current].number
        };
        let target = if earlier {
            current.saturating_sub(count)
        } else {
            current.saturating_add(count)
        };
        if let Some(id) = self.numbered_revision(target) {
            return id;
        }
        if earlier {
            self.kept
                .range(..=current)
                .min_by_key(|(&number, _)| number.abs_diff(target))
                .map_or(self.floor, |(_, &id)| self.revisions[id].parent)
        } else {
            self.kept
                .range(current.saturating_add(1)..)
                .min_by_key(|(&number, _)| number.abs_diff(target))
                .map_or(self.current, |(_, &id)| id)
        }
    }

    /// The revision that was current `duration` before the current one
    /// was made, or after it.
    pub fn revision_at(&self, duration: Duration, earlier: bool) -> usize {
        let now = self.revisions[self.current].timestamp;
        let instant = if earlier {
            now.checked_sub(duration)
        } else {
            now.checked_add(duration)
        };
        match instant {
            Some(instant) => self.revision_near(instant),
            None if earlier => 0,
            None => self.newest_revision(),
        }
    }

    pub fn commit_revision(&mut self, transaction: &Transaction, original: &State) {
        self.commit_revision_at_timestamp(transaction, original, Instant::now());
    }

    pub fn commit_revision_at_timestamp(
        &mut self,
        transaction: &Transaction,
        original: &State,
        timestamp: Instant,
    ) {
        let inversion = transaction
            .invert(&original.doc)
            // Store the current cursor position
            .with_selection(original.selection.clone());

        let new_current = self.revisions.len();
        self.revisions[self.current].children.push(new_current);
        self.last_number += 1;
        self.revisions.push(Revision {
            number: self.last_number,
            parent: self.current,
            children: Vec::new(),
            transaction: transaction.clone(),
            inversion,
            timestamp,
        });
        self.kept.insert(self.last_number, new_current);
        self.current = new_current;
        self.undone_last = false;
    }

    #[inline]
    pub fn current_revision(&self) -> usize {
        self.current
    }

    #[inline]
    pub const fn at_root(&self) -> bool {
        self.current == 0
    }

    /// Returns the changes since the given revision composed into a transaction.
    /// Returns None if there are no changes between the current and given revisions.
    pub fn changes_since(&self, revision: usize) -> Option<Transaction> {
        let lca = self.lowest_common_ancestor(revision, self.current);
        let up = self.path_up(revision, lca);
        let down = self.path_up(self.current, lca);
        let up_txns = up
            .iter()
            .rev()
            .map(|&n| self.revisions[n].inversion.clone());
        let down_txns = down.iter().map(|&n| self.revisions[n].transaction.clone());

        down_txns.chain(up_txns).reduce(|acc, tx| tx.compose(acc))
    }

    /// Undo the last edit.
    pub fn undo(&mut self) -> Option<&Transaction> {
        if !self.can_undo() {
            return None;
        }

        self.undone_last = true;
        let previous = self.current;
        self.current = self.revisions[previous].parent;
        self.prefer_child(previous);
        Some(&self.revisions[previous].inversion)
    }

    /// Redo the last edit.
    pub fn redo(&mut self) -> Option<&Transaction> {
        let current_revision = &self.revisions[self.current];
        let &last_child = current_revision.children.last()?;
        self.current = last_child;
        self.undone_last = false;

        Some(&self.revisions[last_child].transaction)
    }

    fn lowest_common_ancestor(&self, mut a: usize, mut b: usize) -> usize {
        use std::collections::HashSet;
        let mut a_path_set = HashSet::new();
        let mut b_path_set = HashSet::new();
        loop {
            a_path_set.insert(a);
            b_path_set.insert(b);
            if a_path_set.contains(&b) {
                return b;
            }
            if b_path_set.contains(&a) {
                return a;
            }
            a = self.revisions[a].parent; // Relies on the parent of 0 being 0.
            b = self.revisions[b].parent; // Same as above.
        }
    }

    /// List of nodes on the way from `n` to 'a`. Doesn't include `a`.
    /// Includes `n` unless `a == n`. `a` must be an ancestor of `n`.
    fn path_up(&self, mut n: usize, a: usize) -> Vec<usize> {
        let mut path = Vec::new();
        while n != a {
            path.push(n);
            n = self.revisions[n].parent;
        }
        path
    }

    /// Create a [`Transaction`] that will jump to a specific revision in the history.
    fn jump_to(&mut self, to: usize) -> Vec<Transaction> {
        let to = to.max(self.floor);
        if !self.reachable(to) {
            return Vec::new();
        }
        let lca = self.lowest_common_ancestor(self.current, to);
        let up = self.path_up(self.current, lca);
        let down = self.path_up(to, lca);
        for &child in up.iter().chain(down.iter().rev()) {
            self.prefer_child(child);
        }
        self.current = to;
        let up_txns = up.iter().map(|&n| self.revisions[n].inversion.clone());
        let down_txns = down
            .iter()
            .rev()
            .map(|&n| self.revisions[n].transaction.clone());
        up_txns.chain(down_txns).collect()
    }

    /// Creates a [`Transaction`] that will undo `delta` revisions.
    fn jump_backward(&mut self, delta: usize) -> Vec<Transaction> {
        self.jump_to(self.current.saturating_sub(delta))
    }

    /// Creates a [`Transaction`] that will redo `delta` revisions.
    fn jump_forward(&mut self, delta: usize) -> Vec<Transaction> {
        self.jump_to(
            self.current
                .saturating_add(delta)
                .min(self.revisions.len() - 1),
        )
    }

    /// Helper for a binary search case below.
    fn revision_closer_to_instant(&self, i: usize, instant: Instant) -> usize {
        let dur_im1 = instant.duration_since(self.revisions[i - 1].timestamp);
        let dur_i = self.revisions[i].timestamp.duration_since(instant);
        use std::cmp::Ordering::*;
        match dur_im1.cmp(&dur_i) {
            Less => i - 1,
            Equal | Greater => i,
        }
    }

    /// Creates a [`Transaction`] that will match a revision created at around
    /// `instant`.
    fn jump_instant(&mut self, instant: Instant) -> Vec<Transaction> {
        let revision = self.revision_near(instant);
        self.jump_to(revision)
    }

    /// The revision made closest to `instant`.
    fn revision_near(&self, instant: Instant) -> usize {
        let search_result = self
            .revisions
            .binary_search_by(|rev| rev.timestamp.cmp(&instant));
        match search_result {
            Ok(revision) => revision,
            Err(insert_point) => match insert_point {
                0 => 0,
                n if n == self.revisions.len() => n - 1,
                i => self.revision_closer_to_instant(i, instant),
            },
        }
    }

    /// Creates a [`Transaction`] that will match a revision created `duration` ago
    /// from the timestamp of current revision.
    fn jump_duration_backward(&mut self, duration: Duration) -> Vec<Transaction> {
        match self.revisions[self.current].timestamp.checked_sub(duration) {
            Some(instant) => self.jump_instant(instant),
            None => self.jump_to(0),
        }
    }

    /// Creates a [`Transaction`] that will match a revision created `duration` in
    /// the future from the timestamp of the current revision.
    fn jump_duration_forward(&mut self, duration: Duration) -> Vec<Transaction> {
        match self.revisions[self.current].timestamp.checked_add(duration) {
            Some(instant) => self.jump_instant(instant),
            None => self.jump_to(self.revisions.len() - 1),
        }
    }

    /// Creates an undo [`Transaction`].
    pub fn earlier(&mut self, uk: UndoKind) -> Vec<Transaction> {
        use UndoKind::*;
        match uk {
            Steps(n) => self.jump_backward(n),
            TimePeriod(d) => self.jump_duration_backward(d),
        }
    }

    /// Creates a redo [`Transaction`].
    pub fn later(&mut self, uk: UndoKind) -> Vec<Transaction> {
        use UndoKind::*;
        match uk {
            Steps(n) => self.jump_forward(n),
            TimePeriod(d) => self.jump_duration_forward(d),
        }
    }
}

/// Whether to undo by a number of edits or a duration of time.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum UndoKind {
    Steps(usize),
    TimePeriod(std::time::Duration),
}

/// A subset of systemd.time time span syntax units.
const TIME_UNITS: &[(&[&str], &str, u64)] = &[
    (&["seconds", "second", "sec", "s"], "seconds", 1),
    (&["minutes", "minute", "min", "m"], "minutes", 60),
    (&["hours", "hour", "hr", "h"], "hours", 60 * 60),
    (&["days", "day", "d"], "days", 24 * 60 * 60),
];

/// Checks if the duration input can be turned into a valid duration. It must be a
/// positive integer and denote the [unit of time.](`TIME_UNITS`)
/// Examples of valid durations:
///  * `5 sec`
///  * `5 min`
///  * `5 hr`
///  * `5 days`
static DURATION_VALIDATION_REGEX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(?:\d+\s*[a-z]+\s*)+$").unwrap());

/// Captures both the number and unit as separate capture groups.
static NUMBER_UNIT_REGEX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(\d+)\s*([a-z]+)").unwrap());

/// Parse a string (e.g. "5 sec") and try to convert it into a [`Duration`].
fn parse_human_duration(s: &str) -> Result<Duration, String> {
    if !DURATION_VALIDATION_REGEX.is_match(s) {
        return Err("duration should be composed \
        of positive integers followed by time units"
            .to_string());
    }

    let mut specified = [false; TIME_UNITS.len()];
    let mut seconds = 0u64;
    for cap in NUMBER_UNIT_REGEX.captures_iter(s) {
        let (n, unit_str) = (&cap[1], &cap[2]);

        let n: u64 = n.parse().map_err(|_| format!("integer too large: {}", n))?;

        let time_unit = TIME_UNITS
            .iter()
            .enumerate()
            .find(|(_, (forms, _, _))| forms.iter().any(|f| f == &unit_str));

        if let Some((i, (_, unit, mul))) = time_unit {
            if specified[i] {
                return Err(format!("{} specified more than once", unit));
            }
            specified[i] = true;

            let new_seconds = n.checked_mul(*mul).and_then(|s| seconds.checked_add(s));
            match new_seconds {
                Some(ns) => seconds = ns,
                None => return Err("duration too large".to_string()),
            }
        } else {
            return Err(format!("incorrect time unit: {}", unit_str));
        }
    }

    Ok(Duration::from_secs(seconds))
}

impl std::str::FromStr for UndoKind {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let s = s.trim();
        if s.is_empty() {
            Ok(Self::Steps(1usize))
        } else if let Ok(n) = s.parse::<usize>() {
            Ok(UndoKind::Steps(n))
        } else {
            Ok(Self::TimePeriod(parse_human_duration(s)?))
        }
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::Selection;

    #[test]
    fn test_undo_redo() {
        let mut history = History::default();
        let doc = Rope::from("hello");
        let mut state = State {
            doc,
            selection: Selection::point(0),
        };

        let transaction1 =
            Transaction::change(&state.doc, vec![(5, 5, Some(" world!".into()))].into_iter());

        // Need to commit before applying!
        history.commit_revision(&transaction1, &state);
        transaction1.apply(&mut state.doc);
        assert_eq!("hello world!", state.doc);

        // ---

        let transaction2 =
            Transaction::change(&state.doc, vec![(6, 11, Some("世界".into()))].into_iter());

        // Need to commit before applying!
        history.commit_revision(&transaction2, &state);
        transaction2.apply(&mut state.doc);
        assert_eq!("hello 世界!", state.doc);

        // ---
        fn undo(history: &mut History, state: &mut State) {
            if let Some(transaction) = history.undo() {
                transaction.apply(&mut state.doc);
            }
        }
        fn redo(history: &mut History, state: &mut State) {
            if let Some(transaction) = history.redo() {
                transaction.apply(&mut state.doc);
            }
        }

        undo(&mut history, &mut state);
        assert_eq!("hello world!", state.doc);
        redo(&mut history, &mut state);
        assert_eq!("hello 世界!", state.doc);
        undo(&mut history, &mut state);
        undo(&mut history, &mut state);
        assert_eq!("hello", state.doc);

        // undo at root is a no-op
        undo(&mut history, &mut state);
        assert_eq!("hello", state.doc);
    }

    #[test]
    fn test_earlier_later() {
        let mut history = History::default();
        let doc = Rope::from("a\n");
        let mut state = State {
            doc,
            selection: Selection::point(0),
        };

        fn undo(history: &mut History, state: &mut State) {
            if let Some(transaction) = history.undo() {
                transaction.apply(&mut state.doc);
            }
        }

        fn earlier(history: &mut History, state: &mut State, uk: UndoKind) {
            let txns = history.earlier(uk);
            for txn in txns {
                txn.apply(&mut state.doc);
            }
        }

        fn later(history: &mut History, state: &mut State, uk: UndoKind) {
            let txns = history.later(uk);
            for txn in txns {
                txn.apply(&mut state.doc);
            }
        }

        fn commit_change(
            history: &mut History,
            state: &mut State,
            change: crate::transaction::Change,
            instant: Instant,
        ) {
            let txn = Transaction::change(&state.doc, vec![change].into_iter());
            history.commit_revision_at_timestamp(&txn, state, instant);
            txn.apply(&mut state.doc);
        }

        let t0 = Instant::now();
        let t = |n| t0.checked_add(Duration::from_secs(n)).unwrap();

        commit_change(&mut history, &mut state, (1, 1, Some(" b".into())), t(0));
        assert_eq!("a b\n", state.doc);

        commit_change(&mut history, &mut state, (3, 3, Some(" c".into())), t(10));
        assert_eq!("a b c\n", state.doc);

        commit_change(&mut history, &mut state, (5, 5, Some(" d".into())), t(20));
        assert_eq!("a b c d\n", state.doc);

        undo(&mut history, &mut state);
        assert_eq!("a b c\n", state.doc);

        commit_change(&mut history, &mut state, (5, 5, Some(" e".into())), t(30));
        assert_eq!("a b c e\n", state.doc);

        undo(&mut history, &mut state);
        undo(&mut history, &mut state);
        assert_eq!("a b\n", state.doc);

        commit_change(&mut history, &mut state, (1, 3, None), t(40));
        assert_eq!("a\n", state.doc);

        commit_change(&mut history, &mut state, (1, 1, Some(" f".into())), t(50));
        assert_eq!("a f\n", state.doc);

        use UndoKind::*;

        earlier(&mut history, &mut state, Steps(3));
        assert_eq!("a b c d\n", state.doc);

        later(&mut history, &mut state, TimePeriod(Duration::new(20, 0)));
        assert_eq!("a\n", state.doc);

        earlier(&mut history, &mut state, TimePeriod(Duration::new(19, 0)));
        assert_eq!("a b c d\n", state.doc);

        earlier(
            &mut history,
            &mut state,
            TimePeriod(Duration::new(10000, 0)),
        );
        assert_eq!("a\n", state.doc);

        later(&mut history, &mut state, Steps(50));
        assert_eq!("a f\n", state.doc);

        earlier(&mut history, &mut state, Steps(4));
        assert_eq!("a b c\n", state.doc);

        later(&mut history, &mut state, TimePeriod(Duration::new(1, 0)));
        assert_eq!("a b c\n", state.doc);

        later(&mut history, &mut state, TimePeriod(Duration::new(5, 0)));
        assert_eq!("a b c d\n", state.doc);

        later(&mut history, &mut state, TimePeriod(Duration::new(6, 0)));
        assert_eq!("a b c e\n", state.doc);

        later(&mut history, &mut state, Steps(1));
        assert_eq!("a\n", state.doc);
    }

    #[test]
    fn test_parse_undo_kind() {
        use UndoKind::*;

        // Default is one step.
        assert_eq!("".parse(), Ok(Steps(1)));

        // An integer means the number of steps.
        assert_eq!("1".parse(), Ok(Steps(1)));
        assert_eq!("  16 ".parse(), Ok(Steps(16)));

        // Duration has a strict format.
        let validation_err = Err("duration should be composed \
         of positive integers followed by time units"
            .to_string());
        assert_eq!("  16 33".parse::<UndoKind>(), validation_err);
        assert_eq!("  seconds 22  ".parse::<UndoKind>(), validation_err);
        assert_eq!("  -4 m".parse::<UndoKind>(), validation_err);
        assert_eq!("5s 3".parse::<UndoKind>(), validation_err);

        // Units are u64.
        assert_eq!(
            "18446744073709551616minutes".parse::<UndoKind>(),
            Err("integer too large: 18446744073709551616".to_string())
        );

        // Units are validated.
        assert_eq!(
            "1 millennium".parse::<UndoKind>(),
            Err("incorrect time unit: millennium".to_string())
        );

        // Units can't be specified twice.
        assert_eq!(
            "2 seconds 6s".parse::<UndoKind>(),
            Err("seconds specified more than once".to_string())
        );

        // Various formats are correctly handled.
        assert_eq!(
            "4s".parse::<UndoKind>(),
            Ok(TimePeriod(Duration::from_secs(4)))
        );
        assert_eq!(
            "2m".parse::<UndoKind>(),
            Ok(TimePeriod(Duration::from_secs(120)))
        );
        assert_eq!(
            "5h".parse::<UndoKind>(),
            Ok(TimePeriod(Duration::from_secs(5 * 60 * 60)))
        );
        assert_eq!(
            "3d".parse::<UndoKind>(),
            Ok(TimePeriod(Duration::from_secs(3 * 24 * 60 * 60)))
        );
        assert_eq!(
            "1m30s".parse::<UndoKind>(),
            Ok(TimePeriod(Duration::from_secs(90)))
        );
        assert_eq!(
            "1m 20 seconds".parse::<UndoKind>(),
            Ok(TimePeriod(Duration::from_secs(80)))
        );
        assert_eq!(
            "  2 minute 1day".parse::<UndoKind>(),
            Ok(TimePeriod(Duration::from_secs(24 * 60 * 60 + 2 * 60)))
        );
        assert_eq!(
            "3 d 2hour 5 minutes 30sec".parse::<UndoKind>(),
            Ok(TimePeriod(Duration::from_secs(
                3 * 24 * 60 * 60 + 2 * 60 * 60 + 5 * 60 + 30
            )))
        );

        // Sum overflow is handled.
        assert_eq!(
            "18446744073709551615minutes".parse::<UndoKind>(),
            Err("duration too large".to_string())
        );
        assert_eq!(
            "1 minute 18446744073709551615 seconds".parse::<UndoKind>(),
            Err("duration too large".to_string())
        );
    }

    #[test]
    fn redo_after_earlier_restores_the_undone_branch() {
        let mut history = History::default();
        let mut state = State {
            doc: Rope::from("a"),
            selection: Selection::point(0),
        };
        fn append(history: &mut History, state: &mut State, text: &str) {
            let end = state.doc.len_chars();
            let txn = Transaction::change(&state.doc, [(end, end, Some(text.into()))].into_iter());
            history.commit_revision(&txn, state);
            txn.apply(&mut state.doc);
        }
        fn apply(state: &mut State, txn: Option<&Transaction>) {
            txn.unwrap().apply(&mut state.doc);
        }

        append(&mut history, &mut state, "b");
        append(&mut history, &mut state, "c");
        apply(&mut state, history.undo());
        append(&mut history, &mut state, "d");
        for txn in history.earlier(UndoKind::Steps(1)) {
            txn.apply(&mut state.doc);
        }
        assert_eq!(state.doc, "abc");

        apply(&mut state, history.undo());
        apply(&mut state, history.redo());
        assert_eq!(state.doc, "abc");
    }
}
