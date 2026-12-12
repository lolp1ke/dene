// SPDX-License-Identifier: Apache-2.0

use std::{
  collections::BTreeSet,
  ops::Bound,
  sync::{
    Arc,
    atomic::{self, AtomicUsize},
  },
};

use parking_lot::RwLock;
use rustc_hash::FxHashMap;
use slotmap::SlotMap;
use smallvec::SmallVec;

use crate::{App, Window};

slotmap::new_key_type! {
  pub(crate) struct FocusId;
}

pub trait Focusable: 'static {
  fn focus_handle(&self, cx: &App) -> FocusHandle;
}

#[derive(derive_more::Debug)]
pub struct FocusHandle {
  pub(crate) id: FocusId,
  #[debug(skip)]
  pub(crate) focus_map: FocusMap,
}
impl FocusHandle {
  pub(crate) fn new(focus_map: &FocusMap) -> Self {
    let id = focus_map.write().insert(FocusRef {
      rc: AtomicUsize::new(1),
      tab_index: 0,
      tab_stop: false,
    });
    Self {
      id,
      focus_map: focus_map.clone(),
    }
  }

  #[must_use]
  pub fn tab_index(self, tab_index: isize) -> Self {
    if let Some(focus_ref) = self.focus_map.write().get_mut(self.id) {
      focus_ref.tab_index = tab_index;
    }
    self
  }

  #[must_use]
  pub fn tab_stop(self, tab_stop: bool) -> Self {
    if let Some(focus_ref) = self.focus_map.write().get_mut(self.id) {
      focus_ref.tab_stop = tab_stop;
    }
    self
  }

  pub fn focus(&self, window: &mut Window) {
    window.focus(self);
  }

  #[must_use]
  pub fn is_focused(&self, window: &Window) -> bool {
    window.is_focused(self)
  }

  #[must_use]
  pub fn contains_focused(&self, window: &Window) -> bool {
    window.contains_focused(self)
  }

  pub(crate) fn tab_settings(&self) -> (isize, bool) {
    let map = self.focus_map.read();
    let focus_ref = map
      .get(self.id)
      .expect("focus handle slot exists while handle is live");
    (focus_ref.tab_index, focus_ref.tab_stop)
  }
}
impl PartialEq for FocusHandle {
  fn eq(&self, other: &Self) -> bool {
    self.id == other.id
  }
}
impl Eq for FocusHandle {}
impl Clone for FocusHandle {
  fn clone(&self) -> Self {
    self
      .focus_map
      .read()
      .get(self.id)
      .expect("focus handle slot exists while handle is live")
      .rc
      .fetch_add(1, atomic::Ordering::Relaxed);
    Self {
      id: self.id,
      focus_map: self.focus_map.clone(),
    }
  }
}
impl Drop for FocusHandle {
  fn drop(&mut self) {
    let should_remove = {
      let map = self.focus_map.read();
      map
        .get(self.id)
        .expect("focus handle slot exists while handle is live")
        .rc
        .fetch_sub(1, atomic::Ordering::AcqRel)
        == 1
    };
    if should_remove {
      self.focus_map.write().remove(self.id);
    }
  }
}

#[derive(Debug)]
#[derive(Clone)]
#[derive(Default)]
#[derive(derive_more::Deref, derive_more::DerefMut)]
pub(crate) struct FocusMap(Arc<RwLock<SlotMap<FocusId, FocusRef>>>);

#[derive(Debug)]
pub(crate) struct FocusRef {
  pub(crate) rc: AtomicUsize,
  pub(crate) tab_index: isize,
  pub(crate) tab_stop: bool,
}

#[derive(Debug)]
#[derive(Default)]
pub(crate) struct FocusTabStopMap {
  current_path: TabStopPath,
  handles: Vec<FocusHandle>,
  by_id: FxHashMap<FocusId, TabStopNode>,
  order: BTreeSet<TabStopNode>,
}
impl FocusTabStopMap {
  pub(crate) fn start_group(&mut self, tab_index: isize) {
    self.current_path.0.push(tab_index);
  }
  pub(crate) fn end_group(&mut self) {
    self.current_path.0.pop();
  }
  pub(crate) fn insert(
    &mut self,
    focus_handle: &FocusHandle,
    tab_index: isize,
    tab_stop: bool,
  ) {
    if let Some(prev) = self.by_id.remove(&focus_handle.id) {
      self.order.remove(&prev);
    }
    let node_idx = self.handles.len();
    self.handles.push(focus_handle.clone());
    let mut path = self.current_path.clone();
    path.0.push(tab_index);
    let node = TabStopNode {
      path,
      node_idx,
      tab_stop,
    };
    self.by_id.insert(focus_handle.id, node.clone());
    self.order.insert(node);
  }
  pub(crate) fn clear(&mut self) {
    self.current_path.0.clear();
    self.handles.clear();
    self.by_id.clear();
    self.order.clear();
  }

  pub(crate) fn next(
    &self,
    focused_id: Option<&FocusId>,
  ) -> Option<FocusHandle> {
    let Some(focused_id) = focused_id else {
      return self
        .order
        .iter()
        .find(|node| node.tab_stop)
        .map(|node| self.handles[node.node_idx].clone());
    };

    let Some(node) = self.by_id.get(focused_id) else {
      return self.next(None);
    };

    self
      .order
      .range((Bound::Excluded(node), Bound::Unbounded))
      .find(|node| node.tab_stop)
      .map(|node| self.handles[node.node_idx].clone())
      .or_else(|| self.next(None))
  }
  pub(crate) fn prev(
    &self,
    focused_id: Option<&FocusId>,
  ) -> Option<FocusHandle> {
    let Some(focused_id) = focused_id else {
      return self
        .order
        .iter()
        .rev()
        .find(|node| node.tab_stop)
        .map(|node| self.handles[node.node_idx].clone());
    };

    let Some(node) = self.by_id.get(focused_id) else {
      return self.prev(None);
    };

    self
      .order
      .range(..node)
      .rev()
      .find(|node| node.tab_stop)
      .map(|node| self.handles[node.node_idx].clone())
      .or_else(|| self.prev(None))
  }
}

#[derive(Debug)]
#[derive(Clone)]
#[derive(PartialEq, Eq, PartialOrd, Ord)]
#[derive(Default)]
struct TabStopPath(SmallVec<[isize; 8]>);

#[derive(Debug)]
#[derive(Clone)]
struct TabStopNode {
  path: TabStopPath,
  node_idx: usize,
  tab_stop: bool,
}
impl PartialEq for TabStopNode {
  fn eq(&self, other: &Self) -> bool {
    self.path == other.path && self.node_idx == other.node_idx
  }
}
impl Eq for TabStopNode {}
impl PartialOrd for TabStopNode {
  fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
    Some(self.cmp(other))
  }
}
impl Ord for TabStopNode {
  fn cmp(&self, other: &Self) -> std::cmp::Ordering {
    self
      .path
      .cmp(&other.path)
      .then(self.node_idx.cmp(&other.node_idx))
  }
}
