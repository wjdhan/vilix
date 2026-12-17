//! The folds a window has on a buffer.
//!
//! A fold is a run of lines that can be closed: a closed fold is displayed
//! as one line. Folds nest. Lines count from 0.

use helix_core::{line_ending::line_end_char_index, text_annotations::FoldedLines, RopeSlice};

/// Whether a fold is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    /// Opened by a command.
    Open,
    /// Closed by a command, or made by one.
    Closed,
    /// As the option `foldlevel` says: closed if it is in as many folds
    /// as the option says, or in more.
    Level,
}

/// A run of lines, and the folds inside it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Fold {
    first: usize,
    last: usize,
    state: State,
    /// This fold kept its displayed size when a move or an exchange cut
    /// it to one line, so `foldminlines` does not hide it.
    cut: bool,
    /// Displayed closed since this fold was enclosed in its parent.
    measured: bool,
    /// Shifted past the edit without being displayed between commands of
    /// a batch. A subsequent move measures this fold at its new size.
    shifted_unseen: bool,
    /// The folds in these lines, in the order of their lines. No two
    /// share a line.
    nested: Vec<Fold>,
}

impl Fold {
    fn forget_measurement(&mut self) {
        self.measured = false;
        self.nested.iter_mut().for_each(Fold::forget_measurement);
    }

    fn holds(&self, line: usize) -> bool {
        self.first <= line && line <= self.last
    }

    /// Whether the fold has more lines than `min_lines`, or counts as
    /// having them.
    fn wide(&self, min_lines: usize) -> bool {
        self.cut || self.last - self.first + 1 > min_lines
    }

    fn open_all(&mut self) {
        self.state = State::Open;
        self.nested.iter_mut().for_each(Fold::open_all);
    }
}

/// Which folds are displayed closed: the options `foldenable`,
/// `foldminlines` and `foldlevel` of the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shown {
    pub enable: bool,
    /// A closed fold of no more lines than this is displayed open.
    pub min_lines: usize,
    /// A fold that no command opened or closed is closed if it is in
    /// this many folds, or in more.
    pub level: usize,
    /// The line of the cursor, with `foldclose=all`: a fold that does not
    /// hold it and that `level` would close is displayed closed, whatever
    /// commands did to it.
    pub close_others: Option<usize>,
}

impl Shown {
    /// Whether `fold`, which is in `depth` folds, is closed for the
    /// commands that open and close folds: `foldenable` and `foldminlines`
    /// do not matter to them.
    fn set_closed(&self, fold: &Fold, depth: usize) -> bool {
        match fold.state {
            State::Open => false,
            State::Closed => true,
            State::Level => depth >= self.level,
        }
    }

    /// Whether `fold`, which is in `depth` folds, counts as closed for the
    /// commands that delete folds: `foldenable` does not matter to them.
    fn folded(&self, fold: &Fold, depth: usize) -> bool {
        self.set_closed(fold, depth) && fold.wide(self.min_lines)
    }

    /// Whether `fold`, which is in `depth` folds, is displayed closed.
    fn closed(&self, fold: &Fold, depth: usize) -> bool {
        let left = self
            .close_others
            .is_some_and(|line| !fold.holds(line) && depth >= self.level);
        self.enable && (self.set_closed(fold, depth) || left) && fold.wide(self.min_lines)
    }
}

/// How far a command that opens or closes folds goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reach {
    /// This many folds, one in the other: `zo`, `zc`.
    Levels(usize),
    /// Every fold at the line: `zO`, `zC`.
    All,
}

/// The folds of a window on a buffer.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Folds {
    /// The folds that are in no other fold, in the order of their lines.
    folds: Vec<Fold>,
    /// What the folds were computed from, while `foldmethod` is `indent`.
    indent: Option<Indent>,
}

/// What the folds of `foldmethod=indent` are computed from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Indent {
    /// The version of the text.
    pub version: i32,
    /// The columns of one level of indent: `shiftwidth`, or `tabstop`
    /// where that is 0.
    pub width: usize,
    pub tab_width: usize,
}

/// The most folds a line is in with `foldmethod=indent`.
const NEST_MAX: usize = 20;

/// In how many folds `foldmethod=indent` has each line of `text`: the
/// columns of its indent by the columns of one level. A line of blanks
/// only, and one that starts with `#`, is in as many as the line before or
/// the line after it that is no such line, whichever is in fewer.
pub fn indent_levels(text: RopeSlice, indent: Indent) -> Vec<usize> {
    // a text that ends with a line break has no line after it
    let lines = text.len_lines() - usize::from(text.line(text.len_lines() - 1).len_chars() == 0);
    let own: Vec<Option<usize>> = (0..lines)
        .map(|line| {
            let mut column = 0;
            for c in text.line(line).chars() {
                match c {
                    ' ' => column += 1,
                    '\t' => column += indent.tab_width - column % indent.tab_width,
                    '#' | '\n' | '\r' => return None,
                    _ => return Some((column / indent.width.max(1)).min(NEST_MAX)),
                }
            }
            None
        })
        .collect();
    let mut levels = vec![0; lines];
    let mut before = 0;
    for line in 0..lines {
        match own[line] {
            Some(level) => {
                levels[line] = level;
                before = level;
            }
            None => levels[line] = before,
        }
    }
    let mut after = 0;
    for line in (0..lines).rev() {
        match own[line] {
            Some(level) => after = level,
            None => levels[line] = levels[line].min(after),
        }
    }
    levels
}

impl Folds {
    /// Remember the sizes that the window has seen. Measuring a parent
    /// for the first time invalidates the measurements in its children.
    /// When a move later trims this tree, only measured sizes can survive.
    pub(crate) fn measure_closed(&mut self, shown: Shown) {
        fn measure(folds: &mut [Fold], depth: usize, last: usize, shown: Shown) {
            for fold in folds {
                if fold.first > last {
                    break;
                }
                if shown.closed(fold, depth) {
                    if !fold.measured {
                        fold.nested.iter_mut().for_each(Fold::forget_measurement);
                        fold.measured = true;
                    }
                } else {
                    measure(&mut fold.nested, depth + 1, last.min(fold.last), shown);
                }
            }
        }
        if shown.enable {
            measure(&mut self.folds, 0, usize::MAX, shown);
        }
    }

    pub fn is_empty(&self) -> bool {
        self.folds.is_empty()
    }

    /// What the folds were computed from, if `foldmethod=indent` made
    /// them.
    pub fn indent(&self) -> Option<Indent> {
        self.indent
    }

    /// The folds are made by hand from now on: those there are stay.
    pub fn set_manual(&mut self) {
        self.indent = None;
    }

    /// Computes the folds from the indent of the lines of `text`, as
    /// `foldmethod=indent` does.
    pub fn set_indent(&mut self, text: RopeSlice, indent: Indent) {
        self.folds = Self::from_levels(&indent_levels(text, indent), &self.folds);
        self.indent = Some(indent);
    }

    /// During undo, the lines in the saved block are exchanged first.
    /// Re-evaluate their indentation, keeping the fold levels that the
    /// exchange left in the surrounding lines.
    pub(crate) fn indent_exchanged(
        &mut self,
        text: RopeSlice,
        version: i32,
        first: usize,
        gone: usize,
        come: usize,
    ) {
        let Some(mut indent) = self.indent else {
            return;
        };
        self.exchange_block(first, gone, come);
        let mut levels = indent_levels(text, indent);
        fn restore(folds: &[Fold], from: usize, levels: &mut [usize], depth: usize) {
            levels.fill(depth);
            for fold in folds {
                let start = fold.first.max(from);
                let end = (fold.last + 1).min(from + levels.len());
                if start < end {
                    restore(
                        &fold.nested,
                        start,
                        &mut levels[start - from..end - from],
                        depth + 1,
                    );
                }
            }
        }
        let from = first.min(levels.len());
        let to = (first + come).min(levels.len());
        restore(&self.folds, 0, &mut levels[..from], 0);
        restore(&self.folds, to, &mut levels[to..], 0);
        // Exchanging lines can shorten a parent without shortening its
        // child. Opening the parent still exposes the child's full extent.
        let old = std::mem::take(&mut self.folds);
        self.folds = Self::from_levels(&levels, &old);
        fn keep_tails(folds: &mut [Fold], mut old: &[Fold], edge: usize, dirty_end: usize) {
            for fold in folds {
                let at_edge = fold.last == edge && edge.saturating_add(1) >= dirty_end;
                while old.first().is_some_and(|f| f.last < fold.first) {
                    old = &old[1..];
                }
                if let Some(was) = old
                    .first()
                    .filter(|f| f.first <= fold.last.saturating_add(usize::from(at_edge)))
                {
                    if at_edge {
                        fold.last = fold.last.max(was.last);
                    }
                    keep_tails(&mut fold.nested, &was.nested, fold.last, dirty_end);
                }
            }
        }
        keep_tails(&mut self.folds, &old, usize::MAX, first + come);
        indent.version = version;
        self.indent = Some(indent);
    }

    /// The folds that hold `line`, the outermost first, as the places
    /// they have in their lists.
    fn path(&self, line: usize) -> Vec<usize> {
        let mut path = Vec::new();
        let mut folds = &self.folds;
        while let Some(index) = folds.iter().position(|fold| fold.holds(line)) {
            path.push(index);
            folds = &folds[index].nested;
        }
        path
    }

    /// The fold at the end of the first `depth + 1` places of `path`.
    fn at(&mut self, path: &[usize], depth: usize) -> &mut Fold {
        let mut fold = &mut self.folds[path[0]];
        for &index in &path[1..=depth] {
            fold = &mut fold.nested[index];
        }
        fold
    }

    /// Of the folds that hold `line`, the outermost that `closed` says is
    /// closed: how many folds it is in, its first and its last line.
    fn first_closed(
        &self,
        line: usize,
        closed: impl Fn(&Fold, usize) -> bool,
    ) -> Option<(usize, usize, usize)> {
        let mut folds = &self.folds;
        let mut depth = 0;
        loop {
            let fold = folds.iter().find(|fold| fold.holds(line))?;
            if closed(fold, depth) {
                return Some((depth, fold.first, fold.last));
            }
            folds = &fold.nested;
            depth += 1;
        }
    }

    /// How many folds the line that is in most folds is in.
    pub fn depth(&self) -> usize {
        fn depth(folds: &[Fold]) -> usize {
            folds
                .iter()
                .map(|fold| 1 + depth(&fold.nested))
                .max()
                .unwrap_or(0)
        }
        depth(&self.folds)
    }

    /// The first and the last line of the closed fold that is displayed
    /// in place of `line`.
    pub fn closed_at(&self, line: usize, shown: Shown) -> Option<(usize, usize)> {
        self.first_closed(line, |fold, depth| shown.closed(fold, depth))
            .map(|(_, first, last)| (first, last))
    }

    /// The first and the last line of every fold that is displayed closed,
    /// in the order of their lines.
    pub fn closed(&self, shown: Shown) -> Vec<(usize, usize)> {
        fn collect(
            folds: &[Fold],
            depth: usize,
            last: usize,
            shown: Shown,
            found: &mut Vec<(usize, usize)>,
        ) {
            for fold in folds {
                // A child can extend past a shortened parent, but cannot
                // be reached if it starts past the parent's last line.
                if fold.first > last {
                    break;
                }
                if shown.closed(fold, depth) {
                    found.push((fold.first, fold.last));
                } else {
                    collect(&fold.nested, depth + 1, last.min(fold.last), shown, found);
                }
            }
        }
        let mut found = Vec::new();
        if shown.enable {
            collect(&self.folds, 0, usize::MAX, shown, &mut found);
        }
        found
    }

    /// Opens folds at `line`, as `zo` and `zO` do. `zo` opens the
    /// outermost closed fold, and with a count the closed folds in it, as
    /// many as the count says. `zO` opens every fold that holds the line,
    /// and of the outermost closed one all the folds in it as well. Says
    /// whether the line is in a fold.
    pub fn open(&mut self, line: usize, reach: Reach, shown: Shown) -> bool {
        let path = self.path(line);
        if path.is_empty() {
            return false;
        }
        let folded =
            |folds: &Self| folds.first_closed(line, |fold, depth| shown.set_closed(fold, depth));
        match reach {
            Reach::Levels(count) => {
                for _ in 0..count {
                    let Some((depth, ..)) = folded(self) else {
                        break;
                    };
                    self.at(&path, depth).state = State::Open;
                }
            }
            Reach::All => {
                let closed = folded(self).map_or(path.len(), |(depth, ..)| depth);
                for depth in 0..closed {
                    self.at(&path, depth).state = State::Open;
                }
                if closed < path.len() {
                    self.at(&path, closed).open_all();
                }
            }
        }
        true
    }

    /// Closes folds at `line`, as `zc` and `zC` do. `zc` closes the
    /// innermost fold that is open with all the folds it is in, and with a
    /// count the folds around it, as many as the count says. `zC` closes
    /// every fold that holds the line. Says whether the line is in a fold.
    pub fn close(&mut self, line: usize, reach: Reach, shown: Shown) -> bool {
        let path = self.path(line);
        if path.is_empty() {
            return false;
        }
        match reach {
            Reach::Levels(count) => {
                for _ in 0..count {
                    let open = self
                        .first_closed(line, |fold, depth| shown.set_closed(fold, depth))
                        .map_or(path.len(), |(depth, ..)| depth);
                    if open == 0 {
                        break;
                    }
                    self.at(&path, open - 1).state = State::Closed;
                }
            }
            Reach::All => {
                for depth in 0..path.len() {
                    self.at(&path, depth).state = State::Closed;
                }
            }
        }
        true
    }

    /// Opens or closes folds at the lines `first` to `last`, as
    /// `:foldopen` and `:foldclose` do: one level of them, or with `all`
    /// every one. A closed fold that is displayed for one of the two lines
    /// is taken whole. The lines of a fold that is displayed closed are
    /// one line, but not to close every fold (`all`): that is done at each
    /// line. Says whether one of the lines is in a fold.
    pub fn set_in(
        &mut self,
        (mut first, mut last): (usize, usize),
        open: bool,
        all: bool,
        shown: Shown,
    ) -> bool {
        if let Some((start, _)) = self.closed_at(first, shown) {
            first = start;
        }
        if let Some((_, end)) = self.closed_at(last, shown) {
            last = end;
        }
        let reach = if all { Reach::All } else { Reach::Levels(1) };
        let mut found = false;
        let mut line = first;
        while line <= last {
            let mut next = line + 1;
            if open {
                if let Some((_, end)) = self.closed_at(line, shown) {
                    next = end + 1;
                }
                found |= self.open(line, reach, shown);
            } else {
                found |= self.close(line, reach, shown);
                // of the folds around a fold it closed, one level is not
                // closed for each of its lines
                if let (false, Some((_, end))) = (all, self.closed_at(line, shown)) {
                    next = end + 1;
                }
            }
            line = next;
        }
        found
    }

    /// Opens the closed folds that hold `line`, as `zv` does. It does
    /// nothing while `foldenable` is off.
    pub fn view(&mut self, line: usize, shown: Shown) {
        if !shown.enable {
            return;
        }
        let path = self.path(line);
        if self.indent.is_some() {
            // A revealed indent fold stays open when a later change adds
            // another level inside it, even if foldlevel already showed it.
            for depth in 0..path.len() {
                self.at(&path, depth).state = State::Open;
            }
            return;
        }
        while let Some((depth, ..)) =
            self.first_closed(line, |fold, depth| shown.set_closed(fold, depth))
        {
            self.at(&path, depth).state = State::Open;
        }
    }

    /// Makes every fold open or closed as `foldlevel` says, as `zX` does
    /// and setting the option: what commands opened and closed is
    /// forgotten.
    pub fn reset(&mut self) {
        fn reset(folds: &mut [Fold]) {
            for fold in folds {
                fold.state = State::Level;
                reset(&mut fold.nested);
            }
        }
        reset(&mut self.folds);
    }

    /// Makes the folds those of `levels`, as `foldmethod=indent` does:
    /// `levels` says for every line in how many folds it is. A fold of the
    /// lines of a run of lines that are in as many folds or more. A fold
    /// takes over whether it is open from the first fold that was in
    /// some of its lines before, in as many folds. A new child inherits
    /// its parent's state; a new outer fold follows `foldlevel`.
    fn from_levels(levels: &[usize], old: &[Fold]) -> Vec<Fold> {
        fn build(
            levels: &[usize],
            from: usize,
            depth: usize,
            mut old: &[Fold],
            inherited: State,
        ) -> Vec<Fold> {
            let mut folds = Vec::new();
            let mut line = 0;
            while line < levels.len() {
                if levels[line] <= depth {
                    line += 1;
                    continue;
                }
                let end = levels[line..]
                    .iter()
                    .position(|&level| level <= depth)
                    .map_or(levels.len(), |n| line + n);
                let (first, last) = (from + line, from + end - 1);
                while old.first().is_some_and(|f| f.last < first) {
                    old = &old[1..];
                }
                let was = old.first().filter(|f| f.first <= last);
                // When a fold grows into the start of a child below, the
                // merged child takes the state of its new leading lines.
                let state = was
                    .filter(|fold| !(depth > 0 && first < fold.first && last == fold.last))
                    .map_or(inherited, |fold| fold.state);
                folds.push(Fold {
                    first,
                    last,
                    state,
                    measured: false,
                    cut: false,
                    shifted_unseen: false,
                    nested: build(
                        &levels[line..end],
                        first,
                        depth + 1,
                        was.map_or(&[], |fold| &fold.nested),
                        state,
                    ),
                });
                line = end;
            }
            folds
        }
        build(levels, 0, 0, old, State::Level)
    }

    /// Makes a closed fold of the lines `first` to `last`, as `zf` does.
    ///
    /// A closed fold that is displayed for one of the two lines is taken
    /// whole. The new fold goes into the innermost fold that holds all its
    /// lines; the folds there that share a line with it go into it, and it
    /// grows to hold them.
    pub fn create(&mut self, mut first: usize, mut last: usize, shown: Shown) {
        fn insert(folds: &mut Vec<Fold>, mut first: usize, mut last: usize) {
            if let Some(fold) = folds
                .iter_mut()
                .find(|fold| fold.first <= first && last <= fold.last)
            {
                return insert(&mut fold.nested, first, last);
            }
            let from = folds.partition_point(|fold| fold.last < first);
            let to = folds.partition_point(|fold| fold.first <= last);
            let mut nested: Vec<Fold> = folds.drain(from..to).collect();
            nested.iter_mut().for_each(Fold::forget_measurement);
            if let (Some(head), Some(tail)) = (nested.first(), nested.last()) {
                first = first.min(head.first);
                last = last.max(tail.last);
            }
            folds.insert(
                from,
                Fold {
                    first,
                    last,
                    state: State::Closed,
                    measured: false,
                    cut: false,
                    shifted_unseen: false,
                    nested,
                },
            );
        }
        if let Some((start, _)) = self.closed_at(first, shown) {
            first = start;
        }
        if let Some((_, end)) = self.closed_at(last, shown) {
            last = end;
        }
        insert(&mut self.folds, first, last);
    }

    /// Deletes the fold at `line`, as `zd` does and with `recursive` as
    /// `zD` does: the outermost closed fold that holds the line, or the
    /// innermost fold if none is closed. `foldenable` does not matter to
    /// what is closed here. The folds in the fold take its place,
    /// or with `recursive` go with it. Gives the last line of the fold, or
    /// `None` if the line is in no fold.
    pub fn delete(&mut self, line: usize, recursive: bool, shown: Shown) -> Option<usize> {
        fn delete(
            folds: &mut Vec<Fold>,
            depth: usize,
            line: usize,
            how: (bool, Shown),
        ) -> Option<usize> {
            let (recursive, shown) = how;
            let index = folds.iter().position(|fold| fold.holds(line))?;
            if !shown.folded(&folds[index], depth) {
                if let Some(last) = delete(&mut folds[index].nested, depth + 1, line, how) {
                    return Some(last);
                }
            }
            let fold = folds.remove(index);
            if !recursive {
                folds.splice(index..index, fold.nested);
            }
            Some(fold.last)
        }
        delete(&mut self.folds, 0, line, (recursive, shown))
    }

    /// Deletes a fold for the lines `first` to `last`, as `zd` and `zD` do
    /// in Visual mode: the fold at each line, going on after the last line
    /// of the fold that went. Says whether there was one.
    pub fn delete_in(
        &mut self,
        (first, last): (usize, usize),
        recursive: bool,
        shown: Shown,
    ) -> bool {
        let mut found = false;
        let mut line = first;
        while line <= last {
            match self.delete(line, recursive, shown) {
                Some(end) => {
                    found = true;
                    line = end + 1;
                }
                None => line += 1,
            }
        }
        found
    }

    /// Deletes every fold, as `zE` does.
    pub fn clear(&mut self) {
        self.folds.clear();
    }

    /// Lines went: the lines `first` to `last`, and the lines below them
    /// moved by `after` lines. A fold all in these lines goes, one that
    /// ends in them ends before them, and one that starts in them starts
    /// with the first line that stays. The folds in a fold stay inside it.
    ///
    /// `after` is not always how many lines went: where undo puts lines
    /// back before the line `first`, the Oracle takes that one line as
    /// gone and moves the lines below it down by the lines put back.
    pub fn lines_replaced(&mut self, first: usize, last: usize, after: isize) {
        if after < 0 {
            self.removing_lines(first, last);
        }
        self.replace_lines(first, last, after, false);
    }

    /// An undo or a redo exchanged lines, as [`Self::lines_replaced`]
    /// says. A fold in no other fold that keeps only its first line the
    /// Oracle goes on displaying closed, as after a move.
    pub fn lines_exchanged(&mut self, first: usize, last: usize, after: isize) {
        self.replace_lines(first, last, after, true);
    }

    /// Display an exchanged undo block. When it shrinks, the surplus
    /// lines go from its top, including for a join whose text was
    /// appended to its first line.
    pub(crate) fn exchange_block(&mut self, first: usize, gone: usize, come: usize) {
        if gone == come {
            return;
        }
        let removed = if gone > come { gone - come } else { gone };
        let last = first + removed.max(1) - 1;
        if come == 0 {
            self.removing_lines(first, last);
        }
        self.lines_exchanged(first, last, come as isize - gone as isize);
    }

    /// A deletion beside a shortened fold makes the window measure it
    /// again. An insertion or a replacement beside it does not.
    fn removing_lines(&mut self, first: usize, last: usize) {
        for fold in &mut self.folds {
            if fold.last + 1 == first || fold.first == last + 1 {
                fold.cut = false;
            }
        }
    }

    fn replace_lines(&mut self, first: usize, last: usize, after: isize, exchanged: bool) {
        fn moved(line: usize, by: isize) -> usize {
            line.saturating_add_signed(by)
        }
        fn shift(fold: &mut Fold, by: isize) {
            fold.first = moved(fold.first, by);
            fold.last = moved(fold.last, by);
            fold.nested.iter_mut().for_each(|fold| shift(fold, by));
        }
        fn adjust(
            folds: &mut Vec<Fold>,
            range: (usize, usize),
            after: isize,
            cuts: bool,
            exchanged: bool,
        ) {
            let (first, last) = range;
            folds.retain_mut(|fold| {
                if fold.last < first {
                    return true;
                }
                if fold.first > last {
                    shift(fold, after);
                    return true;
                }
                if fold.first >= first && fold.last <= last {
                    return false;
                }
                if fold.first < first {
                    fold.last = if fold.last <= last {
                        first - 1
                    } else {
                        moved(fold.last, after)
                    };
                    fold.cut = cuts && fold.first == fold.last;
                } else {
                    fold.last = first + (fold.last - last) - 1;
                    fold.first = first;
                }
                adjust(&mut fold.nested, range, after, false, exchanged);
                // Children follow the exchanged lines independently of
                // their parent. A shortened parent can still expose a
                // closed child whose last line lies beyond its end.
                if !exchanged {
                    let (start, end) = (fold.first, fold.last);
                    fold.nested.retain_mut(|nested| {
                        nested.first = nested.first.max(start);
                        nested.last = nested.last.min(end);
                        nested.first <= nested.last
                    });
                }
                true
            });
        }
        adjust(&mut self.folds, (first, last), after, exchanged, exchanged);
    }

    /// An undo or a redo moves lines again: no fold counts any longer as
    /// cut short by a move.
    pub fn moved_again(&mut self) {
        fn reset(fold: &mut Fold) {
            fold.cut = false;
            fold.nested.iter_mut().for_each(reset);
        }
        self.folds.iter_mut().for_each(reset);
    }

    /// Lines moved: the lines `first` to `last` are now before what was
    /// the line `dest`, so they and the lines between changed places. A
    /// fold goes with the line it starts in. One that held lines of both
    /// runs, or of one and lines outside, ends as the Oracle has it: at
    /// its last line if that still comes after its first and the fold
    /// starts above the lines that moved, else where the run of its first
    /// line ends, or before the lines that changed places.
    pub fn lines_moved(&mut self, first: usize, last: usize, dest: usize, continuing: bool) {
        if !continuing {
            for fold in &mut self.folds {
                fold.shifted_unseen = false;
            }
        }
        // the runs `a..=b` and `b + 1..=d` change places
        let (a, b, d) = if dest > last + 1 {
            (first, last, dest - 1)
        } else if dest < first {
            (dest, first - 1, last)
        } else {
            return;
        };
        fn shift(fold: &mut Fold, by: isize) {
            fold.first = fold.first.saturating_add_signed(by);
            fold.last = fold.last.saturating_add_signed(by);
            fold.nested.iter_mut().for_each(|fold| shift(fold, by));
        }
        fn swap(folds: &mut [Fold], (a, b, d): (usize, usize, usize), top: bool) {
            let (down, up) = ((d - b) as isize, -((b - a + 1) as isize));
            // A later fold in the left run ends with that run. Only its
            // first fold can keep a tail beyond both exchanged runs.
            let mut prior_in_left = false;
            for fold in folds.iter_mut() {
                let (s, e) = (fold.first, fold.last);
                let follows_left = prior_in_left;
                prior_in_left |= a <= s && s <= b;
                if e < a || s > d {
                    continue;
                }
                if s < a && e > d {
                    swap(&mut fold.nested, (a, b, d), false);
                    continue;
                }
                if s >= a && e <= b {
                    shift(fold, down);
                    continue;
                }
                if s > b && e <= d {
                    // The first line after the removed run is visited;
                    // later folds shift without a display update.
                    fold.shifted_unseen = s > b + 1;
                    shift(fold, up);
                    continue;
                }
                let (first, last) = if s < a {
                    if e <= b {
                        (s, a - 1)
                    } else {
                        (s, e.saturating_add_signed(up))
                    }
                } else if s <= b {
                    (
                        s.saturating_add_signed(down),
                        if e <= d || follows_left { d } else { e },
                    )
                } else {
                    (s.saturating_add_signed(up), d.saturating_add_signed(up))
                };
                // Children belong to the surviving pieces of the parent;
                // unlike outer folds they cannot move into the other run.
                fn retain_parts(
                    folds: &mut Vec<Fold>,
                    parts: &[(usize, usize, isize)],
                    keeps_size: bool,
                ) {
                    folds.retain_mut(|child| {
                        let mut kept = parts.iter().filter_map(|&(lo, hi, by)| {
                            let start = child.first.max(lo);
                            let end = child.last.min(hi);
                            (start <= end).then(|| {
                                (
                                    start.saturating_add_signed(by),
                                    end.saturating_add_signed(by),
                                )
                            })
                        });
                        let Some((start, mut end)) = kept.next() else {
                            return false;
                        };
                        if let Some((_, last)) = kept.next_back() {
                            end = last;
                        }
                        child.cut |= keeps_size
                            && child.measured
                            && child.first < child.last
                            && start == end;
                        child.first = start;
                        child.last = end;
                        retain_parts(&mut child.nested, parts, keeps_size && child.measured);
                        true
                    });
                }
                if s < a {
                    retain_parts(&mut fold.nested, &[(s, a - 1, 0), (b + 1, d, up)], e <= b);
                } else if s <= b {
                    retain_parts(
                        &mut fold.nested,
                        &[(s, b, down), (d + 1, if follows_left { d } else { e }, 0)],
                        false,
                    );
                } else {
                    retain_parts(&mut fold.nested, &[(s, d, up)], false);
                }
                fold.first = first;
                fold.last = last;
                fold.cut = top && !fold.shifted_unseen && s < a && e <= b && first == last;
                fold.nested.retain_mut(|nested| {
                    nested.first = nested.first.max(first);
                    nested.last = nested.last.min(last);
                    nested.first <= nested.last
                });
            }
            folds.sort_by_key(|fold| fold.first);
        }
        swap(&mut self.folds, (a, b, d), true);
    }

    /// Lines came: `count` of them, before the line `line`. A fold that
    /// starts at that line or below it moves down, and one that the line
    /// is in, below its first line, grows.
    pub fn lines_added(&mut self, line: usize, count: usize) {
        fn add(folds: &mut [Fold], line: usize, count: usize) {
            for fold in folds {
                if fold.last < line {
                    continue;
                }
                if fold.first >= line {
                    fold.first += count;
                }
                fold.last += count;
                add(&mut fold.nested, line, count);
            }
        }
        add(&mut self.folds, line, count);
    }

    /// The line `line` was broken in two, as `<CR>` does in Insert mode:
    /// a fold that holds the line grows, also where it is its last line,
    /// and a fold below it moves down.
    pub fn line_broken(&mut self, line: usize) {
        fn add(folds: &mut [Fold], line: usize) {
            for fold in folds {
                if fold.last < line {
                    continue;
                }
                if fold.first > line {
                    fold.first += 1;
                }
                fold.last += 1;
                add(&mut fold.nested, line);
            }
        }
        add(&mut self.folds, line);
    }

    /// The first lines (`ends` off) or the last lines (`ends`) of the
    /// folds that are not inside a closed fold. What is closed here is
    /// what it is to the commands that delete folds.
    fn seen(&self, ends: bool, shown: Shown) -> Vec<usize> {
        fn collect(folds: &[Fold], depth: usize, how: (bool, Shown), found: &mut Vec<usize>) {
            for fold in folds {
                found.push(if how.0 { fold.last } else { fold.first });
                if !how.1.folded(fold, depth) {
                    collect(&fold.nested, depth + 1, how, found);
                }
            }
        }
        let mut found = Vec::new();
        collect(&self.folds, 0, (ends, shown), &mut found);
        found
    }

    /// Where `zj` goes from `line`: the first line of the next fold.
    pub fn next_start(&self, line: usize, shown: Shown) -> Option<usize> {
        let starts = self.seen(false, shown);
        starts.into_iter().filter(|&start| start > line).min()
    }

    /// Where `zk` goes from `line`: the last line of the fold before.
    pub fn previous_end(&self, line: usize, shown: Shown) -> Option<usize> {
        let ends = self.seen(true, shown);
        ends.into_iter().filter(|&end| end < line).max()
    }

    /// Where `[z` goes from `line`, and with `end` where `]z` goes: the
    /// first or the last line of the innermost fold that holds the line
    /// and does not start or end there. The folds in a closed fold are not
    /// seen, nor is the closed fold. `None` if there is none.
    pub fn open_edge(&self, line: usize, end: bool, shown: Shown) -> Option<usize> {
        let mut folds = &self.folds;
        let mut edges = Vec::new();
        let mut depth = 0;
        while let Some(fold) = folds.iter().find(|fold| fold.holds(line)) {
            if shown.folded(fold, depth) {
                break;
            }
            edges.push(if end { fold.last } else { fold.first });
            folds = &fold.nested;
            depth += 1;
        }
        edges.into_iter().rev().find(|&edge| edge != line)
    }

    /// What displays the closed folds of `text` as one line each: the
    /// fixed fold text, which says how many lines there are, then the
    /// first of the lines.
    pub fn folded_lines(&self, text: RopeSlice, shown: Shown) -> Vec<FoldedLines> {
        // a text that ends with a line break has no line after it
        let lines =
            text.len_lines() - usize::from(text.line(text.len_lines() - 1).len_chars() == 0);
        self.closed(shown)
            .into_iter()
            .filter(|&(_, last)| last < lines)
            .map(|(first, last)| FoldedLines {
                start: text.line_to_char(first),
                hide: line_end_char_index(&text, first),
                end: text.line_to_char(last + 1),
                text: fold_text(last - first + 1).into(),
            })
            .collect()
    }
}

/// The text displayed before the first line of a closed fold.
pub fn fold_text(lines: usize) -> String {
    let unit = if lines == 1 { "line" } else { "lines" };
    format!("+--{lines:>3} {unit}: ")
}
