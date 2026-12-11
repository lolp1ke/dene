// SPDX-License-Identifier: Apache-2.0

use std::{
  any::{Any, TypeId},
  cell::RefCell,
  collections::{HashMap, VecDeque},
  fmt::Write as _,
  rc::{self, Rc},
  sync::{
    Arc,
    atomic::{self, AtomicBool},
  },
  time::Duration,
};

use anyhow::Context as _;
use crossterm::event as term_event;
use parking_lot::RwLock;
use rustc_hash::FxHashMap;
use slotmap::SlotMap;
use smallvec::{SmallVec, smallvec};
use tokio::{
  runtime::Handle,
  sync::mpsc::{self, error::TryRecvError},
};

use crate::{
  Action, ActionRegistry, AnyView, AnyWindowHandle, Axis, BackgroundExecutor,
  DeneInput, DispatchPhase, Entity, EntityId, EntityMap, EventDispatcher,
  EventDispatcherSet, FocusHandle, FocusMap, FocusNext, FocusPrev,
  ForegroundExecutor, Global, KeyDownEvent, KeyUpEvent, Keybind, Keybinds,
  Keystroke, MouseButtonDownEvent, MouseButtonUpEvent, Pos, Quit, Render,
  ScrollWheelEvent, TERMINAL, Task, Terminal, Window, WindowHandle, WindowId,
  WindowOptions, elements, get_terminal,
};

mod async_app;
pub use self::async_app::*;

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
  /// check [`try_run`](Self::try_run) for panics.
  pub fn run<F, R>(self, f: F) -> R
  where
    F: FnOnce(&mut App) -> R,
  {
    self.try_run(f).unwrap()
  }

  /// # Errors
  ///
  /// errors when ran outside `tokio` runtime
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
  pub(crate) propagate_event: bool,
  pub(crate) prevent_default: bool,

  pub(crate) entities: EntityMap,

  pending_updates: u32,
  pending_effects: VecDeque<Effect>,
  flushing_effects: bool,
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

    let mut keybinds = Keybinds(Vec::new());
    keybinds.extend([
      Keybind {
        action: Box::new(Quit),
        keystrokes: smallvec![
          Keystroke::parse("ctrl-;").unwrap(),
          Keystroke::parse("ctrl-q").unwrap()
        ],
        key_context: None,
      },
      Keybind {
        action: Box::new(FocusNext),
        keystrokes: smallvec![Keystroke::parse("tab").unwrap()],
        key_context: None,
      },
      Keybind {
        action: Box::new(FocusPrev),
        keystrokes: smallvec![Keystroke::parse("shift-tab").unwrap()],
        key_context: None,
      },
    ]);

    Rc::new_cyclic(|this| {
      RefCell::new(Self {
        this: this.clone(),
        quitting: AtomicBool::new(false),
        foreground_executor: ForegroundExecutor::new(),
        background_executor: BackgroundExecutor::new(dispatcher),
        actions: Rc::default(),
        keybinds: Rc::new(RefCell::new(keybinds)),
        globals_by_type: HashMap::default(),
        focus_map: FocusMap::default(),
        active_window: None,
        windows: SlotMap::default(),
        global_action_listeners: HashMap::default(),
        event_dispatchers: EventDispatcherSet::default(),
        propagate_event: true,
        prevent_default: false,
        entities: EntityMap::default(),
        pending_updates: 0,
        pending_effects: VecDeque::default(),
        flushing_effects: false,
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
      window.render(cx);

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
    let result = f(&mut this.borrow_mut());
    elements::init(&mut this.borrow_mut());

    this.borrow_mut().on_action(|_: &Quit, _, cx| {
      cx.quitting.store(true, atomic::Ordering::Relaxed);
    });

    let mut events = match EventReader::spawn() {
      Ok(reader) => reader,
      Err(err) => {
        get_terminal().write().restore();
        return Err(err);
      }
    };

    while !this.borrow().quitting.load(atomic::Ordering::Relaxed) {
      match events.rx.recv().await {
        Some(Ok(event)) => {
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

  fn on_action<F, A>(&mut self, listener: F)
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
    if let Some(active_window) = self.active_window {
      let is_dirty = self
        .windows
        .get(active_window.window_id)
        .and_then(|slot| slot.as_deref())
        .is_some_and(|window| window.dirty);
      if !is_dirty {
        return;
      }
      _ = active_window.update(self, |_, window, cx| {
        if window.dirty {
          window.render(cx);
        }
      });
    }
  }

  fn handle_mouse_input(&mut self, pos: Pos, dene_input: &DeneInput) {
    if let Some(active_window) = self.active_window
      && let Some(mouse_event) = dene_input.mouse_event()
    {
      let needs_fresh_frame = matches!(
        dene_input,
        DeneInput::MouseButtonDown(_) | DeneInput::MouseButtonUp(_)
      );
      _ = active_window.update(self, |_, window, cx| {
        if needs_fresh_frame && window.dirty {
          window.render(cx);
        }
        window.mouse_position = pos;
        window.dispatch_mouse_event(mouse_event, cx);
      });
    }
  }
  fn handle_key_event(&mut self, key_event: term_event::KeyEvent) {
    use term_event::KeyModifiers;

    let mut keystroke = String::new();

    if matches!(
      key_event.code,
      term_event::KeyCode::Char('\0') | term_event::KeyCode::Null
    ) {
      return;
    }

    if key_event.modifiers.contains(KeyModifiers::SHIFT) {
      keystroke.push_str("shift-");
    }
    if key_event.modifiers.contains(KeyModifiers::CONTROL) {
      keystroke.push_str("ctrl-");
    }
    if key_event.modifiers.contains(KeyModifiers::ALT) {
      keystroke.push_str("alt-");
    }
    if key_event.modifiers.intersects(
      KeyModifiers::SUPER | KeyModifiers::HYPER | KeyModifiers::META,
    ) {
      keystroke.push_str("meta-");
    }

    match key_event.code {
      term_event::KeyCode::Backspace | term_event::KeyCode::Delete => {
        keystroke.push_str("delete");
      }
      term_event::KeyCode::Enter => keystroke.push_str("return"),
      term_event::KeyCode::Left => keystroke.push_str("left"),
      term_event::KeyCode::Right => keystroke.push_str("right"),
      term_event::KeyCode::Up => keystroke.push_str("up"),
      term_event::KeyCode::Down => keystroke.push_str("down"),
      term_event::KeyCode::Tab | term_event::KeyCode::BackTab => {
        keystroke.push_str("tab");
      }

      term_event::KeyCode::F(f) => {
        if let Err(err) = write!(keystroke, "f{}", f) {
          tracing::error!("keystroke `f` key write failed: {:?}", err);
        }
      }
      term_event::KeyCode::Char(ch) => {
        keystroke.push(ch);
      }
      code if !key_event.modifiers.intersects(KeyModifiers::all()) => {
        keystroke.push_str(code.to_string().to_ascii_lowercase().as_str());
      }
      _ => {
        if let Some(ch) = key_event.code.as_char() {
          keystroke.push(ch);
        }

        if !key_event.modifiers.is_empty() {
          return;
        }
      }
    }

    if let Ok(keystroke) = Keystroke::parse(&keystroke) {
      let dene_input = match key_event.kind {
        term_event::KeyEventKind::Press => DeneInput::KeyDown(KeyDownEvent {
          keystroke,
          is_held: false,
        }),
        term_event::KeyEventKind::Repeat => DeneInput::KeyDown(KeyDownEvent {
          keystroke,
          is_held: true,
        }),
        term_event::KeyEventKind::Release => {
          DeneInput::KeyUp(KeyUpEvent { keystroke })
        }
      };

      if let Some(active_window) = self.active_window
        && let Some(keyboard_event) = dene_input.keyboard_event()
      {
        _ = active_window.update(self, |_, window, cx| {
          window.dispatch_keyboard_event(keyboard_event, cx);
        });
      }
    }
  }
  fn handle_pending_event(&mut self, event: PendingEvent) {
    match event {
      PendingEvent::Mouse { pos, input } => {
        self.handle_mouse_input(pos, &input);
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
            window.dirty = true;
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
      if !self.quitting.load(atomic::Ordering::Relaxed) {
        self.render_dirty_window();
      }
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
        Effect::Notify { .. } => {
          if let Some(active_window) = self.active_window
            && let Some(Some(window)) =
              self.windows.get_mut(active_window.window_id)
          {
            window.dirty = true;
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
    let entity = self.entities.read(handle);
    f(entity, self)
  }
  fn update_entity<E, F, R>(&mut self, handle: &Entity<E>, f: F) -> R
  where
    E: 'static,
    F: FnOnce(&mut E, &mut Context<E>) -> R,
  {
    self.update(|cx| {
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
  Mouse { pos: Pos, input: DeneInput },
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
      let Some((pos, input)) = translate_mouse_event(mouse_event) else {
        return;
      };
      match (pending.last_mut(), &input) {
        (
          Some(PendingEvent::Mouse {
            pos: prev_pos,
            input: DeneInput::MouseMove(prev_move),
          }),
          DeneInput::MouseMove(_),
        ) => {
          *prev_pos = pos;
          *prev_move = pos;
        }
        (
          Some(PendingEvent::Mouse {
            input: DeneInput::ScrollWheel(prev),
            ..
          }),
          DeneInput::ScrollWheel(next),
        ) if prev.axis == next.axis
          && prev.modifiers == next.modifiers
          && prev.pos == next.pos
          && prev.scroll_delta.signum() == next.scroll_delta.signum() =>
        {
          prev.scroll_delta =
            prev.scroll_delta.saturating_add(next.scroll_delta);
        }
        _ => pending.push(PendingEvent::Mouse { pos, input }),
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
) -> Option<(Pos, DeneInput)> {
  let pos = Pos {
    x: mouse_event.column,
    y: mouse_event.row,
  };
  let modifiers = mouse_event.modifiers.into();
  let dene_input = match mouse_event.kind {
    term_event::MouseEventKind::Down(button) => {
      DeneInput::MouseButtonDown(MouseButtonDownEvent {
        button: button.into(),
        pos,
        modifiers,
      })
    }
    term_event::MouseEventKind::Up(button) => {
      DeneInput::MouseButtonUp(MouseButtonUpEvent {
        button: button.into(),
        pos,
        modifiers,
      })
    }
    term_event::MouseEventKind::Moved => DeneInput::MouseMove(pos),
    term_event::MouseEventKind::ScrollLeft => {
      DeneInput::ScrollWheel(ScrollWheelEvent {
        pos,
        modifiers,
        scroll_delta: -1,
        axis: Axis::Horizontal,
      })
    }
    term_event::MouseEventKind::ScrollRight => {
      DeneInput::ScrollWheel(ScrollWheelEvent {
        pos,
        modifiers,
        scroll_delta: 1,
        axis: Axis::Horizontal,
      })
    }
    term_event::MouseEventKind::ScrollDown => {
      DeneInput::ScrollWheel(ScrollWheelEvent {
        pos,
        modifiers,
        scroll_delta: 1,
        axis: Axis::Vertical,
      })
    }
    term_event::MouseEventKind::ScrollUp => {
      DeneInput::ScrollWheel(ScrollWheelEvent {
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
  Some((pos, dene_input))
}
