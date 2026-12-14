#![allow(dead_code)] // Foundation: full surface consumed by later UI tasks.
//! Async runtime bridge between GPUI and Tokio.
//!
//! GPUI owns the UI thread; engines run on a multi-threaded Tokio
//! runtime. Work is spawned on Tokio, results travel back over a
//! channel, and entity updates happen on the UI thread. No
//! blocking I/O or network call ever runs on the UI thread.

use std::future::Future;

use gpui::{App, Context, Global};
use tokio::runtime::{Builder, Runtime};
use tokio::task::AbortHandle;

/// Owns the Tokio runtime as a GPUI global.
pub struct TokioBridge {
    runtime: Runtime,
}

impl Global for TokioBridge {}

impl TokioBridge {
    /// Build the runtime and store it as a global. Call once,
    /// during application bootstrap.
    pub fn init(cx: &mut App) {
        let runtime = Builder::new_multi_thread()
            .worker_threads(4)
            .thread_name("mh-v3-tokio")
            .enable_all()
            .build()
            .expect("failed to build the Tokio runtime");
        cx.set_global(Self { runtime });
    }

    pub fn global(cx: &App) -> &Self {
        cx.global::<Self>()
    }

    /// Run a future to completion on the runtime. Bootstrap only:
    /// this blocks the calling thread, so it must never be called
    /// from UI event handlers or rendering.
    pub fn block_on<F: Future>(&self, future: F) -> F::Output {
        self.runtime.block_on(future)
    }

    /// Spawn background work with no owner and no result.
    pub fn spawn_detached<F>(cx: &App, future: F)
    where
        F: Future<Output = ()> + Send + 'static,
    {
        Self::global(cx).runtime.spawn(future);
    }

    /// Spawn work on Tokio and deliver its result to an entity on
    /// the UI thread, then notify observers.
    pub fn spawn_for_entity<E, F, T, U>(cx: &mut Context<E>, future: F, on_complete: U)
    where
        E: 'static,
        F: Future<Output = T> + Send + 'static,
        T: Send + 'static,
        U: FnOnce(&mut E, T, &mut Context<E>) + 'static,
    {
        let _ = Self::spawn_abortable(cx, future, on_complete);
    }

    /// Like `spawn_for_entity`, but returns an `AbortHandle` so a
    /// superseded fetch (fast navigation, a newer search) can be
    /// cancelled cleanly instead of delivering a stale result.
    pub fn spawn_abortable<E, F, T, U>(
        cx: &mut Context<E>,
        future: F,
        on_complete: U,
    ) -> AbortHandle
    where
        E: 'static,
        F: Future<Output = T> + Send + 'static,
        T: Send + 'static,
        U: FnOnce(&mut E, T, &mut Context<E>) + 'static,
    {
        let (sender, receiver) = async_channel::bounded::<T>(1);
        let handle = Self::global(cx)
            .runtime
            .spawn(async move {
                let result = future.await;
                let _ = sender.send(result).await;
            })
            .abort_handle();
        cx.spawn(async move |entity, cx| {
            if let Ok(result) = receiver.recv().await {
                let _ = entity.update(cx, |entity, cx| {
                    on_complete(entity, result, cx);
                    cx.notify();
                });
            }
        })
        .detach();
        handle
    }
}
