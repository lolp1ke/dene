// SPDX-License-Identifier: Apache-2.0

use std::{rc::Rc, sync::Arc};

use anyhow::Context as _;
use smallvec::SmallVec;

use crate::{
  Action, DispatchContextEntry, is_ident_char, is_ident_start_char,
  remove_whitespace,
};

#[derive(Debug)]
#[derive(derive_more::Deref, derive_more::DerefMut)]
#[derive(Default)]
pub struct Keybinds(pub(crate) Vec<Keybind>);
impl Keybinds {
  pub(crate) fn match_input(
    &self,
    input: &[&Keystroke],
  ) -> (SmallVec<[&Keybind; 1]>, bool) {
    let mut exact = SmallVec::<[&Keybind; 1]>::new();
    let mut has_pending = false;

    for binding in &self.0 {
      if !binding.match_keystrokes(input) {
        continue;
      }

      if input.len() == binding.keystrokes.len() {
        exact.push(binding);
      } else {
        has_pending = true;
      }
    }

    (exact, has_pending)
  }
}

#[derive(Debug)]
pub struct Keybind {
  pub action: Box<dyn Action>,
  pub keystrokes: SmallVec<[Keystroke; 2]>,
  pub key_context: Option<Rc<KeybindContextPredicate>>,
}
impl Keybind {
  pub(crate) fn new<A, I>(
    action: A,
    keystrokes: I,
    key_context: Option<&str>,
  ) -> Self
  where
    A: Action,
    I: IntoIterator<Item = anyhow::Result<Keystroke>>,
  {
    Self {
      action: Box::new(action),
      // TODO: send warning
      keystrokes: keystrokes.into_iter().flatten().collect(),
      key_context: key_context
        .map(KeybindContextPredicate::parse)
        .and_then(|k| k.map(Rc::new).ok()),
    }
  }
  fn match_keystrokes(&self, input: &[&Keystroke]) -> bool {
    if input.len() > self.keystrokes.len() {
      return false;
    }

    for (target, input) in self.keystrokes.iter().zip(input.iter()) {
      if target.key != input.key || target.modifiers != input.modifiers {
        return false;
      }
    }
    true
  }
  pub(crate) fn matches_contexts(
    &self,
    contexts: &[DispatchContextEntry],
  ) -> bool {
    match &self.key_context {
      Some(context) => context.matches(contexts),
      None => true,
    }
  }
}

#[derive(Debug)]
#[derive(Clone)]
pub enum KeybindContextPredicate {
  Ident(Arc<str>),
  Eq(Arc<str>, Arc<str>),
  Neq(Arc<str>, Arc<str>),
  Not(Box<Self>),
  And(Box<Self>, Box<Self>),
  Or(Box<Self>, Box<Self>),
}
impl KeybindContextPredicate {
  pub(crate) fn parse(src: &str) -> anyhow::Result<Self> {
    let src = remove_whitespace(src);
    let (this, rest) = Self::parse_expr(src, 0)?;
    if !rest.is_empty() {
      anyhow::bail!("unexpected end: {}", rest);
    }
    Ok(this)
  }

  fn parse_expr(
    mut src: &str,
    min_precendence: u32,
  ) -> anyhow::Result<(Self, &str)> {
    type Op = fn(
      KeybindContextPredicate,
      KeybindContextPredicate,
    ) -> anyhow::Result<KeybindContextPredicate>;
    let (mut lhs, rest) = Self::parse_primary(src)?;
    src = rest;

    'parse: loop {
      for (operator, precendence, constructor) in [
        ("||", PRECENDENCE_OR, Self::new_or as Op),
        ("&&", PRECENDENCE_AND, Self::new_and),
        ("==", PRECENDENCE_EQ, Self::new_eq),
        ("!=", PRECENDENCE_NEQ, Self::new_neq),
      ] {
        if src.starts_with(operator) && precendence >= min_precendence {
          src = remove_whitespace(&src[operator.len()..]);
          let (rhs, rest) = Self::parse_expr(src, precendence)?;
          lhs = (constructor)(lhs, rhs)?;
          src = rest;
          continue 'parse;
        }
      }

      break 'parse;
    }

    Ok((lhs, src))
  }

  fn parse_primary(mut src: &str) -> anyhow::Result<(Self, &str)> {
    let next = src.chars().next().context("unexpected end")?;

    match next {
      '!' => {
        src = &src[1..];
        let (context, rest) = Self::parse_expr(src, PRECENDENCE_NOT)?;
        Ok((Self::Not(Box::new(context)), rest))
      }
      ch if is_ident_start_char(ch) => {
        let len = src.find(|ch| !is_ident_char(ch)).unwrap_or(src.len());
        let (ident, rest) = src.split_at(len);
        src = remove_whitespace(rest);
        Ok((Self::Ident(ident.into()), src))
      }
      _ => anyhow::bail!("unexpected char: {}", next),
    }
  }

  #[allow(clippy::unnecessary_wraps)]
  fn new_or(self, other: Self) -> anyhow::Result<Self> {
    Ok(Self::Or(Box::new(self), Box::new(other)))
  }
  #[allow(clippy::unnecessary_wraps)]
  fn new_and(self, other: Self) -> anyhow::Result<Self> {
    Ok(Self::And(Box::new(self), Box::new(other)))
  }
  #[allow(clippy::needless_pass_by_value)]
  fn new_eq(self, other: Self) -> anyhow::Result<Self> {
    if let (Self::Ident(lhs), Self::Ident(rhs)) = (&self, &other) {
      Ok(Self::Eq(lhs.clone(), rhs.clone()))
    } else {
      anyhow::bail!("Idents are expected; found: {:?} = {:?}", self, other)
    }
  }
  #[allow(clippy::needless_pass_by_value)]
  fn new_neq(self, other: Self) -> anyhow::Result<Self> {
    if let (Self::Ident(lhs), Self::Ident(rhs)) = (&self, &other) {
      Ok(Self::Neq(lhs.clone(), rhs.clone()))
    } else {
      anyhow::bail!("Idents are expected; found: {:?} = {:?}", self, other)
    }
  }

  fn matches(&self, contexts: &[DispatchContextEntry]) -> bool {
    match self {
      Self::Ident(key) => contexts.iter().any(|context| context.key.eq(key)),
      Self::Eq(key, value) => contexts.iter().any(|context| {
        context.key.eq(key) && context.value.as_deref() == Some(value)
      }),
      Self::Neq(key, value) => {
        !Self::Eq(key.clone(), value.clone()).matches(contexts)
      }
      Self::Not(predicate) => !predicate.matches(contexts),
      Self::And(lhs, rhs) => lhs.matches(contexts) && rhs.matches(contexts),
      Self::Or(lhs, rhs) => lhs.matches(contexts) || rhs.matches(contexts),
    }
  }
}

#[derive(Debug)]
#[derive(Clone)]
pub struct Keystroke {
  pub(crate) modifiers: Modifiers,
  pub(crate) key: Arc<str>,
  pub(crate) key_char: Option<Arc<str>>,
}
impl Keystroke {
  /// # Errors
  ///
  /// throws an error on invalid keybind input
  pub fn parse(source: &str) -> anyhow::Result<Self> {
    let mut modifiers = Modifiers::empty();
    let mut key = None;
    let mut key_char = None;

    let mut components = source.split('-').peekable();

    while let Some(component) = components.next() {
      if component.eq_ignore_ascii_case("ctrl") {
        modifiers |= Modifiers::CONTROL;
        continue;
      }
      if component.eq_ignore_ascii_case("alt") {
        modifiers |= Modifiers::ALT;
        continue;
      }
      if component.eq_ignore_ascii_case("shift") {
        modifiers |= Modifiers::SHIFT;
        continue;
      }
      if component.eq_ignore_ascii_case("meta")
        || component.eq_ignore_ascii_case("cmd")
        || component.eq_ignore_ascii_case("super")
        || component.eq_ignore_ascii_case("win")
      {
        modifiers |= Modifiers::META;
        continue;
      }

      let mut key_str = component.to_string();

      if let Some(next) = components.peek() {
        if next.is_empty() && source.ends_with('-') {
          key = Some(String::from("-"));
          break;
        } else if next.len() > 1 && next.starts_with('>') {
          key = Some(key_str.clone());
          components.next();
        } else {
          anyhow::bail!("Invalid keystroke: {}", source);
        }
        continue;
      }

      if component.len() == 1 && component.as_bytes()[0].is_ascii_uppercase() {
        modifiers |= Modifiers::SHIFT;
        key_str.make_ascii_lowercase();
      } else {
        key_str.make_ascii_lowercase();
      }

      key = Some(key_str.clone());
      if modifiers.contains(Modifiers::SHIFT) {
        key_char = Some(key_str.to_uppercase().clone());
      } else {
        key_char = Some(key_str.to_lowercase().clone());
      }
    }

    let key = key
      .ok_or_else(|| anyhow::anyhow!("Invalid keystroke: {}", source))?
      .into();
    let key_char = key_char.and_then(|key_char| {
      if key_char.len() == 1 {
        Some(key_char.into())
      } else {
        None
      }
    });

    Ok(Self {
      modifiers,
      key,
      key_char,
    })
  }
}

bitflags::bitflags! {
  #[derive(Debug)]
  #[derive(Clone, Copy)]
  #[derive(PartialEq)]
  pub struct Modifiers: u32 {
    const NONE = 1 << 0;
    const SHIFT = 1 << 1;
    const CONTROL = 1 << 2;
    const ALT = 1 << 3;
    const META = 1 << 4;
  }
}
impl From<crossterm::event::KeyModifiers> for Modifiers {
  fn from(value: crossterm::event::KeyModifiers) -> Self {
    use crossterm::event::KeyModifiers;
    let mut this = Self::NONE;
    if value.intersects(KeyModifiers::SHIFT) {
      this |= Self::SHIFT;
    }
    if value.intersects(KeyModifiers::CONTROL) {
      this |= Self::CONTROL;
    }
    if value.intersects(KeyModifiers::ALT) {
      this |= Self::ALT;
    }
    if value.intersects(
      KeyModifiers::HYPER | KeyModifiers::META | KeyModifiers::SUPER,
    ) {
      this |= Self::META;
    }
    this
  }
}

const PRECENDENCE_OR: u32 = 2;
const PRECENDENCE_AND: u32 = 3;
const PRECENDENCE_EQ: u32 = 4;
const PRECENDENCE_NEQ: u32 = 4;
const PRECENDENCE_NOT: u32 = 5;
