// SPDX-License-Identifier: Apache-2.0

use ropey::RopeSlice;

use super::{
  CursorMetrics, CursorStyle, InputMode, InputState, Selection,
  text::{self, RopeGraphemes},
};
use crate::{
  App, CellAttrs, Element, Entity, FocusHandle, IntoElement, Rect, Terminal,
  Window, get_terminal,
};

#[derive(Debug)]
pub(super) struct InputContent {
  pub(super) focus_handle: FocusHandle,
  pub(super) input: Entity<InputState>,
  pub(super) disabled: bool,
  pub(super) cursor_visible: bool,
}
impl Element for InputContent {
  type RequestLayoutState = ();
  type PreRenderState = ();

  fn request_layout(
    &mut self,
    window: &mut Window,
    cx: &mut App,
  ) -> (taffy::NodeId, Self::RequestLayoutState) {
    let mut style = taffy::Style::DEFAULT;
    style.size = taffy::Size::percent(1.);
    style.min_size = taffy::Size {
      width: taffy::Dimension::length(1.),
      height: taffy::Dimension::length(1.),
    };
    let node_id = window.request_layout(style, &[], cx);
    (node_id, ())
  }

  fn pre_render(
    &mut self,
    _: Rect,
    (): &mut Self::RequestLayoutState,
    window: &mut Window,
    _: &mut App,
  ) -> Self::PreRenderState {
    if !self.disabled {
      window.handle_input(&self.focus_handle, self.input.clone());
    }
  }

  fn render(
    &mut self,
    bounds: Rect,
    (): &mut Self::RequestLayoutState,
    (): &mut Self::PreRenderState,
    _: &mut Window,
    cx: &mut App,
  ) {
    if bounds.width == 0 || bounds.height == 0 {
      return;
    }

    let state = self.input.read(cx);
    let viewport_width = usize::from(bounds.width);
    let viewport_height = usize::from(bounds.height);
    let (scroll_x, scroll_y, cursor_metrics) =
      state.sync_viewport(viewport_width, viewport_height, self.cursor_visible);

    let mut terminal = get_terminal().write();

    if state.text.len_bytes() == 0 {
      if let Some(placeholder) = state.placeholder.as_deref() {
        render_placeholder(&mut terminal, bounds, placeholder, state.mode);
      }
    } else {
      let rope = &state.text;
      let selection = state.selection;
      let total_lines = rope.len_lines();
      let end_line = (scroll_y + viewport_height).min(total_lines);

      for line_idx in scroll_y..end_line {
        let y = bounds.y + (line_idx - scroll_y) as u16;
        let line_start_byte = rope.line_to_byte(line_idx);
        let line_slice = text::line_content_slice(rope, line_idx);
        let line_end = line_start_byte + line_slice.len_bytes();
        let has_newline_selected = !selection.is_empty()
          && line_idx + 1 < total_lines
          && selection.start() <= line_end
          && selection.end() > line_end;

        let params = LineRenderParams {
          bounds,
          y,
          line_start_byte,
          scroll_x,
          selection,
          has_newline_selected,
        };
        render_line(&mut terminal, line_slice, &params);
      }
    }

    if self.cursor_visible
      && let Some(metrics) = cursor_metrics
    {
      render_cursor(&mut terminal, bounds, state, metrics, scroll_x, scroll_y);
    }
  }
}
impl IntoElement for InputContent {
  type Element = Self;

  fn into_element(self) -> Self::Element {
    self
  }
}

struct LineRenderParams {
  bounds: Rect,
  y: u16,
  line_start_byte: usize,
  scroll_x: usize,
  selection: Selection,
  has_newline_selected: bool,
}

fn render_placeholder(
  terminal: &mut Terminal,
  bounds: Rect,
  placeholder: &str,
  mode: InputMode,
) {
  let max_rows = match mode {
    InputMode::SingleLine => 1,
    InputMode::MultiLine => usize::from(bounds.height),
  };

  for (row, line) in placeholder.split('\n').take(max_rows).enumerate() {
    let line = line.strip_suffix('\r').unwrap_or(line);
    if !line.is_empty() {
      terminal.write_styled_at(
        bounds.x,
        bounds.y + row as u16,
        line,
        CellAttrs::DIM,
      );
    }
  }
}

fn render_line(
  terminal: &mut Terminal,
  line_slice: RopeSlice<'_>,
  params: &LineRenderParams,
) {
  let has_sel_on_line = !params.selection.is_empty()
    && params.selection.end() > params.line_start_byte
    && params.selection.start()
      <= params.line_start_byte + line_slice.len_bytes();

  if text::is_ascii_slice(line_slice) {
    render_ascii_line(terminal, line_slice, params, has_sel_on_line);
  } else {
    render_unicode_line(terminal, line_slice, params, has_sel_on_line);
  }
}

fn render_ascii_line(
  terminal: &mut Terminal,
  line_slice: RopeSlice<'_>,
  params: &LineRenderParams,
  has_sel_on_line: bool,
) {
  let viewport_width = usize::from(params.bounds.width);
  let view_end = params.scroll_x + viewport_width;
  let len = line_slice.len_bytes();
  let vis_start = params.scroll_x.min(len);
  let vis_end = view_end.min(len);

  if vis_start < vis_end {
    if has_sel_on_line {
      let rel_sel_start = params
        .selection
        .start()
        .saturating_sub(params.line_start_byte)
        .min(len);
      let rel_sel_end = params
        .selection
        .end()
        .saturating_sub(params.line_start_byte)
        .min(len);
      let sel_start = rel_sel_start.max(vis_start).min(vis_end);
      let sel_end = rel_sel_end.max(sel_start).min(vis_end);

      if vis_start < sel_start {
        write_ascii_slice(
          terminal,
          params.bounds.x,
          params.y,
          line_slice.byte_slice(vis_start..sel_start),
          CellAttrs::empty(),
        );
      }
      if sel_start < sel_end {
        let x = params.bounds.x + (sel_start - params.scroll_x) as u16;
        write_ascii_slice(
          terminal,
          x,
          params.y,
          line_slice.byte_slice(sel_start..sel_end),
          CellAttrs::REVERSE,
        );
      }
      if sel_end < vis_end {
        let x = params.bounds.x + (sel_end - params.scroll_x) as u16;
        write_ascii_slice(
          terminal,
          x,
          params.y,
          line_slice.byte_slice(sel_end..vis_end),
          CellAttrs::empty(),
        );
      }
    } else {
      write_ascii_slice(
        terminal,
        params.bounds.x,
        params.y,
        line_slice.byte_slice(vis_start..vis_end),
        CellAttrs::empty(),
      );
    }
  }

  if params.has_newline_selected && len >= params.scroll_x && len < view_end {
    let x = params.bounds.x + (len - params.scroll_x) as u16;
    terminal.write_grapheme_at(x, params.y, " ", 1, CellAttrs::REVERSE);
  }
}

fn write_ascii_slice(
  terminal: &mut Terminal,
  mut x: u16,
  y: u16,
  slice: RopeSlice<'_>,
  attrs: CellAttrs,
) {
  for chunk in slice.chunks() {
    terminal.write_styled_at(x, y, chunk, attrs);
    x = x.saturating_add(chunk.len() as u16);
  }
}

fn render_unicode_line(
  terminal: &mut Terminal,
  line_slice: RopeSlice<'_>,
  params: &LineRenderParams,
  has_sel_on_line: bool,
) {
  let viewport_width = usize::from(params.bounds.width);
  let view_end = params.scroll_x + viewport_width;
  let sel_start = params.selection.start();
  let sel_end = params.selection.end();

  let mut col = 0;
  for (g_start, g_end, grapheme) in RopeGraphemes::new(line_slice) {
    let width = text::grapheme_width(&grapheme);
    if width == 0 {
      continue;
    }
    let col_start = col;
    let col_end = col + width;
    col = col_end;

    if col_end <= params.scroll_x {
      continue;
    }
    if col_start >= view_end {
      break;
    }
    if col_start < params.scroll_x || col_end > view_end {
      continue;
    }

    let screen_x = params.bounds.x + (col_start - params.scroll_x) as u16;
    let is_selected = has_sel_on_line
      && params.line_start_byte + g_start >= sel_start
      && params.line_start_byte + g_end <= sel_end;
    let attrs = if is_selected {
      CellAttrs::REVERSE
    } else {
      CellAttrs::empty()
    };
    let symbol = if grapheme.chars().any(char::is_control) {
      " "
    } else {
      &grapheme
    };
    terminal.write_grapheme_at(screen_x, params.y, symbol, width, attrs);
  }

  if params.has_newline_selected && col >= params.scroll_x && col < view_end {
    let x = params.bounds.x + (col - params.scroll_x) as u16;
    terminal.write_grapheme_at(x, params.y, " ", 1, CellAttrs::REVERSE);
  }
}

fn render_cursor(
  terminal: &mut Terminal,
  bounds: Rect,
  state: &InputState,
  metrics: CursorMetrics,
  scroll_x: usize,
  scroll_y: usize,
) {
  let viewport_width = usize::from(bounds.width);
  let viewport_height = usize::from(bounds.height);

  if metrics.line < scroll_y || metrics.line >= scroll_y + viewport_height {
    return;
  }
  if metrics.col < scroll_x || metrics.col >= scroll_x + viewport_width {
    return;
  }

  let x = bounds.x + (metrics.col - scroll_x) as u16;
  let y = bounds.y + (metrics.line - scroll_y) as u16;
  let selection = state.selection;
  let head = selection.head.min(state.text.len_bytes());
  let is_selected = !selection.is_empty()
    && head >= selection.start()
    && head < selection.end();

  match state.cursor_style {
    CursorStyle::Bar => {
      let attrs = if is_selected {
        CellAttrs::REVERSE
      } else {
        CellAttrs::empty()
      };
      terminal.replace_cell_with_bar(x, y, attrs);
    }
    CursorStyle::Block => {
      let attrs = if is_selected {
        CellAttrs::REVERSE | CellAttrs::UNDERLINE
      } else {
        CellAttrs::REVERSE
      };
      terminal.add_attrs_at(x, y, attrs);
    }
    CursorStyle::Underscore => {
      let attrs = if is_selected {
        CellAttrs::REVERSE | CellAttrs::UNDERLINE
      } else {
        CellAttrs::UNDERLINE
      };
      terminal.add_attrs_at(x, y, attrs);
    }
  }
}
