// SPDX-License-Identifier: Apache-2.0

use std::{
  any::{Any, TypeId},
  cell::{Cell, RefCell},
  collections::{HashMap, VecDeque},
  pin::Pin,
  rc::{self, Rc},
  sync::{
    Arc,
    atomic::{self, AtomicBool},
  },
  task::{self, Poll, Waker},
  time::Duration,
};

use anyhow::Context as _;
use crossterm::event as term_event;
use parking_lot::RwLock;
use rustc_hash::{FxHashMap, FxHashSet};
use slotmap::SlotMap;
use smallvec::SmallVec;
use tokio::{
  runtime::Handle,
  sync::mpsc::{self, error::TryRecvError},
};

use crate::{
  Action, ActionRegistry, AnyView, AnyWindowHandle, Axis, BackgroundExecutor,
  DispatchPhase, Entity, EntityId, EntityMap, EventDispatcher,
  EventDispatcherSet, FocusHandle, FocusMap, ForegroundExecutor, Global,
  KeyDownEvent, KeyInput, KeyUpEvent, Keybind, Keybinds, Keystroke,
  MouseButtonDownEvent, MouseButtonUpEvent, MouseInput, Pos, Render,
  ScrollWheelEvent, TERMINAL, Task, Terminal, Window, WindowHandle, WindowId,
  WindowOptions, elements, get_terminal,
};

mod async_app;
pub use async_app::*;

const MAX_EVENTS_PER_FRAME: usize = 128;
const EVENT_CHANNEL_CAPACITY: usize = 256;
const EVENT_POLL_INTERVAL: Duration = Duration::from_millis(50);

#[derive(Debug)]
pub struct Application;
impl Application {
  #[must_use]
  pub fn new() -> Self {
    Self
  }

  /// # Panics
  ///
  /// check [`try_run_async`](Self::try_run_async) for panics.
  pub async fn run_async<F, R>(self, f: F) -> R
  where
    F: FnOnce(&mut App) -> R,
  {
    self.try_run_async(f).await.unwrap()
  }

  /// # Panics
  ///
  /// check [`try_run`](Self::try_run) for panics.
  pub fn run<F, R>(self, f: F) -> R
  where
    F: FnOnce(&mut App) -> R,
  {
    self.try_run(f).unwrap()
  }

  /// # Errors
  ///
  /// errors when ran outside `tokio` runtime.
  #[inline]
  pub async fn try_run_async<F, R>(self, f: F) -> anyhow::Result<R>
  where
    F: FnOnce(&mut App) -> R,
  {
    let dispatcher = Arc::new(tokio::runtime::Handle::try_current()?);
    let app = App::create(dispatcher);

    let local = tokio::task::LocalSet::new();
    local.run_until(App::run(app, f)).await
  }

  /// # Errors
  ///
  /// errors on runtime creation attempt.
  ///
  /// # Panics
  ///
  /// panics if non multi thread flavor is used on tokio runtime.
  #[inline]
  pub fn try_run<F, R>(self, f: F) -> anyhow::Result<R>
  where
    F: FnOnce(&mut App) -> R,
  {
    let rt = tokio::runtime::Builder::new_multi_thread()
      .enable_all()
      .build()?;
    rt.block_on(self.try_run_async(f))
  }
}
impl Default for Application {
  fn default() -> Self {
    Self::new()
  }
}

type GlobalActionListener = Rc<dyn Fn(&dyn Any, DispatchPhase, &mut App)>;
type EventDispatcListener = Box<dyn Fn(&dyn Any, &mut App) -> bool>;
type EntityObserver = Box<dyn 'static + FnMut(&mut App) -> bool>;

#[derive(derive_more::Debug)]
pub struct App {
  this: rc::Weak<RefCell<Self>>,
  quitting: AtomicBool,

  pub(crate) foreground_executor: ForegroundExecutor,
  pub(crate) background_executor: BackgroundExecutor,

  pub(crate) actions: Rc<ActionRegistry>,
  pub(crate) keybinds: Rc<RefCell<Keybinds>>,
  globals_by_type: FxHashMap<TypeId, Box<dyn Any>>,

  pub(crate) focus_map: FocusMap,
  active_window: Option<AnyWindowHandle>,
  windows: SlotMap<WindowId, Option<Box<Window>>>,

  #[debug(skip)]
  pub(crate) global_action_listeners:
    FxHashMap<TypeId, Vec<GlobalActionListener>>,
  #[debug(skip)]
  pub(crate) event_dispatchers:
    EventDispatcherSet<EntityId, (TypeId, EventDispatcListener)>,
  #[debug(skip)]
  observers: FxHashMap<EntityId, Vec<EntityObserver>>,
  pub(crate) propagate_event: bool,
  pub(crate) prevent_default: bool,

  pub(crate) entities: EntityMap,
  rendered_entities: Rc<RefCell<Option<FxHashSet<EntityId>>>>,

  pending_updates: u32,
  pending_effects: VecDeque<Effect>,
  flushing_effects: bool,
  pub(crate) redraw: RedrawSignal,
}
impl App {
  fn create(dispatcher: Arc<Handle>) -> Rc<RefCell<Self>> {
    crate::init_tracing();
    TERMINAL
      .set(RwLock::new(Terminal::new()))
      .expect("failed to init terminal");

    // let panic_hook = std::panic::take_hook();
    // std::panic::set_hook(Box::new(move |info| {
    //   get_terminal().write().restore();

    //   (panic_hook)(info);
    // }));

    Rc::new_cyclic(|this| {
      RefCell::new(Self {
        this: this.clone(),
        quitting: AtomicBool::new(false),
        foreground_executor: ForegroundExecutor::new(),
        background_executor: BackgroundExecutor::new(dispatcher),
        actions: Rc::default(),
        keybinds: Rc::default(),
        globals_by_type: HashMap::default(),
        focus_map: FocusMap::default(),
        active_window: None,
        windows: SlotMap::default(),
        global_action_listeners: HashMap::default(),
        event_dispatchers: EventDispatcherSet::default(),
        observers: FxHashMap::default(),
        propagate_event: true,
        prevent_default: false,
        entities: EntityMap::default(),
        rendered_entities: Rc::default(),
        pending_updates: 0,
        pending_effects: VecDeque::default(),
        flushing_effects: false,
        redraw: RedrawSignal::new(),
      })
    })
  }

  pub fn bind_key(&mut self, keybind: Keybind) {
    self.keybinds.borrow_mut().0.push(keybind);
  }
  pub fn bind_keys<I>(&mut self, keybinds: I)
  where
    I: IntoIterator<Item = Keybind>,
  {
    self.keybinds.borrow_mut().0.extend(keybinds);
  }

  pub fn quit(&self) {
    self.quitting.store(true, atomic::Ordering::Relaxed);
    self.redraw.mark_dirty();
  }

  /// stops propagation of next dispatched events or actions.
  pub fn stop_propagation(&mut self) {
    self.propagate_event = false;
  }
  /// resumes propagation of dispatched events or actions.
  pub fn propagate(&mut self) {
    self.propagate_event = true;
  }

  pub fn prevent_default(&mut self) {
    self.prevent_default = true;
  }
  #[must_use]
  pub const fn default_prevented(&self) -> bool {
    self.prevent_default
  }

  /// # Errors
  ///
  /// errors if the action is unknown or fails to build.
  pub fn build_action(
    &self,
    name: &str,
    value: toml::Value,
  ) -> anyhow::Result<Box<dyn Action>> {
    self.actions.build_action(name, value)
  }

  pub fn to_async(&self) -> AsyncApp {
    AsyncApp {
      app: self.this.clone(),
      foreground_executor: self.foreground_executor.clone(),
    }
  }

  pub fn open_window<F, V>(
    &mut self,
    window_options: WindowOptions,
    f: F,
  ) -> WindowHandle<V>
  where
    F: FnOnce(&mut Window, &mut Self) -> Entity<V>,
    V: Render,
  {
    self.update(move |cx| {
      let window_id = cx.windows.insert(None);
      let handle = WindowHandle::new(window_id);

      let mut window = Window::new(window_options, cx);
      window.root = Some(f(&mut window, cx).into());
      window.mark_dirty();

      let Some(window_slot) = cx.windows.get_mut(window_id) else {
        unreachable!();
      };
      window_slot.replace(Box::new(window));
      cx.active_window = Some(*handle);
      handle
    })
  }

  async fn run<F, R>(this: Rc<RefCell<Self>>, f: F) -> anyhow::Result<R>
  where
    F: FnOnce(&mut Self) -> R,
  {
    elements::init(&mut this.borrow_mut());

    let mut events = match EventReader::spawn() {
      Ok(reader) => reader,
      Err(err) => {
        get_terminal().write().restore();
        return Err(err);
      }
    };

    let result = f(&mut this.borrow_mut());
    let redraw = this.borrow().redraw.clone();

    while !this.borrow().quitting.load(atomic::Ordering::Relaxed) {
      if redraw.is_dirty() {
        this.borrow_mut().render_dirty_window();
      }
      if this.borrow().quitting.load(atomic::Ordering::Relaxed) {
        break;
      }

      tokio::select! {
        biased;
        maybe_event = events.rx.recv() => {
          match maybe_event {
            Some(Ok(event)) => {
              if this.borrow().quitting.load(atomic::Ordering::Relaxed) {
                break;
              }
              let (pending, closed) = drain_events(event, &mut events.rx);
              let mut app = this.borrow_mut();
              app.update(|app| {
                for pending_event in pending {
                  app.handle_pending_event(pending_event);
                  if app.quitting.load(atomic::Ordering::Relaxed) {
                    break;
                  }
                }
              });
              if closed {
                break;
              }
            }
            Some(Err(err)) => {
              tracing::error!("terminal event stream error: {:?}", err);
              break;
            }
            None => break,
          }
        }

        () = redraw.notified() => {}
      }
    }

    drop(events);
    get_terminal().write().restore();
    anyhow::Ok(result)
  }

  pub fn spawn<AsyncFn, R>(&self, f: AsyncFn) -> Task<R>
  where
    AsyncFn: 'static + AsyncFnOnce(&mut AsyncApp) -> R,
    R: 'static,
  {
    let mut cx = self.to_async();
    self
      .foreground_executor
      .spawn(async move { f(&mut cx).await })
  }
  pub fn spawn_on_background<Fut>(&self, f: Fut) -> Task<Fut::Output>
  where
    Fut: 'static + Future + Send,
    Fut::Output: 'static + Send,
  {
    self.background_executor.spawn(f)
  }

  pub fn on_action<F, A>(&mut self, listener: F)
  where
    F: 'static + Fn(&A, DispatchPhase, &mut Self),
    A: Action,
  {
    self
      .global_action_listeners
      .entry(TypeId::of::<A>())
      .or_default()
      .push(Rc::new(move |action, phase, cx| {
        if let Some(action) = action.downcast_ref() {
          (listener)(action, phase, cx);
        }
      }));
  }

  fn render_dirty_window(&mut self) {
    let Some(active_window) = self.active_window else {
      _ = self.redraw.take_dirty();
      return;
    };
    if !self.redraw.is_dirty() {
      return;
    }

    _ = active_window.update(self, |_, window, cx| {
      window.flush_focus_events(cx);
    });
    if !self.flushing_effects {
      self.flushing_effects = true;
      self.flush_effects();
      self.flushing_effects = false;
    }
    if self.quitting.load(atomic::Ordering::Relaxed) {
      return;
    }

    _ = active_window.update(self, |_, window, cx| {
      if window.has_pending_focus_events() {
        window.mark_dirty();
      } else if window.is_dirty() {
        window.render(cx);
      }
    });
  }

  fn handle_mouse_input(&mut self, mouse_input: &MouseInput) {
    if let Some(active_window) = self.active_window {
      _ = active_window.update(self, |_, window, cx| {
        window.dispatch_mouse_event(mouse_input, cx);
      });
    }
  }
  fn handle_key_event(&mut self, key_event: term_event::KeyEvent) {
    let Ok(keystroke) = Keystroke::try_from(key_event) else {
      return;
    };

    let key_input = match key_event.kind {
      term_event::KeyEventKind::Press => KeyInput::Down(KeyDownEvent {
        keystroke,
        is_held: false,
      }),
      term_event::KeyEventKind::Repeat => KeyInput::Down(KeyDownEvent {
        keystroke,
        is_held: true,
      }),
      term_event::KeyEventKind::Release => {
        KeyInput::Up(KeyUpEvent { keystroke })
      }
    };

    if let Some(active_window) = self.active_window {
      _ = active_window.update(self, |_, window, cx| {
        window.dispatch_keyboard_event(&key_input, cx);
      });
    }
  }
  fn handle_pending_event(&mut self, event: PendingEvent) {
    match event {
      PendingEvent::Mouse(input) => {
        self.handle_mouse_input(&input);
      }
      PendingEvent::Key(key_event) => {
        self.handle_key_event(key_event);
      }
      PendingEvent::Resize(width, height) => {
        get_terminal().write().resize(width, height);
        if let Some(active_window) = self.active_window {
          _ = active_window.update(self, |_, window, _| {
            window.bounds.width = width;
            window.bounds.height = height;
            window.mark_dirty();
          });
        }
      }
    }
  }

  pub fn set_global<G>(&mut self, global: G)
  where
    G: Global,
  {
    self
      .globals_by_type
      .insert(TypeId::of::<G>(), Box::new(global));
  }

  /// # Panics
  ///
  /// panics if global was not set.
  pub fn global<G>(&self) -> &G
  where
    G: Global,
  {
    self.try_global().unwrap()
  }
  pub fn try_global<G>(&self) -> Option<&G>
  where
    G: Global,
  {
    self
      .globals_by_type
      .get(&TypeId::of::<G>())
      .and_then(|global| global.downcast_ref())
  }

  fn update_window_id<F, R>(
    &mut self,
    window_id: WindowId,
    f: F,
  ) -> anyhow::Result<R>
  where
    F: FnOnce(AnyView, &mut Window, &mut Self) -> R,
  {
    self
      .update(move |cx| {
        let mut window = cx.windows.get_mut(window_id)?.take()?;
        let view = window.root.clone()?;

        let result = f(view, &mut window, cx);
        cx.windows.get_mut(window_id)?.replace(window);

        Some(result)
      })
      .context("no window id found")
  }

  pub fn notify(&mut self, entity_id: EntityId) {
    self.update(|cx| {
      cx.pending_effects.push_back(Effect::Notify { entity_id });
    });
  }

  pub fn observe<E, F>(&mut self, entity: &Entity<E>, mut observer: F)
  where
    E: 'static,
    F: 'static + FnMut(Entity<E>, &mut Self) -> bool,
  {
    let entity = entity.clone();
    self
      .observers
      .entry(entity.id())
      .or_default()
      .push(Box::new(move |cx| observer(entity.clone(), cx)));
  }

  pub(crate) fn begin_render_tracking(
    &self,
    mut buffer: FxHashSet<EntityId>,
  ) -> RenderTrackingGuard {
    buffer.clear();
    let previous = self.rendered_entities.borrow_mut().replace(buffer);
    RenderTrackingGuard {
      slot: self.rendered_entities.clone(),
      previous,
      is_finished: false,
    }
  }

  pub(crate) fn record_rendered_entity(&self, entity_id: EntityId) {
    if let Some(rendered) = self.rendered_entities.borrow_mut().as_mut() {
      rendered.insert(entity_id);
    }
  }

  fn apply_observe(&mut self, entity_id: EntityId) {
    let Some(mut observers) = self.observers.remove(&entity_id) else {
      return;
    };
    observers.retain_mut(|observer| observer(self));
    if !observers.is_empty() {
      let entry = self.observers.entry(entity_id).or_default();
      observers.append(entry);
      *entry = observers;
    }
  }
  pub fn apply_emit(
    &mut self,
    emitter: &EntityId,
    event_ty: TypeId,
    event: &dyn Any,
  ) {
    self
      .event_dispatchers
      .clone()
      .retain(emitter, |(cb_event_ty, cb)| {
        if *cb_event_ty == event_ty {
          (cb)(event, self)
        } else {
          true
        }
      });
  }

  fn update<F, R>(&mut self, f: F) -> R
  where
    F: FnOnce(&mut Self) -> R,
  {
    self.pending_updates += 1;
    let result = f(self);
    self.finish_update();
    result
  }
  fn finish_update(&mut self) {
    if self.pending_updates == 1 && !self.flushing_effects {
      self.flushing_effects = true;
      self.flush_effects();
      self.flushing_effects = false;
    }
    self.pending_updates -= 1;
  }
  fn flush_effects(&mut self) {
    while let Some(effect) = self.pending_effects.pop_front() {
      match effect {
        Effect::Emit {
          emitter,
          event,
          event_ty,
        } => self.apply_emit(&emitter, event_ty, &*event),
        Effect::Notify { entity_id } => {
          self.apply_observe(entity_id);
          for window in self.windows.values().flatten() {
            if window.current_frame.rendered_entities.contains(&entity_id) {
              window.mark_dirty();
            }
          }
        }
      }
    }
  }

  pub fn focus_handle(&self) -> FocusHandle {
    FocusHandle::new(&self.focus_map)
  }
}
impl AppContext for App {
  fn new_entity<F, E>(&mut self, f: F) -> Entity<E>
  where
    E: 'static,
    F: FnOnce(&mut Context<E>) -> E,
  {
    self.update(|cx| {
      let slot = cx.entities.reserve();
      let handle = slot.0.clone();

      let entity = f(&mut Context::new(cx, handle.clone()));
      cx.entities.insert(slot, entity);
      handle
    })
  }

  fn read_entity<E, F, R>(&self, handle: &Entity<E>, f: F) -> R
  where
    E: 'static,
    F: FnOnce(&E, &App) -> R,
  {
    let entity = handle.read(self);
    f(entity, self)
  }
  fn update_entity<E, F, R>(&mut self, handle: &Entity<E>, f: F) -> R
  where
    E: 'static,
    F: FnOnce(&mut E, &mut Context<E>) -> R,
  {
    self.update(|cx| {
      cx.record_rendered_entity(handle.id());
      let mut lease = cx.entities.lease(handle);
      let result = f(&mut lease, &mut Context::new(cx, handle.clone()));
      cx.entities.end_lease(lease);
      result
    })
  }

  fn update_window<F, R>(
    &mut self,
    handle: AnyWindowHandle,
    f: F,
  ) -> anyhow::Result<R>
  where
    F: FnOnce(AnyView, &mut Window, &mut App) -> R,
  {
    self.update_window_id(handle.window_id, f)
  }

  fn read_global<G, F, R>(&self, f: F) -> R
  where
    G: Global,
    F: FnOnce(&G, &App) -> R,
  {
    let global = self.global();
    f(global, self)
  }
}

#[derive(Debug)]
#[derive(derive_more::Deref, derive_more::DerefMut)]
pub struct Context<'a, E> {
  #[deref]
  #[deref_mut]
  app: &'a mut App,
  entity: Entity<E>,
}
impl<'a, E> Context<'a, E> {
  pub(crate) const fn new(app: &'a mut App, entity: Entity<E>) -> Self {
    Self { app, entity }
  }

  #[must_use]
  pub fn entity(&self) -> Entity<E> {
    self.entity.clone()
  }
  #[must_use]
  pub const fn entity_id(&self) -> EntityId {
    self.entity.id()
  }

  pub fn notify(&mut self) {
    self.app.notify(self.entity_id());
  }

  pub fn observe<E2, F>(&mut self, observed: &Entity<E2>, mut observer: F)
  where
    E: 'static,
    E2: 'static,
    F: 'static + FnMut(&mut E, Entity<E2>, &mut Context<E>) -> bool,
  {
    let entity = self.entity.clone();
    self.app.observe(observed, move |observed, cx| {
      entity.update(cx, |this, cx| observer(this, observed, cx))
    });
  }
  pub fn emit<Event>(&mut self, event: Event)
  where
    Event: 'static,
  {
    self.app.pending_effects.push_back(Effect::Emit {
      emitter: self.entity_id(),
      event: Box::new(event),
      event_ty: TypeId::of::<Event>(),
    });
  }

  pub fn on_event<E2, F, Event>(&mut self, entity: &Entity<E2>, on_event: F)
  where
    E: 'static,
    E2: 'static + EventDispatcher<Event>,
    F: 'static + Fn(Entity<E2>, &Event, &mut App) -> bool,
    Event: 'static,
  {
    let entity = entity.clone();
    self.event_dispatchers.insert(
      entity.id(),
      (
        TypeId::of::<Event>(),
        Box::new(move |event, cx| {
          if let Some(event) = event.downcast_ref::<Event>() {
            (on_event)(entity.clone(), event, cx)
          } else {
            false
          }
        }),
      ),
    );
  }

  pub fn on_focus<F>(
    &self,
    focus_handle: &FocusHandle,
    window: &mut Window,
    listener: F,
  ) where
    E: 'static,
    F: 'static + Fn(&mut E, &mut Window, &mut Context<E>) -> bool,
  {
    let entity = self.entity.clone();
    window.on_focus(focus_handle, move |window, cx| {
      entity.update(cx, |this, cx| listener(this, window, cx))
    });
  }
  pub fn on_blur<F>(
    &self,
    focus_handle: &FocusHandle,
    window: &mut Window,
    listener: F,
  ) where
    E: 'static,
    F: 'static + Fn(&mut E, &mut Window, &mut Context<E>) -> bool,
  {
    let entity = self.entity.clone();
    window.on_blur(focus_handle, move |window, cx| {
      entity.update(cx, |this, cx| listener(this, window, cx))
    });
  }

  pub fn spawn<AsyncFn, R>(&self, f: AsyncFn) -> Task<R>
  where
    E: 'static,
    AsyncFn: 'static + AsyncFnOnce(Entity<E>, &mut AsyncApp) -> R,
    R: 'static,
  {
    let this = self.entity.clone();
    self.app.spawn(async move |cx| f(this, cx).await)
  }
}

#[rust_analyzer::prefer_underscore_import]
pub trait AppContext {
  fn new_entity<F, E>(&mut self, f: F) -> Entity<E>
  where
    E: 'static,
    F: FnOnce(&mut Context<E>) -> E;

  fn read_entity<E, F, R>(&self, handle: &Entity<E>, f: F) -> R
  where
    E: 'static,
    F: FnOnce(&E, &App) -> R;
  fn update_entity<E, F, R>(&mut self, handle: &Entity<E>, f: F) -> R
  where
    E: 'static,
    F: FnOnce(&mut E, &mut Context<E>) -> R;

  fn update_window<F, R>(
    &mut self,
    handle: AnyWindowHandle,
    f: F,
  ) -> anyhow::Result<R>
  where
    F: FnOnce(AnyView, &mut Window, &mut App) -> R;

  fn read_global<G, F, R>(&self, f: F) -> R
  where
    G: Global,
    F: FnOnce(&G, &App) -> R;
}

#[derive(Debug)]
pub(crate) struct RenderTrackingGuard {
  slot: Rc<RefCell<Option<FxHashSet<EntityId>>>>,
  previous: Option<FxHashSet<EntityId>>,
  is_finished: bool,
}
impl RenderTrackingGuard {
  pub(crate) fn finish(mut self) -> FxHashSet<EntityId> {
    self.is_finished = true;
    std::mem::replace(&mut *self.slot.borrow_mut(), self.previous.take())
      .unwrap_or_default()
  }
}
impl Drop for RenderTrackingGuard {
  fn drop(&mut self) {
    if !self.is_finished {
      *self.slot.borrow_mut() = self.previous.take();
    }
  }
}

#[derive(Debug)]
#[derive(Clone)]
#[derive(Default)]
pub(crate) struct RedrawSignal {
  inner: Rc<RedrawSignalInner>,
}
impl RedrawSignal {
  #[must_use]
  pub(crate) fn new() -> Self {
    Self::default()
  }

  pub(crate) fn mark_dirty(&self) {
    self.inner.is_dirty.set(true);
    if let Some(waker) = self.inner.waker.take() {
      waker.wake();
    }
  }

  pub(crate) fn take_dirty(&self) -> bool {
    self.inner.is_dirty.replace(false)
  }

  #[must_use]
  pub(crate) fn is_dirty(&self) -> bool {
    self.inner.is_dirty.get()
  }

  pub(crate) const fn notified(&self) -> RedrawNotified<'_> {
    RedrawNotified {
      signal: self,
      is_registered: false,
    }
  }
}

#[derive(Default)]
#[derive(derive_more::Debug)]
struct RedrawSignalInner {
  is_dirty: Cell<bool>,
  #[debug(skip)]
  waker: Cell<Option<Waker>>,
}

#[must_use]
#[derive(Debug)]
pub(crate) struct RedrawNotified<'a> {
  signal: &'a RedrawSignal,
  is_registered: bool,
}
impl Future for RedrawNotified<'_> {
  type Output = ();

  fn poll(
    self: Pin<&mut Self>,
    cx: &mut task::Context<'_>,
  ) -> Poll<Self::Output> {
    let this = self.get_mut();
    if this.signal.is_dirty() {
      if this.is_registered {
        this.signal.inner.waker.set(None);
        this.is_registered = false;
      }
      return Poll::Ready(());
    }

    let waker = match this.signal.inner.waker.take() {
      Some(existing) if existing.will_wake(cx.waker()) => existing,
      _ => cx.waker().clone(),
    };
    this.signal.inner.waker.set(Some(waker));
    this.is_registered = true;
    Poll::Pending
  }
}
impl Drop for RedrawNotified<'_> {
  fn drop(&mut self) {
    if self.is_registered {
      self.signal.inner.waker.set(None);
    }
  }
}

#[derive(Debug)]
enum Effect {
  Emit {
    emitter: EntityId,
    event: Box<dyn Any>,
    event_ty: TypeId,
  },
  Notify {
    entity_id: EntityId,
  },
}

struct EventReader {
  rx: mpsc::Receiver<std::io::Result<term_event::Event>>,
  stop: Arc<AtomicBool>,
}
impl EventReader {
  fn spawn() -> anyhow::Result<Self> {
    let (tx, rx) = mpsc::channel(EVENT_CHANNEL_CAPACITY);
    let stop = Arc::new(AtomicBool::new(false));
    std::thread::Builder::new()
      .name("dene-input".into())
      .spawn({
        let stop = stop.clone();
        move || {
          while !stop.load(atomic::Ordering::Relaxed) {
            match term_event::poll(EVENT_POLL_INTERVAL) {
              Ok(true) => match term_event::read() {
                Ok(event) => {
                  if tx.blocking_send(Ok(event)).is_err() {
                    break;
                  }
                }
                Err(err) => {
                  _ = tx.blocking_send(Err(err));
                  break;
                }
              },
              Ok(false) => {}
              Err(err) => {
                _ = tx.blocking_send(Err(err));
                break;
              }
            }
          }
        }
      })
      .context("failed to spawn terminal input reader thread")?;

    Ok(Self { rx, stop })
  }
}
impl Drop for EventReader {
  fn drop(&mut self) {
    self.stop.store(true, atomic::Ordering::Relaxed);
  }
}

enum PendingEvent {
  Mouse(MouseInput),
  Key(term_event::KeyEvent),
  Resize(u16, u16),
}

fn drain_events(
  first: term_event::Event,
  rx: &mut mpsc::Receiver<std::io::Result<term_event::Event>>,
) -> (SmallVec<[PendingEvent; 16]>, bool) {
  let mut pending = SmallVec::new();
  coalesce_event(&mut pending, first);

  let mut count = 1usize;
  let mut closed = false;
  while count < MAX_EVENTS_PER_FRAME {
    match rx.try_recv() {
      Ok(Ok(event)) => {
        coalesce_event(&mut pending, event);
        count += 1;
      }
      Ok(Err(err)) => {
        tracing::error!("terminal event stream error: {:?}", err);
        closed = true;
        break;
      }
      Err(TryRecvError::Disconnected) => {
        closed = true;
        break;
      }
      Err(TryRecvError::Empty) => break,
    }
  }

  (pending, closed)
}

fn coalesce_event(
  pending: &mut SmallVec<[PendingEvent; 16]>,
  event: term_event::Event,
) {
  match event {
    term_event::Event::Mouse(mouse_event) => {
      let Some(input) = translate_mouse_event(mouse_event) else {
        return;
      };
      if let Some(PendingEvent::Mouse(MouseInput::ScrollWheel(prev))) =
        pending.last_mut()
        && let MouseInput::ScrollWheel(next) = &input
        && prev.axis == next.axis
        && prev.modifiers == next.modifiers
        && prev.pos == next.pos
        && prev.scroll_delta.signum() == next.scroll_delta.signum()
      {
        prev.scroll_delta = prev.scroll_delta.saturating_add(next.scroll_delta);
      } else {
        pending.push(PendingEvent::Mouse(input));
      }
    }
    term_event::Event::Key(key_event) => {
      pending.push(PendingEvent::Key(key_event));
    }
    term_event::Event::Resize(width, height) => {
      if let Some(PendingEvent::Resize(prev_w, prev_h)) = pending.last_mut() {
        *prev_w = width;
        *prev_h = height;
      } else {
        pending.push(PendingEvent::Resize(width, height));
      }
    }
    _ => {}
  }
}

fn translate_mouse_event(
  mouse_event: term_event::MouseEvent,
) -> Option<MouseInput> {
  let pos = Pos {
    x: mouse_event.column,
    y: mouse_event.row,
  };
  let modifiers = mouse_event.modifiers.into();
  let mouse_input = match mouse_event.kind {
    term_event::MouseEventKind::Down(button) => {
      MouseInput::ButtonDown(MouseButtonDownEvent {
        button: button.into(),
        pos,
        modifiers,
      })
    }
    term_event::MouseEventKind::Up(button) => {
      MouseInput::ButtonUp(MouseButtonUpEvent {
        button: button.into(),
        pos,
        modifiers,
      })
    }
    term_event::MouseEventKind::Moved => return None,
    term_event::MouseEventKind::ScrollLeft => {
      MouseInput::ScrollWheel(ScrollWheelEvent {
        pos,
        modifiers,
        scroll_delta: -1,
        axis: Axis::Horizontal,
      })
    }
    term_event::MouseEventKind::ScrollRight => {
      MouseInput::ScrollWheel(ScrollWheelEvent {
        pos,
        modifiers,
        scroll_delta: 1,
        axis: Axis::Horizontal,
      })
    }
    term_event::MouseEventKind::ScrollDown => {
      MouseInput::ScrollWheel(ScrollWheelEvent {
        pos,
        modifiers,
        scroll_delta: 1,
        axis: Axis::Vertical,
      })
    }
    term_event::MouseEventKind::ScrollUp => {
      MouseInput::ScrollWheel(ScrollWheelEvent {
        pos,
        modifiers,
        scroll_delta: -1,
        axis: Axis::Vertical,
      })
    }
    other => {
      tracing::warn!("not support yet event: {:?}", other);
      return None;
    }
  };
  Some(mouse_input)
}
