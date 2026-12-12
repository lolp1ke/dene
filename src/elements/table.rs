// SPDX-License-Identifier: Apache-2.0

use std::{ops::Range, sync::Arc};

use smallvec::SmallVec;

use crate::{
  AnyElement, App, Axis, Color, Context, Div, Element, ElementExt as _, Empty,
  Entity, EventDispatcher, FocusHandle, Focusable, IndexPath,
  InteractiveElement as _, IntoElement, Keybind, Keystroke, Modifiers,
  ParentElement as _, Rect, ScrollAlignment, ScrollHandle, StyleRefinement,
  StyleableElement, TextAlign, UniformListScrollHandle, Window, actions, div,
  get_terminal, str_width, uniform_list,
};

const DEFAULT_COLUMN_WIDTH: u16 = 16;
const FLEX_EPSILON: f64 = 1e-9;
const HORIZONTAL_SCROLL_STEP: i32 = 3;
const KEY_CONTEXT: &str = "table";

actions! {
  "table",
  [
    Left,
    Right,
    Up,
    Down,
    Cancel,
    Submit,
  ]
}

#[derive(Debug)]
pub struct Table<A>
where
  A: TableAdapter,
{
  state: Entity<TableState<A>>,
  style: StyleRefinement,
}
impl<A> Table<A>
where
  A: TableAdapter,
{
  #[must_use]
  pub fn new(state: &Entity<TableState<A>>) -> Self {
    Self {
      state: state.clone(),
      style: StyleRefinement::default(),
    }
  }
}
impl<A> StyleableElement for Table<A>
where
  A: TableAdapter,
{
  fn style(&mut self) -> &mut StyleRefinement {
    &mut self.style
  }
}

#[doc(hidden)]
pub struct TableLayoutState {
  node_id: taffy::NodeId,
  base: Div,
  base_layout: <Div as Element>::RequestLayoutState,
  is_loading: bool,
}

#[doc(hidden)]
pub struct TablePreRenderState {
  base_pre_render: <Div as Element>::PreRenderState,
  viewport: Rect,
  content: Option<AnyElement>,
}

impl<A> Element for Table<A>
where
  A: 'static + TableAdapter,
{
  type RequestLayoutState = TableLayoutState;
  type PreRenderState = TablePreRenderState;

  fn request_layout(
    &mut self,
    window: &mut Window,
    cx: &mut App,
  ) -> (taffy::NodeId, Self::RequestLayoutState) {
    let state = self.state.read(cx);
    let focus_handle = state.focus_handle.clone();
    let horizontal_scroll = state.horizontal_scroll_handle.clone();
    let is_loading = state.adapter.loading(cx);

    let mut base = div()
      .key_context(KEY_CONTEXT)
      .tab_stop(true)
      .track_focus(&focus_handle)
      .size_full()
      .min_h(0.)
      .flex()
      .flex_col()
      .overflow_hidden()
      .refine_style(&self.style)
      .when(!is_loading, |this| {
        this
          .on_scroll_wheel(move |event, window, cx| {
            let is_horizontal = event.axis == Axis::Horizontal
              || (event.axis == Axis::Vertical
                && event.modifiers.contains(Modifiers::SHIFT));
            if is_horizontal
              && scroll_horizontal(&horizontal_scroll, event.scroll_delta)
            {
              window.mark_dirty();
              cx.propagate_event = false;
            }
          })
          .on_action(window.listener(&self.state, TableState::move_left))
          .on_action(window.listener(&self.state, TableState::move_right))
          .on_action(window.listener(&self.state, TableState::move_up))
          .on_action(window.listener(&self.state, TableState::move_down))
          .on_action(window.listener(&self.state, TableState::cancel))
          .on_action(window.listener(&self.state, TableState::submit))
      });

    let (node_id, base_layout) = base.request_layout(window, cx);
    (
      node_id,
      TableLayoutState {
        node_id,
        base,
        base_layout,
        is_loading,
      },
    )
  }

  fn pre_render(
    &mut self,
    bounds: Rect,
    request_layout: &mut Self::RequestLayoutState,
    window: &mut Window,
    cx: &mut App,
  ) -> Self::PreRenderState {
    let base_pre_render = request_layout.base.pre_render(
      bounds,
      &mut request_layout.base_layout,
      window,
      cx,
    );
    let viewport = window.layout_engine.content_box(request_layout.node_id);
    if matches!(
      request_layout.base_layout.style.display,
      taffy::Display::None
    ) || viewport.width == 0
      || viewport.height == 0
    {
      self
        .state
        .read(cx)
        .horizontal_scroll_handle
        .0
        .borrow_mut()
        .bounds
        .width = 0;
      return TablePreRenderState {
        base_pre_render,
        viewport,
        content: None,
      };
    }

    let mut content = self.state.update(cx, |state, cx| {
      if request_layout.is_loading {
        return div()
          .size_full()
          .child(state.adapter.render_loading(window, cx))
          .into_any_element();
      }

      state.prepare_columns(viewport.width, cx);
      let rows_count = state.adapter.rows_count(cx);
      state.reconcile_selection(rows_count, cx);

      let scrollable_viewport_width =
        state.columns.scrollable_viewport_width(viewport.width);
      state.sync_horizontal_scroll(scrollable_viewport_width);

      let header = state.render_header_row(window, cx);
      let body = state.render_body(rows_count, window, cx);

      div()
        .size_full()
        .min_h(0.)
        .flex()
        .flex_col()
        .overflow_hidden()
        .child(header)
        .child(body)
        .into_any_element()
    });

    let content_node = content.request_layout(window, cx);
    let available = taffy::Size {
      width: taffy::AvailableSpace::Definite(f32::from(viewport.width)),
      height: taffy::AvailableSpace::Definite(f32::from(viewport.height)),
    };
    window.layout_engine.compute(content_node, available);
    content.pre_render(window, cx);

    TablePreRenderState {
      base_pre_render,
      viewport,
      content: Some(content),
    }
  }

  fn render(
    &mut self,
    bounds: Rect,
    request_layout: &mut Self::RequestLayoutState,
    pre_render: &mut Self::PreRenderState,
    window: &mut Window,
    cx: &mut App,
  ) {
    request_layout.base.render(
      bounds,
      &mut request_layout.base_layout,
      &mut pre_render.base_pre_render,
      window,
      cx,
    );
    if matches!(
      request_layout.base_layout.style.display,
      taffy::Display::None
    ) {
      return;
    }
    let Some(content) = pre_render.content.as_mut() else {
      return;
    };

    let viewport = Rect {
      x: bounds.x.saturating_add(pre_render.viewport.x),
      y: bounds.y.saturating_add(pre_render.viewport.y),
      ..pre_render.viewport
    };
    let has_fg = request_layout.base_layout.style.foreground.is_some();
    let old_offset = {
      let mut terminal = get_terminal().write();
      if let Some(fg) = request_layout.base_layout.style.foreground {
        terminal.push_fg(Color::Rgb(fg));
      }
      terminal.push_clip(viewport);
      let old_offset = terminal.draw_offset;
      terminal.draw_offset = (
        old_offset.0 + i64::from(viewport.x),
        old_offset.1 + i64::from(viewport.y),
      );
      old_offset
    };

    content.render(window, cx);

    let mut terminal = get_terminal().write();
    terminal.draw_offset = old_offset;
    terminal.clip_rect_stack.pop();
    if has_fg {
      terminal.pop_fg();
    }
  }
}
impl<A> IntoElement for Table<A>
where
  A: 'static + TableAdapter,
{
  type Element = Self;

  fn into_element(self) -> Self::Element {
    self
  }
}

#[expect(unused_variables, reason = "default trait methods")]
pub trait TableAdapter: Sized {
  fn columns_count(&self, cx: &App) -> usize;
  fn rows_count(&self, cx: &App) -> usize;

  fn column(&self, col_idx: usize, cx: &App) -> Column;

  fn confirm(
    &mut self,
    idx: IndexPath,
    window: &mut Window,
    cx: &mut Context<TableState<Self>>,
  ) {
  }
  fn cancel(
    &mut self,
    window: &mut Window,
    cx: &mut Context<TableState<Self>>,
  ) {
  }

  fn loading(&self, cx: &App) -> bool {
    false
  }
  fn render_loading(
    &mut self,
    window: &mut Window,
    cx: &mut Context<TableState<Self>>,
  ) -> impl IntoElement {
    Empty
  }

  fn render_empty(
    &mut self,
    window: &mut Window,
    cx: &mut Context<TableState<Self>>,
  ) -> impl IntoElement {
    Empty
  }

  fn render_th(
    &mut self,
    col_idx: usize,
    header_state: TableHeaderState,
    window: &mut Window,
    cx: &mut Context<TableState<Self>>,
  ) -> impl IntoElement {
    self.column(col_idx, cx).name
  }
  fn render_td(
    &mut self,
    row_idx: usize,
    col_idx: usize,
    cell_state: TableCellState,
    window: &mut Window,
    cx: &mut Context<TableState<Self>>,
  ) -> impl IntoElement;
}

#[derive(Debug)]
#[derive(Clone, Copy)]
#[derive(PartialEq, Eq)]
#[derive(Default)]
pub struct TableHeaderState {
  pub is_selected: bool,
  pub has_selected_cell: bool,
  pub is_confirmed: bool,
}

#[expect(
  clippy::struct_excessive_bools,
  reason = "independent cell selection and confirmation flags"
)]
#[derive(Debug)]
#[derive(Clone, Copy)]
#[derive(PartialEq, Eq)]
#[derive(Default)]
pub struct TableCellState {
  pub is_selected: bool,
  pub is_row_selected: bool,
  pub is_column_selected: bool,
  pub is_confirmed: bool,
}

#[derive(Debug)]
#[derive(Clone, Copy)]
#[derive(PartialEq, Eq)]
pub enum TableSelection {
  Row(usize),
  Column(usize),
  Cell { row: usize, col: usize },
}
impl TableSelection {
  #[must_use]
  pub const fn to_index_path(self) -> IndexPath {
    match self {
      Self::Row(row) => IndexPath {
        section: 0,
        row,
        col: 0,
      },
      Self::Column(col) => IndexPath {
        section: 0,
        row: 0,
        col,
      },
      Self::Cell { row, col } => IndexPath {
        section: 0,
        row,
        col,
      },
    }
  }
}

#[derive(Debug)]
#[derive(Clone, Copy)]
#[derive(PartialEq, Eq)]
pub enum TableEvent {
  SelectedRow(usize),
  SelectedColumn(usize),
  SelectedCell(usize, usize),
  Submit(IndexPath),
  ClearSelection,
}

#[derive(Debug)]
pub struct TableState<A>
where
  A: TableAdapter,
{
  focus_handle: FocusHandle,
  vertical_scroll_handle: UniformListScrollHandle,
  horizontal_scroll_handle: ScrollHandle,
  adapter: A,
  columns: PreparedColumns,

  selection: Option<TableSelection>,
  confirmed: Option<TableSelection>,
  selection_mode: SelectionMode,
  pending_scroll_col: Option<usize>,
}
impl<A> TableState<A>
where
  A: TableAdapter,
{
  pub fn new(adapter: A, _: &mut Window, cx: &mut Context<Self>) -> Self {
    Self {
      focus_handle: cx.focus_handle(),
      vertical_scroll_handle: UniformListScrollHandle::new(),
      horizontal_scroll_handle: ScrollHandle::new([
        taffy::Overflow::Scroll,
        taffy::Overflow::Hidden,
      ]),
      adapter,
      columns: PreparedColumns::default(),

      selection: None,
      confirmed: None,
      selection_mode: SelectionMode::Row,
      pending_scroll_col: None,
    }
  }

  #[must_use]
  pub const fn with_selection_mode(
    mut self,
    selection_mode: SelectionMode,
  ) -> Self {
    self.selection_mode = selection_mode;
    self
  }

  pub fn adapter(&self) -> &A {
    &self.adapter
  }
  pub fn adapter_mut(&mut self) -> &mut A {
    &mut self.adapter
  }

  #[must_use]
  pub const fn selection(&self) -> Option<TableSelection> {
    self.selection
  }
  #[must_use]
  pub const fn selected_idx(&self) -> Option<IndexPath> {
    match self.selection {
      Some(selection) => Some(selection.to_index_path()),
      None => None,
    }
  }
  #[must_use]
  pub const fn confirmed(&self) -> Option<TableSelection> {
    self.confirmed
  }
  #[must_use]
  pub const fn confirmed_idx(&self) -> Option<IndexPath> {
    match self.confirmed {
      Some(selection) => Some(selection.to_index_path()),
      None => None,
    }
  }
  #[must_use]
  pub const fn selected_row(&self) -> Option<usize> {
    match self.selection {
      Some(TableSelection::Row(row) | TableSelection::Cell { row, .. }) => {
        Some(row)
      }
      Some(TableSelection::Column(_)) | None => None,
    }
  }
  #[must_use]
  pub const fn selected_column(&self) -> Option<usize> {
    match self.selection {
      Some(TableSelection::Column(col) | TableSelection::Cell { col, .. }) => {
        Some(col)
      }
      Some(TableSelection::Row(_)) | None => None,
    }
  }
  #[must_use]
  pub const fn selected_cell(&self) -> Option<(usize, usize)> {
    match self.selection {
      Some(TableSelection::Cell { row, col }) => Some((row, col)),
      Some(TableSelection::Row(_) | TableSelection::Column(_)) | None => None,
    }
  }
  #[must_use]
  pub const fn selection_mode(&self) -> SelectionMode {
    self.selection_mode
  }

  #[must_use]
  pub fn visible_rows(&self) -> Range<usize> {
    self.vertical_scroll_handle.visible_range()
  }
  #[must_use]
  pub fn visible_columns(&self) -> Range<usize> {
    let inner = self.horizontal_scroll_handle.0.borrow();
    visible_scrollable_columns(
      &self.columns,
      inner.offset.borrow().x,
      inner.bounds.width,
    )
  }
}
impl<A> TableState<A>
where
  A: 'static + TableAdapter,
{
  pub fn set_selection_mode(
    &mut self,
    selection_mode: SelectionMode,
    cx: &mut Context<Self>,
  ) {
    if self.selection_mode == selection_mode {
      return;
    }
    self.selection_mode = selection_mode;
    self.pending_scroll_col = None;
    self.confirmed = None;
    if self.selection.take().is_some() {
      cx.emit(TableEvent::ClearSelection);
    }
    cx.notify();
  }

  pub fn clear_selection(&mut self, cx: &mut Context<Self>) {
    self.pending_scroll_col = None;
    if self.selection.is_none() {
      if self.confirmed.take().is_some() {
        cx.notify();
      }
      return;
    }
    self.selection = None;
    cx.emit(TableEvent::ClearSelection);
    cx.notify();
  }

  pub fn set_selected_row(
    &mut self,
    row: Option<usize>,
    cx: &mut Context<Self>,
  ) {
    if self.selection_mode != SelectionMode::Row {
      return;
    }
    let Some(row) = row else {
      self.clear_selection(cx);
      return;
    };
    if row >= self.adapter.rows_count(cx)
      || self.selection == Some(TableSelection::Row(row))
    {
      return;
    }

    self.selection = Some(TableSelection::Row(row));
    self.pending_scroll_col = None;
    self
      .vertical_scroll_handle
      .scroll_to_item(row, ScrollAlignment::Nearest);
    cx.emit(TableEvent::SelectedRow(row));
    cx.notify();
  }

  pub fn set_selected_column(
    &mut self,
    col: Option<usize>,
    cx: &mut Context<Self>,
  ) {
    if self.selection_mode != SelectionMode::Column {
      return;
    }
    let Some(col) = col else {
      self.clear_selection(cx);
      return;
    };
    if !self.is_selectable_column(col, cx)
      || self.selection == Some(TableSelection::Column(col))
    {
      return;
    }

    self.selection = Some(TableSelection::Column(col));
    self.pending_scroll_col = Some(col);
    cx.emit(TableEvent::SelectedColumn(col));
    cx.notify();
  }

  pub fn set_selected_cell(
    &mut self,
    cell: Option<(usize, usize)>,
    cx: &mut Context<Self>,
  ) {
    if self.selection_mode != SelectionMode::Cell {
      return;
    }
    let Some((row, col)) = cell else {
      self.clear_selection(cx);
      return;
    };
    if row >= self.adapter.rows_count(cx)
      || !self.is_selectable_column(col, cx)
      || self.selection == Some(TableSelection::Cell { row, col })
    {
      return;
    }

    self.selection = Some(TableSelection::Cell { row, col });
    self
      .vertical_scroll_handle
      .scroll_to_item(row, ScrollAlignment::Nearest);
    self.pending_scroll_col = Some(col);
    cx.emit(TableEvent::SelectedCell(row, col));
    cx.notify();
  }

  fn is_selectable_column(&self, col_idx: usize, cx: &App) -> bool {
    col_idx < self.adapter.columns_count(cx)
      && self.adapter.column(col_idx, cx).selectable
  }

  fn selectable_columns_in_visual_order(
    &self,
    cx: &App,
  ) -> SmallVec<[usize; 16]> {
    let cols_count = self.adapter.columns_count(cx);
    if cols_count == 0 {
      return SmallVec::new();
    }

    let mut left_fixed = SmallVec::<[usize; 4]>::new();
    let mut scrollable = SmallVec::<[usize; 16]>::new();
    let mut right_fixed = SmallVec::<[usize; 4]>::new();

    for col_idx in 0..cols_count {
      let col = self.adapter.column(col_idx, cx);
      if !col.selectable {
        continue;
      }
      match col.fixed {
        Some(ColumnFixed::Left) => left_fixed.push(col_idx),
        Some(ColumnFixed::Right) => right_fixed.push(col_idx),
        None => scrollable.push(col_idx),
      }
    }

    left_fixed
      .into_iter()
      .chain(scrollable)
      .chain(right_fixed)
      .collect()
  }

  fn active_or_first_selectable_column(&self, cx: &App) -> Option<usize> {
    if let Some(col) = self.selected_column()
      && self.is_selectable_column(col, cx)
    {
      return Some(col);
    }
    self.selectable_columns_in_visual_order(cx).first().copied()
  }

  fn prepare_columns(&mut self, table_width: u16, cx: &App) {
    let cols_count = self.adapter.columns_count(cx);
    self.columns.clear();
    self.columns.columns.reserve(cols_count);
    self.columns.widths.reserve(cols_count);

    for col_idx in 0..cols_count {
      let col = self.adapter.column(col_idx, cx);
      match col.fixed {
        Some(ColumnFixed::Left) => self.columns.left_fixed.push(col_idx),
        Some(ColumnFixed::Right) => self.columns.right_fixed.push(col_idx),
        None => self.columns.scrollable.push(col_idx),
      }
      self.columns.columns.push(col);
    }

    resolve_column_widths(
      &self.columns.columns,
      table_width,
      &mut self.columns.widths,
    );

    self.columns.left_fixed_width =
      self.columns.left_fixed.iter().fold(0u16, |acc, &col_idx| {
        acc.saturating_add(self.columns.widths[col_idx])
      });
    self.columns.right_fixed_width =
      self.columns.right_fixed.iter().fold(0u16, |acc, &col_idx| {
        acc.saturating_add(self.columns.widths[col_idx])
      });

    self
      .columns
      .scrollable_offsets
      .reserve(self.columns.scrollable.len());
    for &col_idx in &self.columns.scrollable {
      self
        .columns
        .scrollable_offsets
        .push(self.columns.scrollable_width);
      self.columns.scrollable_width = self
        .columns
        .scrollable_width
        .saturating_add(self.columns.widths[col_idx]);
    }
  }

  fn is_valid_selection(
    &self,
    selection: TableSelection,
    rows_count: usize,
  ) -> bool {
    match selection {
      TableSelection::Row(row) => {
        self.selection_mode == SelectionMode::Row && row < rows_count
      }
      TableSelection::Column(col) => {
        self.selection_mode == SelectionMode::Column
          && self.columns.is_selectable(col)
      }
      TableSelection::Cell { row, col } => {
        self.selection_mode == SelectionMode::Cell
          && row < rows_count
          && self.columns.is_selectable(col)
      }
    }
  }

  fn is_valid_selection_live(
    &self,
    selection: TableSelection,
    cx: &App,
  ) -> bool {
    match selection {
      TableSelection::Row(row) => {
        self.selection_mode == SelectionMode::Row
          && row < self.adapter.rows_count(cx)
      }
      TableSelection::Column(col) => {
        self.selection_mode == SelectionMode::Column
          && self.is_selectable_column(col, cx)
      }
      TableSelection::Cell { row, col } => {
        self.selection_mode == SelectionMode::Cell
          && row < self.adapter.rows_count(cx)
          && self.is_selectable_column(col, cx)
      }
    }
  }

  fn reconcile_selection(&mut self, rows_count: usize, cx: &mut Context<Self>) {
    if let Some(selection) = self.selection
      && !self.is_valid_selection(selection, rows_count)
    {
      self.selection = None;
      self.pending_scroll_col = None;
      cx.emit(TableEvent::ClearSelection);
    }
    if self
      .confirmed
      .is_some_and(|selection| !self.is_valid_selection(selection, rows_count))
    {
      self.confirmed = None;
    }
  }

  fn sync_horizontal_scroll(&mut self, viewport_width: u16) {
    {
      let mut inner = self.horizontal_scroll_handle.0.borrow_mut();
      inner.bounds.width = viewport_width;
      inner.content_size.width = self.columns.scrollable_width;
      let max_x = self.columns.scrollable_width.saturating_sub(viewport_width);
      let mut offset = inner.offset.borrow_mut();
      if offset.x > max_x {
        offset.x = max_x;
      }
    }

    if let Some(col_idx) = self.pending_scroll_col.take() {
      self.scroll_to_column_now(col_idx, viewport_width);
    }
  }

  fn scroll_to_column_now(&self, col_idx: usize, viewport_width: u16) {
    if viewport_width == 0 {
      return;
    }
    let Some(scroll_pos) = self
      .columns
      .scrollable
      .iter()
      .position(|&idx| idx == col_idx)
    else {
      return;
    };

    let col_start = self.columns.scrollable_offsets[scroll_pos];
    let col_end = col_start.saturating_add(self.columns.widths[col_idx]);
    let max_x = self.columns.scrollable_width.saturating_sub(viewport_width);

    let inner = self.horizontal_scroll_handle.0.borrow();
    let mut offset = inner.offset.borrow_mut();
    if col_start < offset.x {
      offset.x = col_start;
    } else if col_end > offset.x.saturating_add(viewport_width) {
      offset.x = col_start.min(col_end.saturating_sub(viewport_width));
    }
    offset.x = offset.x.min(max_x);
  }

  fn scroll_vertical(&self, delta: i32) -> bool {
    let handle = &self.vertical_scroll_handle;
    let step = handle.item_extent().max(1);
    let current = handle.offset();
    let max_offset = handle
      .content_extent()
      .saturating_sub(handle.viewport_extent());
    let next = if delta < 0 {
      current.saturating_sub(step)
    } else {
      current.saturating_add(step).min(max_offset)
    };
    if next == current {
      return false;
    }
    handle.set_offset(next);
    true
  }

  fn render_header_row(
    &mut self,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Div {
    let selection = self.selection;
    let confirmed = self.confirmed;
    let columns = &self.columns;
    let horizontal_scroll = &self.horizontal_scroll_handle;

    render_row_layout(columns, horizontal_scroll, |col_idx| {
      let header_state = header_state_for(selection, confirmed, col_idx);
      self
        .adapter
        .render_th(col_idx, header_state, window, cx)
        .into_any_element()
    })
    .flex_shrink(0.)
  }

  fn render_row(
    &mut self,
    row_idx: usize,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Div {
    let selection = self.selection;
    let confirmed = self.confirmed;
    let columns = &self.columns;
    let horizontal_scroll = &self.horizontal_scroll_handle;

    render_row_layout(columns, horizontal_scroll, |col_idx| {
      let cell_state = cell_state_for(selection, confirmed, row_idx, col_idx);
      self
        .adapter
        .render_td(row_idx, col_idx, cell_state, window, cx)
        .into_any_element()
    })
  }

  fn render_body(
    &mut self,
    rows_count: usize,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Div {
    let body = div()
      .flex()
      .flex_col()
      .w_full()
      .flex_grow(1.)
      .flex_basis(0.)
      .min_h(0.)
      .overflow_hidden();

    if rows_count == 0 {
      self.vertical_scroll_handle.set_offset(0);
      return body.child(self.adapter.render_empty(window, cx));
    }

    body.child(uniform_list(
      &cx.entity(),
      rows_count,
      &self.vertical_scroll_handle,
      |state, range, window, cx| {
        range
          .map(|row_idx| {
            state.render_row(row_idx, window, cx).into_any_element()
          })
          .collect::<SmallVec<[_; 16]>>()
      },
    ))
  }

  #[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "action listener signature"
  )]
  fn move_left(&mut self, _: &Left, _: &mut Window, cx: &mut Context<Self>) {
    match self.selection_mode {
      SelectionMode::Row => {
        if scroll_horizontal(&self.horizontal_scroll_handle, -1) {
          cx.notify();
        }
      }
      SelectionMode::Column => {
        let cols = self.selectable_columns_in_visual_order(cx);
        let Some(next_col) = prev_in_cycle(&cols, self.selected_column())
        else {
          return;
        };
        self.set_selected_column(Some(next_col), cx);
      }
      SelectionMode::Cell => {
        let rows_count = self.adapter.rows_count(cx);
        if rows_count == 0 {
          return;
        }
        let cols = self.selectable_columns_in_visual_order(cx);
        let Some(next_col) = prev_in_cycle(&cols, self.selected_column())
        else {
          return;
        };
        let row = self.selected_row().map_or(0, |row| row.min(rows_count - 1));
        self.set_selected_cell(Some((row, next_col)), cx);
      }
    }
  }

  #[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "action listener signature"
  )]
  fn move_right(&mut self, _: &Right, _: &mut Window, cx: &mut Context<Self>) {
    match self.selection_mode {
      SelectionMode::Row => {
        if scroll_horizontal(&self.horizontal_scroll_handle, 1) {
          cx.notify();
        }
      }
      SelectionMode::Column => {
        let cols = self.selectable_columns_in_visual_order(cx);
        let Some(next_col) = next_in_cycle(&cols, self.selected_column())
        else {
          return;
        };
        self.set_selected_column(Some(next_col), cx);
      }
      SelectionMode::Cell => {
        let rows_count = self.adapter.rows_count(cx);
        if rows_count == 0 {
          return;
        }
        let cols = self.selectable_columns_in_visual_order(cx);
        let Some(next_col) = next_in_cycle(&cols, self.selected_column())
        else {
          return;
        };
        let row = self.selected_row().map_or(0, |row| row.min(rows_count - 1));
        self.set_selected_cell(Some((row, next_col)), cx);
      }
    }
  }

  #[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "action listener signature"
  )]
  fn move_up(&mut self, _: &Up, _: &mut Window, cx: &mut Context<Self>) {
    match self.selection_mode {
      SelectionMode::Row => {
        let rows_count = self.adapter.rows_count(cx);
        if rows_count == 0 {
          return;
        }
        let next_row = match self.selected_row() {
          Some(0) | None => rows_count - 1,
          Some(row) => row.min(rows_count) - 1,
        };
        self.set_selected_row(Some(next_row), cx);
      }
      SelectionMode::Column => {
        if self.scroll_vertical(-1) {
          cx.notify();
        }
      }
      SelectionMode::Cell => {
        let rows_count = self.adapter.rows_count(cx);
        if rows_count == 0 {
          return;
        }
        let Some(col) = self.active_or_first_selectable_column(cx) else {
          return;
        };
        let next_row = match self.selected_row() {
          Some(0) | None => rows_count - 1,
          Some(row) => row.min(rows_count) - 1,
        };
        self.set_selected_cell(Some((next_row, col)), cx);
      }
    }
  }

  #[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "action listener signature"
  )]
  fn move_down(&mut self, _: &Down, _: &mut Window, cx: &mut Context<Self>) {
    match self.selection_mode {
      SelectionMode::Row => {
        let rows_count = self.adapter.rows_count(cx);
        if rows_count == 0 {
          return;
        }
        let next_row = match self.selected_row() {
          Some(row) if row + 1 < rows_count => row + 1,
          _ => 0,
        };
        self.set_selected_row(Some(next_row), cx);
      }
      SelectionMode::Column => {
        if self.scroll_vertical(1) {
          cx.notify();
        }
      }
      SelectionMode::Cell => {
        let rows_count = self.adapter.rows_count(cx);
        if rows_count == 0 {
          return;
        }
        let Some(col) = self.active_or_first_selectable_column(cx) else {
          return;
        };
        let next_row = match self.selected_row() {
          Some(row) if row + 1 < rows_count => row + 1,
          _ => 0,
        };
        self.set_selected_cell(Some((next_row, col)), cx);
      }
    }
  }

  #[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "action listener signature"
  )]
  fn cancel(
    &mut self,
    _: &Cancel,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    self.clear_selection(cx);
    self.adapter.cancel(window, cx);
  }

  #[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "action listener signature"
  )]
  fn submit(
    &mut self,
    _: &Submit,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    let Some(selection) = self.selection else {
      return;
    };
    if !self.is_valid_selection_live(selection, cx) {
      self.clear_selection(cx);
      return;
    }

    let idx = selection.to_index_path();
    self.confirmed = Some(selection);
    self.adapter.confirm(idx, window, cx);
    cx.emit(TableEvent::Submit(idx));
    cx.notify();
  }
}
impl<A> EventDispatcher<TableEvent> for TableState<A> where A: TableAdapter {}
impl<A> Focusable for TableState<A>
where
  A: 'static + TableAdapter,
{
  fn focus_handle(&self, _: &App) -> FocusHandle {
    self.focus_handle.clone()
  }
}

#[derive(Debug)]
#[derive(Default)]
struct PreparedColumns {
  columns: Vec<Column>,
  widths: Vec<u16>,
  left_fixed: Vec<usize>,
  scrollable: Vec<usize>,
  right_fixed: Vec<usize>,
  left_fixed_width: u16,
  right_fixed_width: u16,
  scrollable_offsets: Vec<u16>,
  scrollable_width: u16,
}
impl PreparedColumns {
  fn clear(&mut self) {
    self.columns.clear();
    self.widths.clear();
    self.left_fixed.clear();
    self.scrollable.clear();
    self.right_fixed.clear();
    self.left_fixed_width = 0;
    self.right_fixed_width = 0;
    self.scrollable_offsets.clear();
    self.scrollable_width = 0;
  }

  fn is_selectable(&self, col_idx: usize) -> bool {
    self.columns.get(col_idx).is_some_and(|col| col.selectable)
  }

  fn scrollable_viewport_width(&self, table_width: u16) -> u16 {
    table_width.saturating_sub(
      self.left_fixed_width.saturating_add(self.right_fixed_width),
    )
  }
}

#[derive(Debug)]
#[derive(Clone, Copy)]
#[derive(PartialEq, Eq)]
#[derive(Default)]
pub enum SelectionMode {
  #[default]
  Row,
  Column,
  Cell,
}

#[derive(Debug)]
#[derive(Clone, Copy)]
#[derive(PartialEq)]
#[derive(Default)]
pub enum ColumnWidth {
  Fixed(u16),
  Flex(f32),
  Percent(f32),
  #[default]
  Auto,
}
impl From<u16> for ColumnWidth {
  fn from(width: u16) -> Self {
    Self::Fixed(width)
  }
}

#[derive(Debug)]
pub struct Column {
  pub(crate) key: Arc<str>,
  pub(crate) name: Arc<str>,
  pub(crate) width: ColumnWidth,
  pub(crate) min_width: Option<u16>,
  pub(crate) max_width: Option<u16>,
  pub(crate) align: TextAlign,
  pub(crate) sort: Option<ColumnSort>,
  pub(crate) fixed: Option<ColumnFixed>,
  pub(crate) selectable: bool,
}
impl Default for Column {
  fn default() -> Self {
    Self::new("", "")
  }
}
impl Column {
  pub fn new(key: impl Into<Arc<str>>, name: impl Into<Arc<str>>) -> Self {
    Self {
      key: key.into(),
      name: name.into(),
      width: ColumnWidth::Auto,
      min_width: None,
      max_width: None,
      align: TextAlign::Left,
      sort: None,
      fixed: None,
      selectable: true,
    }
  }

  #[must_use]
  pub fn key(&self) -> &str {
    &self.key
  }
  #[must_use]
  pub fn name(&self) -> &str {
    &self.name
  }
  #[must_use]
  pub const fn is_selectable(&self) -> bool {
    self.selectable
  }

  #[must_use]
  pub fn width(mut self, width: impl Into<ColumnWidth>) -> Self {
    self.width = width.into();
    self
  }
  #[must_use]
  pub const fn min_width(mut self, min_width: u16) -> Self {
    self.min_width = if min_width == 0 {
      None
    } else {
      Some(min_width)
    };
    self
  }
  #[must_use]
  pub const fn max_width(mut self, max_width: u16) -> Self {
    self.max_width = if max_width == 0 {
      None
    } else {
      Some(max_width)
    };
    self
  }
  #[must_use]
  pub const fn align(mut self, align: TextAlign) -> Self {
    self.align = align;
    self
  }
  #[must_use]
  pub const fn sort(mut self, sort: ColumnSort) -> Self {
    self.sort = Some(sort);
    self
  }
  #[must_use]
  pub const fn fixed(mut self, fixed: ColumnFixed) -> Self {
    self.fixed = Some(fixed);
    self
  }
  #[must_use]
  pub const fn selectable(mut self, selectable: bool) -> Self {
    self.selectable = selectable;
    self
  }
}

#[derive(Debug)]
#[derive(Clone, Copy)]
#[derive(PartialEq, Eq)]
pub enum ColumnSort {
  Default,
  Ascending,
  Descending,
}

#[derive(Debug)]
#[derive(Clone, Copy)]
#[derive(PartialEq, Eq)]
pub enum ColumnFixed {
  Left,
  Right,
}

#[derive(Debug)]
pub struct ColumnGroup {
  pub(crate) label: Arc<str>,
  pub(crate) span: usize,
}
impl ColumnGroup {
  pub fn new(label: impl Into<Arc<str>>, span: usize) -> Self {
    Self {
      label: label.into(),
      span,
    }
  }

  #[must_use]
  pub fn label(&self) -> &str {
    &self.label
  }
  #[must_use]
  pub const fn span(&self) -> usize {
    self.span
  }
}

struct FlexEntry {
  col_idx: usize,
  weight: f64,
  min_w: u16,
  max_w: Option<u16>,
}

struct PercentEntry {
  col_idx: usize,
  frac: f64,
  max_w: Option<u16>,
}

fn column_bounds(col: &Column) -> (u16, Option<u16>) {
  let min_w = col.min_width.unwrap_or(1).max(1);
  let max_w = col.max_width.map(|max| max.max(min_w));
  (min_w, max_w)
}

fn clamp_width(width: u16, min_w: u16, max_w: Option<u16>) -> u16 {
  let width = width.max(min_w);
  match max_w {
    Some(max_w) => width.min(max_w),
    None => width,
  }
}

fn resolve_column_widths(
  columns: &[Column],
  table_width: u16,
  widths: &mut Vec<u16>,
) {
  widths.resize(columns.len(), 0);
  let mut percent_entries = SmallVec::<[PercentEntry; 8]>::new();
  let mut flex_entries = SmallVec::<[FlexEntry; 8]>::new();
  let mut percent_raw_sum = 0.0f64;
  let mut percent_base_sum = 0usize;

  for (col_idx, col) in columns.iter().enumerate() {
    let (min_w, max_w) = column_bounds(col);
    match col.width {
      ColumnWidth::Fixed(width) => {
        widths[col_idx] = clamp_width(width, min_w, max_w);
      }
      ColumnWidth::Auto => {
        let header_w = u16::try_from(str_width(&col.name)).unwrap_or(u16::MAX);
        let natural = header_w.max(DEFAULT_COLUMN_WIDTH);
        widths[col_idx] = clamp_width(natural, min_w, max_w);
      }
      ColumnWidth::Percent(pct) => {
        let pct = if pct.is_finite() && pct > 0.0 {
          f64::from(pct)
        } else {
          0.0
        };
        let upper = max_w.map_or(f64::from(u16::MAX), f64::from);
        let raw = (f64::from(table_width) * pct).clamp(f64::from(min_w), upper);
        let base = (raw.floor().min(f64::from(u16::MAX)) as u16).max(min_w);
        widths[col_idx] = base;
        percent_raw_sum += raw;
        percent_base_sum += usize::from(base);
        percent_entries.push(PercentEntry {
          col_idx,
          frac: raw - f64::from(base),
          max_w,
        });
      }
      ColumnWidth::Flex(weight) => {
        let weight = if weight.is_finite() && weight > 0.0 {
          f64::from(weight)
        } else {
          0.0
        };
        widths[col_idx] = min_w;
        flex_entries.push(FlexEntry {
          col_idx,
          weight,
          min_w,
          max_w,
        });
      }
    }
  }

  // distribute fractional cells across percent columns so percentages summing
  // to 1.0 match the integer table width without trailing gaps or overflow.
  if !percent_entries.is_empty() {
    let target_sum = (percent_raw_sum.round() as usize).max(percent_base_sum);
    let mut extra = target_sum.saturating_sub(percent_base_sum);
    if extra > 0 {
      percent_entries.sort_by(|lhs, rhs| {
        rhs
          .frac
          .total_cmp(&lhs.frac)
          .then_with(|| lhs.col_idx.cmp(&rhs.col_idx))
      });
      for entry in &percent_entries {
        if extra == 0 {
          break;
        }
        if entry.max_w.is_none_or(|max| widths[entry.col_idx] < max) {
          widths[entry.col_idx] = widths[entry.col_idx].saturating_add(1);
          extra -= 1;
        }
      }
    }
  }

  if flex_entries.is_empty() {
    return;
  }

  let mut non_flex_width = 0usize;
  for (col_idx, col) in columns.iter().enumerate() {
    if !matches!(col.width, ColumnWidth::Flex(_)) {
      non_flex_width += usize::from(widths[col_idx]);
    }
  }
  let remaining = usize::from(table_width).saturating_sub(non_flex_width);
  resolve_flex_widths(&flex_entries, remaining, widths);
}

fn resolve_flex_widths(
  entries: &[FlexEntry],
  mut remaining: usize,
  widths: &mut [u16],
) {
  let mut active = SmallVec::<[usize; 8]>::new();
  for (idx, entry) in entries.iter().enumerate() {
    if entry.weight <= 0.0 {
      widths[entry.col_idx] = entry.min_w;
      remaining = remaining.saturating_sub(usize::from(entry.min_w));
    } else {
      active.push(idx);
    }
  }

  let mut shares = SmallVec::<[(usize, f64); 8]>::new();
  loop {
    if active.is_empty() {
      return;
    }
    let total_weight: f64 = active.iter().map(|&idx| entries[idx].weight).sum();
    if total_weight <= 0.0 || remaining == 0 {
      for &idx in &active {
        let entry = &entries[idx];
        widths[entry.col_idx] = entry.min_w;
      }
      return;
    }

    shares.clear();
    let mut total_violation = 0.0f64;
    let mut has_violation = false;

    for &idx in &active {
      let entry = &entries[idx];
      let share = (remaining as f64) * (entry.weight / total_weight);
      let min_f = f64::from(entry.min_w);
      let max_f = entry.max_w.map_or(f64::INFINITY, f64::from);
      let clamped = share.clamp(min_f, max_f);
      let violation = clamped - share;
      if violation.abs() > FLEX_EPSILON {
        has_violation = true;
      }
      total_violation += violation;
      shares.push((idx, share));
    }

    if !has_violation {
      break;
    }

    // follow CSS flexbox water-filling: freeze only the side matching the net
    // violation sign so clamped columns redistribute cleanly.
    let mut next_active = SmallVec::<[usize; 8]>::new();
    for &(idx, share) in &shares {
      let entry = &entries[idx];
      let min_f = f64::from(entry.min_w);
      let max_f = entry.max_w.map_or(f64::INFINITY, f64::from);
      let hit_min = share < min_f;
      let hit_max = share > max_f;
      let freeze_min = hit_min && total_violation >= -FLEX_EPSILON;
      let freeze_max = hit_max && total_violation <= FLEX_EPSILON;

      if freeze_min {
        widths[entry.col_idx] = entry.min_w;
        remaining = remaining.saturating_sub(usize::from(entry.min_w));
      } else if freeze_max {
        let max_w = entry.max_w.expect("hit_max requires max_w");
        widths[entry.col_idx] = max_w;
        remaining = remaining.saturating_sub(usize::from(max_w));
      } else {
        next_active.push(idx);
      }
    }
    if next_active.len() == active.len() {
      break;
    }
    active = next_active;
  }

  let mut remainders = SmallVec::<[(usize, f64, Option<u16>); 8]>::new();
  let mut assigned = 0usize;
  for &(idx, share) in &shares {
    let entry = &entries[idx];
    let base = (share.floor().min(f64::from(u16::MAX)) as u16).max(entry.min_w);
    widths[entry.col_idx] = base;
    assigned += usize::from(base);
    remainders.push((entry.col_idx, share - f64::from(base), entry.max_w));
  }

  let mut extra = remaining.saturating_sub(assigned);
  if extra > 0 {
    remainders.sort_by(|lhs, rhs| {
      rhs.1.total_cmp(&lhs.1).then_with(|| lhs.0.cmp(&rhs.0))
    });
    for &(col_idx, _, max_w) in &remainders {
      if extra == 0 {
        break;
      }
      if max_w.is_none_or(|max| widths[col_idx] < max) {
        widths[col_idx] = widths[col_idx].saturating_add(1);
        extra -= 1;
      }
    }
  }
}

fn visible_scrollable_columns(
  columns: &PreparedColumns,
  start_x: u16,
  viewport_width: u16,
) -> Range<usize> {
  if viewport_width == 0 || columns.scrollable.is_empty() {
    return 0..0;
  }
  let end_x = start_x.saturating_add(viewport_width);
  let start = columns
    .scrollable_offsets
    .partition_point(|&offset| offset < start_x);
  let first = start
    .checked_sub(1)
    .filter(|&idx| {
      let col_idx = columns.scrollable[idx];
      columns.scrollable_offsets[idx].saturating_add(columns.widths[col_idx])
        > start_x
    })
    .unwrap_or(start);
  let end = columns
    .scrollable_offsets
    .partition_point(|&offset| offset < end_x);
  first..end
}

fn prev_in_cycle(items: &[usize], current: Option<usize>) -> Option<usize> {
  if items.is_empty() {
    return None;
  }
  let Some(current) = current else {
    return items.last().copied();
  };
  let pos = items.iter().position(|&item| item == current);
  match pos {
    Some(0) | None => items.last().copied(),
    Some(idx) => Some(items[idx - 1]),
  }
}

fn next_in_cycle(items: &[usize], current: Option<usize>) -> Option<usize> {
  if items.is_empty() {
    return None;
  }
  let Some(current) = current else {
    return items.first().copied();
  };
  let pos = items.iter().position(|&item| item == current);
  match pos {
    Some(idx) if idx + 1 < items.len() => Some(items[idx + 1]),
    _ => items.first().copied(),
  }
}

fn header_state_for(
  selection: Option<TableSelection>,
  confirmed: Option<TableSelection>,
  col_idx: usize,
) -> TableHeaderState {
  let is_confirmed =
    matches!(confirmed, Some(TableSelection::Column(col)) if col == col_idx);
  match selection {
    Some(TableSelection::Column(col)) if col == col_idx => TableHeaderState {
      is_selected: true,
      has_selected_cell: false,
      is_confirmed,
    },
    Some(TableSelection::Cell { col, .. }) if col == col_idx => {
      TableHeaderState {
        is_selected: false,
        has_selected_cell: true,
        is_confirmed,
      }
    }
    _ => TableHeaderState {
      is_confirmed,
      ..TableHeaderState::default()
    },
  }
}

fn cell_state_for(
  selection: Option<TableSelection>,
  confirmed: Option<TableSelection>,
  row_idx: usize,
  col_idx: usize,
) -> TableCellState {
  let is_confirmed = match confirmed {
    Some(TableSelection::Row(row)) => row == row_idx,
    Some(TableSelection::Column(col)) => col == col_idx,
    Some(TableSelection::Cell { row, col }) => row == row_idx && col == col_idx,
    None => false,
  };
  match selection {
    Some(TableSelection::Row(row)) => {
      let is_row_selected = row == row_idx;
      TableCellState {
        is_selected: is_row_selected,
        is_row_selected,
        is_column_selected: false,
        is_confirmed,
      }
    }
    Some(TableSelection::Column(col)) => {
      let is_column_selected = col == col_idx;
      TableCellState {
        is_selected: is_column_selected,
        is_row_selected: false,
        is_column_selected,
        is_confirmed,
      }
    }
    Some(TableSelection::Cell { row, col }) => {
      let is_row_selected = row == row_idx;
      let is_column_selected = col == col_idx;
      TableCellState {
        is_selected: is_row_selected && is_column_selected,
        is_row_selected,
        is_column_selected,
        is_confirmed,
      }
    }
    None => TableCellState {
      is_confirmed,
      ..TableCellState::default()
    },
  }
}

fn scroll_horizontal(scroll_handle: &ScrollHandle, delta: i32) -> bool {
  let inner = scroll_handle.0.borrow();
  let max_x = inner.content_size.width.saturating_sub(inner.bounds.width);
  let mut offset = inner.offset.borrow_mut();
  let next_x = (i32::from(offset.x)
    + delta.saturating_mul(HORIZONTAL_SCROLL_STEP))
  .clamp(0, i32::from(max_x)) as u16;
  if next_x == offset.x {
    return false;
  }
  offset.x = next_x;
  true
}

fn render_spacer(width: u16) -> Div {
  let mut spacer = div().flex_shrink(0.);
  spacer.style().size.width = Some(taffy::Dimension::length(f32::from(width)));
  spacer.style().min_size.width =
    Some(taffy::Dimension::length(f32::from(width)));
  spacer
}

fn render_cell(col: &Column, width: u16, content: AnyElement) -> Div {
  let mut cell = div()
    .flex()
    .items_center()
    .flex_shrink(0.)
    .overflow_hidden()
    .when(col.align == TextAlign::Center, Div::justify_center)
    .when(col.align == TextAlign::Right, Div::justify_end)
    .child(content);
  cell.style().size.width = Some(taffy::Dimension::length(f32::from(width)));
  cell.style().min_size.width =
    Some(taffy::Dimension::length(f32::from(width)));
  cell.style().max_size.width =
    Some(taffy::Dimension::length(f32::from(width)));
  cell
}

fn render_row_layout<F, R>(
  columns: &PreparedColumns,
  horizontal_scroll: &ScrollHandle,
  mut render_col: F,
) -> Div
where
  F: FnMut(usize) -> R,
  R: IntoElement,
{
  let left_cells = columns
    .left_fixed
    .iter()
    .map(|&col_idx| {
      render_cell(
        &columns.columns[col_idx],
        columns.widths[col_idx],
        render_col(col_idx).into_any_element(),
      )
    })
    .collect::<SmallVec<[_; 4]>>();

  let (start_x, viewport_width) = {
    let inner = horizontal_scroll.0.borrow();
    (inner.offset.borrow().x, inner.bounds.width)
  };
  let visible = visible_scrollable_columns(columns, start_x, viewport_width);
  let leading_width = if visible.is_empty() {
    0
  } else {
    columns.scrollable_offsets[visible.start]
  };
  let scrollable_cells = columns.scrollable[visible]
    .iter()
    .map(|&col_idx| {
      render_cell(
        &columns.columns[col_idx],
        columns.widths[col_idx],
        render_col(col_idx).into_any_element(),
      )
    })
    .collect::<SmallVec<[_; 16]>>();

  let right_cells = columns
    .right_fixed
    .iter()
    .map(|&col_idx| {
      render_cell(
        &columns.columns[col_idx],
        columns.widths[col_idx],
        render_col(col_idx).into_any_element(),
      )
    })
    .collect::<SmallVec<[_; 4]>>();

  let mut scrollable_inner = div()
    .flex()
    .flex_row()
    .flex_shrink(0.)
    .when(leading_width > 0, |this| {
      this.child(render_spacer(leading_width))
    })
    .children(scrollable_cells);
  scrollable_inner.style().size.width = Some(taffy::Dimension::length(
    f32::from(columns.scrollable_width),
  ));
  scrollable_inner.style().min_size.width = Some(taffy::Dimension::length(
    f32::from(columns.scrollable_width),
  ));

  div()
    .flex()
    .flex_row()
    .w_full()
    .min_w(0.)
    .when(!left_cells.is_empty(), |this| {
      this.child(div().flex().flex_row().flex_shrink(0.).children(left_cells))
    })
    .child(
      div()
        .flex()
        .flex_row()
        .flex_grow(1.)
        .flex_basis(0.)
        .min_w(0.)
        .overflow_hidden()
        .track_scroll(horizontal_scroll)
        .child(scrollable_inner),
    )
    .when(!right_cells.is_empty(), |this| {
      this.child(
        div()
          .flex()
          .flex_row()
          .flex_shrink(0.)
          .children(right_cells),
      )
    })
}

pub(crate) fn init(cx: &mut App) {
  let key_context = Some(KEY_CONTEXT);
  cx.bind_keys([
    Keybind::new(Left, [Keystroke::parse("left")], key_context),
    Keybind::new(Right, [Keystroke::parse("right")], key_context),
    Keybind::new(Up, [Keystroke::parse("up")], key_context),
    Keybind::new(Down, [Keystroke::parse("down")], key_context),
    Keybind::new(Cancel, [Keystroke::parse("esc")], key_context),
    Keybind::new(Submit, [Keystroke::parse("return")], key_context),
  ]);
}
