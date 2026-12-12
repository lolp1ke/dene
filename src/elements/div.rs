// SPDX-License-Identifier: Apache-2.0

use smallvec::SmallVec;

use crate::{
  AnyElement, App, Color, Element, Hitbox, InteractiveElement, Interactivity,
  IntoElement, ParentElement, Pos, Rect, Refine as _, Size, Style,
  StyleRefinement, StyleableElement, TabStop, Terminal, Window, get_terminal,
};

#[doc(hidden)]
pub struct DivRequestLayoutState {
  child_node_ids: SmallVec<[taffy::NodeId; 8]>,
  pub(crate) style: Style,
}

#[derive(Debug)]
#[derive(Default)]
pub struct Div {
  interactivity: Interactivity,
  children: Vec<AnyElement>,
}
impl Element for Div {
  type RequestLayoutState = DivRequestLayoutState;
  type PreRenderState = Option<Hitbox>;

  fn request_layout(
    &mut self,
    window: &mut Window,
    cx: &mut App,
  ) -> (taffy::NodeId, Self::RequestLayoutState) {
    let mut style = Style::default();
    style.refine(&self.interactivity.base_style);
    if self
      .interactivity
      .tracking_focus_handle
      .as_ref()
      .is_some_and(|handle| handle.is_focused(window))
    {
      style.refine(&self.interactivity.focus_style);
    }
    if let Some(scroll_handle) =
      self.interactivity.tracking_scroll_handle.as_ref()
    {
      self.interactivity.scroll_offset =
        Some(scroll_handle.0.borrow().offset.clone());
    } else if matches!(style.overflow.x, taffy::Overflow::Scroll)
      || matches!(style.overflow.y, taffy::Overflow::Scroll)
    {
      todo!();
    }

    let child_node_ids = self
      .children
      .iter_mut()
      .map(|child| child.request_layout(window, cx))
      .collect::<SmallVec<_>>();

    let node_id =
      window.request_layout(style.clone().into(), &child_node_ids, cx);
    (
      node_id,
      DivRequestLayoutState {
        child_node_ids,
        style,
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
    if matches!(request_layout.style.display, taffy::Display::None) {
      return None;
    }

    if let Some(focus_handle) =
      self.interactivity.tracking_focus_handle.as_ref()
    {
      window.set_focus_handle(focus_handle);
    }
    if !self.interactivity.key_contexts.is_empty() {
      window.set_key_contexts(&self.interactivity.key_contexts);
    }

    let mut child_min = Pos {
      x: u16::MAX,
      y: u16::MAX,
    };
    let mut child_max = Pos::default();
    let _content_size = if request_layout.child_node_ids.is_empty() {
      bounds.as_size()
    } else if let Some(scroll_handle) =
      self.interactivity.tracking_scroll_handle.as_ref()
    {
      for child_node_id in &request_layout.child_node_ids {
        let child_bounds = window.layout_bounds(*child_node_id);
        child_min = child_min.min(child_bounds.as_pos());
        child_max = child_max.max(child_bounds.as_bottom_right_pos());
      }
      let (bl, br, bt, bb) = border_widths(request_layout.style.border);
      let mut lock = scroll_handle.0.borrow_mut();
      lock.bounds = Rect {
        x: bounds.x + bl,
        y: bounds.y + bt,
        width: bounds.width.saturating_sub(bl + br),
        height: bounds.height.saturating_sub(bt + bb),
      };
      drop(lock);
      let content_size = Size {
        width: child_max.x.saturating_sub(child_min.x),
        height: child_max.y.saturating_sub(child_min.y),
      };
      scroll_handle.0.borrow_mut().content_size = content_size;
      content_size
    } else {
      for child_node_id in &request_layout.child_node_ids {
        let child_bounds = window.layout_bounds(*child_node_id);
        child_min = child_min.min(child_bounds.as_pos());
        child_max = child_max.max(child_bounds.as_bottom_right_pos());
      }
      Size {
        width: child_max.x.saturating_sub(child_min.x),
        height: child_max.y.saturating_sub(child_min.y),
      }
    };

    for child in &mut self.children {
      child.pre_render(window, cx);
    }

    None
  }
  fn render(
    &mut self,
    bounds: Rect,
    request_layout: &mut Self::RequestLayoutState,
    _: &mut Self::PreRenderState,
    window: &mut Window,
    cx: &mut App,
  ) {
    if matches!(request_layout.style.display, taffy::Display::None) {
      return;
    }

    let bg = request_layout.style.background;
    let fg = request_layout.style.foreground;
    let has_fg = fg.is_some();

    if let Some(focus_handle) =
      self.interactivity.tracking_focus_handle.as_ref()
    {
      let (handle_tab_index, handle_tab_stop) = focus_handle.tab_settings();
      let tab_index = self.interactivity.tab_index.unwrap_or(handle_tab_index);
      let tab_stop = match self.interactivity.tab_stop {
        TabStop::Inherit => handle_tab_stop,
        TabStop::Enabled => true,
        TabStop::Disabled => false,
      };
      window
        .next_frame
        .tab_stop_map
        .insert(focus_handle, tab_index, tab_stop);
    }

    let scroll_offset = self
      .interactivity
      .scroll_offset
      .as_ref()
      .map(|pos| *pos.borrow())
      .unwrap_or_default();
    let (bl, br, bt, bb) = border_widths(request_layout.style.border);
    let has_border = (bl | br | bt | bb) > 0;
    let overflow = request_layout.style.overflow;
    let clip_x = has_border || clips_overflow(overflow.x);
    let clip_y = has_border || clips_overflow(overflow.y);
    let has_clip = clip_x || clip_y;
    let hitbox = {
      let mut terminal = get_terminal().write();
      if let Some(fg) = fg {
        terminal.push_fg(Color::Rgb(fg));
      }
      if let Some(bg) = bg {
        terminal.fill_background(bounds, bg);
      }
      let hitbox = Hitbox {
        bounds: terminal.visible_bounds(bounds),
      };
      if has_clip {
        let clip = Rect {
          x: bounds.x.saturating_add(bl),
          y: bounds.y.saturating_add(bt),
          width: bounds.width.saturating_sub(bl.saturating_add(br)),
          height: bounds.height.saturating_sub(bt.saturating_add(bb)),
        };
        terminal.push_clip_axes(clip, clip_x, clip_y);
      }
      hitbox
    };

    if let Some(focus_handle) =
      self.interactivity.tracking_focus_handle.as_ref()
    {
      window
        .next_frame
        .focus_hitboxes
        .push((hitbox.clone(), focus_handle.clone()));
    }

    let has_scroll = scroll_offset.x != 0 || scroll_offset.y != 0;
    window.with_tab_group(self.interactivity.tab_group, |window| {
      self.interactivity.apply_mouse_listeners(&hitbox, window);
      self.interactivity.apply_keyboard_listeners(window);
      let old_offset = has_scroll.then(|| {
        let mut terminal = get_terminal().write();
        let old_offset = terminal.draw_offset;
        terminal.draw_offset.0 -= i64::from(scroll_offset.x);
        terminal.draw_offset.1 -= i64::from(scroll_offset.y);
        old_offset
      });
      for child in &mut self.children {
        child.render(window, cx);
      }
      if let Some(old_offset) = old_offset {
        get_terminal().write().draw_offset = old_offset;
      }
    });

    if has_clip || has_border || has_fg {
      let mut terminal = get_terminal().write();
      if has_clip {
        terminal.clip_rect_stack.pop();
      }
      if has_border {
        draw_border(&mut terminal, bounds, bl, br, bt, bb);
      }
      if has_fg {
        terminal.pop_fg();
      }
    }
  }
}
impl IntoElement for Div {
  type Element = Self;

  fn into_element(self) -> Self::Element {
    self
  }
}
impl ParentElement for Div {
  fn extend<Iter>(&mut self, children: Iter)
  where
    Iter: IntoIterator,
    Iter::Item: IntoElement,
  {
    self
      .children
      .extend(children.into_iter().map(IntoElement::into_any_element));
  }
}
impl StyleableElement for Div {
  fn style(&mut self) -> &mut StyleRefinement {
    &mut self.interactivity.base_style
  }
}
impl InteractiveElement for Div {
  fn interactivity(&mut self) -> &mut Interactivity {
    &mut self.interactivity
  }
}

#[must_use]
pub fn div() -> Div {
  Div::default()
}

fn border_widths(
  border: taffy::Rect<taffy::LengthPercentage>,
) -> (u16, u16, u16, u16) {
  (
    border.left.into_raw().value() as u16,
    border.right.into_raw().value() as u16,
    border.top.into_raw().value() as u16,
    border.bottom.into_raw().value() as u16,
  )
}

fn clips_overflow(overflow: taffy::Overflow) -> bool {
  matches!(
    overflow,
    taffy::Overflow::Hidden | taffy::Overflow::Clip | taffy::Overflow::Scroll
  )
}

fn draw_border(
  terminal: &mut Terminal,
  bounds: Rect,
  bl: u16,
  br: u16,
  bt: u16,
  bb: u16,
) {
  if bounds.width == 0 || bounds.height == 0 {
    return;
  }

  let left = bounds.x;
  let right = bounds.x.saturating_add(bounds.width - 1);
  let top = bounds.y;
  let bottom = bounds.y.saturating_add(bounds.height - 1);

  if bl > 0 {
    for offset in bt..bounds.height.saturating_sub(bb) {
      if let Some(y) = top.checked_add(offset) {
        terminal.write_at(left, y, "│");
      }
    }
  }
  if br > 0 {
    for offset in bt..bounds.height.saturating_sub(bb) {
      if let Some(y) = top.checked_add(offset) {
        terminal.write_at(right, y, "│");
      }
    }
  }
  if bt > 0 {
    let y = top;
    if bl > 0 {
      terminal.write_at(left, y, "┌");
    }
    if let Some(x_start) = left.checked_add(bl) {
      let line =
        "─".repeat(bounds.width.saturating_sub(bl.saturating_add(br)) as usize);
      terminal.write_at(x_start, y, line.as_str());
    }
    if br > 0 {
      terminal.write_at(right, y, "┐");
    }
  }
  if bb > 0 {
    let y = bottom;

    if bl > 0 {
      terminal.write_at(left, y, "└");
    }
    if let Some(x_start) = left.checked_add(bl) {
      let line =
        "─".repeat(bounds.width.saturating_sub(bl.saturating_add(br)) as usize);
      terminal.write_at(x_start, y, line.as_str());
    }
    if br > 0 {
      terminal.write_at(right, y, "┘");
    }
  }
}
