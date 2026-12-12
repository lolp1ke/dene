// SPDX-License-Identifier: Apache-2.0

use std::{
  any::{Any, TypeId},
  cell::RefCell,
  ops::{Index, IndexMut},
  rc::Rc,
  sync::Arc,
};

use rustc_hash::FxHashMap;
use smallvec::SmallVec;

use crate::{
  Action, App, FocusId, KeyDownEvent, KeyUpEvent, Keybind, Keybinds, Keystroke,
  Window, is_ident_char, remove_whitespace,
};

#[derive(Debug)]
#[derive(Clone, Copy)]
#[derive(PartialEq)]
pub(crate) struct DispatchNodeId(pub(crate) usize);
impl Index<DispatchNodeId> for Vec<DispatchNode> {
  type Output = DispatchNode;
  fn index(&self, index: DispatchNodeId) -> &Self::Output {
    &self[index.0]
  }
}
impl IndexMut<DispatchNodeId> for Vec<DispatchNode> {
  fn index_mut(&mut self, index: DispatchNodeId) -> &mut Self::Output {
    &mut self[index.0]
  }
}

#[derive(derive_more::Debug)]
pub(crate) struct DispatchTree {
  pub(crate) node_stack: Vec<DispatchNodeId>,
  pub(crate) nodes: Vec<DispatchNode>,
  focusable_node_ids: FxHashMap<FocusId, DispatchNodeId>,
  #[debug(skip)]
  keybinds: Rc<RefCell<Keybinds>>,
}
impl DispatchTree {
  pub(crate) fn new(keybinds: Rc<RefCell<Keybinds>>) -> Self {
    Self {
      node_stack: Vec::default(),
      nodes: Vec::default(),
      focusable_node_ids: FxHashMap::default(),
      keybinds,
    }
  }

  pub(crate) fn clear(&mut self) {
    self.node_stack.clear();
    self.nodes.clear();
    self.focusable_node_ids.clear();
  }

  pub(crate) fn dispatch_keystroke(
    &self,
    pending: &[Keystroke],
    keystroke: &Keystroke,
    focused_node_id: DispatchNodeId,
  ) -> DispatchKeystrokeResult {
    let input = pending
      .iter()
      .chain(std::iter::once(keystroke))
      .collect::<SmallVec<[&Keystroke; 2]>>();
    let keybinds = self.keybinds.borrow();
    let (exact, pending_bindings) = keybinds.match_input(input.as_slice());
    let (contexts, boundaries) = self.active_contexts(focused_node_id);

    let mut best: Option<((usize, bool), &Keybind)> = None;
    for binding in exact.into_iter().rev() {
      if !binding.matches_contexts(&contexts) {
        continue;
      }
      let rank = binding_specificity(binding, &contexts, &boundaries);
      if best.is_none_or(|(best_rank, _)| rank > best_rank) {
        best = Some((rank, binding));
      }
    }

    if let Some((_, binding)) = best {
      DispatchKeystrokeResult::Match(binding.action.boxed_clone())
    } else if pending_bindings
      .into_iter()
      .any(|binding| binding.matches_contexts(&contexts))
    {
      DispatchKeystrokeResult::Pending
    } else {
      DispatchKeystrokeResult::Nope
    }
  }
  pub(crate) fn dispatch_path(
    &self,
    target: DispatchNodeId,
  ) -> SmallVec<[DispatchNodeId; 8]> {
    let mut dispatch_path = SmallVec::new();
    let mut current_node_id = Some(target);
    while let Some(node_id) = current_node_id {
      dispatch_path.push(node_id);
      current_node_id = self.nodes.get(node_id.0).and_then(|node| node.parent);
    }
    dispatch_path.reverse();
    dispatch_path
  }

  pub(crate) fn push_node(&mut self) -> DispatchNodeId {
    let parent = self.node_stack.last().copied();
    let node_id = DispatchNodeId(self.nodes.len());
    self.nodes.push(DispatchNode {
      parent,
      ..Default::default()
    });
    self.node_stack.push(node_id);
    node_id
  }
  pub(crate) fn pop_node(&mut self) {
    self.node_stack.pop();
  }
  pub(crate) fn node(&self, node_id: DispatchNodeId) -> &DispatchNode {
    &self.nodes[node_id]
  }

  pub(crate) fn set_active_node(&mut self, node_id: DispatchNodeId) {
    let parent = self.nodes[node_id].parent;
    while self.node_stack.last().copied() != parent
      && !self.node_stack.is_empty()
    {
      self.pop_node();
    }

    assert_eq!(
      self.node_stack.last().copied(),
      parent,
      "dispatch node activated out of tree order"
    );
    self.node_stack.push(node_id);
  }
  pub(crate) fn set_focus_id(&mut self, focus_id: FocusId) {
    let node_id = self
      .node_stack
      .last()
      .copied()
      .expect("dispatch tree has an active node");
    self.nodes[node_id].focus_id = Some(focus_id);
    self.focusable_node_ids.insert(focus_id, node_id);
  }

  pub(crate) fn focusable_node_id(
    &self,
    focus_id: FocusId,
  ) -> Option<DispatchNodeId> {
    self.focusable_node_ids.get(&focus_id).copied()
  }
  pub(crate) fn is_focus_within(
    &self,
    ancestor: FocusId,
    focused: FocusId,
  ) -> bool {
    if ancestor == focused {
      return true;
    }
    let Some(mut node_id) = self.focusable_node_id(focused) else {
      return false;
    };
    while let Some(parent_id) = self.node(node_id).parent {
      if self.node(parent_id).focus_id == Some(ancestor) {
        return true;
      }
      node_id = parent_id;
    }
    false
  }

  pub(crate) fn on_key_down(&mut self, listener: KeyListener<KeyDownEvent>) {
    self.active_node().key_down_listeners.push(listener);
  }
  pub(crate) fn on_key_up(&mut self, listener: KeyListener<KeyUpEvent>) {
    self.active_node().key_up_listeners.push(listener);
  }
  pub(crate) fn on_action(
    &mut self,
    action_ty_id: TypeId,
    listener: ActionListener,
  ) {
    self
      .active_node()
      .action_listeners
      .push((action_ty_id, listener));
  }

  fn active_contexts(
    &self,
    focused_node_id: DispatchNodeId,
  ) -> (SmallVec<[DispatchContextEntry; 4]>, SmallVec<[usize; 4]>) {
    let mut contexts = SmallVec::new();
    let mut boundaries = SmallVec::new();
    for node_id in self.dispatch_path(focused_node_id) {
      if let Some(context) = self.node(node_id).context.as_ref()
        && !context.0.is_empty()
      {
        contexts.extend(context.0.iter().cloned());
        boundaries.push(contexts.len());
      }
    }
    (contexts, boundaries)
  }
  pub(crate) fn set_active_contexts(&mut self, contexts: &[Arc<str>]) {
    let node_id = self
      .active_node_id()
      .expect("dispatch tree has an active node");
    let node_context = self.nodes[node_id].context.get_or_insert_default();

    for src in contexts {
      let Ok(entries) = DispatchContext::try_from(src.as_ref()) else {
        tracing::warn!("`DispatchContext::try_from` failed; {}", src);
        continue;
      };

      for entry in entries.0 {
        match entry.value {
          Some(value) => node_context.set(entry.key, value),
          None => node_context.add(entry.key),
        }
      }
    }
  }

  fn active_node_id(&self) -> Option<DispatchNodeId> {
    self.node_stack.last().copied()
  }
  fn active_node(&mut self) -> &mut DispatchNode {
    let idx = self.active_node_id().unwrap();
    &mut self.nodes[idx]
  }
  pub(crate) fn root_node_id(&self) -> DispatchNodeId {
    debug_assert!(!self.nodes.is_empty());
    DispatchNodeId(0)
  }
}

pub(crate) type KeyListener<E> =
  Rc<dyn Fn(&E, DispatchPhase, &mut Window, &mut App)>;
type ActionListener =
  Rc<dyn Fn(&dyn Any, DispatchPhase, &mut Window, &mut App)>;
#[derive(derive_more::Debug)]
#[derive(Default)]
pub(crate) struct DispatchNode {
  pub(crate) parent: Option<DispatchNodeId>,
  focus_id: Option<FocusId>,
  context: Option<DispatchContext>,

  #[debug(skip)]
  pub(crate) key_down_listeners: Vec<KeyListener<KeyDownEvent>>,
  #[debug(skip)]
  pub(crate) key_up_listeners: Vec<KeyListener<KeyUpEvent>>,
  #[debug(skip)]
  pub(crate) action_listeners: Vec<(TypeId, ActionListener)>,
}

#[derive(Debug)]
#[derive(Clone)]
#[derive(Default)]
pub struct DispatchContext(Vec<DispatchContextEntry>);
impl DispatchContext {
  fn parse(src: &str) -> anyhow::Result<Self> {
    let mut this = Self::default();
    let value = remove_whitespace(src);
    Self::parse_expr(value, &mut this)?;
    Ok(this)
  }
  fn parse_expr(mut src: &str, this: &mut Self) -> anyhow::Result<()> {
    if src.is_empty() {
      return Ok(());
    }

    let key = src
      .chars()
      .take_while(|c| is_ident_char(*c))
      .collect::<String>();
    src = remove_whitespace(&src[key.len()..]);
    if let Some(suffix) = src.strip_prefix('-') {
      src = remove_whitespace(suffix);
      let value = src
        .chars()
        .take_while(|ch| is_ident_char(*ch))
        .collect::<String>();
      src = remove_whitespace(&src[value.len()..]);
      this.set(key, value);
    } else {
      this.add(key);
    }

    Self::parse_expr(src, this)
  }

  fn contains(&self, key: &str) -> bool {
    self.0.iter().any(|entry| entry.key.as_ref() == key)
  }
  fn set<I1, I2>(&mut self, key: I1, value: I2)
  where
    I1: Into<Arc<str>>,
    I2: Into<Arc<str>>,
  {
    let key = key.into();

    if !self.contains(&key) {
      self.0.push(DispatchContextEntry {
        key,
        value: Some(value.into()),
      });
    }
  }
  fn add<I>(&mut self, ident: I)
  where
    I: Into<Arc<str>>,
  {
    let ident = ident.into();

    if !self.contains(&ident) {
      self.0.push(DispatchContextEntry {
        key: ident,
        value: None,
      });
    }
  }
}
impl TryFrom<&'_ str> for DispatchContext {
  type Error = anyhow::Error;

  fn try_from(value: &'_ str) -> Result<Self, Self::Error> {
    Self::parse(value)
  }
}

#[derive(Debug)]
#[derive(Clone)]
pub(crate) struct DispatchContextEntry {
  pub(crate) key: Arc<str>,
  pub(crate) value: Option<Arc<str>>,
}

#[derive(Debug)]
#[derive(Clone, Copy)]
#[derive(PartialEq, Eq)]
pub enum DispatchPhase {
  Capture,
  Bubble,
}

#[derive(Debug)]
pub(crate) enum DispatchKeystrokeResult {
  Match(Box<dyn Action>),
  Pending,
  Nope,
}

fn binding_specificity(
  binding: &Keybind,
  contexts: &[DispatchContextEntry],
  boundaries: &[usize],
) -> (usize, bool) {
  if !binding.has_context() {
    return (0, false);
  }
  for idx in (0..boundaries.len()).rev() {
    let prev_len = idx.checked_sub(1).map_or(0, |prev| boundaries[prev]);
    if !binding.matches_contexts(&contexts[..prev_len]) {
      return (idx + 1, true);
    }
  }
  (0, true)
}
