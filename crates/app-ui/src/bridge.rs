//! Tokio-to-GPUI async bridge.
//!
//! Stores a multi-threaded `tokio::runtime::Runtime` inside a GPUI `Global` (`TokioBridge`)
//! and provides safe helpers to run Tokio futures in the background and deliver results
//! back onto GPUI's foreground thread to update `Entity` state and trigger `cx.notify()`.

use std::future::Future;
use std::time::{Duration, Instant};

use gpui::{App, Context, Global};
use tokio::runtime::{Builder, Runtime};

/// Global wrapper holding MediaHub's multi-threaded Tokio runtime.
pub struct TokioBridge {
    runtime: Runtime,
}

impl Global for TokioBridge {}

impl TokioBridge {
    /// Initializes the multi-threaded Tokio runtime and stores it as a GPUI `Global`.
    pub fn init(cx: &mut App) {
        let runtime = Builder::new_multi_thread()
            .worker_threads(4)
            .thread_name("mediahub-tokio")
            .enable_all()
            .build()
            .expect("failed to initialize Tokio multi-threaded runtime");

        cx.set_global(Self { runtime });
    }

    /// Returns a reference to the global `TokioBridge`.
    pub fn global(cx: &App) -> &Self {
        cx.global::<Self>()
    }

    /// Runs a short startup future to completion on the Tokio runtime (used only during app bootstrap).
    pub fn block_on<F: Future>(&self, future: F) -> F::Output {
        self.runtime.block_on(future)
    }

    /// Spawns a detached background future onto Tokio without needing a UI callback.
    pub fn spawn_detached<F>(cx: &App, future: F)
    where
        F: Future<Output = ()> + Send + 'static,
    {
        Self::global(cx).runtime.handle().spawn(future);
    }

    /// Spawns a future onto Tokio and delivers its output back to GPUI's foreground thread,
    /// invoking `on_complete` with mutable access to the entity `E` and automatically calling
    /// `cx.notify()`.
    pub fn spawn_for_entity<E, F, T, U>(cx: &mut Context<E>, future: F, on_complete: U)
    where
        E: 'static,
        F: Future<Output = T> + Send + 'static,
        T: Send + 'static,
        U: FnOnce(&mut E, T, &mut Context<E>) + 'static,
    {
        let (tx, rx) = async_channel::bounded::<T>(1);
        let handle = Self::global(cx).runtime.handle().clone();

        handle.spawn(async move {
            let output = future.await;
            let _ = tx.send(output).await;
        });

        cx.spawn(async move |this, cx| {
            if let Ok(result) = rx.recv().await {
                let _ = this.update(cx, |entity, cx| {
                    on_complete(entity, result, cx);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// Runs a verifiable 300ms async task on the Tokio thread pool without blocking GPUI.
    /// Returns `(elapsed_ms, worker_thread_name)`.
    pub async fn smoke_test_task() -> (u128, String) {
        let started = Instant::now();
        tokio::time::sleep(Duration::from_millis(300)).await;
        let elapsed_ms = started.elapsed().as_millis();
        let thread_name = std::thread::current()
            .name()
            .unwrap_or("tokio-worker")
            .to_string();
        (elapsed_ms, thread_name)
    }
}
