//! Native embedded WebView host abstraction (`wry` WebView2 on Windows, WKWebView on macOS,
//! optional `linux-webview` or clean fallback on Linux).

use gpui::Window;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ViewportRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Debug, Clone)]
pub struct BrowserIpcEvent {
    pub tab_id: String,
    pub payload: String,
}

pub trait BrowserBackend {
    fn is_supported(&self) -> bool;
    fn sync_viewport(
        &mut self,
        window: &Window,
        active_tab_id: Option<&str>,
        active_url: Option<&str>,
        bounds: Option<ViewportRect>,
        visible: bool,
    );
    fn navigate(&mut self, tab_id: &str, url: &str);
    fn go_back(&mut self, tab_id: &str);
    fn go_forward(&mut self, tab_id: &str);
    fn reload(&mut self, tab_id: &str, fallback_url: Option<&str>);
    fn close_tab(&mut self, tab_id: &str);
}

#[cfg(any(target_os = "windows", target_os = "macos", feature = "linux-webview"))]
mod native {
    use std::collections::HashMap;
    use std::path::PathBuf;

    use core_sniffer::{SNIFFER_INIT_SCRIPT, is_internal_browser_url};
    use directories::ProjectDirs;
    use gpui::Window;
    use raw_window_handle::HasWindowHandle;
    #[cfg(target_os = "windows")]
    use wry::WebViewBuilderExtWindows;
    use wry::dpi::{LogicalPosition, LogicalSize};
    use wry::{Rect, WebContext, WebView, WebViewBuilder};

    use super::{BrowserBackend, BrowserIpcEvent, ViewportRect};

    struct ParentHandleWrapper<'a>(&'a Window);

    impl<'a> HasWindowHandle for ParentHandleWrapper<'a> {
        fn window_handle(
            &self,
        ) -> Result<raw_window_handle::WindowHandle<'_>, raw_window_handle::HandleError> {
            HasWindowHandle::window_handle(self.0)
        }
    }

    pub struct WryBrowserBackend {
        web_context: Option<WebContext>,
        webviews: HashMap<String, WebView>,
        loaded_urls: HashMap<String, String>,
        last_bounds: HashMap<String, ViewportRect>,
        last_visible: HashMap<String, bool>,
        ipc_tx: async_channel::Sender<BrowserIpcEvent>,
    }

    impl WryBrowserBackend {
        pub fn new(ipc_tx: async_channel::Sender<BrowserIpcEvent>) -> Self {
            let data_dir: Option<PathBuf> = ProjectDirs::from("com", "MediaHub", "MediaHub")
                .map(|dirs| dirs.data_local_dir().join("webview2"));
            if let Some(ref dir) = data_dir {
                let _ = std::fs::create_dir_all(dir);
            }
            let web_context = Some(WebContext::new(data_dir));
            Self {
                web_context,
                webviews: HashMap::new(),
                loaded_urls: HashMap::new(),
                last_bounds: HashMap::new(),
                last_visible: HashMap::new(),
                ipc_tx,
            }
        }

        fn ensure_webview(
            &mut self,
            window: &Window,
            tab_id: &str,
            url: &str,
            bounds: ViewportRect,
        ) -> bool {
            if self.webviews.contains_key(tab_id) {
                return true;
            }

            let rect = to_wry_rect(bounds);
            let tx = self.ipc_tx.clone();
            let tid = tab_id.to_string();

            let mut builder = match self.web_context.as_mut() {
                Some(ctx) => WebViewBuilder::new_with_web_context(ctx),
                None => WebViewBuilder::new(),
            };

            builder = builder
                .with_url(url)
                .with_initialization_script(SNIFFER_INIT_SCRIPT)
                .with_bounds(rect)
                .with_ipc_handler(move |req| {
                    let _ = tx.try_send(BrowserIpcEvent {
                        tab_id: tid.clone(),
                        payload: req.into_body(),
                    });
                });

            #[cfg(target_os = "windows")]
            {
                builder = builder
                    .with_additional_browser_args("--disable-blink-features=AutomationControlled");
            }

            let parent = ParentHandleWrapper(window);
            match builder.build_as_child(&parent) {
                Ok(wv) => {
                    self.loaded_urls.insert(tab_id.to_string(), url.to_string());
                    self.last_bounds.insert(tab_id.to_string(), bounds);
                    self.last_visible.insert(tab_id.to_string(), true);
                    self.webviews.insert(tab_id.to_string(), wv);
                    true
                }
                Err(err) => {
                    eprintln!("[BrowserHost] Failed creating child WebView for {tab_id}: {err}");
                    false
                }
            }
        }
    }

    impl BrowserBackend for WryBrowserBackend {
        fn is_supported(&self) -> bool {
            true
        }

        fn sync_viewport(
            &mut self,
            window: &Window,
            active_tab_id: Option<&str>,
            active_url: Option<&str>,
            bounds: Option<ViewportRect>,
            visible: bool,
        ) {
            let show_active = visible
                && active_tab_id.is_some()
                && active_url
                    .map(|u| !u.trim().is_empty() && u != "about:blank")
                    .unwrap_or(false)
                && bounds
                    .map(|b| b.width >= 20.0 && b.height >= 20.0)
                    .unwrap_or(false);

            if !show_active {
                for (id, wv) in &self.webviews {
                    if self.last_visible.get(id).copied().unwrap_or(true) {
                        let _ = wv.set_visible(false);
                        self.last_visible.insert(id.clone(), false);
                    }
                }
                return;
            }

            let tab_id = active_tab_id.unwrap();
            let url = active_url.unwrap();
            let rect_bounds = bounds.unwrap();

            for (id, wv) in &self.webviews {
                if id != tab_id && self.last_visible.get(id).copied().unwrap_or(true) {
                    let _ = wv.set_visible(false);
                    self.last_visible.insert(id.clone(), false);
                }
            }

            if self.ensure_webview(window, tab_id, url, rect_bounds) {
                if let Some(wv) = self.webviews.get(tab_id) {
                    let bounds_changed = self
                        .last_bounds
                        .get(tab_id)
                        .map(|b| {
                            (b.x - rect_bounds.x).abs() >= 0.5
                                || (b.y - rect_bounds.y).abs() >= 0.5
                                || (b.width - rect_bounds.width).abs() >= 0.5
                                || (b.height - rect_bounds.height).abs() >= 0.5
                        })
                        .unwrap_or(true);
                    if bounds_changed {
                        let _ = wv.set_bounds(to_wry_rect(rect_bounds));
                        self.last_bounds.insert(tab_id.to_string(), rect_bounds);
                    }
                    if !self.last_visible.get(tab_id).copied().unwrap_or(false) {
                        let _ = wv.set_visible(true);
                        self.last_visible.insert(tab_id.to_string(), true);
                    }
                }
            }
        }

        fn navigate(&mut self, tab_id: &str, url: &str) {
            if url.trim().is_empty() || url == "about:blank" {
                if let Some(wv) = self.webviews.get(tab_id) {
                    if self.last_visible.get(tab_id).copied().unwrap_or(true) {
                        let _ = wv.set_visible(false);
                        self.last_visible.insert(tab_id.to_string(), false);
                    }
                }
                self.loaded_urls.insert(tab_id.to_string(), "about:blank".to_string());
                return;
            }
            self.loaded_urls.insert(tab_id.to_string(), url.to_string());
            if let Some(wv) = self.webviews.get(tab_id) {
                let _ = wv.load_url(url);
            }
        }

        fn go_back(&mut self, tab_id: &str) {
            if let Some(wv) = self.webviews.get(tab_id) {
                let _ = wv.evaluate_script("window.history.back();");
            }
        }

        fn go_forward(&mut self, tab_id: &str) {
            if let Some(wv) = self.webviews.get(tab_id) {
                let _ = wv.evaluate_script("window.history.forward();");
            }
        }

        fn reload(&mut self, tab_id: &str, fallback_url: Option<&str>) {
            if let Some(wv) = self.webviews.get(tab_id) {
                let on_error_page = wv
                    .url()
                    .map(|u| is_internal_browser_url(&u))
                    .unwrap_or(false);
                if on_error_page {
                    if let Some(target) = fallback_url
                        .filter(|u| !u.trim().is_empty() && !is_internal_browser_url(u) && *u != "about:blank")
                        .or_else(|| {
                            self.loaded_urls
                                .get(tab_id)
                                .map(|s| s.as_str())
                                .filter(|u| !u.trim().is_empty() && !is_internal_browser_url(u) && *u != "about:blank")
                        })
                    {
                        let _ = wv.load_url(target);
                        return;
                    }
                }
                let _ = wv.evaluate_script("window.location.reload();");
            }
        }

        fn close_tab(&mut self, tab_id: &str) {
            self.loaded_urls.remove(tab_id);
            self.last_bounds.remove(tab_id);
            self.last_visible.remove(tab_id);
            if let Some(wv) = self.webviews.remove(tab_id) {
                let _ = wv.set_visible(false);
                drop(wv);
            }
        }
    }

    fn to_wry_rect(b: ViewportRect) -> Rect {
        Rect {
            position: LogicalPosition::new(b.x, b.y).into(),
            size: LogicalSize::new(b.width.max(1.0), b.height.max(1.0)).into(),
        }
    }

    pub fn create_backend(ipc_tx: async_channel::Sender<BrowserIpcEvent>) -> Box<dyn BrowserBackend> {
        Box::new(WryBrowserBackend::new(ipc_tx))
    }
}

#[cfg(not(any(target_os = "windows", target_os = "macos", feature = "linux-webview")))]
mod fallback {
    use gpui::Window;

    use super::{BrowserBackend, BrowserIpcEvent, ViewportRect};

    pub struct StubBrowserBackend;

    impl BrowserBackend for StubBrowserBackend {
        fn is_supported(&self) -> bool {
            false
        }

        fn sync_viewport(
            &mut self,
            _window: &Window,
            _active_tab_id: Option<&str>,
            _active_url: Option<&str>,
            _bounds: Option<ViewportRect>,
            _visible: bool,
        ) {
        }

        fn navigate(&mut self, _tab_id: &str, _url: &str) {}
        fn go_back(&mut self, _tab_id: &str) {}
        fn go_forward(&mut self, _tab_id: &str) {}
        fn reload(&mut self, _tab_id: &str, _fallback_url: Option<&str>) {}
        fn close_tab(&mut self, _tab_id: &str) {}
    }

    pub fn create_backend(_ipc_tx: async_channel::Sender<BrowserIpcEvent>) -> Box<dyn BrowserBackend> {
        Box::new(StubBrowserBackend)
    }
}

#[cfg(any(target_os = "windows", target_os = "macos", feature = "linux-webview"))]
pub use native::create_backend;

#[cfg(not(any(target_os = "windows", target_os = "macos", feature = "linux-webview")))]
pub use fallback::create_backend;
