// SPDX-License-Identifier: Apache-2.0

use std::{
  any::{Any, TypeId},
  marker::PhantomData,
  rc::Rc,
  sync::Arc,
};

use rustc_hash::{FxHashMap, FxHashSet};
use smallvec::SmallVec;
use taffy::AvailableSpace;

use crate::{
  Action, AnyView, App, AppContext, Context, DispatchKeystrokeResult,
  DispatchNode, DispatchNodeId, DispatchPhase, DispatchTree, Entity, EntityId,
  FocusHandle, FocusId, FocusTabStopMap, Hitbox, InputHandler, KeyDownEvent,
  KeyInput, KeyListener, KeyUpEvent, Keystroke, LayoutEngine, Modifiers,
  MouseButton, MouseButtonDownEvent, MouseButtonUpEvent, MouseInput, NoAction,
  Rect, RedrawSignal, ScrollWheelEvent, get_terminal,
};

slotmap::new_key_type! {
  pub struct WindowId;
}

type FocusCallback = Box<dyn 'static + Fn(&mut Window, &mut App) -> bool>;

#[derive(derive_more::Debug)]
pub struct Window {
  pub(crate) focus: Option<FocusId>,
  last_focus: Option<FocusId>,
  focus_modified: bool,
  #[debug(skip)]
  focus_listeners: FxHashMap<FocusId, Vec<FocusCallback>>,
  #[debug(skip)]
  blur_listeners: FxHashMap<FocusId, Vec<FocusCallback>>,
  pub(crate) bounds: Rect,
  redraw: RedrawSignal,

  pub(crate) root: Option<AnyView>,

  pub(crate) current_frame: Frame,
  pub(crate) next_frame: Frame,

  pub(crate) layout_engine: LayoutEngine,
}
impl Window {
  pub(crate) fn new(opts: WindowOptions, cx: &mut App) -> Self {
    let WindowOptions { bounds, .. } = opts;

    Self {
      focus: None,
      last_focus: None,
      focus_modified: false,
      focus_listeners: FxHashMap::default(),
      blur_listeners: FxHashMap::default(),
      bounds,
      redraw: cx.redraw.clone(),
      root: None,
      current_frame: Frame::new(DispatchTree::new(cx.keybinds.clone())),
      next_frame: Frame::new(DispatchTree::new(cx.keybinds.clone())),
      layout_engine: LayoutEngine::new(),
    }
  }

  pub(crate) fn mark_dirty(&self) {
    self.redraw.mark_dirty();
  }
  #[must_use]
  pub(crate) fn is_dirty(&self) -> bool {
    self.redraw.is_dirty()
  }

  pub(crate) fn render(&mut self, cx: &mut App) {
    _ = self.redraw.take_dirty();
    let Some(root) = self.root.clone() else {
      return;
    };
    self.layout_engine.clear();

    let render_guard = cx.begin_render_tracking(std::mem::take(
      &mut self.next_frame.rendered_entities,
    ));

    let mut root_element = root.render(self, cx);
    let root_node_id = root_element.request_layout(self, cx);

    let available_space = taffy::Size {
      width: AvailableSpace::Definite(f32::from(self.bounds.width)),
      height: AvailableSpace::Definite(f32::from(self.bounds.height)),
    };
    self.layout_engine.compute(root_node_id, available_space);

    root_element.pre_render(self, cx);
    get_terminal().write().clear();
    root_element.render(self, cx);
    get_terminal().write().render();

    self.next_frame.rendered_entities = render_guard.finish();

    std::mem::swap(&mut self.next_frame, &mut self.current_frame);
    self.next_frame.clear();

    if let Some(focused_id) = self.focus
      && self
        .current_frame
        .dispatch_tree
        .focusable_node_id(focused_id)
        .is_none()
    {
      self.focus = None;
      self.mark_dirty();
    }
  }

  pub(crate) fn has_pending_focus_events(&self) -> bool {
    self.last_focus != self.focus
  }

  pub(crate) fn flush_focus_events(&mut self, cx: &mut App) {
    if self.last_focus == self.focus {
      return;
    }
    let prev = self.last_focus;
    let next = self.focus;
    self.last_focus = None;

    if let Some(prev_id) = prev {
      self.fire_blur(prev_id, cx);
      if !cx.focus_map.read().contains_key(prev_id) {
        self.focus_listeners.remove(&prev_id);
        self.blur_listeners.remove(&prev_id);
      }
    }

    if self.focus != next {
      return;
    }

    self.last_focus = next;
    if let Some(next_id) = next {
      self.fire_focus(next_id, cx);
    }
  }

  fn fire_focus(&mut self, id: FocusId, cx: &mut App) {
    let Some(mut callbacks) = self.focus_listeners.remove(&id) else {
      return;
    };
    callbacks.retain_mut(|cb| cb(self, cx));
    if !callbacks.is_empty() {
      let entry = self.focus_listeners.entry(id).or_default();
      callbacks.append(entry);
      *entry = callbacks;
    }
  }

  fn fire_blur(&mut self, id: FocusId, cx: &mut App) {
    let Some(mut callbacks) = self.blur_listeners.remove(&id) else {
      return;
    };
    callbacks.retain_mut(|cb| cb(self, cx));
    if !callbacks.is_empty() {
      let entry = self.blur_listeners.entry(id).or_default();
      callbacks.append(entry);
      *entry = callbacks;
    }
  }

  pub(crate) fn request_layout(
    &mut self,
    style: taffy::Style,
    children: &[taffy::NodeId],
    _cx: &mut App,
  ) -> taffy::NodeId {
    self.layout_engine.request_layout(style, children)
  }
  pub(crate) fn layout_bounds(&mut self, node_id: taffy::NodeId) -> Rect {
    self.layout_engine.layout_bounds(node_id)
  }

  pub(crate) fn dispatch_mouse_event(
    &mut self,
    event: &MouseInput,
    cx: &mut App,
  ) {
    match event {
      MouseInput::ButtonDown(event) => {
        self.focus_modified = false;
        let mut listeners =
          std::mem::take(&mut self.current_frame.mouse_button_down_listeners);
        self.dispatch_mouse_listeners(&mut listeners, event, cx);
        self
          .current_frame
          .mouse_button_down_listeners
          .extend(listeners);

        if event.button == MouseButton::Left
          && !cx.prevent_default
          && !self.focus_modified
        {
          let target = self
            .current_frame
            .focus_hitboxes
            .iter()
            .rev()
            .find(|(hitbox, _)| hitbox.contains(event.pos))
            .map(|(_, handle)| handle.clone());
          match target {
            Some(handle) => self.focus(&handle),
            None => self.blur(),
          }
        }
      }
      MouseInput::ButtonUp(event) => {
        let mut listeners =
          std::mem::take(&mut self.current_frame.mouse_button_up_listeners);
        self.dispatch_mouse_listeners(&mut listeners, event, cx);
        self
          .current_frame
          .mouse_button_up_listeners
          .extend(listeners);
      }
      MouseInput::ScrollWheel(event) => {
        let mut listeners =
          std::mem::take(&mut self.current_frame.scroll_wheel_listeners);
        self.dispatch_mouse_listeners(&mut listeners, event, cx);
        self.current_frame.scroll_wheel_listeners.extend(listeners);
      }
    }
  }
  fn dispatch_mouse_listeners<E>(
    &mut self,
    listeners: &mut [MouseListener<E>],
    event: &E,
    cx: &mut App,
  ) {
    cx.propagate_event = true;
    cx.prevent_default = false;

    for listener in listeners.iter_mut() {
      (listener)(event, DispatchPhase::Capture, self, cx);
      if !cx.propagate_event {
        break;
      }
    }

    if cx.propagate_event {
      for listener in listeners.iter_mut().rev() {
        (listener)(event, DispatchPhase::Bubble, self, cx);
        if !cx.propagate_event {
          break;
        }
      }
    }
  }
  pub(crate) fn dispatch_keyboard_event(
    &mut self,
    event: &KeyInput,
    cx: &mut App,
  ) {
    let node_id = self.focus_in_current_frame(self.focus);
    let dispatch_path = self.current_frame.dispatch_tree.dispatch_path(node_id);

    match event {
      KeyInput::Down(event) => {
        cx.propagate_event = true;
        cx.prevent_default = false;

        self.dispatch_key_listeners(
          event,
          &dispatch_path,
          DispatchPhase::Capture,
          |node| &node.key_down_listeners,
          cx,
        );
        if !cx.propagate_event {
          self.current_frame.pending_keystrokes.clear();
          return;
        }

        let key_char = event.keystroke.key_char.clone();
        let modifiers = event.keystroke.modifiers;
        let pending = &self.current_frame.pending_keystrokes;
        match self.current_frame.dispatch_tree.dispatch_keystroke(
          pending,
          &event.keystroke,
          node_id,
        ) {
          DispatchKeystrokeResult::Match(action) => {
            self.current_frame.pending_keystrokes.clear();
            if action.partial_eq(&NoAction as &dyn Action) {
              return;
            }
            self.dispatch_action_on_node(node_id, &*action, cx);
            if !cx.propagate_event {
              return;
            }
          }
          DispatchKeystrokeResult::Pending => {
            self
              .current_frame
              .pending_keystrokes
              .push(event.keystroke.clone());
            return;
          }
          DispatchKeystrokeResult::Nope => {
            self.current_frame.pending_keystrokes.clear();
          }
        }

        cx.propagate_event = true;
        self.dispatch_key_listeners(
          event,
          &dispatch_path,
          DispatchPhase::Bubble,
          |node| &node.key_down_listeners,
          cx,
        );
        if !cx.propagate_event || cx.prevent_default {
          return;
        }

        if !modifiers
          .intersects(Modifiers::CONTROL | Modifiers::ALT | Modifiers::META)
          && let Some(chars) = key_char.as_deref()
          && let Some(focused_id) = self.focus
          && let Some(mut input_handler) =
            self.current_frame.input_handlers.remove(&focused_id)
        {
          input_handler.insert_str(None, chars, self, cx);
          self
            .current_frame
            .input_handlers
            .insert(focused_id, input_handler);
        }
      }
      KeyInput::Up(event) => {
        cx.propagate_event = true;
        cx.prevent_default = false;
        self.dispatch_key_listeners(
          event,
          &dispatch_path,
          DispatchPhase::Capture,
          |node| &node.key_up_listeners,
          cx,
        );
        if !cx.propagate_event {
          return;
        }
        self.dispatch_key_listeners(
          event,
          &dispatch_path,
          DispatchPhase::Bubble,
          |node| &node.key_up_listeners,
          cx,
        );
      }
    }
  }

  fn dispatch_key_listeners<E, F>(
    &mut self,
    event: &E,
    dispatch_path: &[DispatchNodeId],
    phase: DispatchPhase,
    listeners: F,
    cx: &mut App,
  ) where
    F: Fn(&DispatchNode) -> &[KeyListener<E>],
  {
    match phase {
      DispatchPhase::Capture => {
        for node_id in dispatch_path {
          let node = self.current_frame.dispatch_tree.node(*node_id);
          let node_listeners = listeners(node).to_vec();

          for listener in node_listeners {
            (listener)(event, DispatchPhase::Capture, self, cx);
            if !cx.propagate_event {
              return;
            }
          }
        }
      }
      DispatchPhase::Bubble => {
        for node_id in dispatch_path.iter().rev() {
          let node = self.current_frame.dispatch_tree.node(*node_id);
          let node_listeners = listeners(node).to_vec();

          for listener in node_listeners {
            (listener)(event, DispatchPhase::Bubble, self, cx);
            if !cx.propagate_event {
              return;
            }
          }
        }
      }
    }
  }
  pub(crate) fn dispatch_action_on_node(
    &mut self,
    node_id: DispatchNodeId,
    action: &dyn Action,
    cx: &mut App,
  ) {
    let dispatch_path = self.current_frame.dispatch_tree.dispatch_path(node_id);

    cx.propagate_event = true;
    if let Some(global_action_listeners) = cx
      .global_action_listeners
      .remove(&action.as_any().type_id())
    {
      for listener in &global_action_listeners {
        (listener)(action, DispatchPhase::Capture, cx);
        if !cx.propagate_event {
          break;
        }
      }

      cx.global_action_listeners
        .insert(action.as_any().type_id(), global_action_listeners);
    }

    if !cx.propagate_event {
      return;
    }

    for node_id in &dispatch_path {
      let node = self.current_frame.dispatch_tree.node(*node_id);

      for (action_ty_id, listener) in node.action_listeners.clone() {
        let any_action = action.as_any();
        if action_ty_id == any_action.type_id() {
          (listener)(any_action, DispatchPhase::Capture, self, cx);

          if !cx.propagate_event {
            return;
          }
        }
      }
    }

    for node_id in dispatch_path.iter().rev() {
      let node = self.current_frame.dispatch_tree.node(*node_id);

      for (action_ty_id, listener) in node.action_listeners.clone() {
        let any_action = action.as_any();
        if action_ty_id == any_action.type_id() {
          cx.propagate_event = false;
          (listener)(any_action, DispatchPhase::Bubble, self, cx);
          if !cx.propagate_event {
            return;
          }
        }
      }
    }

    if let Some(global_action_listeners) = cx
      .global_action_listeners
      .remove(&action.as_any().type_id())
    {
      for listener in global_action_listeners.iter().rev() {
        cx.propagate_event = false;
        (listener)(action, DispatchPhase::Bubble, cx);
        if !cx.propagate_event {
          break;
        }
      }

      cx.global_action_listeners
        .insert(action.as_any().type_id(), global_action_listeners);
    }
  }

  pub(crate) fn on_mouse_button_down<F>(&mut self, listener: F)
  where
    F: 'static
      + FnMut(&MouseButtonDownEvent, DispatchPhase, &mut Self, &mut App),
  {
    self
      .next_frame
      .mouse_button_down_listeners
      .push(Box::new(listener));
  }
  pub(crate) fn on_mouse_button_up<F>(&mut self, listener: F)
  where
    F: 'static + FnMut(&MouseButtonUpEvent, DispatchPhase, &mut Self, &mut App),
  {
    self
      .next_frame
      .mouse_button_up_listeners
      .push(Box::new(listener));
  }
  pub(crate) fn on_scroll_wheel<F>(&mut self, listener: F)
  where
    F: 'static + FnMut(&ScrollWheelEvent, DispatchPhase, &mut Self, &mut App),
  {
    self
      .next_frame
      .scroll_wheel_listeners
      .push(Box::new(listener));
  }
  pub(crate) fn on_key_down<F>(&mut self, listener: F)
  where
    F: 'static + Fn(&KeyDownEvent, DispatchPhase, &mut Self, &mut App),
  {
    self.next_frame.dispatch_tree.on_key_down(Rc::new(listener));
  }
  pub(crate) fn on_key_up<F>(&mut self, listener: F)
  where
    F: 'static + Fn(&KeyUpEvent, DispatchPhase, &mut Self, &mut App),
  {
    self.next_frame.dispatch_tree.on_key_up(Rc::new(listener));
  }
  pub(crate) fn on_action<F>(&mut self, action_ty_id: TypeId, listener: F)
  where
    F: 'static + Fn(&dyn Any, DispatchPhase, &mut Window, &mut App),
  {
    self
      .next_frame
      .dispatch_tree
      .on_action(action_ty_id, Rc::new(listener));
  }

  pub fn on_focus<F>(&mut self, focus_handle: &FocusHandle, listener: F)
  where
    F: 'static + Fn(&mut Self, &mut App) -> bool,
  {
    self
      .focus_listeners
      .entry(focus_handle.id)
      .or_default()
      .push(Box::new(listener));
  }
  pub fn on_blur<F>(&mut self, focus_handle: &FocusHandle, listener: F)
  where
    F: 'static + Fn(&mut Self, &mut App) -> bool,
  {
    self
      .blur_listeners
      .entry(focus_handle.id)
      .or_default()
      .push(Box::new(listener));
  }

  pub(crate) fn set_key_contexts(&mut self, contexts: &[Arc<str>]) {
    self.next_frame.dispatch_tree.set_active_contexts(contexts);
  }
  fn focus_in_current_frame(
    &self,
    focus_id: Option<FocusId>,
  ) -> DispatchNodeId {
    focus_id
      .and_then(|focus_id| {
        self.current_frame.dispatch_tree.focusable_node_id(focus_id)
      })
      .unwrap_or_else(|| self.current_frame.dispatch_tree.root_node_id())
  }
  pub(crate) fn set_focus_handle(&mut self, focus_handle: &FocusHandle) {
    self.next_frame.dispatch_tree.set_focus_id(focus_handle.id);
  }
  pub fn focus(&mut self, focus_handle: &FocusHandle) {
    self.focus_modified = true;
    if self.focus == Some(focus_handle.id) {
      return;
    }
    self.focus = Some(focus_handle.id);
    self.mark_dirty();
  }
  pub fn blur(&mut self) {
    self.focus_modified = true;
    if self.focus.take().is_some() {
      self.mark_dirty();
    }
  }
  #[must_use]
  pub fn is_focused(&self, focus_handle: &FocusHandle) -> bool {
    self.focus == Some(focus_handle.id)
  }
  #[must_use]
  pub fn contains_focused(&self, focus_handle: &FocusHandle) -> bool {
    let Some(focused) = self.focus else {
      return false;
    };
    self
      .current_frame
      .dispatch_tree
      .is_focus_within(focus_handle.id, focused)
  }
  pub fn focus_next(&mut self) {
    if let Some(handle) =
      self.current_frame.tab_stop_map.next(self.focus.as_ref())
    {
      self.focus(&handle);
    }
  }
  pub fn focus_prev(&mut self) {
    if let Some(handle) =
      self.current_frame.tab_stop_map.prev(self.focus.as_ref())
    {
      self.focus(&handle);
    }
  }
  pub fn handle_input<H>(
    &mut self,
    focus_handle: &FocusHandle,
    input_handler: H,
  ) where
    H: InputHandler,
  {
    self
      .next_frame
      .input_handlers
      .insert(focus_handle.id, Box::new(input_handler));
  }

  pub(crate) fn with_tab_group<F, R>(
    &mut self,
    tab_index: Option<isize>,
    f: F,
  ) -> R
  where
    F: FnOnce(&mut Self) -> R,
  {
    if let Some(tab_index) = tab_index {
      self.next_frame.tab_stop_map.start_group(tab_index);
      let result = f(self);
      self.next_frame.tab_stop_map.end_group();
      result
    } else {
      f(self)
    }
  }

  #[allow(clippy::unused_self)]
  pub(crate) fn listener<E, F, AnyEvent>(
    &self,
    view: &Entity<E>,
    f: F,
  ) -> impl 'static + Fn(&AnyEvent, &mut Self, &mut App)
  where
    E: 'static,
    F: 'static + Fn(&mut E, &AnyEvent, &mut Self, &mut Context<E>),
  {
    let view = view.clone();
    move |e, window, cx| view.update(cx, |view, cx| f(view, e, window, cx))
  }
}

type MouseListener<E> =
  Box<dyn 'static + FnMut(&E, DispatchPhase, &mut Window, &mut App)>;

#[derive(derive_more::Debug)]
pub(crate) struct Frame {
  pub(crate) dispatch_tree: DispatchTree,
  pub(crate) pending_keystrokes: SmallVec<[Keystroke; 2]>,
  #[debug(skip)]
  pub(crate) mouse_button_down_listeners:
    Vec<MouseListener<MouseButtonDownEvent>>,
  #[debug(skip)]
  pub(crate) mouse_button_up_listeners: Vec<MouseListener<MouseButtonUpEvent>>,
  #[debug(skip)]
  pub(crate) scroll_wheel_listeners: Vec<MouseListener<ScrollWheelEvent>>,
  #[debug(skip)]
  pub(crate) input_handlers: FxHashMap<FocusId, Box<dyn InputHandler>>,
  pub(crate) tab_stop_map: FocusTabStopMap,
  pub(crate) focus_hitboxes: Vec<(Hitbox, FocusHandle)>,
  pub(crate) rendered_entities: FxHashSet<EntityId>,
}
impl Frame {
  pub(crate) fn new(dispatch_tree: DispatchTree) -> Self {
    Self {
      dispatch_tree,
      pending_keystrokes: SmallVec::default(),
      mouse_button_down_listeners: Vec::default(),
      mouse_button_up_listeners: Vec::default(),
      scroll_wheel_listeners: Vec::default(),
      input_handlers: FxHashMap::default(),
      tab_stop_map: FocusTabStopMap::default(),
      focus_hitboxes: Vec::default(),
      rendered_entities: FxHashSet::default(),
    }
  }

  pub(crate) fn clear(&mut self) {
    self.dispatch_tree.clear();
    self.mouse_button_down_listeners.clear();
    self.mouse_button_up_listeners.clear();
    self.scroll_wheel_listeners.clear();
    self.input_handlers.clear();
    self.tab_stop_map.clear();
    self.focus_hitboxes.clear();
    self.rendered_entities.clear();
  }
}

#[derive(Debug)]
#[derive(Clone, Copy)]
#[derive(derive_more::Deref, derive_more::DerefMut)]
pub struct WindowHandle<W> {
  #[deref]
  #[deref_mut]
  any: AnyWindowHandle,
  _marker: PhantomData<W>,
}
impl<W> WindowHandle<W> {
  pub(crate) fn new(window_id: WindowId) -> Self
  where
    W: 'static,
  {
    Self {
      any: AnyWindowHandle::new::<W>(window_id),
      _marker: PhantomData,
    }
  }
}

#[derive(Debug)]
#[derive(Clone, Copy)]
pub struct AnyWindowHandle {
  pub(crate) window_id: WindowId,
  ty_id: TypeId,
}
impl AnyWindowHandle {
  fn new<W>(window_id: WindowId) -> Self
  where
    W: 'static,
  {
    Self {
      window_id,
      ty_id: TypeId::of::<W>(),
    }
  }

  pub(crate) fn update<C, F, R>(self, cx: &mut C, f: F) -> anyhow::Result<R>
  where
    C: AppContext,
    F: FnOnce(AnyView, &mut Window, &mut App) -> R,
  {
    cx.update_window(self, f)
  }
}

#[derive(Debug)]
#[derive(Clone, Copy)]
pub struct WindowOptions {
  pub bounds: Rect,
}
impl Default for WindowOptions {
  fn default() -> Self {
    let (width, height) = crate::Terminal::size();

    Self {
      bounds: Rect {
        x: 0,
        y: 0,
        width,
        height,
      },
    }
  }
}
