//! The window layout: a tree of windows, each with a size.
//!
//! A node is a window or a container whose children lie side by side
//! ([`Layout::Vertical`]) or one above the other ([`Layout::Horizontal`]).
//! A container never holds a single child, nor a container of its own
//! layout. Sizes follow vim's rules for splitting, closing, resizing,
//! equalizing and moving windows, under the options in [`Sizing`].
//!
//! The size of a node counts the status line below a window and the
//! separator column to its right. The windows at the right edge of the screen
//! have no separator: the tree is laid out one column wider than its area
//! and their separator falls outside it. In the same way the windows at the
//! bottom have no status line when `laststatus` takes it away: the tree is
//! then laid out one line higher than its area.

use crate::{graphics::Rect, options::Options, View, ViewId};
use slotmap::SlotMap;

/// The axes of a size and a position: columns and lines.
const WIDTH: usize = 0;
const HEIGHT: usize = 1;
/// Which axes an equalization may change.
const BOTH: [bool; 2] = [true, true];

/// The vim options that decide where a new window goes and how large
/// windows are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sizing {
    pub splitbelow: bool,
    pub splitright: bool,
    pub equalalways: bool,
    pub winheight: u16,
    pub winwidth: u16,
    pub winminheight: u16,
    pub winminwidth: u16,
}

impl Default for Sizing {
    fn default() -> Self {
        Sizing::from(&Options::default())
    }
}

impl From<&Options> for Sizing {
    fn from(options: &Options) -> Self {
        let size = |value: i64| value.clamp(0, 10_000) as u16;
        Sizing {
            splitbelow: options.splitbelow,
            splitright: options.splitright,
            equalalways: options.equalalways,
            winheight: size(options.winheight),
            winwidth: size(options.winwidth),
            winminheight: size(options.winminheight),
            winminwidth: size(options.winminwidth),
        }
    }
}

/// What `laststatus` says of the status line of the windows at the bottom.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LastStatus {
    /// They have none.
    Never,
    /// They have one while the tab page has two windows or more.
    WithTwoWindows,
    /// They have one.
    Always,
}

impl LastStatus {
    /// What the value of the option means. As in vim, a value below 0 acts
    /// as 0 and one above 1 as 2; that 3 draws one status line for all
    /// windows is the screen's matter, the layout is that of 2.
    pub fn of(laststatus: i64) -> Self {
        match laststatus {
            i64::MIN..=0 => LastStatus::Never,
            1 => LastStatus::WithTwoWindows,
            _ => LastStatus::Always,
        }
    }
}

impl Sizing {
    /// The smallest size of a window: `winminwidth` or `winminheight`.
    fn min(&self, axis: usize) -> i32 {
        [self.winminwidth, self.winminheight][axis].into()
    }

    /// The size the current window is given at least: `winwidth` or
    /// `winheight`.
    fn want(&self, axis: usize) -> i32 {
        [self.winwidth, self.winheight][axis].into()
    }
}

/// The options that enlarge the current window when they are set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SizeOption {
    Winheight,
    Winwidth,
}

/// A change of the height of a window. How a window scrolls its text when
/// its height changes depends on every step, so the tree reports them all.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    /// The window is now `height` lines high, without its status line.
    Height { window: ViewId, height: u16 },
    /// The window was taken out of the layout and is about to get its new
    /// place, split off the window `beside`.
    Moved { window: ViewId, beside: ViewId },
}

/// The sizes and the focus of a layout, as [`Tree::open_at_bottom`] found
/// them.
#[derive(Debug, Clone)]
pub struct Saved {
    sizes: Vec<(ViewId, [u16; 2])>,
    focus: ViewId,
    previous: Option<ViewId>,
}

/// Why a window command changed nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LayoutError {
    /// There is only one window.
    OnlyWindow,
    /// A sibling of the window is split: the windows cannot rotate.
    SiblingIsSplit,
    /// The windows cannot be made small enough.
    NoRoom,
}

/// Whose larger minimum counts when the smallest size of a node is asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MinFor {
    /// The current window keeps one line and one column even where the
    /// minimum is 0.
    Current,
    /// Every window may be as small as the minimum.
    Nobody,
    /// This window is about to be the current one and gets `winheight`
    /// and `winwidth`.
    Window(ViewId),
}

/// Saved when leaving a page. All pages share the node arena so window IDs
/// (including the keys used for document selections) remain unique.
#[derive(Clone, Copy, Debug)]
struct Page {
    root: ViewId,
    focus: ViewId,
    previous: Option<ViewId>,
    area: Rect,
    unused_lines: u16,
    last_status: bool,
}

#[derive(Debug)]
pub struct Tree {
    /// Holds the layout: a container with no child, or with the one node
    /// that fills the area.
    root: ViewId,
    pub focus: ViewId,
    /// The window that had the focus before the current one.
    previous: Option<ViewId>,
    area: Rect,
    /// The lines at the bottom of the area the layout has given up: a
    /// window that fills the height can be made lower, which in vim makes
    /// the command line higher.
    unused_lines: u16,
    /// Whether the windows at the bottom have a status line now, which
    /// `last_status_rule` decides. See [`Self::set_last_status`].
    last_status: bool,
    last_status_rule: LastStatus,
    sizing: Sizing,
    /// The size the next [`Self::split`] gives its window.
    next_split_size: Option<u16>,
    /// `:tab {cmd}` redirects the next split to a new page at this index.
    next_split_tab: Option<usize>,
    /// See [`Self::take_changes`].
    changes: Vec<Change>,

    nodes: SlotMap<ViewId, Node>,
    pages: Vec<Page>,
    current_page: usize,
    alternate_page: Option<ViewId>,

    // used for traversals
    stack: Vec<(ViewId, [u16; 2])>,
}

#[derive(Debug)]
pub struct Node {
    parent: ViewId,
    content: Content,
    /// Columns and lines, with the separator and the status line.
    size: [u16; 2],
    /// Column and line of the top left corner.
    at: [u16; 2],
}

#[derive(Debug)]
pub enum Content {
    View(Box<View>),
    Container(Box<Container>),
}

impl Node {
    pub fn container(layout: Layout) -> Self {
        Self {
            parent: ViewId::default(),
            content: Content::Container(Box::new(Container::new(layout))),
            size: [0; 2],
            at: [0; 2],
        }
    }

    pub fn view(view: View) -> Self {
        Self {
            parent: ViewId::default(),
            content: Content::View(Box::new(view)),
            size: [0; 2],
            at: [0; 2],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layout {
    /// The windows are one above the other.
    Horizontal,
    /// The windows are side by side.
    Vertical,
}

impl Layout {
    /// The axis along which the children of such a container follow each
    /// other.
    fn axis(self) -> usize {
        match self {
            Layout::Vertical => WIDTH,
            Layout::Horizontal => HEIGHT,
        }
    }

    fn along(axis: usize) -> Self {
        if axis == WIDTH {
            Layout::Vertical
        } else {
            Layout::Horizontal
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Up,
    Down,
    Left,
    Right,
}

impl Direction {
    /// The axis of the direction, and whether it points to its start.
    fn axis(self) -> (usize, bool) {
        match self {
            Direction::Left => (WIDTH, true),
            Direction::Right => (WIDTH, false),
            Direction::Up => (HEIGHT, true),
            Direction::Down => (HEIGHT, false),
        }
    }
}

#[derive(Debug)]
pub struct Container {
    layout: Layout,
    children: Vec<ViewId>,
}

impl Container {
    pub fn new(layout: Layout) -> Self {
        Self {
            layout,
            children: Vec::new(),
        }
    }
}

impl Default for Container {
    fn default() -> Self {
        Self::new(Layout::Vertical)
    }
}

/// What taking a window out of the layout left behind.
struct Removed {
    /// The window that got the space.
    receiver: ViewId,
    /// The axis along which the space was given.
    axis: usize,
    /// The container the window was in, if it is still one.
    container: Option<ViewId>,
}

impl Tree {
    pub fn new(area: Rect) -> Self {
        let root = Node::container(Layout::Vertical);

        let mut nodes = SlotMap::with_key();
        let root = nodes.insert(root);

        // root is it's own parent
        nodes[root].parent = root;

        Self {
            root,
            focus: root,
            previous: None,
            area,
            unused_lines: 0,
            last_status: true,
            last_status_rule: LastStatus::Always,
            sizing: Sizing::default(),
            next_split_size: None,
            next_split_tab: None,
            changes: Vec::new(),
            nodes,
            stack: Vec::new(),
            pages: vec![Page {
                root,
                focus: root,
                previous: None,
                area,
                unused_lines: 0,
                last_status: true,
            }],
            current_page: 0,
            alternate_page: None,
        }
    }

    pub fn tab_count(&self) -> usize {
        self.pages.len()
    }
    pub fn tab_index(&self) -> usize {
        self.current_page
    }
    pub fn alternate_tab(&self) -> Option<usize> {
        self.pages
            .iter()
            .position(|page| Some(page.root) == self.alternate_page)
    }
    pub fn tab_focus(&self, i: usize) -> ViewId {
        if i == self.current_page {
            self.focus
        } else {
            self.pages[i].focus
        }
    }
    pub fn tab_windows(&self, i: usize) -> Traverse<'_> {
        Traverse {
            tree: self,
            stack: vec![self.pages[i].root],
        }
    }
    pub fn select_tab(&mut self, i: usize) {
        if i == self.current_page {
            return;
        }
        let area = self.area;
        self.pages[self.current_page] = Page {
            root: self.root,
            focus: self.focus,
            previous: self.previous,
            area,
            unused_lines: self.unused_lines,
            last_status: self.last_status,
        };
        self.alternate_page = Some(self.root);
        self.current_page = i;
        let page = self.pages[i];
        self.root = page.root;
        self.focus = page.focus;
        self.previous = page.previous;
        self.unused_lines = page.unused_lines;
        self.area = page.area;
        // the layout of the page is as its last status line left it
        self.last_status = page.last_status;
        self.resize(area);
        self.apply_last_status();
    }
    /// Open an empty layout at the insertion index. The caller supplies its first window.
    fn new_tab(&mut self, i: usize) {
        let root = self.nodes.insert(Node::container(Layout::Vertical));
        self.nodes[root].parent = root;
        self.pages.insert(
            i,
            Page {
                root,
                focus: root,
                previous: None,
                area: self.area,
                unused_lines: 0,
                last_status: self.last_status,
            },
        );
        if i <= self.current_page {
            self.current_page += 1;
        }
        self.select_tab(i);
    }
    pub fn reorder_tab(&mut self, after: usize) {
        let page = self.pages.remove(self.current_page);
        self.current_page = after - usize::from(after > self.current_page);
        self.pages.insert(self.current_page, page);
    }
    pub fn detach_window(&mut self, after: usize) {
        let window = self.focus;
        let Some(removed) = self.take_out(window) else {
            unreachable!("cannot detach the only window")
        };
        if self.previous == Some(window) {
            self.previous = None;
        }
        self.finish_removal(window, removed);
        self.new_tab(after);
        self.place(window, Layout::Vertical, 0, None, None);
        self.focus = window;
        self.recalculate();
    }

    // ----- the nodes ---------------------------------------------------------

    fn container(&self, id: ViewId) -> &Container {
        match &self.nodes[id].content {
            Content::Container(container) => container,
            Content::View(_) => unreachable!(),
        }
    }

    /// Get a mutable reference to a [Container] by index.
    /// # Panics
    /// Panics if `index` is not in self.nodes, or if the node's content is not a [Content::Container].
    fn container_mut(&mut self, index: ViewId) -> &mut Container {
        match &mut self.nodes[index].content {
            Content::Container(container) => container,
            Content::View(_) => unreachable!(),
        }
    }

    fn is_view(&self, id: ViewId) -> bool {
        matches!(self.nodes[id].content, Content::View(_))
    }

    /// The layout of `id`, if it is a container.
    fn layout(&self, id: ViewId) -> Option<Layout> {
        match &self.nodes[id].content {
            Content::Container(container) => Some(container.layout),
            Content::View(_) => None,
        }
    }

    /// Whether `id` is a container whose children follow each other along
    /// `axis`.
    fn stacks(&self, id: ViewId, axis: usize) -> bool {
        id != self.root && self.layout(id).is_some_and(|layout| layout.axis() == axis)
    }

    fn children(&self, id: ViewId) -> Vec<ViewId> {
        match &self.nodes[id].content {
            Content::Container(container) => container.children.clone(),
            Content::View(_) => Vec::new(),
        }
    }

    fn position(&self, id: ViewId) -> usize {
        let parent = self.nodes[id].parent;
        let children = &self.container(parent).children;
        children.iter().position(|&child| child == id).unwrap()
    }

    /// The node that fills the area.
    fn top(&self) -> Option<ViewId> {
        self.container(self.root).children.first().copied()
    }

    /// The size of the whole layout.
    fn total(&self, axis: usize) -> i32 {
        if axis == WIDTH {
            i32::from(self.area.width) + 1
        } else {
            self.lines().saturating_sub(self.unused_lines).into()
        }
    }

    /// The lines the layout has: those of the area, and one more below it
    /// for the status line the windows at the bottom do not show.
    fn lines(&self) -> u16 {
        self.area.height + u16::from(!self.last_status)
    }

    fn size(&self, id: ViewId, axis: usize) -> i32 {
        self.nodes[id].size[axis].into()
    }

    /// The size of the window `id` without separator or status line.
    fn inner(&self, id: ViewId, axis: usize) -> i32 {
        self.size(id, axis) - 1
    }

    fn put_size(&mut self, id: ViewId, axis: usize, size: i32) {
        let size = size.clamp(0, u16::MAX.into()) as u16;
        let old = std::mem::replace(&mut self.nodes[id].size[axis], size);
        if axis == HEIGHT && old != size && self.is_view(id) {
            let height = size.saturating_sub(1);
            self.changes.push(Change::Height { window: id, height });
        }
    }

    /// What happened to the heights of windows since the last call, in
    /// order. A window is listed once for every change.
    pub fn take_changes(&mut self) -> Vec<Change> {
        std::mem::take(&mut self.changes)
    }

    /// Whether the window `view` is `id` or inside it.
    fn holds(&self, id: ViewId, view: ViewId) -> bool {
        let mut node = view;
        loop {
            if node == id {
                return true;
            }
            let parent = self.nodes[node].parent;
            if parent == node || parent == self.root {
                return false;
            }
            node = parent;
        }
    }

    /// Whether `id` reaches the end of the layout along `axis`.
    fn at_end(&self, id: ViewId, axis: usize) -> bool {
        let mut node = id;
        while self.nodes[node].parent != self.root {
            let parent = self.nodes[node].parent;
            if self.stacks(parent, axis) && self.container(parent).children.last() != Some(&node) {
                return false;
            }
            node = parent;
        }
        true
    }

    /// The first window of `id`.
    fn first_in(&self, mut id: ViewId) -> ViewId {
        while let Content::Container(container) = &self.nodes[id].content {
            id = container.children[0];
        }
        id
    }

    /// The last window of `id`.
    fn last_in(&self, mut id: ViewId) -> ViewId {
        while let Content::Container(container) = &self.nodes[id].content {
            id = *container.children.last().unwrap();
        }
        id
    }

    // ----- sizes -------------------------------------------------------------

    /// The smallest size `id` can have.
    fn min_size(&self, id: ViewId, axis: usize, who: MinFor) -> i32 {
        self.min_size_without(id, axis, who, None)
    }

    /// The smallest size `id` can have once the window `without` is taken
    /// out of it.
    fn min_size_without(
        &self,
        id: ViewId,
        axis: usize,
        who: MinFor,
        without: Option<ViewId>,
    ) -> i32 {
        match &self.nodes[id].content {
            Content::View(_) => {
                let min = self.sizing.min(axis);
                let size = match who {
                    MinFor::Window(view) if view == id => self.sizing.want(axis),
                    MinFor::Current if min == 0 && id == self.focus => 1,
                    _ => min,
                };
                size + 1
            }
            Content::Container(container) => {
                let sizes = container
                    .children
                    .iter()
                    .filter(|&&child| Some(child) != without)
                    .map(|&child| self.min_size_without(child, axis, who, without));
                if container.layout.axis() == axis {
                    sizes.sum()
                } else {
                    sizes.max().unwrap_or(0)
                }
            }
        }
    }

    /// Gives `id` the size `size`, and its children what follows from it:
    /// what a container gains goes to its last child, or to its first one if
    /// `first`; what it loses is taken from that end on, child by child,
    /// down to the smallest size of each.
    fn set_size(&mut self, id: ViewId, axis: usize, mut size: i32, first: bool) {
        let Some(layout) = self.layout(id) else {
            return self.put_size(id, axis, size);
        };
        let mut children = self.children(id);
        if layout.axis() != axis {
            // the children share this size; one that cannot be that small
            // makes all of them larger
            loop {
                let larger = children.iter().find_map(|&child| {
                    self.set_size(child, axis, size, first);
                    Some(self.size(child, axis)).filter(|&actual| actual > size)
                });
                match larger {
                    Some(actual) => size = actual,
                    None => break,
                }
            }
        } else {
            let mut extra = size - self.size(id, axis);
            if !first {
                children.reverse();
            }
            if extra > 0 {
                let child = children[0];
                self.set_size(child, axis, self.size(child, axis) + extra, first);
            } else if extra < 0 {
                for child in children {
                    let min = self.min_size(child, axis, MinFor::Current);
                    let current = self.size(child, axis);
                    if current + extra < min {
                        extra += current - min;
                        self.set_size(child, axis, min, first);
                    } else {
                        self.set_size(child, axis, current + extra, first);
                        extra = 0;
                        break;
                    }
                }
                // what could not be taken stays
                size -= extra;
            }
        }
        self.put_size(id, axis, size);
    }

    /// Changes the size of `id` to `size` by taking from its neighbours, or
    /// giving to them: first the ones after it, then the ones before it. If
    /// they have too little, the container grows at the cost of its own
    /// neighbours.
    fn resize_node(&mut self, id: ViewId, axis: usize, mut size: i32) {
        let parent = self.nodes[id].parent;
        if parent == self.root {
            // the whole layout: its width is the screen's, its height is
            // what the command line leaves
            let size = size.min(self.lines().into());
            if axis == HEIGHT && size > 0 {
                self.set_size(id, axis, size, false);
                let used = self.nodes[id].size[HEIGHT];
                self.unused_lines = self.lines().saturating_sub(used);
            }
            return;
        }
        if !self.stacks(parent, axis) {
            // the siblings share this size: the container changes
            let size = size.max(self.min_size(id, axis, MinFor::Current));
            return self.resize_node(parent, axis, size);
        }

        for second in [false, true] {
            // what `id` can have with every sibling at its smallest
            let room: i32 = self
                .children(parent)
                .into_iter()
                .map(|child| {
                    let min = if child == id {
                        0
                    } else {
                        self.min_size(child, axis, MinFor::Current)
                    };
                    self.size(child, axis) - min
                })
                .sum();
            if size <= room {
                break;
            }
            let across = 1 - axis;
            if second || self.size(id, across) >= self.total(across) {
                size = room;
                break;
            }
            // the windows at the right edge of the screen have no separator
            // to count
            let separator = i32::from(axis == HEIGHT || !self.at_end(id, WIDTH));
            let others = self.min_size(parent, axis, MinFor::Nobody) - self.sizing.min(axis) - 1;
            self.resize_node(parent, axis, size - 1 + separator + others);
        }

        let mut take = size - self.size(id, axis);
        self.set_size(id, axis, size, false);
        let siblings = self.children(parent);
        let position = siblings.iter().position(|&child| child == id).unwrap();
        let after = siblings[position + 1..].iter();
        let before = siblings[..position].iter().rev();
        for &sibling in after.chain(before) {
            if take == 0 {
                break;
            }
            let min = self.min_size(sibling, axis, MinFor::Current);
            let current = self.size(sibling, axis);
            if current - take < min {
                take -= current - min;
                self.set_size(sibling, axis, min, false);
            } else {
                self.set_size(sibling, axis, current - take, false);
                take = 0;
            }
        }
    }

    /// Gives the window `id` the inner size `size`, as far as there is room.
    fn resize_window(&mut self, id: ViewId, axis: usize, size: i32) {
        let min = self.sizing.min(axis);
        let floor = if id == self.focus { min.max(1) } else { min };
        self.resize_node(id, axis, size.max(floor) + 1);
    }

    /// Makes the windows of `id` equally large along the axes of `axes`,
    /// within `size`. The window `current` gets `winwidth` and `winheight` at
    /// least. With `only_current`, a child of the top node that keeps its
    /// size and does not hold `current` is left as it is.
    fn equalize_node(
        &mut self,
        id: ViewId,
        current: ViewId,
        only_current: bool,
        axes: [bool; 2],
        size: [i32; 2],
    ) {
        self.put_size(id, WIDTH, size[WIDTH]);
        self.put_size(id, HEIGHT, size[HEIGHT]);
        let Some(layout) = self.layout(id) else {
            return;
        };
        let axis = layout.axis();

        let (min, want) = (self.sizing.min(axis), self.sizing.want(axis));
        // how many windows share the room, and the room they share beyond
        // their smallest sizes
        let mut windows = 0;
        let mut room = 0;
        // what `current` gets
        let mut current_size = 0;
        let mut holds_current = false;
        if axes[axis] {
            windows = self.min_size(id, axis, MinFor::Nobody) / (min + 1);
            holds_current = self.holds(id, current);
            room = size[axis] - self.min_size(id, axis, MinFor::Window(current));
            if room < 0 {
                current_size = want + room;
                room = 0;
            } else if !holds_current {
                current_size = 0;
            } else if windows > 1 && (room + windows - 2) / (windows - 1) > want {
                // every window can be larger than `current` asks for
                current_size = (room + want + (windows - 1) * min + windows - 1) / windows;
                room -= current_size - want;
            } else {
                current_size = want;
            }
            if holds_current {
                windows -= 1;
            }
        }

        let children = self.children(id);
        let is_top = self.nodes[id].parent == self.root;
        let mut left = size[axis];
        for (index, &child) in children.iter().enumerate() {
            let mut count = 1;
            let new_size = if index + 1 == children.len() {
                // the last one gets what remains
                left
            } else if !axes[axis] {
                self.size(child, axis)
            } else {
                let smallest = self.min_size(child, axis, MinFor::Nobody);
                count = smallest / (min + 1);
                let with_current = self.min_size(child, axis, MinFor::Window(current));
                let has_current = holds_current && self.holds(child, current);
                if has_current {
                    count -= 1;
                }
                let mut share = if windows == 0 {
                    room
                } else {
                    (count * room + windows / 2) / windows
                };
                if has_current {
                    current_size -= want - (with_current - smallest);
                    share += current_size;
                    room -= share - current_size;
                } else {
                    room -= share;
                }
                share + smallest
            };
            if !only_current
                || axes[axis]
                || !is_top
                || new_size != self.size(child, axis)
                || self.holds(child, current)
            {
                let mut child_size = size;
                child_size[axis] = new_size;
                self.equalize_node(child, current, only_current, axes, child_size);
            }
            left -= new_size;
            windows -= count;
        }
    }

    fn equalize_for(&mut self, current: ViewId, only_current: bool, axes: [bool; 2]) {
        if let Some(top) = self.top() {
            let size = [self.total(WIDTH), self.total(HEIGHT)];
            self.equalize_node(top, current, only_current, axes, size);
        }
    }

    /// Gives the current window `winheight` lines and `winwidth` columns if
    /// it has less, as entering a window does.
    fn grow_current(&mut self) {
        let focus = self.focus;
        if !self.nodes.contains_key(focus) || !self.is_view(focus) {
            return;
        }
        let height = self.inner(focus, HEIGHT);
        if height < self.sizing.want(HEIGHT) {
            self.resize_window(focus, HEIGHT, self.sizing.want(HEIGHT));
        } else if height == 0 {
            self.resize_window(focus, HEIGHT, 1);
        }
        if self.inner(focus, WIDTH) < self.sizing.want(WIDTH) {
            self.resize_window(focus, WIDTH, self.sizing.want(WIDTH));
        }
    }

    // ----- structure ---------------------------------------------------------

    /// Puts `target` into a new container of `layout` that takes its place.
    fn wrap(&mut self, target: ViewId, layout: Layout) -> ViewId {
        let parent = self.nodes[target].parent;
        let position = self.position(target);
        let mut node = Node::container(layout);
        node.parent = parent;
        node.size = self.nodes[target].size;
        let id = self.nodes.insert(node);
        self.container_mut(parent).children[position] = id;
        self.container_mut(id).children.push(target);
        self.nodes[target].parent = id;
        id
    }

    /// Whether there is room to split the current window along `layout`.
    pub fn has_room_to_split(&self, layout: Layout) -> bool {
        if self.next_split_tab.is_some() {
            return true;
        }
        if self.top().is_none() {
            return true;
        }
        let (minimum, available) = self.room_to_split(self.focus, layout.axis(), None);
        available > minimum + self.sizing.min(layout.axis()).max(1)
    }

    /// The smallest size of what a split along `axis` has to fit beside the
    /// new window, and the size it has to fit in.
    fn room_to_split(&self, old: ViewId, axis: usize, edge: Option<bool>) -> (i32, i32) {
        let top = self.top().unwrap();
        if edge.is_some() {
            (
                self.min_size(top, axis, MinFor::Nobody),
                self.size(top, axis),
            )
        } else if self.sizing.equalalways {
            // every window along the axis may shrink
            let mut minimum = self.min_size(old, axis, MinFor::Nobody);
            let mut node = old;
            while self.nodes[node].parent != self.root {
                let parent = self.nodes[node].parent;
                if self.stacks(parent, axis) {
                    minimum += self
                        .container(parent)
                        .children
                        .iter()
                        .filter(|&&child| child != node)
                        .map(|&child| self.min_size(child, axis, MinFor::Nobody))
                        .sum::<i32>();
                }
                node = parent;
            }
            (minimum, self.size(top, axis))
        } else {
            (
                self.min_size(old, axis, MinFor::Nobody),
                self.size(old, axis),
            )
        }
    }

    /// Puts the window `node`, which is in no container, beside the current
    /// window, or with `edge` at the start (`true`) or the end of the whole
    /// layout. `size` is the size asked for, 0 for half of the window that
    /// is split. `removed` is the axis along which the window gave up its
    /// old place, if it had one.
    fn place(
        &mut self,
        node: ViewId,
        layout: Layout,
        size: i32,
        edge: Option<bool>,
        removed: Option<usize>,
    ) {
        let Some(top) = self.top() else {
            self.nodes[node].parent = self.root;
            let root = self.root;
            self.container_mut(root).children.push(node);
            self.put_size(node, WIDTH, self.total(WIDTH));
            self.put_size(node, HEIGHT, self.total(HEIGHT));
            return;
        };
        let axis = layout.axis();
        let min = self.sizing.min(axis);
        let old = match edge {
            Some(true) => self.first_in(top),
            Some(false) => self.last_in(top),
            None => self.focus,
        };
        let (minimum, available) = self.room_to_split(old, axis, edge);
        let old_size = self.inner(old, axis);
        let mut new_size = if size == 0 { old_size / 2 } else { size };
        new_size = new_size.min(available - minimum - 1).max(min.max(1));

        // the windows are made equal if the new one does not fit in the old
        // one, or if a neighbour would be larger than one of the halves
        let mut equalize = old_size - new_size - 1 < min;
        let parent = self.nodes[old].parent;
        if !equalize && self.sizing.equalalways && size == 0 && parent != self.root {
            equalize = self.children(parent).into_iter().any(|sibling| {
                let other = self.inner(sibling, axis);
                sibling != old
                    && self.is_view(sibling)
                    && (other > new_size || other > old_size - new_size - 1)
            });
        }

        let (target, before) = match edge {
            Some(start) if self.layout(top) == Some(layout) => {
                let children = &self.container(top).children;
                let child = if start {
                    children[0]
                } else {
                    *children.last().unwrap()
                };
                (child, start)
            }
            Some(start) => (top, start),
            None if axis == WIDTH => (old, !self.sizing.splitright),
            None => (old, !self.sizing.splitbelow),
        };
        let mut parent = self.nodes[target].parent;
        if parent == self.root || self.layout(parent) != Some(layout) {
            parent = self.wrap(target, layout);
        }
        let position = self.position(target) + usize::from(!before);
        self.container_mut(parent).children.insert(position, node);
        self.nodes[node].parent = parent;

        let across = 1 - axis;
        self.put_size(node, across, self.size(target, across));
        self.put_size(node, axis, new_size + 1);
        if let Some(start) = edge {
            let rest = self.size(target, axis) - (new_size + 1);
            self.set_size(target, axis, rest, start);
        } else {
            self.put_size(old, axis, old_size - new_size);
        }

        if equalize || removed.is_some() {
            let mut axes = [false; 2];
            axes[axis] = true;
            if let Some(removed) = removed {
                axes[removed] = true;
            }
            self.equalize_for(node, true, axes);
        }
    }

    /// Takes `id` out of the layout and gives its space to a neighbour. The
    /// node itself stays in `self.nodes`.
    fn take_out(&mut self, id: ViewId) -> Option<Removed> {
        let parent = self.nodes[id].parent;
        if parent == self.root {
            let root = self.root;
            self.container_mut(root).children.clear();
            return None;
        }
        let siblings = self.children(parent);
        let position = siblings.iter().position(|&child| child == id).unwrap();
        let axis = self.layout(parent).unwrap().axis();
        // the next one gets the space, unless new windows open on that side
        let to_previous = if axis == WIDTH {
            self.sizing.splitright
        } else {
            self.sizing.splitbelow
        };
        let target = if position == 0 {
            siblings[1]
        } else if position + 1 == siblings.len() || to_previous {
            siblings[position - 1]
        } else {
            siblings[position + 1]
        };
        let receiver = self.first_in(target);
        let after = siblings.get(position + 1) == Some(&target);

        self.container_mut(parent).children.remove(position);
        let size = self.size(target, axis) + self.size(id, axis);
        self.set_size(target, axis, size, after);

        let mut container = Some(parent);
        if siblings.len() == 2 {
            // `target` is alone in its container and takes its place
            let grandparent = self.nodes[parent].parent;
            let position = self.position(parent);
            self.nodes.remove(parent);
            self.container_mut(grandparent).children[position] = target;
            self.nodes[target].parent = grandparent;
            container = None;
            if grandparent == self.root {
                if !self.is_view(target) {
                    container = Some(target);
                }
            } else if self.layout(target) == self.layout(grandparent) {
                // a container in a container of the same layout
                self.dissolve(target);
            }
        }
        Some(Removed {
            receiver,
            axis,
            container,
        })
    }

    // ----- windows -----------------------------------------------------------

    /// Gives the options that decide sizes new values, as `:set` does. A
    /// change takes effect at once: `equalalways` switched on makes the
    /// windows equal, and setting `winheight` or `winwidth` (`set`) enlarges
    /// the current window if it is smaller.
    pub fn set_sizing(&mut self, sizing: Sizing, set: Option<SizeOption>) {
        let old = std::mem::replace(&mut self.sizing, sizing);
        if self.top().is_none() {
            return;
        }
        if sizing.equalalways && !old.equalalways {
            self.equalize_for(self.focus, false, BOTH);
        }
        let axis = match set {
            Some(SizeOption::Winheight) => HEIGHT,
            Some(SizeOption::Winwidth) => WIDTH,
            None => return self.recalculate(),
        };
        if self.len() > 1 && self.inner(self.focus, axis) < sizing.want(axis) {
            self.resize_window(self.focus, axis, sizing.want(axis));
        }
        self.recalculate();
    }

    pub fn sizing(&self) -> Sizing {
        self.sizing
    }

    /// The number of windows.
    pub fn len(&self) -> usize {
        self.traverse().count()
    }

    /// Adds a window beside the current one and gives it the focus: beside
    /// it in its container, or as the first window.
    pub fn insert(&mut self, view: View) -> ViewId {
        let layout = match self.nodes.get(self.focus) {
            Some(node) if self.focus != self.root => self.layout(node.parent),
            _ => None,
        };
        self.split(view, layout.unwrap_or(Layout::Vertical))
    }

    /// Splits the current window along `layout` and gives the new window the
    /// focus.
    pub fn split(&mut self, view: View, layout: Layout) -> ViewId {
        let size = self.next_split_size.take();
        self.split_sized(view, layout, size)
    }

    pub fn redirect_split_to_tab(&mut self, after: Option<usize>) -> Option<usize> {
        std::mem::replace(&mut self.next_split_tab, after)
    }

    /// Adds a window of `height` lines (fewer where there is no room) at
    /// the bottom of the layout, over its whole width, and gives it the
    /// focus: the place of the cmdline window. Returns it with what
    /// [`Self::close_restoring`] puts back; `None` if there is no room for
    /// another window.
    pub fn open_at_bottom(&mut self, view: View, height: u16) -> Option<(ViewId, Saved)> {
        self.show_last_status_for_another_window();
        let top = self.top()?;
        let minimum = self.min_size(top, HEIGHT, MinFor::Nobody);
        if self.size(top, HEIGHT) - minimum - 1 < 1 {
            return None;
        }
        let saved = Saved {
            sizes: self
                .nodes
                .iter()
                .map(|(id, node)| (id, node.size))
                .collect(),
            focus: self.focus,
            previous: self.previous,
        };
        let node = self.nodes.insert(Node::view(view));
        self.get_mut(node).id = node;
        // the windows above keep their sizes as far as there is room
        let sizing = self.sizing;
        self.sizing.equalalways = false;
        self.place(node, Layout::Horizontal, height.into(), Some(false), None);
        self.sizing = sizing;
        self.previous = Some(self.focus);
        self.focus = node;
        self.recalculate();
        Some((node, saved))
    }

    /// Closes the window `id` that [`Self::open_at_bottom`] opened: the
    /// other windows get the sizes and the focus they had before.
    pub fn close_restoring(&mut self, id: ViewId, saved: Saved) {
        self.remove(id);
        for (node, size) in saved.sizes {
            if self.nodes.contains_key(node) {
                self.put_size(node, WIDTH, size[WIDTH].into());
                self.put_size(node, HEIGHT, size[HEIGHT].into());
            }
        }
        if self.contains(saved.focus) {
            self.focus = saved.focus;
        }
        self.previous = saved.previous.filter(|&id| self.nodes.contains_key(id));
        self.recalculate();
    }

    /// Asks the next [`Self::split`] for a window of `size` lines or columns,
    /// as a count before a split command does.
    pub fn size_next_split(&mut self, size: Option<u16>) {
        self.next_split_size = size;
    }

    /// Splits the current window along `layout`. The new window is `size`
    /// lines or columns large, or half of the current one, and gets the
    /// focus. `splitbelow` and `splitright` decide its side.
    pub fn split_sized(&mut self, view: View, layout: Layout, size: Option<u16>) -> ViewId {
        if let Some(after) = self.next_split_tab.take() {
            self.new_tab(after.min(self.tab_count()));
        }
        self.show_last_status_for_another_window();
        let node = self.nodes.insert(Node::view(view));
        self.get_mut(node).id = node;
        let first = self.top().is_none();
        let size = size.map_or(0, i32::from);
        self.place(node, layout, size, None, None);
        if first {
            self.focus = node;
        } else {
            // entering the window gives it the size that was asked for
            let axis = layout.axis();
            let sizing = self.sizing;
            if size != 0 {
                let size = size.clamp(0, u16::MAX.into()) as u16;
                if axis == WIDTH {
                    self.sizing.winwidth = size;
                } else {
                    self.sizing.winheight = size;
                }
            }
            self.enter_window(node);
            self.sizing = sizing;
        }
        self.recalculate();
        self.apply_last_status();
        node
    }

    fn enter_window(&mut self, id: ViewId) {
        if id == self.focus {
            return;
        }
        if self.nodes.contains_key(self.focus) && self.focus != self.root {
            self.previous = Some(self.focus);
        }
        self.focus = id;
        self.grow_current();
    }

    /// Gives the window `id` the focus. It grows to `winheight` lines and
    /// `winwidth` columns if it is smaller.
    pub fn enter(&mut self, id: ViewId) {
        self.enter_window(id);
        self.recalculate();
    }

    /// The window that had the focus before the current one, if it is still
    /// there.
    pub fn previous(&self) -> Option<ViewId> {
        self.previous.filter(|&id| self.contains(id))
    }

    /// Closes the window `index`. Its space goes to the window after it, or
    /// to the one before it if it is the last one or new windows open on
    /// that side; the window that gets the space gets the focus if `index`
    /// had it.
    pub fn remove(&mut self, index: ViewId) {
        if self.tab_count() > 1 && !self.traverse().any(|(id, _)| id == index) {
            let origin = self.root;
            let alternate = self.alternate_page;
            let i = (0..self.tab_count())
                .find(|&i| self.tab_windows(i).any(|(id, _)| id == index))
                .unwrap();
            self.select_tab(i);
            self.remove(index);
            let i = self.pages.iter().position(|p| p.root == origin).unwrap();
            self.select_tab(i);
            self.alternate_page = alternate.filter(|id| self.nodes.contains_key(*id));
            return;
        }
        let removed = self.take_out(index);
        self.nodes.remove(index);
        if self.previous == Some(index) {
            self.previous = None;
        }
        let Some(removed) = removed else {
            self.recalculate();
            if self.tab_count() > 1 {
                let old = self.current_page;
                let next = if old + 1 < self.tab_count() {
                    old + 1
                } else {
                    old - 1
                };
                let root = self.root;
                self.select_tab(next);
                self.pages.remove(old);
                self.nodes.remove(root);
                self.current_page -= usize::from(next > old);
                self.alternate_page = None;
            }
            return;
        };
        self.finish_removal(index, removed);
    }

    fn finish_removal(&mut self, index: ViewId, removed: Removed) {
        let had_focus = self.focus == index;
        if had_focus {
            self.focus = removed.receiver;
        }
        if self.sizing.equalalways {
            let focus = self.focus;
            let only_current = removed.container == Some(self.nodes[focus].parent);
            let mut axes = [false; 2];
            axes[removed.axis] = true;
            self.equalize_for(focus, only_current, axes);
        }
        if had_focus {
            self.grow_current();
        }
        self.recalculate();
        self.apply_last_status();
    }

    /// Makes all windows equally high and wide, as far as `winheight` and
    /// `winwidth` of the current one allow.
    pub fn equalize(&mut self) {
        self.equalize_for(self.focus, false, BOTH);
        self.recalculate();
    }

    /// The height of the window `id` in lines, without its status line.
    pub fn window_height(&self, id: ViewId) -> u16 {
        self.inner(id, HEIGHT).max(0) as u16
    }

    /// The width of the window `id` in columns.
    pub fn window_width(&self, id: ViewId) -> u16 {
        self.inner(id, WIDTH).max(0) as u16
    }

    /// Makes the window `id` `height` lines high, as far as there is room:
    /// the windows below it give or get the lines first, then the ones
    /// above.
    pub fn set_window_height(&mut self, id: ViewId, height: usize) {
        self.resize_window(id, HEIGHT, height.min(10_000) as i32);
        self.recalculate();
    }

    /// Makes the window `id` `width` columns wide, as far as there is room:
    /// the windows right of it give or get the columns first, then the ones
    /// left of it.
    pub fn set_window_width(&mut self, id: ViewId, width: usize) {
        self.resize_window(id, WIDTH, width.min(10_000) as i32);
        self.recalculate();
    }

    /// Rotates the windows of the container of the current window `count`
    /// times: downwards and rightwards the last one becomes the first, with
    /// `upwards` the first one becomes the last. Each keeps its size.
    pub fn rotate(&mut self, upwards: bool, count: usize) -> Result<(), LayoutError> {
        let parent = self.nodes[self.focus].parent;
        if parent == self.root {
            return Err(LayoutError::OnlyWindow);
        }
        let children = &self.container(parent).children;
        if !children.iter().all(|&child| self.is_view(child)) {
            return Err(LayoutError::SiblingIsSplit);
        }
        let by = count % children.len();
        let children = &mut self.container_mut(parent).children;
        if upwards {
            children.rotate_left(by);
        } else {
            children.rotate_right(by);
        }
        self.recalculate();
        Ok(())
    }

    /// Exchanges the current window with the next one of its container, the
    /// previous one if it is the last, or the one numbered `count` in the
    /// container. Each keeps its size. The focus stays on the current
    /// window: the caller enters the other one, which is returned. `None` if
    /// there is no window to exchange with.
    pub fn exchange(&mut self, count: Option<usize>) -> Option<ViewId> {
        let focus = self.focus;
        let parent = self.nodes[focus].parent;
        if parent == self.root {
            return None;
        }
        let children = &self.container(parent).children;
        let position = self.position(focus);
        let other = match count {
            Some(count) => count.max(1) - 1,
            None if position + 1 < children.len() => position + 1,
            None => position - 1,
        };
        let with = *children.get(other)?;
        if with == focus || !self.is_view(with) {
            return None;
        }
        self.container_mut(parent).children.swap(position, other);
        self.recalculate();
        Some(with)
    }

    /// Moves the current window to the edge of the layout in `direction`,
    /// where it takes the full height or width.
    pub fn move_to_edge(
        &mut self,
        direction: Direction,
        count: Option<u16>,
    ) -> Result<(), LayoutError> {
        let focus = self.focus;
        let (axis, start) = direction.axis();
        let top = self.top().filter(|&top| top != focus);
        let top = top.ok_or(LayoutError::OnlyWindow)?;
        // the other windows at their smallest must leave room for this one
        let others = self.min_size_without(top, axis, MinFor::Nobody, Some(focus));
        if self.size(top, axis) < others + self.sizing.min(axis).max(1) + 1 {
            return Err(LayoutError::NoRoom);
        }
        let height = self.inner(focus, HEIGHT);
        let removed = self.take_out(focus).ok_or(LayoutError::OnlyWindow)?;
        // the window is split off the one at that edge
        let top = self.top().unwrap();
        let beside = if start {
            self.first_in(top)
        } else {
            self.last_in(top)
        };
        self.changes.push(Change::Moved {
            window: focus,
            beside,
        });
        let size = count.map_or(0, i32::from);
        self.place(
            focus,
            Layout::along(axis),
            size,
            Some(start),
            Some(removed.axis),
        );
        if axis == HEIGHT && size == 0 {
            // the window keeps its height
            self.resize_window(focus, HEIGHT, height);
            if self.sizing.equalalways {
                self.equalize_for(focus, true, [false, true]);
            }
        }
        self.recalculate();
        Ok(())
    }

    /// The window `count` windows away from the current one in `direction`,
    /// or the last one on the way. Where several windows are on that side,
    /// it is the one at the line or column of `cursor`, the position of the
    /// cursor on the screen as column and line.
    pub fn neighbor(&self, direction: Direction, count: usize, cursor: (u16, u16)) -> ViewId {
        self.neighbor_of(self.focus, direction, count, cursor)
    }

    fn neighbor_of(
        &self,
        from: ViewId,
        direction: Direction,
        count: usize,
        cursor: (u16, u16),
    ) -> ViewId {
        let (axis, back) = direction.axis();
        let cursor = [i32::from(cursor.0), i32::from(cursor.1)];
        let mut found = from;
        'count: for _ in 0..count {
            // up to a node that has a sibling on that side
            let mut node = found;
            let mut next = loop {
                let parent = self.nodes[node].parent;
                if parent == self.root {
                    break 'count;
                }
                if self.stacks(parent, axis) {
                    let children = &self.container(parent).children;
                    let position = self.position(node);
                    let sibling = if back {
                        position.checked_sub(1)
                    } else {
                        Some(position + 1).filter(|&next| next < children.len())
                    };
                    if let Some(sibling) = sibling {
                        break children[sibling];
                    }
                }
                node = parent;
            };
            // down to the window of it that is nearest
            while let Content::Container(container) = &self.nodes[next].content {
                let children = &container.children;
                let along = container.layout.axis();
                let mut pick = 0;
                if along != axis {
                    // side by side for this direction: the one at the cursor
                    while pick + 1 < children.len() {
                        let child = &self.nodes[children[pick]];
                        let end = i32::from(child.at[along]) + i32::from(child.size[along]);
                        if end > cursor[along] {
                            break;
                        }
                        pick += 1;
                    }
                } else if back {
                    pick = children.len() - 1;
                }
                next = children[pick];
            }
            found = next;
        }
        found
    }

    /// The window numbered `number` from 1 in the order of [`Self::traverse`],
    /// or the last one.
    pub fn nth(&self, number: usize) -> ViewId {
        let mut views = self.traverse().map(|(id, _)| id);
        let last = self.last();
        views.nth(number.saturating_sub(1)).unwrap_or(last)
    }

    /// The top left window.
    pub fn first(&self) -> ViewId {
        self.top().map_or(self.root, |top| self.first_in(top))
    }

    /// The bottom right window.
    pub fn last(&self) -> ViewId {
        self.top().map_or(self.root, |top| self.last_in(top))
    }

    pub fn views(&self) -> impl Iterator<Item = (&View, bool)> {
        self.traverse().map(|(id, view)| (view, self.focus == id))
    }

    pub fn all_views(&self) -> impl Iterator<Item = (&View, bool)> {
        let focus = self.focus;
        self.nodes.iter().filter_map(move |(key, node)| match node {
            Node {
                content: Content::View(view),
                ..
            } => Some((view.as_ref(), focus == key)),
            _ => None,
        })
    }

    /// Mutable iteration for document maintenance includes parked windows.
    pub fn views_mut(&mut self) -> impl Iterator<Item = (&mut View, bool)> {
        let focus = self.focus;
        self.nodes
            .iter_mut()
            .filter_map(move |(key, node)| match node {
                Node {
                    content: Content::View(view),
                    ..
                } => Some((view.as_mut(), focus == key)),
                _ => None,
            })
    }

    /// Get reference to a [View] by index.
    /// # Panics
    ///
    /// Panics if `index` is not in self.nodes, or if the node's content is not [Content::View]. This can be checked with [Self::contains].
    pub fn get(&self, index: ViewId) -> &View {
        self.try_get(index).unwrap()
    }

    /// Try to get reference to a [View] by index. Returns `None` if node content is not a [`Content::View`].
    ///
    /// Does not panic if the view does not exists anymore.
    pub fn try_get(&self, index: ViewId) -> Option<&View> {
        match self.nodes.get(index) {
            Some(Node {
                content: Content::View(view),
                ..
            }) => Some(view),
            _ => None,
        }
    }

    /// Get a mutable reference to a [View] by index.
    /// # Panics
    ///
    /// Panics if `index` is not in self.nodes, or if the node's content is not [Content::View]. This can be checked with [Self::contains].
    pub fn get_mut(&mut self, index: ViewId) -> &mut View {
        match &mut self.nodes[index] {
            Node {
                content: Content::View(view),
                ..
            } => view,
            _ => unreachable!(),
        }
    }

    /// Check if tree contains a [Node] with a given index.
    pub fn contains(&self, index: ViewId) -> bool {
        self.nodes.contains_key(index)
    }

    pub fn is_empty(&self) -> bool {
        self.top().is_none()
    }

    /// The screen has a new size. What it gained goes to the last windows,
    /// what it lost is taken from them, down to their smallest size, then
    /// from the ones before them.
    pub fn resize(&mut self, area: Rect) -> bool {
        if self.area != area {
            self.area = area;
            self.fit();
            return true;
        }
        false
    }

    /// Says when the windows at the bottom have a status line, as
    /// `laststatus` decides. The line they lose goes to their text and the
    /// one they get is taken from it, as when the screen changes its size.
    /// Returns whether the layout changed.
    pub fn set_last_status(&mut self, rule: LastStatus) -> bool {
        self.last_status_rule = rule;
        self.apply_last_status()
    }

    /// Gives the windows at the bottom their status line or takes it away,
    /// if the rule says something else than what they have.
    fn apply_last_status(&mut self) -> bool {
        let shown = match self.last_status_rule {
            LastStatus::Never => false,
            LastStatus::WithTwoWindows => self.views().nth(1).is_some(),
            LastStatus::Always => true,
        };
        self.show_last_status(shown)
    }

    fn show_last_status(&mut self, shown: bool) -> bool {
        if self.last_status != shown {
            self.last_status = shown;
            self.fit();
            return true;
        }
        false
    }

    /// As in vim, an only window gets the status line that a second window
    /// brings before it gives the new window its part.
    fn show_last_status_for_another_window(&mut self) {
        if self.last_status_rule == LastStatus::WithTwoWindows && self.top().is_some() {
            self.show_last_status(true);
        }
    }

    /// Makes the layout as large as the area is now.
    fn fit(&mut self) {
        if let Some(top) = self.top() {
            for axis in [HEIGHT, WIDTH] {
                // the lines given up come back if the windows need them
                let size = self
                    .total(axis)
                    .max(self.min_size(top, axis, MinFor::Current));
                self.set_size(top, axis, size, false);
            }
            let used = self.nodes[top].size[HEIGHT];
            self.unused_lines = self.lines().saturating_sub(used);
        }
        self.recalculate();
    }

    /// The line below the windows at the bottom: the end of the area, or
    /// less when the layout has given lines up.
    pub fn bottom(&self) -> u16 {
        self.views()
            .map(|(view, _)| view.area.bottom())
            .max()
            .unwrap_or(self.area.bottom())
    }

    /// Gives every window its place on the screen, from the sizes.
    pub fn recalculate(&mut self) {
        let Some(top) = self.top() else {
            // There are no more views, so the tree should focus itself again.
            self.focus = self.root;
            return;
        };
        let (right, bottom) = (self.area.right(), self.area.bottom());
        let last_status = self.last_status;
        self.stack.push((top, [self.area.x, self.area.y]));
        while let Some((key, at)) = self.stack.pop() {
            let node = &mut self.nodes[key];
            node.at = at;
            let size = node.size;
            match &mut node.content {
                Content::View(view) => {
                    // a window that does not fit shows what does
                    let (x, y) = (at[WIDTH].min(right), at[HEIGHT].min(bottom));
                    let width = size[WIDTH].saturating_sub(1).min(right - x);
                    let height = size[HEIGHT].min(bottom - y);
                    view.area = Rect::new(x, y, width, height);
                    // the status line of a window at the bottom is below
                    // the area when the layout is a line higher than it
                    view.status_line = last_status || y.saturating_add(size[HEIGHT]) <= bottom;
                }
                Content::Container(container) => {
                    let axis = container.layout.axis();
                    let mut at = at;
                    let children = container.children.clone();
                    for child in children {
                        self.stack.push((child, at));
                        at[axis] = at[axis].saturating_add(self.nodes[child].size[axis]);
                    }
                }
            }
        }
    }

    pub fn traverse(&self) -> Traverse<'_> {
        Traverse::new(self)
    }

    /// Finds the split in the given direction if it exists
    pub fn find_split_in_direction(&self, id: ViewId, direction: Direction) -> Option<ViewId> {
        let view = self.try_get(id)?;
        let found = self.neighbor_of(id, direction, 1, (view.area.x, view.area.y));
        (found != id).then_some(found)
    }

    pub fn prev(&self) -> ViewId {
        let mut views = self
            .traverse()
            .rev()
            .skip_while(|&(id, _view)| id != self.focus)
            .skip(1); // Skip focused value
        if let Some((id, _)) = views.next() {
            id
        } else {
            // extremely crude, take the last item
            let (key, _) = self.traverse().next_back().unwrap();
            key
        }
    }

    pub fn next(&self) -> ViewId {
        let mut views = self
            .traverse()
            .skip_while(|&(id, _view)| id != self.focus)
            .skip(1); // Skip focused value
        if let Some((id, _)) = views.next() {
            id
        } else {
            // extremely crude, take the first item again
            let (key, _) = self.traverse().next().unwrap();
            key
        }
    }

    /// Turns the container of the current window: windows that were side by
    /// side are one above the other and the reverse. All windows are made
    /// equal.
    pub fn transpose(&mut self) {
        let parent = self.nodes[self.focus].parent;
        if parent == self.root {
            return;
        }
        let layout = match self.container(parent).layout {
            Layout::Vertical => Layout::Horizontal,
            Layout::Horizontal => Layout::Vertical,
        };
        self.container_mut(parent).layout = layout;
        // containers of the same layout in each other become one
        for child in self.children(parent) {
            if self.layout(child) == Some(layout) {
                self.dissolve(child);
            }
        }
        let grandparent = self.nodes[parent].parent;
        if grandparent != self.root && self.layout(grandparent) == Some(layout) {
            self.dissolve(parent);
        }
        self.equalize_for(self.focus, false, BOTH);
        self.recalculate();
    }

    /// Gives the children of the container `id` to its parent, in its place.
    fn dissolve(&mut self, id: ViewId) {
        let parent = self.nodes[id].parent;
        let position = self.position(id);
        let children = self.children(id);
        self.nodes.remove(id);
        for &child in &children {
            self.nodes[child].parent = parent;
        }
        self.container_mut(parent)
            .children
            .splice(position..=position, children);
    }

    /// Exchanges the current window with the one in `direction`. The sizes
    /// stay where they are; the current window keeps the focus.
    pub fn swap_split_in_direction(&mut self, direction: Direction) -> Option<()> {
        let focus = self.focus;
        let target = self.find_split_in_direction(focus, direction)?;
        let (focus_parent, target_parent) = (self.nodes[focus].parent, self.nodes[target].parent);
        let (focus_position, target_position) = (self.position(focus), self.position(target));
        self.container_mut(focus_parent).children[focus_position] = target;
        self.container_mut(target_parent).children[target_position] = focus;
        self.nodes[focus].parent = target_parent;
        self.nodes[target].parent = focus_parent;
        let size = self.nodes[focus].size;
        self.nodes[focus].size = self.nodes[target].size;
        self.nodes[target].size = size;
        self.recalculate();
        Some(())
    }

    pub fn area(&self) -> Rect {
        self.area
    }
}

#[derive(Debug)]
pub struct Traverse<'a> {
    tree: &'a Tree,
    stack: Vec<ViewId>, // TODO: reuse the one we use on update
}

impl<'a> Traverse<'a> {
    fn new(tree: &'a Tree) -> Self {
        Self {
            tree,
            stack: vec![tree.root],
        }
    }
}

impl<'a> Iterator for Traverse<'a> {
    type Item = (ViewId, &'a View);

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            let key = self.stack.pop()?;

            let node = &self.tree.nodes[key];

            match &node.content {
                Content::View(view) => return Some((key, view)),
                Content::Container(container) => {
                    self.stack.extend(container.children.iter().rev());
                }
            }
        }
    }
}

impl DoubleEndedIterator for Traverse<'_> {
    fn next_back(&mut self) -> Option<Self::Item> {
        loop {
            let key = self.stack.pop()?;

            let node = &self.tree.nodes[key];

            match &node.content {
                Content::View(view) => return Some((key, view)),
                Content::Container(container) => {
                    self.stack.extend(container.children.iter());
                }
            }
        }
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::editor::GutterConfig;
    use crate::DocumentId;

    /// A tree in which new windows open to the right and below, as the
    /// tests draw them.
    fn tree(width: u16, height: u16) -> Tree {
        let mut tree = Tree::new(Rect::new(0, 0, width, height));
        let sizing = Sizing {
            splitbelow: true,
            splitright: true,
            ..Sizing::default()
        };
        tree.set_sizing(sizing, None);
        tree
    }

    #[test]
    fn find_split_in_direction() {
        let mut tree = tree(180, 80);
        let mut view = View::new(DocumentId::default(), GutterConfig::default());
        view.area = Rect::new(0, 0, 180, 80);
        tree.insert(view);

        let l0 = tree.focus;
        let view = View::new(DocumentId::default(), GutterConfig::default());
        tree.split(view, Layout::Vertical);
        let r0 = tree.focus;

        tree.focus = l0;
        let view = View::new(DocumentId::default(), GutterConfig::default());
        tree.split(view, Layout::Horizontal);
        let l1 = tree.focus;

        tree.focus = l0;
        let view = View::new(DocumentId::default(), GutterConfig::default());
        tree.split(view, Layout::Vertical);

        // Tree in test
        // | L0  | L2 |    |
        // |    L1    | R0 |
        let l2 = tree.focus;
        assert_eq!(Some(l0), tree.find_split_in_direction(l2, Direction::Left));
        assert_eq!(Some(l1), tree.find_split_in_direction(l2, Direction::Down));
        assert_eq!(Some(r0), tree.find_split_in_direction(l2, Direction::Right));
        assert_eq!(None, tree.find_split_in_direction(l2, Direction::Up));

        tree.focus = l1;
        assert_eq!(None, tree.find_split_in_direction(l1, Direction::Left));
        assert_eq!(None, tree.find_split_in_direction(l1, Direction::Down));
        assert_eq!(Some(r0), tree.find_split_in_direction(l1, Direction::Right));
        assert_eq!(Some(l0), tree.find_split_in_direction(l1, Direction::Up));

        tree.focus = l0;
        assert_eq!(None, tree.find_split_in_direction(l0, Direction::Left));
        assert_eq!(Some(l1), tree.find_split_in_direction(l0, Direction::Down));
        assert_eq!(Some(l2), tree.find_split_in_direction(l0, Direction::Right));
        assert_eq!(None, tree.find_split_in_direction(l0, Direction::Up));

        tree.focus = r0;
        assert_eq!(Some(l2), tree.find_split_in_direction(r0, Direction::Left));
        assert_eq!(None, tree.find_split_in_direction(r0, Direction::Down));
        assert_eq!(None, tree.find_split_in_direction(r0, Direction::Right));
        assert_eq!(None, tree.find_split_in_direction(r0, Direction::Up));
    }

    #[test]
    fn swap_split_in_direction() {
        let mut tree = tree(180, 80);

        let doc_l0 = DocumentId::default();
        let mut view = View::new(doc_l0, GutterConfig::default());
        view.area = Rect::new(0, 0, 180, 80);
        tree.insert(view);

        let l0 = tree.focus;

        let doc_r0 = DocumentId::default();
        let view = View::new(doc_r0, GutterConfig::default());
        tree.split(view, Layout::Vertical);
        let r0 = tree.focus;

        tree.focus = l0;

        let doc_l1 = DocumentId::default();
        let view = View::new(doc_l1, GutterConfig::default());
        tree.split(view, Layout::Horizontal);
        let l1 = tree.focus;

        tree.focus = l0;

        let doc_l2 = DocumentId::default();
        let view = View::new(doc_l2, GutterConfig::default());
        tree.split(view, Layout::Vertical);
        let l2 = tree.focus;

        // Views in test
        // | L0  | L2 |    |
        // |    L1    | R0 |

        // Document IDs in test
        // | l0  | l2 |    |
        // |    l1    | r0 |

        fn doc_id(tree: &Tree, view_id: ViewId) -> Option<DocumentId> {
            if let Content::View(view) = &tree.nodes[view_id].content {
                Some(view.doc)
            } else {
                None
            }
        }

        tree.focus = l0;
        // `*` marks the view in focus from view table (here L0)
        // | l0*  | l2 |    |
        // |    l1     | r0 |
        tree.swap_split_in_direction(Direction::Down);
        // | l1   | l2 |    |
        // |    l0*    | r0 |
        assert_eq!(tree.focus, l0);
        assert_eq!(doc_id(&tree, l0), Some(doc_l1));
        assert_eq!(doc_id(&tree, l1), Some(doc_l0));
        assert_eq!(doc_id(&tree, l2), Some(doc_l2));
        assert_eq!(doc_id(&tree, r0), Some(doc_r0));

        tree.swap_split_in_direction(Direction::Right);

        // | l1  | l2 |     |
        // |    r0    | l0* |
        assert_eq!(tree.focus, l0);
        assert_eq!(doc_id(&tree, l0), Some(doc_l1));
        assert_eq!(doc_id(&tree, l1), Some(doc_r0));
        assert_eq!(doc_id(&tree, l2), Some(doc_l2));
        assert_eq!(doc_id(&tree, r0), Some(doc_l0));

        // cannot swap, nothing changes
        tree.swap_split_in_direction(Direction::Up);
        // | l1  | l2 |     |
        // |    r0    | l0* |
        assert_eq!(tree.focus, l0);
        assert_eq!(doc_id(&tree, l0), Some(doc_l1));
        assert_eq!(doc_id(&tree, l1), Some(doc_r0));
        assert_eq!(doc_id(&tree, l2), Some(doc_l2));
        assert_eq!(doc_id(&tree, r0), Some(doc_l0));

        // cannot swap, nothing changes
        tree.swap_split_in_direction(Direction::Down);
        // | l1  | l2 |     |
        // |    r0    | l0* |
        assert_eq!(tree.focus, l0);
        assert_eq!(doc_id(&tree, l0), Some(doc_l1));
        assert_eq!(doc_id(&tree, l1), Some(doc_r0));
        assert_eq!(doc_id(&tree, l2), Some(doc_l2));
        assert_eq!(doc_id(&tree, r0), Some(doc_l0));

        tree.focus = l2;
        // | l1  | l2* |    |
        // |    r0     | l0 |

        tree.swap_split_in_direction(Direction::Down);
        // | l1  | r0  |    |
        // |    l2*    | l0 |
        assert_eq!(tree.focus, l2);
        assert_eq!(doc_id(&tree, l0), Some(doc_l1));
        assert_eq!(doc_id(&tree, l1), Some(doc_l2));
        assert_eq!(doc_id(&tree, l2), Some(doc_r0));
        assert_eq!(doc_id(&tree, r0), Some(doc_l0));

        tree.swap_split_in_direction(Direction::Up);
        // | l2* | r0 |    |
        // |    l1    | l0 |
        assert_eq!(tree.focus, l2);
        assert_eq!(doc_id(&tree, l0), Some(doc_l2));
        assert_eq!(doc_id(&tree, l1), Some(doc_l1));
        assert_eq!(doc_id(&tree, l2), Some(doc_r0));
        assert_eq!(doc_id(&tree, r0), Some(doc_l0));
    }

    #[test]
    fn all_vertical_views_have_same_width() {
        let tree_area_width = 180;
        let mut tree = tree(tree_area_width, 80);
        let mut view = View::new(DocumentId::default(), GutterConfig::default());
        view.area = Rect::new(0, 0, 180, 80);
        tree.insert(view);

        let view = View::new(DocumentId::default(), GutterConfig::default());
        tree.split(view, Layout::Vertical);

        let view = View::new(DocumentId::default(), GutterConfig::default());
        tree.split(view, Layout::Horizontal);

        tree.remove(tree.focus);

        let view = View::new(DocumentId::default(), GutterConfig::default());
        tree.split(view, Layout::Vertical);

        // Make sure that we only have one level in the tree.
        assert_eq!(3, tree.views().count());
        assert_eq!(
            vec![
                tree_area_width / 3 - 1, // gap here
                tree_area_width / 3 - 1, // gap here
                tree_area_width / 3
            ],
            tree.views()
                .map(|(view, _)| view.area.width)
                .collect::<Vec<_>>()
        );
    }

    /// As in the Oracle on a screen of 24 lines: the windows at the bottom
    /// get the line of the status line they do not show.
    #[test]
    fn the_windows_at_the_bottom_have_no_status_line_when_it_is_taken_away() {
        let mut tree = tree(80, 23);
        tree.insert(View::new(DocumentId::default(), GutterConfig::default()));
        tree.split(
            View::new(DocumentId::default(), GutterConfig::default()),
            Layout::Horizontal,
        );
        let windows = |tree: &Tree| -> Vec<(u16, u16, bool)> {
            let mut windows: Vec<_> = tree
                .views()
                .map(|(view, _)| (view.area.y, view.area.height, view.status_line))
                .collect();
            windows.sort();
            windows
        };
        assert_eq!(windows(&tree), [(0, 11, true), (11, 12, true)]);

        assert!(tree.set_last_status(LastStatus::Never));
        assert_eq!(windows(&tree), [(0, 11, true), (11, 12, false)]);
        assert!(!tree.set_last_status(LastStatus::Never));

        tree.remove(tree.focus);
        assert_eq!(windows(&tree), [(0, 23, false)]);
        assert!(tree.set_last_status(LastStatus::Always));
        assert_eq!(windows(&tree), [(0, 23, true)]);

        // an only window gets its status line before it is split
        assert!(tree.set_last_status(LastStatus::WithTwoWindows));
        assert_eq!(windows(&tree), [(0, 23, false)]);
        let new = tree.split(
            View::new(DocumentId::default(), GutterConfig::default()),
            Layout::Horizontal,
        );
        assert_eq!(windows(&tree), [(0, 11, true), (11, 12, true)]);
        tree.remove(new);
        assert_eq!(windows(&tree), [(0, 23, false)]);
    }

    #[test]
    fn vsplit_sizes_follow_winwidth() {
        let (tree_area_width, tree_area_height) = (80, 24);
        let mut tree = tree(tree_area_width, tree_area_height);
        let mut view = View::new(DocumentId::default(), GutterConfig::default());
        view.area = Rect::new(0, 0, tree_area_width, tree_area_height);
        tree.insert(view);

        for _ in 0..9 {
            let view = View::new(DocumentId::default(), GutterConfig::default());
            tree.split(view, Layout::Vertical);
        }

        // The widths vim gives after nine `CTRL-W v` with `splitright`: the
        // windows are equal while a split leaves the new one `winwidth` (20)
        // columns, then the window that is split gives up its columns.
        assert_eq!(10, tree.views().count());
        assert_eq!(
            vec![9, 9, 9, 9, 9, 3, 1, 1, 1, 20],
            tree.traverse()
                .map(|(_, view)| view.area.width)
                .collect::<Vec<_>>()
        );
    }
}
