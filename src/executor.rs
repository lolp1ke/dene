// SPDX-License-Identifier: Apache-2.0

use std::{
  pin::Pin,
  sync::Arc,
  task::{Context, Poll},
};

use tokio::runtime::Handle;

#[derive(Debug)]
#[derive(Clone)]
pub(crate) struct ForegroundExecutor;
impl ForegroundExecutor {
  pub(crate) fn new() -> Self {
    Self
  }

  #[expect(
    clippy::unused_self,
    reason = "keeps executor method shape consistent with BackgroundExecutor"
  )]
  pub(crate) fn spawn<Fut, R>(&self, future: Fut) -> Task<R>
  where
    Fut: 'static + Future<Output = R>,
    R: 'static,
  {
    Task(TaskState::Spawned(Some(tokio::task::spawn_local(future))))
  }
}

#[derive(Debug)]
#[derive(Clone)]
pub(crate) struct BackgroundExecutor {
  dispatcher: Arc<Handle>,
}
impl BackgroundExecutor {
  pub(crate) fn new(dispatcher: Arc<Handle>) -> Self {
    Self { dispatcher }
  }

  pub(crate) fn spawn<Fut>(&self, future: Fut) -> Task<Fut::Output>
  where
    Fut: 'static + Future + Send,
    Fut::Output: 'static + Send,
  {
    Task(TaskState::Spawned(Some(self.dispatcher.spawn(future))))
  }
}

#[must_use = "dropping a task cancels it; await it, store it, or call `detach`"]
#[derive(Debug)]
pub struct Task<T>(TaskState<T>);
impl<T> Task<T> {
  pub const fn ready(val: T) -> Self {
    Self(TaskState::Ready(Some(val)))
  }

  pub fn detach(mut self) {
    if let TaskState::Spawned(task) = &mut self.0 {
      _ = task.take();
    }
  }
}
// Task never projects a pin to T: JoinHandle<T> is Unpin, and Ready moves T
// out on completion.
impl<T> Unpin for Task<T> {}
impl<T> Drop for Task<T> {
  fn drop(&mut self) {
    if let TaskState::Spawned(task) = &mut self.0
      && let Some(task) = task
    {
      task.abort();
    }
  }
}
impl<T> Future for Task<T> {
  type Output = T;

  fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
    match &mut self.get_mut().0 {
      TaskState::Ready(val) => {
        Poll::Ready(val.take().expect("task polled after completion"))
      }
      TaskState::Spawned(slot) => {
        let handle = slot.as_mut().expect("task polled after completion");
        match Pin::new(handle).poll(cx) {
          Poll::Pending => Poll::Pending,
          Poll::Ready(Ok(val)) => {
            _ = slot.take();
            Poll::Ready(val)
          }
          Poll::Ready(Err(err)) => {
            _ = slot.take();
            if err.is_panic() {
              std::panic::resume_unwind(err.into_panic());
            }
            panic!("task cancelled externally: {}", err);
          }
        }
      }
    }
  }
}

#[derive(Debug)]
enum TaskState<T> {
  Ready(Option<T>),
  Spawned(Option<tokio::task::JoinHandle<T>>),
}
