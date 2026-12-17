// Each component declares its own size constraints and gets fitted based on its parent.
// Q: how does this work with popups?
// cursive does compositor.screen_mut().add_layer_at(pos::absolute(x, y), <component>)
use helix_core::Position;
use helix_view::graphics::{CursorKind, Rect};

use tui::buffer::Buffer as Surface;

pub type Callback = Box<dyn FnOnce(&mut Compositor, &mut Context)>;
// Cursive-inspired
pub enum EventResult {
    Ignored(Option<Callback>),
    Consumed(Option<Callback>),
}

use crate::job::Jobs;
use crate::ui::{picker, EditorView};
use crate::vim::{Focus, Input, Next};
use helix_view::Editor;
use std::time::{Duration, Instant};

pub use helix_view::input::Event;

pub struct Context<'a> {
    pub editor: &'a mut Editor,
    pub scroll: Option<usize>,
    pub jobs: &'a mut Jobs,
}

impl Context<'_> {
    /// Waits on all pending jobs, and then tries to flush all pending write
    /// operations for all documents.
    pub fn block_try_flush_writes(&mut self) -> anyhow::Result<()> {
        tokio::task::block_in_place(|| helix_lsp::block_on(self.jobs.finish(self.editor, None)))?;
        tokio::task::block_in_place(|| helix_lsp::block_on(self.editor.flush_writes()))?;
        Ok(())
    }
}

pub trait Component: Any + AnyComponent {
    /// Process input events, return true if handled.
    fn handle_event(&mut self, _event: &Event, _ctx: &mut Context) -> EventResult {
        EventResult::Ignored(None)
    }
    // , args: ()

    /// Render the component onto the provided surface.
    fn render(&mut self, area: Rect, frame: &mut Surface, ctx: &mut Context);

    /// Get cursor position and cursor kind.
    fn cursor(&self, _area: Rect, _ctx: &Editor) -> (Option<Position>, CursorKind) {
        (None, CursorKind::Hidden)
    }

    /// May be used by the parent component to compute the child area.
    /// viewport is the maximum allowed area, and the child should stay within those bounds.
    ///
    /// The returned size might be larger than the viewport if the child is too big to fit.
    /// In this case the parent can use the values to calculate scroll.
    fn required_size(&mut self, _viewport: (u16, u16)) -> Option<(u16, u16)> {
        None
    }

    fn type_name(&self) -> &'static str {
        std::any::type_name::<Self>()
    }

    fn id(&self) -> Option<&'static str> {
        None
    }

    /// Which mappings and abbreviations apply to the next key if this layer
    /// is the one that takes it. `None` if the layer lets keys through to
    /// the layer behind it. A layer that says nothing takes keys as they are.
    fn typeahead_focus(&self, _editor: &Editor) -> Option<Focus> {
        Some(Focus::default())
    }
}

pub struct Compositor {
    layers: Vec<Box<dyn Component>>,
    area: Rect,

    pub(crate) last_picker: Option<Box<dyn Component>>,
    pub(crate) full_redraw: bool,
    /// When the wait for the rest of a mapping is over (`timeoutlen`).
    typeahead_deadline: Option<Instant>,
}

impl Compositor {
    pub fn new(area: Rect) -> Self {
        Self {
            layers: Vec::new(),
            area,
            last_picker: None,
            full_redraw: false,
            typeahead_deadline: None,
        }
    }

    pub fn size(&self) -> Rect {
        self.area
    }

    pub fn resize(&mut self, area: Rect) {
        self.area = area;
    }

    /// Add a layer to be rendered in front of all existing layers.
    pub fn push(&mut self, mut layer: Box<dyn Component>) {
        // immediately clear last_picker field to avoid excessive memory
        // consumption for picker with many items
        if layer.id() == Some(picker::ID) {
            self.last_picker = None;
        }
        let size = self.size();
        // trigger required_size on init
        layer.required_size((size.width, size.height));
        self.layers.push(layer);
    }

    /// Replace a component that has the given `id` with the new layer and if
    /// no component is found, push the layer normally.
    pub fn replace_or_push<T: Component>(&mut self, id: &'static str, layer: T) {
        if let Some(component) = self.find_id(id) {
            *component = layer;
        } else {
            self.push(Box::new(layer))
        }
    }

    pub fn pop(&mut self) -> Option<Box<dyn Component>> {
        self.layers.pop()
    }

    pub fn remove(&mut self, id: &'static str) -> Option<Box<dyn Component>> {
        let idx = self
            .layers
            .iter()
            .position(|layer| layer.id() == Some(id))?;
        Some(self.layers.remove(idx))
    }

    pub fn remove_type<T: 'static>(&mut self) {
        self.remove_type_if::<T>(|_| true);
    }

    pub(crate) fn remove_type_if<T: 'static>(&mut self, matches: impl Fn(&T) -> bool) {
        self.layers
            .retain(|layer| !layer.as_any().downcast_ref::<T>().is_some_and(&matches));
    }

    pub fn handle_event(&mut self, event: &Event, cx: &mut Context) -> bool {
        // If it is a key event, a macro is being recorded, and a macro isn't being replayed,
        // push the key event to the recording.
        if let (Event::Key(key), Some((_, keys))) = (event, &mut cx.editor.macro_recording) {
            if cx.editor.macro_replaying.is_empty() {
                keys.push(*key);
            }
        }

        // Every key goes through the typeahead queue of the vim engine,
        // where mappings and abbreviations are resolved, and so does
        // whatever is run again from it.
        let Event::Key(key) = event else {
            return self.dispatch(event, cx);
        };
        if let Some(prompt) = self.find::<crate::ui::Prompt>() {
            prompt.typed_in_prompt = true;
        }
        match self.find::<EditorView>() {
            Some(view) => view.vim().typeahead().typed(*key),
            None => return self.dispatch(event, cx),
        }
        self.run_typeahead(cx, false)
    }

    /// When the keys that wait in the typeahead queue stop waiting for the
    /// rest of a mapping. `None` if none wait, or `timeout` is off.
    pub fn typeahead_deadline(&self) -> Option<Instant> {
        self.typeahead_deadline
    }

    /// The wait for the rest of a mapping is over: the keys that waited are
    /// handled as what they are without it.
    pub fn typeahead_timed_out(&mut self, cx: &mut Context) {
        self.run_typeahead(cx, true);
    }

    /// Which mappings and abbreviations apply to the next key: that is up
    /// to the layer that takes it.
    fn typeahead_focus(&self, editor: &Editor) -> Focus {
        self.layers
            .iter()
            .rev()
            .find_map(|layer| layer.typeahead_focus(editor))
            .unwrap_or_default()
    }

    /// Hands the inputs of the typeahead queue to the layers, one at a
    /// time, until it is empty or waits for the rest of a mapping.
    fn run_typeahead(&mut self, cx: &mut Context, mut timed_out: bool) -> bool {
        self.typeahead_deadline = None;
        // the info box of the keys that waited for the rest of a mapping
        // goes: the wait is over, or begins again below
        // (a box that was shown is drawn over even if the keys that end the
        // wait do nothing, as those mapped to `<Nop>`)
        let mut waited = false;
        if let Some(view) = self.find::<EditorView>() {
            waited = view.vim().mapping_waits();
            view.vim().set_mapping_wait(None);
        }
        let mut consumed = waited;
        loop {
            self.run_inherited(cx);
            let focus = self.typeahead_focus(cx.editor);
            let maxmapdepth = usize::try_from(cx.editor.options.maxmapdepth).unwrap_or(1);
            let Some(view) = self.find::<EditorView>() else {
                break;
            };
            let next = view.vim().typeahead().next(
                cx.editor,
                &focus,
                maxmapdepth,
                std::mem::take(&mut timed_out),
            );
            // of the patterns one mapping searches for, the last one goes
            // into the search history
            if matches!(
                next,
                Next::Input(_) | Next::Cmd(_) | Next::Again(_) | Next::Line(_)
            ) {
                let mapped = view.vim().typeahead().mapped();
                let began = view.vim().typeahead().mapping_began();
                let history = &mut cx.editor.cmdline_history.search;
                if !mapped || began {
                    history.end_group();
                }
                if mapped {
                    history.begin_group();
                }
            }
            // what a mapping or an executed register changes is one undo
            // step, made when no more of its input is next
            let scripted = view.vim().typeahead().scripted();
            match next {
                Next::Input(_)
                | Next::Cmd(_)
                | Next::Again(_)
                | Next::Line(_)
                | Next::End
                | Next::Resume
                    if scripted =>
                {
                    view.vim().hold_step(cx.editor)
                }
                _ => view.vim().release_step(cx.editor),
            }
            cx.editor.errored = false;
            match next {
                // a question of the Ex line takes the key as its answer
                Next::Input(Input::Key(key))
                    if crate::vim::ex::line::answer(cx, key)
                        || crate::vim::buffers::answer(cx, key)
                        || crate::vim::ex::substitute::answer(cx, key) =>
                {
                    consumed = true
                }
                Next::Input(Input::Key(key)) => consumed |= self.dispatch(&Event::Key(key), cx),
                Next::Input(input) => {
                    // replayed text is the engine's
                    if let EventResult::Consumed(Some(callback))
                    | EventResult::Ignored(Some(callback)) = view.handle_input_event(input, cx)
                    {
                        callback(self, cx);
                    }
                    consumed = true;
                }
                // an Ex line that comes while a backwards range waits for
                // its answer is none, as the keys of it would be
                Next::Cmd(_) | Next::Again(_) if cx.editor.ex.question.is_some() => consumed = true,
                Next::Cmd(line) => {
                    crate::commands::typed::execute_ex_line(cx, &line);
                    consumed = true;
                }
                Next::Again(line) => {
                    if let Err(error) = crate::vim::ex::line::execute_again(cx, &line) {
                        cx.editor.set_error(error.to_string());
                    }
                    consumed = true;
                }
                Next::Line(line) => {
                    view.vim().normal_at_line(cx.editor, line);
                    consumed = true;
                }
                Next::End => {
                    self.end_normal(cx);
                    consumed = true;
                }
                Next::Resume => {
                    use helix_view::ex::GlobalWaits;
                    if cx.editor.ex.global.is_some() {
                        view.vim().keys_left_column(cx.editor);
                    }
                    crate::vim::ex::global::resume_after(cx, GlobalWaits::Keys);
                    crate::vim::quickfix::resume_after(cx, GlobalWaits::Keys);
                    consumed = true;
                }
                Next::Wait => {
                    view.show_pending_keys(cx.editor);
                    // only shown: the keys that follow are read as ever
                    view.vim().set_mapping_wait(focus.mode);
                    let options = &cx.editor.options;
                    let wait = Duration::from_millis(options.timeoutlen.try_into().unwrap_or(0));
                    self.typeahead_deadline = options.timeout.then(|| Instant::now() + wait);
                    return true;
                }
                Next::Asleep(until) => {
                    self.typeahead_deadline = Some(until);
                    return true;
                }
                Next::Failed(message) => {
                    cx.editor.set_error(message);
                    return true;
                }
                Next::Empty => {
                    // the keys that waited are shown no longer, whatever
                    // they were mapped to; nor are the keys of an executed
                    // register that another layer took or that an error
                    // dropped (a range session refused on replay)
                    view.show_pending_keys(cx.editor);
                    // the keys that the command after Insert-mode `CTRL-O`
                    // typed are over
                    if view.vim().insert_waits_for_keys() {
                        if let EventResult::Consumed(Some(callback))
                        | EventResult::Ignored(Some(callback)) = view.normal_ended(cx)
                        {
                            callback(self, cx);
                        }
                    }
                    break;
                }
            }
            if cx
                .editor
                .cmdwin
                .as_mut()
                .is_some_and(|window| std::mem::take(&mut window.return_to_prompt))
            {
                // The nested Ex prompt has been popped. Give the window's
                // line back to the outer prompt, just as CTRL-C would.
                self.dispatch(&Event::Key(crate::ctrl!('c')), cx);
            }
            self.run_inherited(cx);
            // the keys of a `:normal` are next
            if let Some(view) = self.find::<EditorView>() {
                let from_insert = cx.editor.mode == helix_view::document::Mode::Insert
                    && !cx.editor.ex.normal.is_empty();
                if from_insert {
                    if let EventResult::Consumed(Some(callback))
                    | EventResult::Ignored(Some(callback)) = view.normal_begins(cx)
                    {
                        callback(self, cx);
                    }
                }
            }
            if let Some(view) = self.find::<EditorView>() {
                view.vim().type_normal(cx.editor);
            }
            // an error ends the mapping or the executed register it is in
            if std::mem::take(&mut cx.editor.errored) {
                if let Some(view) = self.find::<EditorView>() {
                    view.vim().typeahead().clear();
                }
            }
            if cx.editor.should_close() {
                if let Some(view) = self.find::<EditorView>() {
                    view.vim().typeahead().clear_all();
                }
                break;
            }
        }
        // the editor waits for a key now, unless a command line does
        if self.find::<crate::ui::Prompt>().is_none() {
            if let Some(view) = self.find::<EditorView>() {
                view.vim().before_waiting(cx.editor);
            }
        }
        consumed
    }

    /// The keys of a `:normal` are over: what they left unfinished is given
    /// up, as if `<Esc>` was typed. A command line is not entered, a
    /// pending command is forgotten and Insert mode ends.
    fn end_normal(&mut self, cx: &mut Context) {
        cx.editor.ex.normal_depth = cx.editor.ex.normal_depth.saturating_sub(1);
        if cx.editor.ex.normal_depth == 0 {
            cx.editor.ex.normal_of = None;
            cx.editor.ex.normal_is_held = false;
        }
        // a question of `:substitute` is answered with `<Esc>`, and so is
        // the one of a backwards range
        crate::vim::ex::substitute::answer(cx, crate::vim::ESC);
        crate::vim::ex::line::answer(cx, crate::vim::ESC);
        if self.find::<crate::ui::Prompt>().is_some() {
            self.dispatch(&Event::Key(crate::vim::ESC), cx);
        }
        let Some(view) = self.find::<EditorView>() else {
            return;
        };
        if cx.editor.mode != helix_view::document::Mode::Insert {
            view.vim().cancel(cx.editor);
            if let EventResult::Consumed(Some(callback)) | EventResult::Ignored(Some(callback)) =
                view.normal_ended(cx)
            {
                callback(self, cx);
            }
        } else if let EventResult::Consumed(Some(callback)) | EventResult::Ignored(Some(callback)) =
            view.handle_input_event(Input::Key(crate::vim::ESC), cx)
        {
            callback(self, cx);
        }
    }

    /// Has the vim engine run the Inherited commands an Ex line asked for
    /// (`vim::leader::request`), now that the line is over: before the next
    /// key is read, so that it goes to what such a command opened.
    fn run_inherited(&mut self, cx: &mut Context) {
        while !cx.editor.ex.inherited.is_empty() {
            let name = cx.editor.ex.inherited.remove(0);
            let Some(view) = self.find::<EditorView>() else {
                cx.editor.ex.inherited.clear();
                break;
            };
            if let EventResult::Consumed(Some(callback)) | EventResult::Ignored(Some(callback)) =
                view.inherited(name, cx)
            {
                callback(self, cx);
            }
        }
    }

    /// Hands `event` to the layers, from the front one back, until one
    /// takes it.
    fn dispatch(&mut self, event: &Event, cx: &mut Context) -> bool {
        let mut callbacks = Vec::new();
        let mut consumed = false;

        // propagate events through the layers until we either find a layer that consumes it or we
        // run out of layers (event bubbling), starting at the front layer and then moving to the
        // background.
        for layer in self.layers.iter_mut().rev() {
            match layer.handle_event(event, cx) {
                EventResult::Consumed(Some(callback)) => {
                    callbacks.push(callback);
                    consumed = true;
                    break;
                }
                EventResult::Consumed(None) => {
                    consumed = true;
                    break;
                }
                EventResult::Ignored(Some(callback)) => {
                    callbacks.push(callback);
                }
                EventResult::Ignored(None) => {}
            };
        }

        for callback in callbacks {
            callback(self, cx)
        }

        consumed
    }

    pub fn render(&mut self, area: Rect, surface: &mut Surface, cx: &mut Context) {
        for layer in &mut self.layers {
            layer.render(area, surface, cx);
        }
        // Only a wait in the actual input recipient can explain the next key.
        let Some((top, below)) = self.layers.split_last() else {
            return;
        };
        if let Some(view) = top.as_any().downcast_ref::<EditorView>() {
            view.render_next_input_hint(None, area, surface, cx);
        } else if let Some(prompt) = top.as_any().downcast_ref::<crate::ui::Prompt>() {
            if let Some(view) = below
                .iter()
                .find_map(|layer| layer.as_any().downcast_ref::<EditorView>())
            {
                view.render_next_input_hint(Some(prompt), area, surface, cx);
            }
        }
    }

    pub fn cursor(&self, area: Rect, editor: &Editor) -> (Option<Position>, CursorKind) {
        for layer in self.layers.iter().rev() {
            if let (Some(pos), kind) = layer.cursor(area, editor) {
                return (Some(pos), kind);
            }
        }
        (None, CursorKind::Hidden)
    }

    pub fn has_component(&self, type_name: &str) -> bool {
        self.layers
            .iter()
            .any(|component| component.type_name() == type_name)
    }

    pub fn find<T: 'static>(&mut self) -> Option<&mut T> {
        let type_name = std::any::type_name::<T>();
        self.layers
            .iter_mut()
            .find(|component| component.type_name() == type_name)
            .and_then(|component| component.as_any_mut().downcast_mut())
    }

    pub fn find_id<T: 'static>(&mut self, id: &'static str) -> Option<&mut T> {
        self.layers
            .iter_mut()
            .find(|component| component.id() == Some(id))
            .and_then(|component| component.as_any_mut().downcast_mut())
    }

    pub fn need_full_redraw(&mut self) {
        self.full_redraw = true;
    }

    pub fn layer_count(&self) -> usize {
        self.layers.len()
    }
}

// View casting, taken straight from Cursive

use std::any::Any;

/// A view that can be downcasted to its concrete type.
///
/// This trait is automatically implemented for any `T: Component`.
pub trait AnyComponent {
    /// Downcast self to a `Any`.
    fn as_any(&self) -> &dyn Any;

    /// Downcast self to a mutable `Any`.
    fn as_any_mut(&mut self) -> &mut dyn Any;

    /// Returns a boxed any from a boxed self.
    ///
    /// Can be used before `Box::downcast()`.
    ///
    /// # Examples
    ///
    /// ```rust
    /// use helix_term::{ui::Text, compositor::Component};
    /// let boxed: Box<dyn Component> = Box::new(Text::new("text".to_string()));
    /// let text: Box<Text> = boxed.as_boxed_any().downcast().unwrap();
    /// ```
    fn as_boxed_any(self: Box<Self>) -> Box<dyn Any>;
}

impl<T: Component> AnyComponent for T {
    /// Downcast self to a `Any`.
    fn as_any(&self) -> &dyn Any {
        self
    }

    /// Downcast self to a mutable `Any`.
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    fn as_boxed_any(self: Box<Self>) -> Box<dyn Any> {
        self
    }
}

impl dyn AnyComponent {
    /// Attempts to downcast `self` to a concrete type.
    pub fn downcast_ref<T: Any>(&self) -> Option<&T> {
        self.as_any().downcast_ref()
    }

    /// Attempts to downcast `self` to a concrete type.
    pub fn downcast_mut<T: Any>(&mut self) -> Option<&mut T> {
        self.as_any_mut().downcast_mut()
    }

    /// Attempts to downcast `Box<Self>` to a concrete type.
    pub fn downcast<T: Any>(self: Box<Self>) -> Result<Box<T>, Box<Self>> {
        // Do the check here + unwrap, so the error
        // value is `Self` and not `dyn Any`.
        if self.as_any().is::<T>() {
            Ok(self.as_boxed_any().downcast().unwrap())
        } else {
            Err(self)
        }
    }

    /// Checks if this view is of type `T`.
    pub fn is<T: Any>(&mut self) -> bool {
        self.as_any().is::<T>()
    }
}
