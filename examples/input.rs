// SPDX-License-Identifier: Apache-2.0

use std::{ops::Range, sync::Arc};

use dene::{
  actions,
  app::{App, AppContext as _, Application, Context},
  color::{Rgb, rgb},
  dispatch::DispatchPhase,
  element::{
    InteractiveElement as _, IntoElement, ParentElement as _, Render,
    StyleableElement as _,
  },
  elements::{
    Div, div,
    input::{CursorStyle, Input, InputEvent, InputMode, InputState, Selection},
  },
  entity::Entity,
  focus::Focusable as _,
  interactive::{EntityInputHandler as _, MouseButton},
  keybind::{Keybind, Keystroke},
  window::{Window, WindowOptions},
};

actions! {
  [
    Quit,
    FocusNext,
    FocusPrev,
  ]
}

const INPUT_COUNT: usize = 6;
const SUBMIT_PREVIEW_CHARS: usize = 56;

const BG_APP: u32 = 0x111111;
const BG_INPUT: u32 = 0x222222;
const BG_INPUT_FOCUSED: u32 = 0x0000aa;
const BG_INPUT_DISABLED: u32 = 0x440000;
const BG_BUTTON: u32 = 0x0000ff;
const BG_BUTTON_ACTIVE: u32 = 0xff0000;
const BG_HEADER_PRIMARY: u32 = 0xff00ff;
const BG_HEADER_SECONDARY: u32 = 0x00ffff;
const BG_FOCUSED_BADGE: u32 = 0x00ff00;
const BG_STATUS: u32 = 0x222222;

const SAMPLE_SHORT: &str = "hello dene input!";
const SAMPLE_LONG_SCROLL: &str = "horizontal scrolling showcase with SAFE_MARGIN=3 — keep moving right or left with arrows, alt-left/right, home/end, and shift-select across the viewport edge!";
const SAMPLE_UNICODE: &str =
  "hello 世界! café e\u{0301} 👨‍👩‍👧‍👦 rust_2024::input(α, β) — 東京🦀";
const SAMPLE_CRLF: &str = "line one\r\nline two\rline three";
const SAMPLE_MULTILINE: &str = "\
# dene multiline input showcase
line 02: return or shift-return inserts a newline
line 03: ctrl-return or alt-return emits InputEvent::Submit
line 04: up / down preserves preferred display column across short and long lines

line 06: blank line above tests empty-line navigation and newline selection highlight
line 07: very long line for horizontal scrolling via cursor movement or shift+wheel — 0123456789 abcdefghijklmnopqrstuvwxyz ABCDEFGHIJKLMNOPQRSTUVWXYZ
line 08: unicode line: 東京 🦀 café e\u{0301} 👨‍👩‍👧‍👦 word::boundary(foo_bar, 42)
line 09: ctrl-a selects everything; esc cancels active selection
line 10: shift+up / shift+down selects vertically across multiple lines
line 11: ctrl-z undoes grouped edits (up to 128 snapshots)
line 12: ctrl-y or ctrl-shift-z redoes undone edits
line 13: ctrl-u deletes to line start; ctrl-k deletes to line end
line 14: ctrl-w / alt-backspace deletes word back; alt-d / alt-delete forward
line 15: mouse wheel scrolls vertically inside this multiline viewport
line 16: shift + mouse wheel (or horizontal wheel) scrolls horizontally
line 17: try clicking toolbar buttons above to mutate mode, cursor, or selection
line 18: switching multiline -> singleline strips line breaks automatically
line 19: clearing text reveals a multi-line dimmed placeholder
line 20: footer line A
line 21: footer line B
line 22: end of document — reach here with down arrows or mouse wheel";

const CHEATSHEET_ROWS: &[CheatsheetRow] = &[
  CheatsheetRow::Section("edit / delete"),
  CheatsheetRow::Binding {
    keys: "bksp / del",
    desc: "del prev / next",
  },
  CheatsheetRow::Binding {
    keys: "ctrl-u / ctrl-k",
    desc: "del line st / end",
  },
  CheatsheetRow::Binding {
    keys: "ctrl-w / alt-bs",
    desc: "del word start",
  },
  CheatsheetRow::Binding {
    keys: "alt-del / alt-d",
    desc: "del word end",
  },
  CheatsheetRow::Section("navigation"),
  CheatsheetRow::Binding {
    keys: "left / right",
    desc: "move grapheme",
  },
  CheatsheetRow::Binding {
    keys: "up / down",
    desc: "move line (multi)",
  },
  CheatsheetRow::Binding {
    keys: "alt/ctrl + l/r",
    desc: "move word",
  },
  CheatsheetRow::Binding {
    keys: "home / end",
    desc: "line start / end",
  },
  CheatsheetRow::Section("selection"),
  CheatsheetRow::Binding {
    keys: "ctrl-a",
    desc: "select all",
  },
  CheatsheetRow::Binding {
    keys: "shift + arrows",
    desc: "select ch / line",
  },
  CheatsheetRow::Binding {
    keys: "shift + hom/end",
    desc: "select to edge",
  },
  CheatsheetRow::Binding {
    keys: "alt/ct+sh + l/r",
    desc: "select word",
  },
  CheatsheetRow::Binding {
    keys: "esc",
    desc: "cancel selection",
  },
  CheatsheetRow::Section("history / submit"),
  CheatsheetRow::Binding {
    keys: "ctrl-z",
    desc: "undo (128 max)",
  },
  CheatsheetRow::Binding {
    keys: "ctrl-y / ct-sh-z",
    desc: "redo",
  },
  CheatsheetRow::Binding {
    keys: "return",
    desc: "submit (1-line)",
  },
  CheatsheetRow::Binding {
    keys: "ret / shift-ret",
    desc: "newline (multi)",
  },
  CheatsheetRow::Binding {
    keys: "ctrl/alt + ret",
    desc: "submit (multi)",
  },
  CheatsheetRow::Section("scroll / focus / app"),
  CheatsheetRow::Binding {
    keys: "wheel / sh-whl",
    desc: "scroll v / h (ml)",
  },
  CheatsheetRow::Binding {
    keys: "tab / shift-tab",
    desc: "focus next / prev",
  },
  CheatsheetRow::Binding {
    keys: "ctrl-; ctrl-q",
    desc: "quit",
  },
];

fn main() {
  let app = Application::new();

  app.run(move |cx| {
    cx.bind_keys([
      Keybind::new(
        Quit,
        [Keystroke::parse("ctrl-;"), Keystroke::parse("ctrl-q")],
        None,
      ),
      Keybind::new(FocusNext, [Keystroke::parse("tab")], None),
      Keybind::new(FocusPrev, [Keystroke::parse("shift-tab")], None),
    ]);
    cx.on_action(|_: &Quit, phase, cx| {
      if phase == DispatchPhase::Bubble {
        cx.quit();
      }
    });

    cx.open_window(WindowOptions::default(), move |window, cx| {
      cx.new_entity(|cx| InputExample::new(window, cx))
    });
  });
}

#[derive(Debug)]
struct InputExample {
  entries: [InputEntry; INPUT_COUNT],
  target: InputSlot,
  focused: Option<InputSlot>,
  change_count: usize,
  submit_count: usize,
  last_event: Arc<str>,
  last_submit: Arc<str>,
}
impl InputExample {
  fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
    let entries = InputSlot::ALL.map(|slot| create_entry(slot, window, cx));

    for entry in &entries {
      subscribe_entry(entry, window, cx);
    }

    let initial_focus = entries[InputSlot::Playground.index()]
      .state
      .focus_handle(cx);
    window.focus(&initial_focus);

    Self {
      entries,
      target: InputSlot::Playground,
      focused: Some(InputSlot::Playground),
      change_count: 0,
      submit_count: 0,
      last_event: "ready (focus: playground)".into(),
      last_submit: "none".into(),
    }
  }

  const fn entry(&self, slot: InputSlot) -> &InputEntry {
    &self.entries[slot.index()]
  }

  const fn entry_mut(&mut self, slot: InputSlot) -> &mut InputEntry {
    &mut self.entries[slot.index()]
  }

  fn select_target(
    &mut self,
    slot: InputSlot,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    self.target = slot;
    let entry = self.entry(slot);
    if !entry.is_disabled(cx) {
      let handle = entry.state.focus_handle(cx);
      window.focus(&handle);
    }
    self.last_event = format!("target -> {}", slot.label()).into();
    cx.notify();
  }

  fn toggle_mode(&mut self, cx: &mut Context<Self>) {
    let slot = self.target;
    let state = self.entry(slot).state.clone();
    let next = cx.update_entity(&state, |input, cx| {
      let next = match input.mode() {
        InputMode::SingleLine => InputMode::MultiLine,
        InputMode::MultiLine => InputMode::SingleLine,
      };
      input.set_mode(next, cx);
      next
    });

    self.last_event =
      format!("{}: mode -> {}", slot.label(), mode_label(next)).into();
    cx.notify();
  }

  fn cycle_cursor_style(&mut self, cx: &mut Context<Self>) {
    let slot = self.target;
    let state = self.entry(slot).state.clone();
    let next = cx.update_entity(&state, |input, cx| {
      let next = match input.cursor_style() {
        CursorStyle::Underscore => CursorStyle::Block,
        CursorStyle::Block => CursorStyle::Bar,
        CursorStyle::Bar => CursorStyle::Underscore,
      };
      input.set_cursor_style(next, cx);
      next
    });

    self.last_event =
      format!("{}: cursor -> {}", slot.label(), cursor_style_label(next))
        .into();
    cx.notify();
  }

  fn toggle_placeholder(&mut self, cx: &mut Context<Self>) {
    let slot = self.target;
    let state = self.entry(slot).state.clone();
    let enabled = cx.update_entity(&state, |input, cx| {
      if input.placeholder().is_some() {
        input.clear_placeholder(cx);
        false
      } else {
        input.set_placeholder(slot.default_placeholder(), cx);
        true
      }
    });
    self.last_event = if enabled {
      format!("{}: set_placeholder()", slot.label()).into()
    } else {
      format!("{}: clear_placeholder()", slot.label()).into()
    };
    cx.notify();
  }

  fn toggle_state_disabled(&mut self, cx: &mut Context<Self>) {
    let slot = self.target;
    let state = self.entry(slot).state.clone();
    let next = cx.update_entity(&state, |input, cx| {
      let next = !input.is_disabled();
      input.set_disabled(next, cx);
      next
    });

    self.last_event =
      format!("{}: state.set_disabled({})", slot.label(), next).into();
    cx.notify();
  }

  fn toggle_element_disabled(&mut self, cx: &mut Context<Self>) {
    let slot = self.target;
    let entry = self.entry_mut(slot);
    let next = !entry.is_element_disabled;
    entry.is_element_disabled = next;

    self.last_event =
      format!("{}: Input::disabled({})", slot.label(), next).into();
    cx.notify();
  }

  fn apply_value_preset(
    &mut self,
    preset: ValuePreset,
    cx: &mut Context<Self>,
  ) {
    let slot = self.target;
    let state = self.entry(slot).state.clone();
    cx.update_entity(&state, |input, cx| input.set_value(preset.value(), cx));

    self.last_event =
      format!("{}: set_value({})", slot.label(), preset.label()).into();
    cx.notify();
  }

  fn clear_target(&mut self, cx: &mut Context<Self>) {
    let slot = self.target;
    let state = self.entry(slot).state.clone();
    cx.update_entity(&state, InputState::clear);

    self.last_event = format!("{}: clear()", slot.label()).into();
    cx.notify();
  }

  fn apply_selection(
    &mut self,
    preset: SelectionPreset,
    cx: &mut Context<Self>,
  ) {
    let slot = self.target;
    let selection = preset.selection();
    let state = self.entry(slot).state.clone();
    cx.update_entity(&state, |input, cx| input.set_selection(selection, cx));

    let range = selection.range();
    let dir = if selection.is_empty() {
      "collapsed"
    } else if selection.is_reversed() {
      "rev"
    } else {
      "fwd"
    };
    self.last_event = format!(
      "{}: set_selection({}..{}, {}, anchor={}, head={}, start={}, end={})",
      slot.label(),
      range.start,
      range.end,
      dir,
      selection.anchor,
      selection.head,
      selection.start(),
      selection.end(),
    )
    .into();
    cx.notify();
  }

  fn insert_snippet(
    &mut self,
    range: Option<Range<usize>>,
    snippet: &'static str,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    let slot = self.target;
    let state = self.entry(slot).state.clone();
    let label = match &range {
      Some(bytes) => {
        format!("insert_str({}..{}, {:?})", bytes.start, bytes.end, snippet)
      }
      None => format!("insert_str(cursor, {:?})", snippet),
    };
    cx.update_entity(&state, |input, cx| {
      input.insert_str(range, snippet, window, cx);
    });

    self.last_event = format!("{}: {}", slot.label(), label).into();
    cx.notify();
  }

  fn render_toolbar_controls(&self, cx: &Context<Self>) -> Div {
    let view = cx.entity();
    let target = self.entry(self.target);
    let target_state = target.state.read(cx);
    let mode = target_state.mode();
    let cursor_style = target_state.cursor_style();
    let has_placeholder = target_state.placeholder().is_some();
    let is_state_disabled = target_state.is_disabled();

    let target_btn = toolbar_button(
      format!("target: {}", target.slot.label()),
      ButtonTone::Active,
      {
        let view = view.clone();
        let next_slot = target.slot.next();
        move |window, cx| {
          view.update(cx, |this, cx| this.select_target(next_slot, window, cx));
        }
      },
    );

    let mode_btn = toolbar_button(
      format!("mode: {}", mode_label(mode)),
      ButtonTone::from_active(mode == InputMode::MultiLine),
      {
        let view = view.clone();
        move |_, cx| view.update(cx, InputExample::toggle_mode)
      },
    );

    let cursor_btn = toolbar_button(
      format!("cursor: {}", cursor_style_label(cursor_style)),
      ButtonTone::Normal,
      {
        let view = view.clone();
        move |_, cx| view.update(cx, InputExample::cycle_cursor_style)
      },
    );

    let placeholder_btn = toolbar_button(
      format!("ph: {}", if has_placeholder { "on" } else { "off" }),
      ButtonTone::from_active(has_placeholder),
      {
        let view = view.clone();
        move |_, cx| view.update(cx, InputExample::toggle_placeholder)
      },
    );

    let state_dis_btn = toolbar_button(
      format!(
        "state-dis: {}",
        if is_state_disabled { "on" } else { "off" }
      ),
      ButtonTone::from_active(is_state_disabled),
      {
        let view = view.clone();
        move |_, cx| view.update(cx, InputExample::toggle_state_disabled)
      },
    );

    let elem_dis_btn = toolbar_button(
      format!(
        "elem-dis: {}",
        if target.is_element_disabled {
          "on"
        } else {
          "off"
        }
      ),
      ButtonTone::from_active(target.is_element_disabled),
      {
        let view = view.clone();
        move |_, cx| view.update(cx, InputExample::toggle_element_disabled)
      },
    );

    let blur_btn = toolbar_button("blur", ButtonTone::Normal, {
      let view = view.clone();
      move |window, cx| {
        window.blur();
        view.update(cx, |this, cx| {
          this.last_event = "window.blur()".into();
          cx.notify();
        });
      }
    });

    div()
      .w_full()
      .flex()
      .flex_row()
      .flex_wrap()
      .flex_shrink(0.)
      .gap_x(1.)
      .px(1.)
      .child(div().px(1.).bg(rgb(BG_HEADER_PRIMARY)).child("ctrl"))
      .child(target_btn)
      .child(mode_btn)
      .child(cursor_btn)
      .child(placeholder_btn)
      .child(state_dis_btn)
      .child(elem_dis_btn)
      .child(blur_btn)
  }

  fn render_toolbar_actions(cx: &Context<Self>) -> Div {
    let view = cx.entity();

    let value_buttons = ValuePreset::ALL.into_iter().map(|preset| {
      let view = view.clone();
      toolbar_button(
        format!("val:{}", preset.label()),
        ButtonTone::Normal,
        move |_, cx| {
          view.update(cx, |this, cx| this.apply_value_preset(preset, cx));
        },
      )
    });

    let clear_btn = toolbar_button("clear", ButtonTone::Normal, {
      let view = view.clone();
      move |_, cx| view.update(cx, InputExample::clear_target)
    });

    let selection_buttons = SelectionPreset::ALL.into_iter().map(|preset| {
      let view = view.clone();
      toolbar_button(
        format!("sel:{}", preset.label()),
        ButtonTone::Normal,
        move |_, cx| {
          view.update(cx, |this, cx| this.apply_selection(preset, cx));
        },
      )
    });

    let insert_cursor_btn = toolbar_button("insert@cur", ButtonTone::Normal, {
      let view = view.clone();
      move |window, cx| {
        view.update(cx, |this, cx| {
          this.insert_snippet(None, " [東京🚀] ", window, cx);
        });
      }
    });

    let replace_range_btn = toolbar_button("repl:0..5", ButtonTone::Normal, {
      let view = view.clone();
      move |window, cx| {
        view.update(cx, |this, cx| {
          this.insert_snippet(Some(0..5), "DENE:", window, cx);
        });
      }
    });

    div()
      .w_full()
      .flex()
      .flex_row()
      .flex_wrap()
      .flex_shrink(0.)
      .gap_x(1.)
      .px(1.)
      .child(div().px(1.).bg(rgb(BG_HEADER_SECONDARY)).child("ops "))
      .children(value_buttons)
      .child(clear_btn)
      .children(selection_buttons)
      .child(insert_cursor_btn)
      .child(replace_range_btn)
  }

  fn render_input_card(
    &self,
    slot: InputSlot,
    height_mode: CardHeight,
    window: &Window,
    cx: &Context<Self>,
  ) -> Div {
    let entry = self.entry(slot);
    let state = entry.state.read(cx);
    let mode = state.mode();
    let cursor_style = state.cursor_style();
    let is_state_disabled = state.is_disabled();
    let is_focused = entry.state.focus_handle(cx).is_focused(window);
    let is_target = self.target == slot;
    let is_disabled = is_state_disabled || entry.is_element_disabled;

    let input_bg = if is_disabled {
      rgb(BG_INPUT_DISABLED)
    } else if is_focused {
      rgb(BG_INPUT_FOCUSED)
    } else {
      rgb(BG_INPUT)
    };

    let header_bg = if is_focused {
      rgb(BG_FOCUSED_BADGE)
    } else if is_target {
      rgb(BG_HEADER_PRIMARY)
    } else {
      rgb(BG_HEADER_SECONDARY)
    };

    let disabled_tag = match (is_state_disabled, entry.is_element_disabled) {
      (true, true) => " [state+elem dis]",
      (true, false) => " [state dis]",
      (false, true) => " [elem dis]",
      (false, false) => "",
    };

    let header_text = format!(
      "{} [tab:{}] {} {}{}",
      slot.label(),
      slot.tab_index(),
      mode_label(mode),
      cursor_style_label(cursor_style),
      disabled_tag,
    );

    let view = cx.entity();
    let header = div()
      .w_full()
      .min_w(0.)
      .overflow_hidden()
      .flex_shrink(0.)
      .px(1.)
      .bg(header_bg)
      .on_mouse_button_down(MouseButton::Left, move |_, window, cx| {
        cx.prevent_default();
        view.update(cx, |this, cx| this.select_target(slot, window, cx));
      })
      .child(header_text);

    let input = Input::new(&entry.state)
      .tab_index(slot.tab_index())
      .disabled(entry.is_element_disabled)
      .w_full()
      .min_w(10.)
      .bg(input_bg);

    let input = match height_mode {
      CardHeight::Auto => match mode {
        InputMode::SingleLine => input.min_h(3.).max_h(3.),
        InputMode::MultiLine => input.min_h(6.).max_h(6.),
      },
      CardHeight::Pair => match mode {
        InputMode::SingleLine => input.min_h(3.).max_h(3.),
        InputMode::MultiLine => input.min_h(5.).max_h(5.),
      },
      CardHeight::Grow => match mode {
        InputMode::SingleLine => input.min_h(3.).max_h(3.),
        InputMode::MultiLine => input.flex_grow(1.).flex_basis(0.).min_h(5.),
      },
    };

    let card = div().flex().flex_col().min_w(0.).child(header).child(input);

    match height_mode {
      CardHeight::Grow => card.w_full().flex_grow(1.).flex_basis(0.).min_h(6.),
      CardHeight::Auto => card.w_full().flex_shrink(0.),
      CardHeight::Pair => card.flex_grow(1.).flex_basis(0.),
    }
  }

  fn render_inputs_column(&self, window: &Window, cx: &Context<Self>) -> Div {
    let playground = self.render_input_card(
      InputSlot::Playground,
      CardHeight::Auto,
      window,
      cx,
    );

    let unicode_and_tab_zero = div()
      .w_full()
      .flex()
      .flex_row()
      .flex_shrink(0.)
      .gap_x(1.)
      .child(self.render_input_card(
        InputSlot::Unicode,
        CardHeight::Pair,
        window,
        cx,
      ))
      .child(self.render_input_card(
        InputSlot::TabZero,
        CardHeight::Pair,
        window,
        cx,
      ));

    let multiline = self.render_input_card(
      InputSlot::MultiLine,
      CardHeight::Grow,
      window,
      cx,
    );

    let disabled_pair = div()
      .w_full()
      .flex()
      .flex_row()
      .flex_shrink(0.)
      .gap_x(1.)
      .child(self.render_input_card(
        InputSlot::StateDisabled,
        CardHeight::Pair,
        window,
        cx,
      ))
      .child(self.render_input_card(
        InputSlot::ElementDisabled,
        CardHeight::Pair,
        window,
        cx,
      ));

    div()
      .flex()
      .flex_col()
      .flex_grow(1.)
      .flex_basis(0.)
      .min_w(0.)
      .min_h(0.)
      .px(1.)
      .child(playground)
      .child(unicode_and_tab_zero)
      .child(multiline)
      .child(disabled_pair)
  }

  fn render_status_bar(&self, cx: &Context<Self>) -> Div {
    let inspect_slot = self.focused.unwrap_or(self.target);
    let inspect_state = self.entry(inspect_slot).state.read(cx);
    let selection = inspect_state.selection();
    let selection_label = if selection.is_empty() {
      format!("@{}", selection.head)
    } else {
      let range = selection.range();
      let dir = if selection.is_reversed() {
        "rev"
      } else {
        "fwd"
      };
      format!("{}..{} ({})", range.start, range.end, dir)
    };

    let focus_label = self.focused.map_or("none", InputSlot::label);

    let summary_row = div()
      .w_full()
      .min_w(0.)
      .overflow_hidden()
      .flex()
      .flex_row()
      .justify_between()
      .px(1.)
      .bg(rgb(BG_STATUS))
      .child(format!(
        "focus: {} | target: {} | sel({}): {}",
        focus_label,
        self.target.label(),
        inspect_slot.label(),
        selection_label,
      ))
      .child(format!(
        "changes: {} | submits: {}",
        self.change_count, self.submit_count
      ));

    let event_row = div()
      .w_full()
      .min_w(0.)
      .overflow_hidden()
      .flex()
      .flex_row()
      .justify_between()
      .gap_x(2.)
      .px(1.)
      .bg(rgb(BG_STATUS))
      .child(
        div()
          .min_w(0.)
          .overflow_hidden()
          .child(format!("event: {}", self.last_event)),
      )
      .child(
        div()
          .min_w(0.)
          .overflow_hidden()
          .child(format!("last submit: {}", self.last_submit)),
      );

    div()
      .w_full()
      .flex()
      .flex_col()
      .flex_shrink(0.)
      .child(summary_row)
      .child(event_row)
  }
}
impl Render for InputExample {
  fn render(
    &mut self,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> impl IntoElement {
    let toolbar_controls = self.render_toolbar_controls(cx);
    let toolbar_actions = Self::render_toolbar_actions(cx);
    let inputs_column = self.render_inputs_column(window, cx);
    let cheatsheet = render_cheatsheet();
    let status_bar = self.render_status_bar(cx);

    div()
      .size_full()
      .bg(rgb(BG_APP))
      .on_action(|_: &FocusNext, window, _| window.focus_next())
      .on_action(|_: &FocusPrev, window, _| window.focus_prev())
      .flex()
      .flex_col()
      .child(toolbar_controls)
      .child(toolbar_actions)
      .child(
        div()
          .w_full()
          .flex()
          .flex_row()
          .flex_grow(1.)
          .flex_basis(0.)
          .min_h(0.)
          .child(inputs_column)
          .child(cheatsheet),
      )
      .child(status_bar)
  }
}

#[derive(Debug)]
struct InputEntry {
  slot: InputSlot,
  state: Entity<InputState>,
  is_element_disabled: bool,
}
impl InputEntry {
  fn is_disabled(&self, cx: &App) -> bool {
    self.is_element_disabled || self.state.read(cx).is_disabled()
  }
}

#[derive(Debug)]
#[derive(Clone, Copy)]
#[derive(PartialEq, Eq)]
enum InputSlot {
  Playground,
  Unicode,
  TabZero,
  MultiLine,
  StateDisabled,
  ElementDisabled,
}
impl InputSlot {
  const ALL: [Self; INPUT_COUNT] = [
    Self::Playground,
    Self::Unicode,
    Self::TabZero,
    Self::MultiLine,
    Self::StateDisabled,
    Self::ElementDisabled,
  ];

  const fn index(self) -> usize {
    match self {
      Self::Playground => 0,
      Self::Unicode => 1,
      Self::TabZero => 2,
      Self::MultiLine => 3,
      Self::StateDisabled => 4,
      Self::ElementDisabled => 5,
    }
  }

  const fn next(self) -> Self {
    match self {
      Self::Playground => Self::Unicode,
      Self::Unicode => Self::TabZero,
      Self::TabZero => Self::MultiLine,
      Self::MultiLine => Self::StateDisabled,
      Self::StateDisabled => Self::ElementDisabled,
      Self::ElementDisabled => Self::Playground,
    }
  }

  const fn label(self) -> &'static str {
    match self {
      Self::Playground => "playground",
      Self::Unicode => "unicode",
      Self::TabZero => "tab-zero",
      Self::MultiLine => "multiline",
      Self::StateDisabled => "state-dis",
      Self::ElementDisabled => "elem-dis",
    }
  }

  const fn tab_index(self) -> isize {
    match self {
      // placed visually after playground to show tab_index controls order.
      Self::TabZero => 0,
      Self::Playground => 1,
      Self::Unicode => 2,
      Self::MultiLine => 3,
      Self::StateDisabled => 4,
      Self::ElementDisabled => 5,
    }
  }

  const fn default_placeholder(self) -> &'static str {
    match self {
      Self::Playground => {
        "type here... (return submits, click toolbar to toggle features)"
      }
      Self::Unicode => "日本語 / café / 🚀 unicode placeholder",
      Self::TabZero => {
        "empty input (tab:0) — focus shows cursor on placeholder"
      }
      Self::MultiLine => {
        "multiline placeholder line 1\nsecond dimmed line\nctrl-return or alt-return submits"
      }
      Self::StateDisabled => "state-disabled placeholder",
      Self::ElementDisabled => "element-disabled placeholder",
    }
  }
}

#[derive(Debug)]
#[derive(Clone, Copy)]
#[derive(PartialEq, Eq)]
enum CardHeight {
  Auto,
  Pair,
  Grow,
}

#[derive(Debug)]
#[derive(Clone, Copy)]
#[derive(PartialEq, Eq)]
enum ButtonTone {
  Normal,
  Active,
}
impl ButtonTone {
  const fn from_active(is_active: bool) -> Self {
    if is_active {
      Self::Active
    } else {
      Self::Normal
    }
  }
}

#[derive(Debug)]
#[derive(Clone, Copy)]
#[derive(PartialEq, Eq)]
enum ValuePreset {
  Short,
  LongScroll,
  MultiLine,
  Unicode,
  Crlf,
}
impl ValuePreset {
  const ALL: [Self; 5] = [
    Self::Short,
    Self::LongScroll,
    Self::MultiLine,
    Self::Unicode,
    Self::Crlf,
  ];

  const fn label(self) -> &'static str {
    match self {
      Self::Short => "short",
      Self::LongScroll => "long",
      Self::MultiLine => "multi",
      Self::Unicode => "uni",
      Self::Crlf => "crlf",
    }
  }

  const fn value(self) -> &'static str {
    match self {
      Self::Short => SAMPLE_SHORT,
      Self::LongScroll => SAMPLE_LONG_SCROLL,
      Self::MultiLine => SAMPLE_MULTILINE,
      Self::Unicode => SAMPLE_UNICODE,
      Self::Crlf => SAMPLE_CRLF,
    }
  }
}

#[derive(Debug)]
#[derive(Clone, Copy)]
#[derive(PartialEq, Eq)]
enum SelectionPreset {
  Forward,
  Reversed,
  GraphemeClamp,
  CollapseStart,
}
impl SelectionPreset {
  const ALL: [Self; 4] = [
    Self::Forward,
    Self::Reversed,
    Self::GraphemeClamp,
    Self::CollapseStart,
  ];

  const fn label(self) -> &'static str {
    match self {
      Self::Forward => "0..6",
      Self::Reversed => "rev",
      Self::GraphemeClamp => "clamp",
      Self::CollapseStart => "0",
    }
  }

  const fn selection(self) -> Selection {
    match self {
      Self::Forward => Selection::new(0, 6),
      Self::Reversed => Selection::new(12, 4),
      // odd byte offsets exercise clamping onto valid UTF-8 grapheme bounds.
      Self::GraphemeClamp => Selection::new(1, 9),
      Self::CollapseStart => Selection::collapsed(0),
    }
  }
}

#[derive(Debug)]
#[derive(Clone, Copy)]
enum CheatsheetRow {
  Section(&'static str),
  Binding {
    keys: &'static str,
    desc: &'static str,
  },
}

fn create_entry(
  slot: InputSlot,
  window: &mut Window,
  cx: &mut Context<InputExample>,
) -> InputEntry {
  let (
    mode,
    cursor_style,
    initial_value,
    is_state_disabled,
    is_element_disabled,
  ) = match slot {
    InputSlot::Playground => (
      InputMode::SingleLine,
      CursorStyle::Underscore,
      Some(SAMPLE_LONG_SCROLL),
      false,
      false,
    ),
    InputSlot::Unicode => (
      InputMode::SingleLine,
      CursorStyle::Bar,
      Some(SAMPLE_UNICODE),
      false,
      false,
    ),
    InputSlot::TabZero => (
      InputMode::SingleLine,
      CursorStyle::Underscore,
      None,
      false,
      false,
    ),
    InputSlot::MultiLine => (
      InputMode::MultiLine,
      CursorStyle::Block,
      Some(SAMPLE_MULTILINE),
      false,
      false,
    ),
    InputSlot::StateDisabled => (
      InputMode::SingleLine,
      CursorStyle::Underscore,
      Some("disabled via InputState::set_disabled(true)"),
      true,
      false,
    ),
    InputSlot::ElementDisabled => (
      InputMode::SingleLine,
      CursorStyle::Underscore,
      Some("disabled via Input::disabled(true)"),
      false,
      true,
    ),
  };

  let placeholder = slot.default_placeholder();
  let state = cx.new_entity(|cx| {
    let mut input = InputState::new(window, cx);
    input.set_mode(mode, cx);
    input.set_cursor_style(cursor_style, cx);
    input.set_placeholder(placeholder, cx);
    if let Some(value) = initial_value {
      input.set_value(value, cx);
    }
    if is_state_disabled {
      input.set_disabled(true, cx);
    }
    input
  });

  InputEntry {
    slot,
    state,
    is_element_disabled,
  }
}

fn subscribe_entry(
  entry: &InputEntry,
  window: &mut Window,
  cx: &mut Context<InputExample>,
) {
  let slot = entry.slot;
  let view = cx.entity();
  cx.on_event(&entry.state, move |_, event: &InputEvent, cx| {
    view.update(cx, |this, cx| {
      match event {
        InputEvent::Change => {
          this.change_count += 1;
          this.last_event = format!("{}: Change", slot.label()).into();
        }
        InputEvent::Submit(text) => {
          this.submit_count += 1;
          let preview = format_submit_preview(text);
          tracing::info!(slot = slot.label(), value = %text, "input submitted");
          this.last_submit = format!("[{}] {}", slot.label(), preview).into();
          this.last_event =
            format!("{}: Submit({} bytes)", slot.label(), text.len()).into();
        }
      }
      cx.notify();
    });
    true
  });

  let focus_handle = entry.state.focus_handle(cx);
  cx.on_focus(&focus_handle, window, move |this, _, cx| {
    this.focused = Some(slot);
    this.target = slot;
    this.last_event = format!("focus: {}", slot.label()).into();
    cx.notify();
    true
  });
  cx.on_blur(&focus_handle, window, move |this, _, cx| {
    if this.focused == Some(slot) {
      this.focused = None;
    }
    this.last_event = format!("blur: {}", slot.label()).into();
    cx.notify();
    true
  });
}

fn render_cheatsheet() -> Div {
  let rows = CHEATSHEET_ROWS.iter().map(|row| match *row {
    CheatsheetRow::Section(title) => div()
      .w_full()
      .px(1.)
      .bg(rgb(BG_HEADER_PRIMARY))
      .child(title),
    CheatsheetRow::Binding { keys, desc } => {
      div().w_full().px(1.).child(format!("{:<17}{}", keys, desc))
    }
  });

  div()
    .border()
    .overflow_hidden()
    .flex()
    .flex_col()
    .flex_shrink(0.)
    .min_w(38.)
    .max_w(38.)
    .bg(rgb(BG_INPUT))
    .child(
      div()
        .w_full()
        .px(1.)
        .bg(rgb(BG_HEADER_SECONDARY))
        .child("input keybindings (all 28)"),
    )
    .children(rows)
}

fn toolbar_button<S, F>(label: S, tone: ButtonTone, on_click: F) -> Div
where
  S: IntoElement,
  F: 'static + Fn(&mut Window, &mut App),
{
  let bg: Rgb = match tone {
    ButtonTone::Normal => rgb(BG_BUTTON),
    ButtonTone::Active => rgb(BG_BUTTON_ACTIVE),
  };

  div()
    .px(1.)
    .bg(bg)
    .on_mouse_button_down(MouseButton::Left, move |_, window, cx| {
      // keep focus on the active input when clicking toolbar controls.
      cx.prevent_default();
      on_click(window, cx);
    })
    .child(label)
}

fn format_submit_preview(text: &str) -> String {
  // escape newlines so multiline submissions stay on a single status row.
  let escaped = text.replace('\n', "\\n");
  let mut preview = String::new();
  let mut chars = escaped.chars();
  for ch in chars.by_ref().take(SUBMIT_PREVIEW_CHARS) {
    preview.push(ch);
  }
  if chars.next().is_some() {
    preview.push_str("...");
  }
  format!("\"{}\"", preview)
}

const fn mode_label(mode: InputMode) -> &'static str {
  match mode {
    InputMode::SingleLine => "single",
    InputMode::MultiLine => "multi",
  }
}

const fn cursor_style_label(style: CursorStyle) -> &'static str {
  match style {
    CursorStyle::Bar => "bar",
    CursorStyle::Block => "block",
    CursorStyle::Underscore => "under",
  }
}
