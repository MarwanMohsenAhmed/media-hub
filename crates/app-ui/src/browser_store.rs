//! Central `BrowserStore` entity managing multi-tab state and live per-tab `SnifferEngine` streams.

use core_sniffer::{SnifferEngine, SnifferUpdate};
use core_types::{DetectedMedia, DetectedMediaType};
use gpui::{Context, Entity};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SnifferFilter {
    #[default]
    All,
    Video,
    Streams,
    Audio,
}

impl SnifferFilter {
    pub fn label(&self) -> &'static str {
        match self {
            SnifferFilter::All => "All",
            SnifferFilter::Video => "Video",
            SnifferFilter::Streams => "HLS / DASH",
            SnifferFilter::Audio => "Audio",
        }
    }

    pub fn matches(&self, media: &DetectedMedia) -> bool {
        match self {
            SnifferFilter::All => true,
            SnifferFilter::Video => matches!(media.media_type, DetectedMediaType::Mp4),
            SnifferFilter::Streams => {
                matches!(media.media_type, DetectedMediaType::Hls | DetectedMediaType::Dash)
            }
            SnifferFilter::Audio => matches!(media.media_type, DetectedMediaType::Audio),
        }
    }
}

#[derive(Debug, Clone)]
pub struct BrowserTab {
    pub id: String,
    pub title: String,
    pub url: String,
    pub is_loading: bool,
    pub can_go_back: bool,
    pub detected_count: usize,
}

impl BrowserTab {
    fn new_speed_dial(id: String) -> Self {
        Self {
            id,
            title: "Speed Dial".to_string(),
            url: "about:blank".to_string(),
            is_loading: false,
            can_go_back: false,
            detected_count: 0,
        }
    }

    pub fn is_speed_dial(&self) -> bool {
        let u = self.url.trim();
        u.is_empty() || u == "about:blank"
    }
}

pub type BrowserStoreEntity = Entity<BrowserStore>;

pub struct BrowserStore {
    pub tabs: Vec<BrowserTab>,
    pub active_tab_id: String,
    pub sniffer: SnifferEngine,
    pub sniffer_filter: SnifferFilter,
    next_tab_seq: usize,
}

impl BrowserStore {
    pub fn new(_cx: &mut Context<Self>) -> Self {
        let first_id = "tab-1".to_string();
        let sniffer = SnifferEngine::new();
        sniffer.set_active_tab(&first_id);
        Self {
            tabs: vec![BrowserTab::new_speed_dial(first_id.clone())],
            active_tab_id: first_id,
            sniffer,
            sniffer_filter: SnifferFilter::All,
            next_tab_seq: 2,
        }
    }

    pub fn active_tab(&self) -> Option<&BrowserTab> {
        self.tabs.iter().find(|t| t.id == self.active_tab_id)
    }

    pub fn new_tab(&mut self, url: Option<String>, cx: &mut Context<Self>) -> String {
        let id = format!("tab-{}", self.next_tab_seq);
        self.next_tab_seq += 1;
        let mut tab = BrowserTab::new_speed_dial(id.clone());
        if let Some(raw) = url {
            let norm = normalize_browser_input(&raw);
            if norm != "about:blank" {
                tab.title = domain_or_url(&norm);
                tab.url = norm;
                tab.is_loading = true;
            }
        }
        self.tabs.push(tab);
        self.active_tab_id = id.clone();
        self.sniffer.set_active_tab(&id);
        cx.notify();
        id
    }

    pub fn select_tab(&mut self, tab_id: &str, cx: &mut Context<Self>) {
        if self.tabs.iter().any(|t| t.id == tab_id) {
            self.active_tab_id = tab_id.to_string();
            self.sniffer.set_active_tab(tab_id);
            cx.notify();
        }
    }

    /// Closes a tab and returns `Some(tab_id)` if the WebView should be destroyed.
    pub fn close_tab(&mut self, tab_id: &str, cx: &mut Context<Self>) -> Option<String> {
        let idx = self.tabs.iter().position(|t| t.id == tab_id)?;
        self.tabs.remove(idx);
        self.sniffer.remove_tab(tab_id);

        if self.tabs.is_empty() {
            let replacement = format!("tab-{}", self.next_tab_seq);
            self.next_tab_seq += 1;
            self.tabs.push(BrowserTab::new_speed_dial(replacement.clone()));
            self.active_tab_id = replacement.clone();
            self.sniffer.set_active_tab(&replacement);
        } else if self.active_tab_id == tab_id {
            let next_idx = idx.min(self.tabs.len() - 1);
            self.active_tab_id = self.tabs[next_idx].id.clone();
            self.sniffer.set_active_tab(&self.active_tab_id);
        }
        cx.notify();
        Some(tab_id.to_string())
    }

    pub fn navigate_active(&mut self, raw_input: &str, cx: &mut Context<Self>) -> String {
        let target = normalize_browser_input(raw_input);
        let active_id = self.active_tab_id.clone();
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == active_id) {
            if target == "about:blank" {
                tab.url = "about:blank".to_string();
                tab.title = "Speed Dial".to_string();
                tab.is_loading = false;
            } else {
                if tab.url != target {
                    tab.can_go_back = !tab.is_speed_dial();
                }
                tab.url = target.clone();
                tab.title = domain_or_url(&target);
                tab.is_loading = true;
            }
        }
        cx.notify();
        target
    }

    pub fn ingest_ipc(&mut self, tab_id: &str, raw_json: &str, cx: &mut Context<Self>) -> bool {
        let Some(update) = self.sniffer.ingest_ipc_message(tab_id, raw_json) else {
            return false;
        };
        match update {
            SnifferUpdate::Media(_) => {
                let count = self.sniffer.list_for_tab(tab_id).len();
                if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
                    tab.detected_count = count;
                }
                cx.notify();
                true
            }
            SnifferUpdate::Navigation { url, title } => {
                if core_sniffer::is_internal_browser_url(&url) {
                    return false;
                }
                if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
                    if !url.trim().is_empty() {
                        tab.url = url;
                    }
                    if !title.trim().is_empty() {
                        tab.title = title;
                    }
                    tab.is_loading = false;
                }
                cx.notify();
                false
            }
        }
    }

    pub fn clear_detected_active(&mut self, cx: &mut Context<Self>) {
        let id = self.active_tab_id.clone();
        self.sniffer.clear_tab(&id);
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == id) {
            tab.detected_count = 0;
        }
        cx.notify();
    }

    pub fn detected_for_active(&self) -> Vec<DetectedMedia> {
        self.sniffer.list_for_tab(&self.active_tab_id)
    }

    pub fn filtered_detected_for_active(&self) -> Vec<DetectedMedia> {
        self.sniffer
            .list_for_tab(&self.active_tab_id)
            .into_iter()
            .filter(|m| self.sniffer_filter.matches(m))
            .collect()
    }

    pub fn set_sniffer_filter(&mut self, filter: SnifferFilter, cx: &mut Context<Self>) {
        self.sniffer_filter = filter;
        cx.notify();
    }
}

pub fn normalize_browser_input(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("about:blank") {
        return "about:blank".to_string();
    }
    if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        return trimmed.to_string();
    }
    if trimmed.contains('.') && !trimmed.contains(' ') {
        return format!("https://{trimmed}");
    }
    let encoded: String = url::form_urlencoded::byte_serialize(trimmed.as_bytes()).collect();
    format!("https://www.google.com/search?q={encoded}")
}

fn domain_or_url(raw: &str) -> String {
    url::Url::parse(raw)
        .ok()
        .and_then(|u| u.host_str().map(|h| h.trim_start_matches("www.").to_string()))
        .unwrap_or_else(|| raw.to_string())
}
