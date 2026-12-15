//! Thin GPUI adapter over `mh_thumbnails::ThumbnailEngine`.
//! All HTTP, disk, coalescing, and eviction logic stays in the
//! engine; this entity only mirrors per-URL state for rendering
//! and notifies when a fetch lands.

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Duration;

use gpui::{Context, Entity};
use mh_thumbnails::ThumbnailEngine;

use crate::bridge::TokioBridge;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ThumbState {
    Loading,
    Ready(PathBuf),
    Failed,
}

pub struct ThumbCache {
    engine: ThumbnailEngine,
    states: HashMap<String, ThumbState>,
    /// True while a batched notify is already scheduled, so a
    /// grid of thumbnails landing together repaints once, not
    /// once per image.
    notify_scheduled: bool,
}

pub type ThumbCacheEntity = Entity<ThumbCache>;

impl ThumbCache {
    pub fn new(engine: ThumbnailEngine) -> Self {
        Self {
            engine,
            states: HashMap::new(),
            notify_scheduled: false,
        }
    }

    /// Current state for `url`, starting a background fetch on a
    /// miss. A disk hit returns `Ready` synchronously; a miss
    /// returns `Loading` and the entity notifies when the fetch
    /// completes. Repeated requests never start duplicate work:
    /// the state map short-circuits here and the engine coalesces
    /// concurrent fetches underneath.
    pub fn get_or_request(&mut self, url: &str, cx: &mut Context<Self>) -> ThumbState {
        let key = url.trim().to_string();
        if let Some(state) = self.states.get(&key) {
            return state.clone();
        }
        if let Some(path) = self.engine.peek_cached(&key) {
            let state = ThumbState::Ready(path);
            self.states.insert(key, state.clone());
            return state;
        }
        self.states.insert(key.clone(), ThumbState::Loading);
        let engine = self.engine.clone();
        let fetch_url = key.clone();
        TokioBridge::spawn_for_entity(
            cx,
            async move { engine.get_or_fetch(&fetch_url).await },
            move |cache, result, cx| {
                let state = match result {
                    Ok(path) => ThumbState::Ready(path),
                    Err(_) => ThumbState::Failed,
                };
                cache.states.insert(key, state);
                cache.schedule_batched_notify(cx);
            },
        );
        ThumbState::Loading
    }

    pub fn reset(&mut self) {
        self.states.clear();
    }

    fn schedule_batched_notify(&mut self, cx: &mut Context<Self>) {
        if self.notify_scheduled {
            return;
        }
        self.notify_scheduled = true;
        cx.spawn(async move |cache, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(60))
                .await;
            let _ = cache.update(cx, |cache, cx| {
                cache.notify_scheduled = false;
                cx.notify();
            });
        })
        .detach();
    }
}
