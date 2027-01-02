use crate::{graphics::Rect, View, ViewId};
use slotmap::SlotMap;

// the dimensions are recomputed on window resize/tree change.
//
#[derive(Debug)]
pub struct Tree {
    root: ViewId,
    // (container, index inside the container)
    pub focus: ViewId,
    // fullscreen: bool,
    area: Rect,

    nodes: SlotMap<ViewId, Node>,

    // used for traversals
    stack: Vec<(ViewId, Rect)>,

    /// From the outermost to the innermost.
    docks: Vec<Dock>,
    /// Docks that aren't shown, to open them again where they were and with the size they had.
    closed_docks: Vec<Dock>,
    /// The split that had focus before a dock.
    previous_split: Option<ViewId>,
}

/// The panes that can be docked, from the outermost to the innermost.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum DockKind {
    FileTree,
    Terminal,
    Agent,
    /// What is typed to the agent. It's within the dock of the agent, at the bottom.
    AgentPrompt,
}

/// The narrowest dock worth drawing, and the columns that are always left to the splits.
const MIN_DOCK_WIDTH: u16 = 10;
const MIN_SPLITS_WIDTH: u16 = 20;
/// One line and the statusline.
const MIN_DOCK_HEIGHT: u16 = 2;
const MIN_SPLITS_HEIGHT: u16 = 4;
/// How small a split can be made.
const MIN_SPLIT_WIDTH: u16 = 10;
const MIN_SPLIT_HEIGHT: u16 = 3;

/// A view beside the splits that isn't part of their layout. It's its own parent, and it isn't
/// visited by [`Tree::traverse`].
#[derive(Debug)]
struct Dock {
    kind: DockKind,
    view: ViewId,
    layout: DockLayout,
    /// What `layout` was before the user moved or resized the dock.
    configured: DockLayout,
}

/// Where a dock is and how big it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DockLayout {
    /// The side of the splits that the dock is on.
    pub side: Direction,
    /// The width with the border towards the splits. Only used on the left and right.
    pub width: u16,
    /// Only used above and below the splits, and for the prompt of the agent.
    pub height: u16,
}

impl DockLayout {
    fn size(&self) -> u16 {
        match self.side.axis() {
            Layout::Vertical => self.width,
            Layout::Horizontal => self.height,
        }
    }
}

impl Dock {
    /// Takes over what changed in the configuration. Anything else stays as the user made it.
    fn configure(&mut self, new: DockLayout) {
        let old = std::mem::replace(&mut self.configured, new);
        if old.side != new.side {
            self.layout.side = new.side;
        }
        if old.width != new.width {
            self.layout.width = new.width;
        }
        if old.height != new.height {
            self.layout.height = new.height;
        }
    }
}

/// Divides the dock of the agent into the output and the prompt below it. The output gets the whole
/// area if there isn't enough room for both.
fn prompt_areas(area: Rect, height: u16) -> (Rect, Rect) {
    let room = area.height.saturating_sub(MIN_DOCK_HEIGHT);
    if room < MIN_DOCK_HEIGHT {
        return (area, Rect::default());
    }
    let height = height.clamp(MIN_DOCK_HEIGHT, room);
    (
        area.clip_bottom(height),
        area.clip_top(area.height - height),
    )
}

/// Divides `area` into the dock, without its border, and the rest. Returns `None` if there isn't
/// enough room for both.
fn dock_areas(area: Rect, side: Direction, size: u16) -> Option<(Rect, Rect)> {
    let (available, min_dock, min_splits) = match side {
        Direction::Left | Direction::Right => (area.width, MIN_DOCK_WIDTH, MIN_SPLITS_WIDTH),
        Direction::Up | Direction::Down => (area.height, MIN_DOCK_HEIGHT, MIN_SPLITS_HEIGHT),
    };
    let room = available.saturating_sub(min_splits);
    if room < min_dock || area.height < MIN_DOCK_HEIGHT {
        return None;
    }
    let size = size.clamp(min_dock, room);
    Some(match side {
        Direction::Left => (area.with_width(size - 1), area.clip_left(size)),
        Direction::Right => (area.clip_left(area.width - size + 1), area.clip_right(size)),
        Direction::Up => (area.with_height(size), area.clip_top(size)),
        Direction::Down => (area.clip_top(area.height - size), area.clip_bottom(size)),
    })
}

#[derive(Debug)]
pub struct Node {
    parent: ViewId,
    content: Content,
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
        }
    }

    pub fn view(view: View) -> Self {
        Self {
            parent: ViewId::default(),
            content: Content::View(Box::new(view)),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layout {
    Horizontal,
    Vertical,
    // could explore stacked/tabbed
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Up,
    Down,
    Left,
    Right,
}

impl Direction {
    /// The layout that puts views beside each other in this direction.
    fn axis(self) -> Layout {
        match self {
            Self::Left | Self::Right => Layout::Vertical,
            Self::Up | Self::Down => Layout::Horizontal,
        }
    }

    fn opposite(self) -> Self {
        match self {
            Self::Up => Self::Down,
            Self::Down => Self::Up,
            Self::Left => Self::Right,
            Self::Right => Self::Left,
        }
    }
}

#[derive(Debug)]
pub struct Container {
    layout: Layout,
    children: Vec<ViewId>,
    /// The sizes of the children relative to each other. Empty if all have the same size.
    sizes: Vec<u16>,
    area: Rect,
}

impl Container {
    pub fn new(layout: Layout) -> Self {
        Self {
            layout,
            children: Vec::new(),
            sizes: Vec::new(),
            area: Rect::default(),
        }
    }

    /// Adds `new` after `child`. If the children were resized, they share the room of `child`.
    fn insert_after(&mut self, child: ViewId, new: ViewId) {
        let pos = self.children.iter().position(|&id| id == child).unwrap();
        self.children.insert(pos + 1, new);
        if let Some(size) = self.sizes.get_mut(pos) {
            let half = (*size / 2).max(1);
            *size = (*size - *size / 2).max(1);
            self.sizes.insert(pos + 1, half);
        }
    }

    fn remove(&mut self, pos: usize) {
        self.children.remove(pos);
        if !self.sizes.is_empty() {
            self.sizes.remove(pos);
        }
    }
}

/// The room between `len` children of a container.
fn total_gap(layout: Layout, len: usize) -> u16 {
    match layout {
        Layout::Vertical => len.saturating_sub(1) as u16,
        Layout::Horizontal => 0,
    }
}

/// Divides `total` in proportion to `sizes`, without going below `mins`. Returns `None` if there
/// isn't enough room for that.
fn distribute(total: u16, sizes: &[u16], mins: &[u16]) -> Option<Vec<u16>> {
    let sum = |sizes: &[u16]| sizes.iter().map(|&size| u64::from(size)).sum::<u64>();
    let all = sum(sizes);
    if all == 0 || sum(mins) > u64::from(total) {
        return None;
    }
    let (mut before, mut end) = (0, 0);
    let mut result: Vec<u16> = sizes
        .iter()
        .map(|&size| {
            before += u64::from(size);
            let start = std::mem::replace(&mut end, u64::from(total) * before / all);
            (end - start) as u16
        })
        .collect();
    for index in 0..result.len() {
        while result[index] < mins[index] {
            let spare = |other: usize| result[other].saturating_sub(mins[other]);
            let largest = (0..result.len()).max_by_key(|&other| spare(other))?;
            let taken = spare(largest).min(mins[index] - result[index]);
            result[largest] -= taken;
            result[index] += taken;
        }
    }
    Some(result)
}

/// Grows or shrinks one of `sizes` by up to `amount`. The room comes from the ones after it, or if
/// that isn't enough, from the ones before it. Returns whether anything changed.
fn shift_sizes(sizes: &mut [u16], mins: &[u16], index: usize, amount: i32) -> bool {
    let mut left = u16::try_from(amount.unsigned_abs()).unwrap_or(u16::MAX);
    if amount < 0 {
        let neighbor = if index + 1 < sizes.len() {
            index + 1
        } else {
            index - 1
        };
        let given = left.min(sizes[index].saturating_sub(mins[index]));
        sizes[index] -= given;
        sizes[neighbor] += given;
        return given > 0;
    }
    let before = sizes[index];
    for other in (index + 1..sizes.len()).chain((0..index).rev()) {
        let taken = left.min(sizes[other].saturating_sub(mins[other]));
        sizes[other] -= taken;
        sizes[index] += taken;
        left -= taken;
    }
    sizes[index] != before
}

impl Default for Container {
    fn default() -> Self {
        Self::new(Layout::Vertical)
    }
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
            // fullscreen: false,
            area,
            nodes,
            stack: Vec::new(),
            docks: Vec::new(),
            closed_docks: Vec::new(),
            previous_split: None,
        }
    }

    /// Adds a view beside the splits. It doesn't get focus. There can be one of each kind. If there
    /// was one before that the user moved or resized, this takes its place.
    pub fn dock(&mut self, kind: DockKind, view: View, layout: DockLayout) -> ViewId {
        debug_assert!(self.docked(kind).is_none());
        let node = self.nodes.insert(Node::view(view));
        self.nodes[node].parent = node;
        self.get_mut(node).id = node;
        let index = self.docks.partition_point(|dock| dock.kind < kind);
        let closed = self.closed_docks.iter().position(|dock| dock.kind == kind);
        let dock = match closed.map(|index| self.closed_docks.swap_remove(index)) {
            Some(mut dock) => {
                dock.view = node;
                dock.configure(layout);
                dock
            }
            None => Dock {
                kind,
                view: node,
                layout,
                configured: layout,
            },
        };
        self.docks.insert(index, dock);
        self.recalculate();
        node
    }

    /// The view of this kind beside the splits.
    pub fn docked(&self, kind: DockKind) -> Option<ViewId> {
        let dock = self.docks.iter().find(|dock| dock.kind == kind);
        dock.map(|dock| dock.view)
    }

    /// The kind of the dock that the view is in.
    pub fn dock_kind(&self, view: ViewId) -> Option<DockKind> {
        let dock = self.docks.iter().find(|dock| dock.view == view);
        dock.map(|dock| dock.kind)
    }

    pub fn is_docked(&self, view: ViewId) -> bool {
        self.dock_kind(view).is_some()
    }

    /// Whether the screen has room for the view. This is always the case for splits.
    pub fn is_visible(&self, view: ViewId) -> bool {
        !self.is_docked(view) || self.get(view).area.width > 0
    }

    /// The docks that there is room for, from the outermost to the innermost.
    fn visible_docks(&self) -> impl DoubleEndedIterator<Item = &Dock> {
        let docks = self.docks.iter();
        docks.filter(|dock| self.is_visible(dock.view))
    }

    /// The docks that there is room for without the ones that are within another dock.
    fn outer_docks(&self) -> impl DoubleEndedIterator<Item = &Dock> {
        let docks = self.visible_docks();
        docks.filter(|dock| dock.kind != DockKind::AgentPrompt)
    }

    /// Sets the layout from the configuration. This only changes what is different from the last
    /// time, so that it doesn't undo what the user did. Returns whether anything changed.
    pub fn set_dock_layout(&mut self, kind: DockKind, layout: DockLayout) -> bool {
        match self.docks.iter_mut().find(|dock| dock.kind == kind) {
            Some(dock) if dock.configured != layout => {
                dock.configure(layout);
                self.recalculate();
                true
            }
            _ => false,
        }
    }

    /// Moves a dock to another side of the splits.
    pub fn move_dock(&mut self, kind: DockKind, side: Direction) -> Result<(), &'static str> {
        if kind != DockKind::Terminal && side.axis() == Layout::Horizontal {
            return Err("This pane can only be on the left or right");
        }
        let is_moved = |dock: &Dock| match kind {
            DockKind::Agent | DockKind::AgentPrompt => {
                matches!(dock.kind, DockKind::Agent | DockKind::AgentPrompt)
            }
            _ => dock.kind == kind,
        };
        let visible = self.visible_docks().count();
        let old: Vec<_> = self.docks.iter().map(|dock| dock.layout).collect();
        for dock in self.docks.iter_mut().filter(|dock| is_moved(dock)) {
            dock.layout.side = side;
        }
        self.recalculate();
        if self.visible_docks().count() < visible {
            for (dock, layout) in self.docks.iter_mut().zip(old) {
                dock.layout = layout;
            }
            self.recalculate();
            return Err("There is no room for the pane on that side");
        }
        Ok(())
    }

    /// Makes the focused view wider (`Layout::Vertical`) or taller (`Layout::Horizontal`), or the
    /// opposite if `amount` is negative. Returns whether there was room for any of it.
    pub fn resize_focused(&mut self, axis: Layout, amount: i32) -> bool {
        let is_changed = match self.dock_kind(self.focus) {
            Some(kind) => self.resize_dock_beside(Some(kind), axis, amount),
            None => match self.resize_split(self.focus, axis, amount) {
                Some(true) => true,
                // it's as small as it can be
                Some(false) if amount < 0 => false,
                _ => self.resize_dock_beside(None, axis, amount),
            },
        };
        if is_changed {
            self.recalculate();
        }
        is_changed
    }

    /// Gives all splits the same size again, and the docks the configured one.
    pub fn reset_sizes(&mut self) {
        for node in self.nodes.values_mut() {
            if let Content::Container(container) = &mut node.content {
                container.sizes.clear();
            }
        }
        for dock in self.docks.iter_mut().chain(&mut self.closed_docks) {
            dock.layout.width = dock.configured.width;
            dock.layout.height = dock.configured.height;
        }
        self.recalculate();
    }

    /// Returns `None` if there are no splits beside `view` on this axis.
    fn resize_split(&mut self, view: ViewId, axis: Layout, amount: i32) -> Option<bool> {
        let mut result = None;
        let mut child = view;
        loop {
            let parent = self.nodes[child].parent;
            if parent == child {
                return result;
            }
            let Content::Container(container) = &self.nodes[parent].content else {
                unreachable!()
            };
            if container.layout == axis && container.children.len() > 1 {
                let children = &container.children;
                let index = children.iter().position(|&id| id == child).unwrap();
                let mut sizes: Vec<_> = children.iter().map(|&id| self.size(id, axis)).collect();
                let mins = self.min_sizes(children, axis);
                if shift_sizes(&mut sizes, &mins, index, amount) {
                    self.container_mut(parent).sizes = sizes;
                    return Some(true);
                }
                result = Some(false);
                if amount < 0 {
                    return result;
                }
            }
            child = parent;
        }
    }

    /// Resizes the view of this kind, or the splits if it's `None`, by changing the size of a dock:
    /// its own, or the one next to it.
    fn resize_dock_beside(&mut self, kind: Option<DockKind>, axis: Layout, amount: i32) -> bool {
        let is_agent = matches!(kind, Some(DockKind::Agent | DockKind::AgentPrompt));
        if is_agent && axis == Layout::Horizontal {
            let prompt = self.docked(DockKind::AgentPrompt);
            if prompt.is_some_and(|prompt| self.is_visible(prompt)) {
                let is_prompt = kind == Some(DockKind::AgentPrompt);
                let amount = if is_prompt { amount } else { -amount };
                return self.resize_dock(DockKind::AgentPrompt, amount);
            }
        }
        let kind = if is_agent {
            Some(DockKind::Agent)
        } else {
            kind
        };
        // the ones further inside don't limit it
        let mut docks = self.outer_docks().rev();
        let dock = docks.find(|dock| {
            dock.layout.side.axis() == axis && kind.is_none_or(|kind| dock.kind <= kind)
        });
        let found = dock.map(|dock| dock.kind);
        drop(docks);
        match found {
            Some(other) if Some(other) == kind => self.resize_dock(other, amount),
            Some(other) => self.resize_dock(other, -amount),
            None => false,
        }
    }

    fn resize_dock(&mut self, kind: DockKind, amount: i32) -> bool {
        let index = self.docks.iter().position(|dock| dock.kind == kind);
        let Some(index) = index else {
            return false;
        };
        let Dock { view, layout, .. } = self.docks[index];
        let axis = match kind {
            DockKind::AgentPrompt => Layout::Horizontal,
            _ => layout.side.axis(),
        };
        // not what is in the layout, as there can be less room than that
        let (size, min) = match axis {
            Layout::Vertical => (self.size(view, axis) + 1, MIN_DOCK_WIDTH),
            Layout::Horizontal => (self.size(view, axis), MIN_DOCK_HEIGHT),
        };
        let room = match (kind, self.docked(DockKind::Agent)) {
            (DockKind::AgentPrompt, Some(agent)) => {
                self.size(agent, axis).saturating_sub(MIN_DOCK_HEIGHT)
            }
            _ => {
                let min_splits = match axis {
                    Layout::Vertical => MIN_SPLITS_WIDTH,
                    Layout::Horizontal => MIN_SPLITS_HEIGHT,
                };
                let min_splits = min_splits.max(self.min_size(self.root, axis));
                self.size(self.root, axis).saturating_sub(min_splits)
            }
        };
        let change = u16::try_from(amount.unsigned_abs()).unwrap_or(u16::MAX);
        let new_size = if amount < 0 {
            size - change.min(size.saturating_sub(min))
        } else {
            size + change.min(room)
        };
        let layout = &mut self.docks[index].layout;
        match axis {
            Layout::Vertical => layout.width = new_size,
            Layout::Horizontal => layout.height = new_size,
        }
        new_size != size
    }

    /// The width (`Layout::Vertical`) or height (`Layout::Horizontal`) of a view or container.
    fn size(&self, id: ViewId, axis: Layout) -> u16 {
        let area = match &self.nodes[id].content {
            Content::View(view) => view.area,
            Content::Container(container) => container.area,
        };
        match axis {
            Layout::Vertical => area.width,
            Layout::Horizontal => area.height,
        }
    }

    /// How small a split or container can be made.
    fn min_size(&self, id: ViewId, axis: Layout) -> u16 {
        match &self.nodes[id].content {
            Content::View(_) => match axis {
                Layout::Vertical => MIN_SPLIT_WIDTH,
                Layout::Horizontal => MIN_SPLIT_HEIGHT,
            },
            Content::Container(container) => {
                let mins = self.min_sizes(&container.children, axis);
                if container.layout != axis {
                    return mins.into_iter().max().unwrap_or(0);
                }
                let gaps = total_gap(axis, mins.len());
                mins.into_iter().fold(gaps, u16::saturating_add)
            }
        }
    }

    fn min_sizes(&self, ids: &[ViewId], axis: Layout) -> Vec<u16> {
        ids.iter().map(|&id| self.min_size(id, axis)).collect()
    }

    /// The areas of the children of a container that were resized. Returns `None` if they weren't,
    /// or if there isn't enough room for that.
    fn resized_areas(&self, id: ViewId, area: Rect) -> Option<Vec<(ViewId, Rect)>> {
        let Content::Container(container) = &self.nodes[id].content else {
            return None;
        };
        if container.sizes.is_empty() {
            return None;
        }
        let axis = container.layout;
        let total = match axis {
            Layout::Vertical => area.width,
            Layout::Horizontal => area.height,
        };
        let total = total.saturating_sub(total_gap(axis, container.children.len()));
        let mins = self.min_sizes(&container.children, axis);
        let sizes = distribute(total, &container.sizes, &mins)?;
        let (mut x, mut y) = (area.x, area.y);
        let children = container.children.iter().zip(sizes);
        let areas = children.map(|(&child, size)| match axis {
            Layout::Vertical => {
                let area = Rect::new(x, y, size, area.height);
                x += size + 1;
                (child, area)
            }
            Layout::Horizontal => {
                let area = Rect::new(x, y, area.width, size);
                y += size;
                (child, area)
            }
        });
        Some(areas.collect())
    }

    /// The split or dock to go to from `view`.
    pub fn find_in_direction(&self, view: ViewId, direction: Direction) -> Option<ViewId> {
        let agent = self.docked(DockKind::Agent);
        let prompt = self.docked(DockKind::AgentPrompt);
        let prompt = prompt.filter(|&prompt| self.is_visible(prompt));
        match direction {
            Direction::Down if Some(view) == agent && prompt.is_some() => return prompt,
            Direction::Up if Some(view) == prompt => return agent,
            _ => (),
        }
        // from here on the prompt is a part of the agent's dock
        let view = agent.filter(|_| Some(view) == prompt).unwrap_or(view);
        let on_this_side = |dock: &&Dock| dock.layout.side == direction;
        let Some(dock) = self.docks.iter().find(|dock| dock.view == view) else {
            return self.find_split_in_direction(view, direction).or_else(|| {
                let mut docks = self.outer_docks().rev();
                docks.find(on_this_side).map(|dock| dock.view)
            });
        };
        if direction == dock.layout.side.opposite() {
            // another dock can be between this one and the splits
            return self
                .outer_docks()
                .find(|other| other.kind > dock.kind && other.layout.side == dock.layout.side)
                .map(|dock| dock.view)
                .or_else(|| self.focused_split());
        }
        let mut outer = self.outer_docks().rev();
        outer
            .find(|other| other.kind < dock.kind && on_this_side(other))
            .map(|dock| dock.view)
    }

    /// Remembers the split to return to from a dock.
    pub(crate) fn set_previous_split(&mut self, view: ViewId) {
        self.previous_split = Some(view);
    }

    /// The focused split, or the one that had focus before a dock.
    pub fn focused_split(&self) -> Option<ViewId> {
        if !self.is_docked(self.focus) {
            return self.try_get(self.focus).map(|view| view.id);
        }
        self.previous_split
            .filter(|&view| self.try_get(view).is_some())
            .or_else(|| self.traverse().next().map(|(id, _)| id))
    }

    /// Views can't be split off the dock, so that moves the focus to the splits.
    fn leave_dock(&mut self) {
        if self.is_docked(self.focus) {
            self.focus = self.focused_split().unwrap_or(self.root);
        }
    }

    pub fn insert(&mut self, view: View) -> ViewId {
        self.leave_dock();
        let focus = self.focus;
        let parent = self.nodes[focus].parent;
        let mut node = Node::view(view);
        node.parent = parent;
        let node = self.nodes.insert(node);
        self.get_mut(node).id = node;

        let container = match &mut self.nodes[parent] {
            Node {
                content: Content::Container(container),
                ..
            } => container,
            _ => unreachable!(),
        };

        if container.children.is_empty() {
            container.children.push(node);
        } else {
            container.insert_after(focus, node);
        }
        // focus the new node
        self.focus = node;

        // recalculate all the sizes
        self.recalculate();

        node
    }

    pub fn split(&mut self, view: View, layout: Layout) -> ViewId {
        self.leave_dock();
        let focus = self.focus;
        let parent = self.nodes[focus].parent;

        let node = Node::view(view);
        let node = self.nodes.insert(node);
        self.get_mut(node).id = node;

        let container = match &mut self.nodes[parent] {
            Node {
                content: Content::Container(container),
                ..
            } => container,
            _ => unreachable!(),
        };
        if container.layout == layout {
            if container.children.is_empty() {
                container.children.push(node);
            } else {
                container.insert_after(focus, node);
            }
            self.nodes[node].parent = parent;
        } else {
            let mut split = Node::container(layout);
            split.parent = parent;
            let split = self.nodes.insert(split);

            let container = match &mut self.nodes[split] {
                Node {
                    content: Content::Container(container),
                    ..
                } => container,
                _ => unreachable!(),
            };
            container.children.push(focus);
            container.children.push(node);
            self.nodes[focus].parent = split;
            self.nodes[node].parent = split;

            let container = match &mut self.nodes[parent] {
                Node {
                    content: Content::Container(container),
                    ..
                } => container,
                _ => unreachable!(),
            };

            let pos = container
                .children
                .iter()
                .position(|&child| child == focus)
                .unwrap();

            // replace focus on parent with split
            container.children[pos] = split;
        }

        // focus the new node
        self.focus = node;

        // recalculate all the sizes
        self.recalculate();

        node
    }

    /// Get a mutable reference to a [Container] by index.
    /// # Panics
    /// Panics if `index` is not in self.nodes, or if the node's content is not a [Content::Container].
    fn container_mut(&mut self, index: ViewId) -> &mut Container {
        match &mut self.nodes[index] {
            Node {
                content: Content::Container(container),
                ..
            } => container,
            _ => unreachable!(),
        }
    }

    fn remove_or_replace(&mut self, child: ViewId, replacement: Option<ViewId>) {
        let parent = self.nodes[child].parent;

        self.nodes.remove(child);

        let container = self.container_mut(parent);
        let pos = container
            .children
            .iter()
            .position(|&item| item == child)
            .unwrap();

        if let Some(new) = replacement {
            container.children[pos] = new;
            self.nodes[new].parent = parent;
        } else {
            container.remove(pos);
        }
    }

    pub fn remove(&mut self, index: ViewId) {
        if self.is_docked(index) {
            if self.focus == index {
                self.leave_dock();
            }
            let position = self.docks.iter().position(|dock| dock.view == index);
            let dock = position.map(|position| self.docks.remove(position));
            self.closed_docks.extend(dock);
            self.nodes.remove(index);
            self.recalculate();
            return;
        }

        if self.focus == index {
            // focus on something else
            self.focus = self.prev_split();
        }

        let parent = self.nodes[index].parent;
        let parent_is_root = parent == self.root;

        self.remove_or_replace(index, None);

        let parent_container = self.container_mut(parent);
        if parent_container.children.len() == 1 && !parent_is_root {
            // Lets merge the only child back to its grandparent so that Views
            // are equally spaced.
            let sibling = parent_container.children.pop().unwrap();
            self.remove_or_replace(parent, Some(sibling));
        }

        self.recalculate()
    }

    pub fn views(&self) -> impl Iterator<Item = (&View, bool)> {
        let focus = self.focus;
        self.nodes.iter().filter_map(move |(key, node)| match node {
            Node {
                content: Content::View(view),
                ..
            } => Some((view.as_ref(), focus == key)),
            _ => None,
        })
    }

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
        match &self.nodes[self.root] {
            Node {
                content: Content::Container(container),
                ..
            } => container.children.is_empty(),
            _ => unreachable!(),
        }
    }

    pub fn resize(&mut self, area: Rect) -> bool {
        if self.area != area {
            self.area = area;
            self.recalculate();
            return true;
        }
        false
    }

    pub fn recalculate(&mut self) {
        let mut splits_area = self.area;
        for index in 0..self.docks.len() {
            let Dock {
                kind, view, layout, ..
            } = self.docks[index];
            if kind == DockKind::AgentPrompt {
                let Some(agent) = self.docked(DockKind::Agent) else {
                    self.get_mut(view).area = Rect::default();
                    continue;
                };
                let (output, prompt) = prompt_areas(self.get(agent).area, layout.height);
                self.get_mut(agent).area = output;
                self.get_mut(view).area = prompt;
                continue;
            }
            let areas = dock_areas(splits_area, layout.side, layout.size());
            // a view without an area isn't drawn
            let (dock_area, rest) = areas.unwrap_or((Rect::default(), splits_area));
            self.get_mut(view).area = dock_area;
            splits_area = rest;
        }

        if self.is_empty() {
            // There are no more views, so the tree should focus itself again.
            self.focus = self.root;

            return;
        }

        self.stack.push((self.root, splits_area));

        // take the area
        // fetch the node
        // a) node is view, give it whole area
        // b) node is container, calculate areas for each child and push them on the stack

        while let Some((key, area)) = self.stack.pop() {
            if let Some(areas) = self.resized_areas(key, area) {
                self.container_mut(key).area = area;
                self.stack.extend(areas);
                continue;
            }

            let node = &mut self.nodes[key];

            match &mut node.content {
                Content::View(view) => {
                    // debug!!("setting view area {:?}", area);
                    view.area = area;
                } // TODO: call f()
                Content::Container(container) => {
                    // debug!!("setting container area {:?}", area);
                    container.area = area;

                    match container.layout {
                        Layout::Horizontal => {
                            let len = container.children.len();

                            let height = area.height / len as u16;

                            let mut child_y = area.y;

                            for (i, child) in container.children.iter().enumerate() {
                                let mut area = Rect::new(
                                    container.area.x,
                                    child_y,
                                    container.area.width,
                                    height,
                                );
                                child_y += height;

                                // last child takes the remaining width because we can get uneven
                                // space from rounding
                                if i == len - 1 {
                                    area.height = container.area.y + container.area.height - area.y;
                                }

                                self.stack.push((*child, area));
                            }
                        }
                        Layout::Vertical => {
                            let len = container.children.len();
                            let len_u16 = len as u16;

                            let inner_gap = 1u16;
                            let total_gap = inner_gap * len_u16.saturating_sub(2);

                            let used_area = area.width.saturating_sub(total_gap);
                            let width = used_area / len_u16;

                            let mut child_x = area.x;

                            for (i, child) in container.children.iter().enumerate() {
                                let mut area = Rect::new(
                                    child_x,
                                    container.area.y,
                                    width,
                                    container.area.height,
                                );
                                child_x += width + inner_gap;

                                // last child takes the remaining width because we can get uneven
                                // space from rounding
                                if i == len - 1 {
                                    area.width = container.area.x + container.area.width - area.x;
                                }

                                self.stack.push((*child, area));
                            }
                        }
                    }
                }
            }
        }
    }

    pub fn traverse(&self) -> Traverse<'_> {
        Traverse::new(self)
    }

    // Finds the split in the given direction if it exists
    pub fn find_split_in_direction(&self, id: ViewId, direction: Direction) -> Option<ViewId> {
        let parent = self.nodes[id].parent;
        // Base case, we found the root of the tree
        if parent == id {
            return None;
        }
        // Parent must always be a container
        let parent_container = match &self.nodes[parent].content {
            Content::Container(container) => container,
            Content::View(_) => unreachable!(),
        };

        match (direction, parent_container.layout) {
            (Direction::Up, Layout::Vertical)
            | (Direction::Left, Layout::Horizontal)
            | (Direction::Right, Layout::Horizontal)
            | (Direction::Down, Layout::Vertical) => {
                // The desired direction of movement is not possible within
                // the parent container so the search must continue closer to
                // the root of the split tree.
                self.find_split_in_direction(parent, direction)
            }
            (Direction::Up, Layout::Horizontal)
            | (Direction::Down, Layout::Horizontal)
            | (Direction::Left, Layout::Vertical)
            | (Direction::Right, Layout::Vertical) => {
                // It's possible to move in the desired direction within
                // the parent container so an attempt is made to find the
                // correct child.
                match self.find_child(id, &parent_container.children, direction) {
                    // Child is found, search is ended
                    Some(id) => Some(id),
                    // A child is not found. This could be because of either two scenarios
                    // 1. Its not possible to move in the desired direction, and search should end
                    // 2. A layout like the following with focus at X and desired direction Right
                    // | _ | x |   |
                    // | _ _ _ |   |
                    // | _ _ _ |   |
                    // The container containing X ends at X so no rightward movement is possible
                    // however there still exists another view/container to the right that hasn't
                    // been explored. Thus another search is done here in the parent container
                    // before concluding it's not possible to move in the desired direction.
                    None => self.find_split_in_direction(parent, direction),
                }
            }
        }
    }

    fn find_child(&self, id: ViewId, children: &[ViewId], direction: Direction) -> Option<ViewId> {
        let mut child_id = match direction {
            // index wise in the child list the Up and Left represents a -1
            // thus reversed iterator.
            Direction::Up | Direction::Left => children
                .iter()
                .rev()
                .skip_while(|i| **i != id)
                .copied()
                .nth(1)?,
            // Down and Right => +1 index wise in the child list
            Direction::Down | Direction::Right => {
                children.iter().skip_while(|i| **i != id).copied().nth(1)?
            }
        };
        let (current_x, current_y) = match &self.nodes[self.focus].content {
            Content::View(current_view) => (current_view.area.left(), current_view.area.top()),
            Content::Container(_) => unreachable!(),
        };

        // If the child is a container the search finds the closest container child
        // visually based on screen location.
        while let Content::Container(container) = &self.nodes[child_id].content {
            match (direction, container.layout) {
                (_, Layout::Vertical) => {
                    // find closest split based on x because y is irrelevant
                    // in a vertical container (and already correct based on previous search)
                    child_id = *container.children.iter().min_by_key(|id| {
                        let x = match &self.nodes[**id].content {
                            Content::View(view) => view.area.left(),
                            Content::Container(container) => container.area.left(),
                        };
                        (current_x as i16 - x as i16).abs()
                    })?;
                }
                (_, Layout::Horizontal) => {
                    // find closest split based on y because x is irrelevant
                    // in a horizontal container (and already correct based on previous search)
                    child_id = *container.children.iter().min_by_key(|id| {
                        let y = match &self.nodes[**id].content {
                            Content::View(view) => view.area.top(),
                            Content::Container(container) => container.area.top(),
                        };
                        (current_y as i16 - y as i16).abs()
                    })?;
                }
            }
        }
        Some(child_id)
    }

    /// The views in the order that the focus goes through them: the splits, then the docks.
    fn focus_order(&self) -> Vec<ViewId> {
        let splits = self.traverse().map(|(id, _)| id);
        splits
            .chain(self.visible_docks().map(|dock| dock.view))
            .collect()
    }

    /// The view before the focused one.
    pub fn prev(&self) -> ViewId {
        let views = self.focus_order();
        let current = views.iter().position(|&id| id == self.focus);
        let index = current.unwrap_or(0).checked_sub(1);
        views[index.unwrap_or(views.len() - 1)]
    }

    fn prev_split(&self) -> ViewId {
        // This function is very dumb, but that's because we don't store any parent links.
        // (we'd be able to go parent.prev_sibling() recursively until we find something)
        // For now that's okay though, since it's unlikely you'll be able to open a large enough
        // number of splits to notice.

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

    /// The view after the focused one.
    pub fn next(&self) -> ViewId {
        let views = self.focus_order();
        let current = views.iter().position(|&id| id == self.focus);
        views[current.map_or(0, |index| index + 1) % views.len()]
    }

    pub fn transpose(&mut self) {
        let focus = self.focus;
        let parent = self.nodes[focus].parent;
        if let Content::Container(container) = &mut self.nodes[parent].content {
            container.layout = match container.layout {
                Layout::Vertical => Layout::Horizontal,
                Layout::Horizontal => Layout::Vertical,
            };
            self.recalculate();
        }
    }

    pub fn swap_split_in_direction(&mut self, direction: Direction) -> Option<()> {
        let focus = self.focus;
        let target = self.find_split_in_direction(focus, direction)?;
        let focus_parent = self.nodes[focus].parent;
        let target_parent = self.nodes[target].parent;

        if focus_parent == target_parent {
            let parent = focus_parent;
            let [parent, focus, target] = self.nodes.get_disjoint_mut([parent, focus, target])?;
            match (&mut parent.content, &mut focus.content, &mut target.content) {
                (
                    Content::Container(parent),
                    Content::View(focus_view),
                    Content::View(target_view),
                ) => {
                    let focus_pos = parent.children.iter().position(|id| focus_view.id == *id)?;
                    let target_pos = parent
                        .children
                        .iter()
                        .position(|id| target_view.id == *id)?;
                    // swap node positions so that traversal order is kept
                    parent.children[focus_pos] = target_view.id;
                    parent.children[target_pos] = focus_view.id;
                    // swap area so that views rendered at the correct location
                    std::mem::swap(&mut focus_view.area, &mut target_view.area);

                    Some(())
                }
                _ => unreachable!(),
            }
        } else {
            let [focus_parent, target_parent, focus, target] =
                self.nodes
                    .get_disjoint_mut([focus_parent, target_parent, focus, target])?;
            match (
                &mut focus_parent.content,
                &mut target_parent.content,
                &mut focus.content,
                &mut target.content,
            ) {
                (
                    Content::Container(focus_parent),
                    Content::Container(target_parent),
                    Content::View(focus_view),
                    Content::View(target_view),
                ) => {
                    let focus_pos = focus_parent
                        .children
                        .iter()
                        .position(|id| focus_view.id == *id)?;
                    let target_pos = target_parent
                        .children
                        .iter()
                        .position(|id| target_view.id == *id)?;
                    // re-parent target and focus nodes
                    std::mem::swap(
                        &mut focus_parent.children[focus_pos],
                        &mut target_parent.children[target_pos],
                    );
                    std::mem::swap(&mut focus.parent, &mut target.parent);
                    // swap area so that views rendered at the correct location
                    std::mem::swap(&mut focus_view.area, &mut target_view.area);

                    Some(())
                }
                _ => unreachable!(),
            }
        }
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

    fn layout(side: Direction, size: u16) -> DockLayout {
        DockLayout {
            side,
            width: size,
            height: size,
        }
    }

    fn view() -> View {
        View::new(DocumentId::default(), GutterConfig::default())
    }

    fn widths(tree: &Tree) -> Vec<u16> {
        tree.traverse().map(|(_, view)| view.area.width).collect()
    }

    #[test]
    fn resize_splits() {
        use Layout::*;
        let mut tree = Tree::new(Rect::new(0, 0, 102, 30));
        let first = tree.insert(view());
        // there is nothing beside it
        assert!(!tree.resize_focused(Vertical, 5));
        let second = tree.split(view(), Vertical);
        let third = tree.split(view(), Vertical);
        tree.reset_sizes();
        assert_eq!(widths(&tree), [33, 33, 34]);

        tree.focus = first;
        assert!(tree.resize_focused(Vertical, 7));
        assert_eq!(widths(&tree), [40, 26, 34]);
        assert_eq!(tree.get(second).area.x, 41);
        assert_eq!(tree.get(third).area, Rect::new(68, 0, 34, 30));
        assert!(tree.resize_focused(Vertical, -7));
        assert_eq!(widths(&tree), [33, 33, 34]);
        // the last one has only the one before it
        tree.focus = third;
        assert!(tree.resize_focused(Vertical, -4));
        assert_eq!(widths(&tree), [33, 37, 30]);
        assert!(!tree.resize_focused(Horizontal, 1));

        // as far as it goes
        assert!(tree.resize_focused(Vertical, i32::MAX));
        assert_eq!(widths(&tree), [10, 10, 80]);
        assert!(!tree.resize_focused(Vertical, 1));
        tree.focus = first;
        assert!(!tree.resize_focused(Vertical, -1));

        // the proportions stay when the screen changes, also after it got too small for them
        tree.resize(Rect::new(0, 0, 52, 30));
        assert_eq!(widths(&tree), [10, 10, 30]);
        tree.resize(Rect::new(0, 0, 20, 30));
        assert_eq!(widths(&tree).iter().sum::<u16>(), 18);
        tree.resize(Rect::new(0, 0, 202, 30));
        assert_eq!(widths(&tree), [20, 20, 160]);

        // a new one shares the room of the focused one, and gives it to all when it's closed
        tree.focus = third;
        let fourth = tree.split(view(), Vertical);
        assert_eq!(widths(&tree).len(), 4);
        assert_eq!(widths(&tree)[0], 19);
        assert!(widths(&tree)[2].abs_diff(widths(&tree)[3]) <= 1);
        tree.remove(fourth);
        assert_eq!(widths(&tree).iter().sum::<u16>(), 200);

        tree.reset_sizes();
        assert_eq!(widths(&tree), [67, 67, 66]);
    }

    #[test]
    fn resize_nested_splits() {
        use Layout::*;
        let mut tree = Tree::new(Rect::new(0, 0, 101, 30));
        let left = tree.insert(view());
        let top = tree.split(view(), Vertical);
        let bottom = tree.split(view(), Horizontal);
        assert!(tree.resize_focused(Horizontal, 5));
        assert_eq!(tree.get(top).area, Rect::new(51, 0, 50, 10));
        assert_eq!(tree.get(bottom).area, Rect::new(51, 10, 50, 20));
        // the width is the one of both
        assert!(tree.resize_focused(Vertical, 10));
        assert_eq!(tree.get(left).area.width, 40);
        assert_eq!(tree.get(top).area, Rect::new(41, 0, 60, 10));
        assert_eq!(tree.get(bottom).area, Rect::new(41, 10, 60, 20));
        // all of the splits within one need room
        let _ = tree.split(view(), Vertical);
        tree.focus = left;
        assert!(tree.resize_focused(Vertical, 100));
        assert_eq!(tree.get(top).area.width, 21);
        // closing one of two leaves the size of the others alone
        tree.remove(top);
        assert_eq!(tree.get(left).area.width, 79);
    }

    #[test]
    fn distribute_sizes() {
        assert_eq!(distribute(10, &[3, 7], &[1, 1]), Some(vec![3, 7]));
        assert_eq!(distribute(10, &[1, 99], &[3, 3]), Some(vec![3, 7]));
        assert_eq!(distribute(9, &[1, 1, 50], &[3, 3, 3]), Some(vec![3, 3, 3]));
        assert_eq!(distribute(8, &[1, 1, 50], &[3, 3, 3]), None);
        let max = u16::MAX;
        let sizes = distribute(max, &[max; 3], &[0; 3]).unwrap();
        assert_eq!(sizes, [max / 3; 3]);
    }

    #[test]
    fn resize_docks() {
        use Direction::*;
        use Layout::*;
        let mut tree = Tree::new(Rect::new(0, 0, 150, 30));
        let split = tree.insert(view());
        let files = tree.dock(DockKind::FileTree, view(), layout(Left, 30));
        let terminal = tree.dock(DockKind::Terminal, view(), layout(Down, 10));
        let agent = tree.dock(DockKind::Agent, view(), layout(Right, 40));
        let prompt = tree.dock(DockKind::AgentPrompt, view(), layout(Right, 5));
        let sizes = |tree: &Tree| {
            (
                tree.get(files).area.width,
                tree.get(terminal).area.height,
                tree.get(agent).area.width,
                tree.get(prompt).area.height,
            )
        };
        assert_eq!(sizes(&tree), (29, 10, 39, 5));
        for (focus, axis, amount, expected) in [
            (files, Vertical, 5, (34, 10, 39, 5)),
            (terminal, Horizontal, -2, (34, 8, 39, 5)),
            (agent, Vertical, 5, (34, 8, 44, 5)),
            (prompt, Vertical, -5, (34, 8, 39, 5)),
            (prompt, Horizontal, 3, (34, 8, 39, 8)),
            (agent, Horizontal, 1, (34, 8, 39, 7)),
            // the views beside a dock
            (terminal, Vertical, 5, (29, 8, 39, 7)),
            (split, Vertical, 5, (29, 8, 34, 7)),
            (split, Horizontal, -2, (29, 10, 34, 7)),
        ] {
            tree.focus = focus;
            assert!(tree.resize_focused(axis, amount));
            assert_eq!(sizes(&tree), expected);
        }
        tree.focus = files;
        assert!(!tree.resize_focused(Horizontal, 1));

        // it doesn't push out the others
        assert!(tree.resize_focused(Vertical, 1000));
        assert!(!tree.resize_focused(Vertical, 1));
        assert_eq!(tree.get(split).area.width, MIN_SPLITS_WIDTH);
        assert_eq!(tree.get(agent).area.width, 34);
        assert!(tree.resize_focused(Vertical, -1000));
        assert!(!tree.resize_focused(Vertical, -1));
        assert_eq!(tree.get(files).area.width, MIN_DOCK_WIDTH - 1);

        // it has the same size when it's opened again, unless the configuration changed
        tree.remove(files);
        let files = tree.dock(DockKind::FileTree, view(), layout(Left, 30));
        assert_eq!(tree.get(files).area.width, MIN_DOCK_WIDTH - 1);
        assert!(!tree.set_dock_layout(DockKind::FileTree, layout(Left, 30)));
        tree.remove(files);
        let files = tree.dock(DockKind::FileTree, view(), layout(Left, 25));
        assert_eq!(tree.get(files).area.width, 24);

        tree.reset_sizes();
        assert_eq!(tree.get(agent).area.width, 39);
        assert_eq!(tree.get(prompt).area.height, 5);
    }

    #[test]
    fn move_docks() {
        use Direction::*;
        let mut tree = Tree::new(Rect::new(0, 0, 100, 30));
        let split = tree.insert(view());
        let config = DockLayout {
            side: Down,
            width: 40,
            height: 10,
        };
        let terminal = tree.dock(DockKind::Terminal, view(), config);
        let agent = tree.dock(DockKind::Agent, view(), layout(Right, 30));
        let prompt = tree.dock(DockKind::AgentPrompt, view(), layout(Right, 5));
        for (side, area) in [
            (Left, Rect::new(0, 0, 39, 30)),
            (Up, Rect::new(0, 0, 100, 10)),
            (Right, Rect::new(61, 0, 39, 30)),
        ] {
            assert_eq!(tree.move_dock(DockKind::Terminal, side), Ok(()));
            assert_eq!(tree.get(terminal).area, area);
        }
        assert_eq!(tree.move_dock(DockKind::AgentPrompt, Left), Ok(()));
        assert_eq!(tree.get(agent).area, Rect::new(0, 0, 29, 25));
        assert_eq!(tree.get(prompt).area, Rect::new(0, 25, 29, 5));
        assert_eq!(tree.get(split).area, Rect::new(30, 0, 30, 30));
        assert!(tree.move_dock(DockKind::Agent, Down).is_err());

        // a change of the configuration only changes what is different
        let config = DockLayout {
            width: 20,
            ..config
        };
        assert!(tree.set_dock_layout(DockKind::Terminal, config));
        assert_eq!(tree.get(terminal).area, Rect::new(81, 0, 19, 30));
        let config = DockLayout { side: Up, ..config };
        assert!(tree.set_dock_layout(DockKind::Terminal, config));
        assert_eq!(tree.get(terminal).area, Rect::new(0, 0, 100, 10));

        // no room
        tree.resize(Rect::new(0, 0, 35, 30));
        assert!(tree.move_dock(DockKind::Terminal, Left).is_err());
        assert_eq!(tree.get(terminal).area, Rect::new(0, 0, 35, 10));
    }

    #[test]
    fn dock_leaves_room_for_the_splits() {
        use Direction::*;
        let area = Rect::new(0, 1, 100, 10);
        assert_eq!(
            dock_areas(area, Left, 30),
            Some((Rect::new(0, 1, 29, 10), Rect::new(30, 1, 70, 10)))
        );
        assert_eq!(
            dock_areas(area, Right, 30),
            Some((Rect::new(71, 1, 29, 10), Rect::new(0, 1, 70, 10)))
        );
        // out of range widths
        for (width, splits) in [(0, 100 - MIN_DOCK_WIDTH), (u16::MAX, MIN_SPLITS_WIDTH)] {
            assert_eq!(dock_areas(area, Left, width).unwrap().1.width, splits);
        }
        // too small
        for (width, height) in [(29, 10), (100, 1), (0, 0)] {
            assert_eq!(dock_areas(Rect::new(0, 0, width, height), Left, 30), None);
        }

        assert_eq!(
            dock_areas(area, Down, 4),
            Some((Rect::new(0, 7, 100, 4), Rect::new(0, 1, 100, 6)))
        );
        assert_eq!(
            dock_areas(area, Up, 4),
            Some((Rect::new(0, 1, 100, 4), Rect::new(0, 5, 100, 6)))
        );
        for (height, splits) in [(0, 10 - MIN_DOCK_HEIGHT), (u16::MAX, MIN_SPLITS_HEIGHT)] {
            assert_eq!(dock_areas(area, Down, height).unwrap().1.height, splits);
        }
        assert_eq!(dock_areas(Rect::new(0, 0, 100, 5), Down, 4), None);
    }

    #[test]
    fn dock_is_outside_of_the_splits() {
        let view = || View::new(DocumentId::default(), GutterConfig::default());
        let mut tree = Tree::new(Rect::new(0, 0, 100, 10));
        let first = tree.insert(view());
        let dock = tree.dock(DockKind::FileTree, view(), layout(Direction::Left, 30));
        assert_eq!(tree.focus, first);
        assert_eq!(tree.get(first).area, Rect::new(30, 0, 70, 10));
        assert_eq!(tree.traverse().count(), 1);

        // splitting from the dock splits the view that had focus before
        let second = tree.split(view(), Layout::Vertical);
        tree.set_previous_split(first);
        tree.focus = dock;
        assert_eq!(tree.find_split_in_direction(dock, Direction::Right), None);
        assert_eq!(tree.swap_split_in_direction(Direction::Right), None);
        tree.transpose();
        let third = tree.split(view(), Layout::Vertical);
        let order: Vec<_> = tree.traverse().map(|(id, _)| id).collect();
        assert_eq!(order, [first, third, second]);

        // the dock is between the last and the first split
        tree.focus = second;
        assert_eq!(tree.next(), dock);
        tree.focus = first;
        assert_eq!(tree.prev(), dock);
        tree.focus = dock;
        assert_eq!((tree.next(), tree.prev()), (first, second));
        assert_eq!(tree.find_in_direction(dock, Direction::Left), None);
        assert_eq!(tree.find_in_direction(first, Direction::Left), Some(dock));

        // the split to return to is gone
        tree.set_previous_split(third);
        tree.focus = dock;
        tree.remove(third);
        assert_eq!(tree.focused_split(), Some(first));
        tree.remove(dock);
        assert_eq!(tree.focus, first);
        assert_eq!(tree.docked(DockKind::FileTree), None);
        assert_eq!(tree.get(first).area.x, 0);
    }

    #[test]
    fn docks_beside_each_other() {
        use Direction::*;
        let view = || View::new(DocumentId::default(), GutterConfig::default());
        let mut tree = Tree::new(Rect::new(0, 0, 100, 20));
        let split = tree.insert(view());
        // the order doesn't matter
        let terminal = tree.dock(DockKind::Terminal, view(), layout(Down, 5));
        let files = tree.dock(DockKind::FileTree, view(), layout(Left, 30));
        assert_eq!(tree.get(files).area, Rect::new(0, 0, 29, 20));
        assert_eq!(tree.get(terminal).area, Rect::new(30, 15, 70, 5));
        assert_eq!(tree.get(split).area, Rect::new(30, 0, 70, 15));

        let check = |tree: &mut Tree, expected: [(ViewId, [Option<ViewId>; 4]); 3]| {
            for (from, targets) in expected {
                tree.focus = from;
                let found = [Left, Down, Up, Right].map(|dir| tree.find_in_direction(from, dir));
                assert_eq!(found, targets, "from {from:?}");
            }
        };
        let expected = [
            (split, [Some(files), Some(terminal), None, None]),
            (files, [None, None, None, Some(split)]),
            (terminal, [Some(files), None, Some(split), None]),
        ];
        check(&mut tree, expected);

        // both on the same side
        assert!(tree.set_dock_layout(DockKind::Terminal, layout(Left, 40)));
        assert_eq!(tree.get(terminal).area, Rect::new(30, 0, 39, 20));
        assert_eq!(tree.get(split).area, Rect::new(70, 0, 30, 20));
        let expected = [
            (split, [Some(terminal), None, None, None]),
            (files, [None, None, None, Some(terminal)]),
            (terminal, [Some(files), None, None, Some(split)]),
        ];
        check(&mut tree, expected);

        for (from, next) in [(split, files), (files, terminal), (terminal, split)] {
            tree.focus = from;
            assert_eq!(tree.next(), next);
            tree.focus = next;
            assert_eq!(tree.prev(), from);
        }

        // removing one that doesn't have the focus doesn't move it
        tree.focus = terminal;
        tree.remove(files);
        assert_eq!(tree.focus, terminal);
        assert_eq!(tree.get(terminal).area.x, 0);

        // no room
        tree.resize(Rect::new(0, 0, 25, 20));
        assert!(!tree.is_visible(terminal));
        assert_eq!(tree.find_in_direction(split, Left), None);
        tree.focus = split;
        assert_eq!(tree.next(), split);
    }

    #[test]
    fn find_split_in_direction() {
        let mut tree = Tree::new(Rect {
            x: 0,
            y: 0,
            width: 180,
            height: 80,
        });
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
        let mut tree = Tree::new(Rect {
            x: 0,
            y: 0,
            width: 180,
            height: 80,
        });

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
        let mut tree = Tree::new(Rect {
            x: 0,
            y: 0,
            width: tree_area_width,
            height: 80,
        });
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

    #[test]
    fn vsplit_gap_rounding() {
        let (tree_area_width, tree_area_height) = (80, 24);
        let mut tree = Tree::new(Rect {
            x: 0,
            y: 0,
            width: tree_area_width,
            height: tree_area_height,
        });
        let mut view = View::new(DocumentId::default(), GutterConfig::default());
        view.area = Rect::new(0, 0, tree_area_width, tree_area_height);
        tree.insert(view);

        for _ in 0..9 {
            let view = View::new(DocumentId::default(), GutterConfig::default());
            tree.split(view, Layout::Vertical);
        }

        assert_eq!(10, tree.views().count());
        assert_eq!(
            std::iter::repeat_n(7, 9)
                .chain(Some(8)) // Rounding in `recalculate`.
                .collect::<Vec<_>>(),
            tree.views()
                .map(|(view, _)| view.area.width)
                .collect::<Vec<_>>()
        );
    }
}
