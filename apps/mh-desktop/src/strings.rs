//! Every user-visible string in one catalog, keyed by meaning.
//! Screens read `Strings::global(cx)` and never embed literals,
//! so a new language is a new catalog with the same keys —
//! translation becomes data, not a rewrite.

#![allow(dead_code)]

use gpui::{App, Global};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Language {
    En,
    Ar,
}

impl Language {
    pub fn from_code(code: &str) -> Self {
        if code.eq_ignore_ascii_case("ar") {
            Self::Ar
        } else {
            Self::En
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            Self::En => "en",
            Self::Ar => "ar",
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Strings {
    pub app_name: &'static str,
    pub app_tagline: &'static str,
    pub omnibar_placeholder: &'static str,
    pub omnibar_go: &'static str,
    pub refresh: &'static str,
    pub menu: &'static str,
    pub nav_home: &'static str,
    pub nav_downloads: &'static str,
    pub nav_library: &'static str,
    pub nav_settings: &'static str,
    pub paste_any_link: &'static str,
    pub paste_any_link_hint: &'static str,
    pub setup_banner: &'static str,
    pub setup_now: &'static str,
    pub refresh_toast: &'static str,
    pub categories: [&'static str; 7],
    pub download: &'static str,
    pub download_added: &'static str,
    pub download_failed: &'static str,
    pub load_failed: &'static str,
    pub retry: &'static str,
    pub load_more: &'static str,
    pub loading_more: &'static str,
    pub subscribe: &'static str,
    pub subscribed: &'static str,
    pub download_all: &'static str,
    pub no_results: &'static str,
    pub search_filters: [&'static str; 4],
    pub loading_video: &'static str,
    pub watch_in_browser: &'static str,
    pub inspect_formats: &'static str,
    pub probing_formats: &'static str,
    pub related_videos: &'static str,
    pub description: &'static str,
    pub show_more: &'static str,
    pub show_less: &'static str,
    pub inspecting_url: &'static str,
    pub try_direct_download: &'static str,
    pub exact_formats: &'static str,
    pub downloads_title: &'static str,
    pub open_downloads_folder: &'static str,
    pub tab_all: &'static str,
    pub tab_active: &'static str,
    pub tab_completed: &'static str,
    pub downloads_empty: &'static str,
    pub status_queued: &'static str,
    pub status_downloading: &'static str,
    pub status_merging: &'static str,
    pub status_paused: &'static str,
    pub status_completed: &'static str,
    pub status_cancelled: &'static str,
    pub status_failed: &'static str,
    pub merging_message: &'static str,
    pub pause: &'static str,
    pub resume: &'static str,
    pub retry_download: &'static str,
    pub cancel: &'static str,
    pub play: &'static str,
    pub open_folder: &'static str,
    pub remove: &'static str,
    pub library_title: &'static str,
    pub tab_history: &'static str,
    pub tab_subscriptions: &'static str,
    pub clear_history: &'static str,
    pub history_empty: &'static str,
    pub subscriptions_empty: &'static str,
    pub unsubscribe: &'static str,
    pub history_cleared: &'static str,
    pub unsubscribed: &'static str,
    pub settings_title: &'static str,
    pub section_engines: &'static str,
    pub section_downloads: &'static str,
    pub section_appearance: &'static str,
    pub section_maintenance: &'static str,
    pub tool_ready: &'static str,
    pub tool_missing: &'static str,
    pub install: &'static str,
    pub update: &'static str,
    pub install_missing: &'static str,
    pub recheck: &'static str,
    pub source_managed: &'static str,
    pub source_system: &'static str,
    pub default_quality: &'static str,
    pub simultaneous: &'static str,
    pub download_folder: &'static str,
    pub apply: &'static str,
    pub reset_default: &'static str,
    pub theme_label: &'static str,
    pub theme_dark: &'static str,
    pub theme_light: &'static str,
    pub language_label: &'static str,
    pub thumb_cache: &'static str,
    pub clear_cache: &'static str,
    pub cache_cleared: &'static str,
    pub search_history_label: &'static str,
    pub clear_search_history: &'static str,
    pub search_history_cleared: &'static str,
    pub settings_saved: &'static str,
    pub tool_installed: &'static str,
    pub tool_install_failed: &'static str,
    pub tool_up_to_date: &'static str,
    pub tool_approval_needed: &'static str,
    pub updates_section: &'static str,
    pub check_updates_label: &'static str,
    pub auto_update_ytdlp_label: &'static str,
    pub check_updates_now: &'static str,
    pub update_available: &'static str,
    pub updates_available_toast: &'static str,
    pub on_label: &'static str,
    pub off_label: &'static str,
    pub tool_timed_out: &'static str,
    pub error_disk_space: &'static str,
    pub error_stalled: &'static str,
    pub checking: &'static str,
    pub updating: &'static str,
    pub installing: &'static str,
    pub confirm_download: &'static str,
    pub added_short: &'static str,
    pub all_up_to_date: &'static str,
    pub toolchain_rechecked: &'static str,
    pub tool_updated: &'static str,
    pub is_arabic: bool,
}

impl Global for Strings {}

impl Strings {
    pub fn for_language(language: Language) -> Self {
        match language {
            Language::En => Self::en(),
            Language::Ar => Self::ar(),
        }
    }

    pub fn en() -> Self {
        Self {
            app_name: "MediaHub",
            app_tagline: "Watch · Download · Keep",
            omnibar_placeholder: "Search YouTube or paste any link...",
            omnibar_go: "Search",
            refresh: "Refresh",
            menu: "MENU",
            nav_home: "Home",
            nav_downloads: "Downloads",
            nav_library: "Library",
            nav_settings: "Settings",
            paste_any_link: "Paste any link",
            paste_any_link_hint: "YouTube, TikTok, Instagram and 1,000+ sites. Ctrl+L to jump to the bar.",
            setup_banner: "MediaHub needs yt-dlp and FFmpeg to download. Set them up in one click.",
            setup_now: "Set up now",
            refresh_toast: "Refreshed.",
            download: "Download",
            download_added: "Added to downloads.",
            download_failed: "Could not start the download.",
            load_failed: "Could not load. Check your connection and refresh.",
            retry: "Retry",
            load_more: "Load More Videos",
            loading_more: "Loading more...",
            subscribe: "Subscribe",
            subscribed: "Subscribed",
            download_all: "Download All",
            no_results: "No results. Try a different search.",
            search_filters: ["All", "Videos", "Channels", "Playlists"],
            loading_video: "Loading video...",
            watch_in_browser: "Watch in Browser",
            inspect_formats: "Inspect Exact Formats (yt-dlp)",
            probing_formats: "Probing exact formats with yt-dlp...",
            related_videos: "Related Videos",
            description: "Description",
            show_more: "Show more",
            show_less: "Show less",
            inspecting_url: "Inspecting link with yt-dlp...",
            try_direct_download: "Try Direct Download Anyway",
            exact_formats: "Exact formats",
            downloads_title: "Downloads",
            open_downloads_folder: "Open Downloads Folder",
            tab_all: "All",
            tab_active: "Active",
            tab_completed: "Completed",
            downloads_empty: "Nothing here yet. Downloads you start will appear in this list.",
            status_queued: "Queued",
            status_downloading: "Downloading",
            status_merging: "Merging",
            status_paused: "Paused",
            status_completed: "Completed",
            status_cancelled: "Cancelled",
            status_failed: "Failed",
            merging_message: "Merging video and audio...",
            pause: "Pause",
            resume: "Resume",
            retry_download: "Retry",
            cancel: "Cancel",
            play: "Play",
            open_folder: "Folder",
            remove: "Remove",
            library_title: "Library",
            tab_history: "Watch History",
            tab_subscriptions: "Subscriptions",
            clear_history: "Clear History",
            history_empty: "No watch history yet. Videos you open will appear here.",
            subscriptions_empty: "No subscriptions yet. Subscribe to a channel and it will appear here.",
            unsubscribe: "Unsubscribe",
            history_cleared: "Watch history cleared.",
            unsubscribed: "Unsubscribed.",
            settings_title: "Settings",
            section_engines: "Download Engines",
            section_downloads: "Downloads",
            section_appearance: "Appearance & Language",
            section_maintenance: "Storage & Maintenance",
            tool_ready: "Ready",
            tool_missing: "Missing",
            install: "Install",
            update: "Update",
            install_missing: "Install Missing",
            recheck: "Re-check",
            source_managed: "Managed by MediaHub",
            source_system: "Found on this computer",
            default_quality: "Default 1-Click Quality",
            simultaneous: "Simultaneous Downloads",
            download_folder: "Download Folder",
            apply: "Apply",
            reset_default: "Reset to Default",
            theme_label: "Theme",
            theme_dark: "Dark",
            theme_light: "Light",
            language_label: "Language",
            thumb_cache: "Thumbnail Cache",
            clear_cache: "Clear Cache",
            cache_cleared: "Thumbnail cache cleared.",
            search_history_label: "Search History",
            clear_search_history: "Clear Search History",
            search_history_cleared: "Search history cleared.",
            settings_saved: "Settings saved.",
            tool_installed: "Tool installed and ready.",
            tool_install_failed: "Could not install the tool. Check your connection.",
            tool_up_to_date: "Already up to date. Nothing to download.",
            tool_approval_needed: "A download is needed. Click again to approve it.",
            updates_section: "Updates",
            check_updates_label: "Check for tool updates on startup and in Settings",
            auto_update_ytdlp_label: "Update yt-dlp automatically (critical tool)",
            check_updates_now: "Check now",
            update_available: "Update available",
            updates_available_toast: "Tool updates are available in Settings.",
            on_label: "On",
            off_label: "Off",
            tool_timed_out: "Timed out starting. It may still work; try Re-check.",
            error_disk_space: "Not enough disk space for this download.",
            error_stalled: "Download stalled. Check your connection and retry.",
            checking: "Checking...",
            updating: "Updating...",
            installing: "Installing...",
            confirm_download: "Confirm Download",
            added_short: "Added",
            all_up_to_date: "All tools are up to date.",
            toolchain_rechecked: "Toolchain checked.",
            tool_updated: "Updated successfully.",
            is_arabic: false,
            categories: [
                "Trending",
                "Music",
                "Gaming",
                "Tech",
                "News",
                "Sports",
                "Education",
            ],
        }
    }

    pub fn ar() -> Self {
        Self {
            app_name: "MediaHub",
            app_tagline: "شاهد · حمّل · احتفظ",
            omnibar_placeholder: "ابحث في يوتيوب أو الصق أي رابط...",
            omnibar_go: "بحث",
            refresh: "تحديث",
            menu: "القائمة",
            nav_home: "الرئيسية",
            nav_downloads: "التحميلات",
            nav_library: "المكتبة",
            nav_settings: "الإعدادات",
            paste_any_link: "الصق أي رابط",
            paste_any_link_hint: "يوتيوب وتيك توك وإنستجرام وأكثر من 1000 موقع. Ctrl+L للانتقال إلى الشريط.",
            setup_banner: "يحتاج MediaHub إلى yt-dlp وFFmpeg للتحميل. ثبّتهما بضغطة واحدة.",
            setup_now: "ثبّت الآن",
            refresh_toast: "تم التحديث.",
            download: "تحميل",
            download_added: "أُضيف إلى التحميلات.",
            download_failed: "تعذر بدء التحميل.",
            load_failed: "تعذر التحميل. تحقق من الاتصال وحدّث.",
            retry: "إعادة المحاولة",
            load_more: "تحميل المزيد من الفيديوهات",
            loading_more: "جارٍ تحميل المزيد...",
            subscribe: "اشتراك",
            subscribed: "مشترك",
            download_all: "تحميل الكل",
            no_results: "لا توجد نتائج. جرّب بحثًا آخر.",
            loading_video: "جارٍ تحميل الفيديو...",
            watch_in_browser: "المشاهدة في المتصفح",
            inspect_formats: "فحص الصيغ الدقيقة (yt-dlp)",
            probing_formats: "جارٍ فحص الصيغ الدقيقة...",
            related_videos: "فيديوهات ذات صلة",
            description: "الوصف",
            show_more: "عرض المزيد",
            show_less: "عرض أقل",
            inspecting_url: "جارٍ فحص الرابط...",
            try_direct_download: "محاولة التحميل المباشر على أي حال",
            exact_formats: "الصيغ الدقيقة",
            downloads_title: "التحميلات",
            open_downloads_folder: "فتح مجلد التحميلات",
            tab_all: "الكل",
            tab_active: "النشط",
            tab_completed: "المكتمل",
            downloads_empty: "لا شيء هنا بعد. التحميلات التي تبدأها ستظهر في هذه القائمة.",
            status_queued: "في الانتظار",
            status_downloading: "جارٍ التحميل",
            status_merging: "جارٍ الدمج",
            status_paused: "متوقف مؤقتًا",
            status_completed: "اكتمل",
            status_cancelled: "أُلغي",
            status_failed: "فشل",
            merging_message: "جارٍ دمج الفيديو والصوت...",
            pause: "إيقاف مؤقت",
            resume: "استئناف",
            retry_download: "إعادة المحاولة",
            cancel: "إلغاء",
            play: "تشغيل",
            open_folder: "المجلد",
            remove: "حذف",
            library_title: "المكتبة",
            tab_history: "سجل المشاهدة",
            tab_subscriptions: "الاشتراكات",
            clear_history: "مسح السجل",
            history_empty: "لا يوجد سجل مشاهدة بعد. الفيديوهات التي تفتحها ستظهر هنا.",
            subscriptions_empty: "لا توجد اشتراكات بعد. اشترك في قناة وستظهر هنا.",
            unsubscribe: "إلغاء الاشتراك",
            history_cleared: "تم مسح سجل المشاهدة.",
            unsubscribed: "تم إلغاء الاشتراك.",
            settings_title: "الإعدادات",
            section_engines: "محركات التحميل",
            section_downloads: "التحميلات",
            section_appearance: "المظهر واللغة",
            section_maintenance: "التخزين والصيانة",
            tool_ready: "جاهز",
            tool_missing: "غير مثبت",
            install: "تثبيت",
            update: "تحديث",
            install_missing: "تثبيت الناقص",
            recheck: "إعادة الفحص",
            source_managed: "يديره MediaHub",
            source_system: "موجود على الجهاز",
            default_quality: "جودة التحميل الافتراضية",
            simultaneous: "التحميلات المتزامنة",
            download_folder: "مجلد التحميل",
            apply: "تطبيق",
            reset_default: "الافتراضي",
            theme_label: "المظهر",
            theme_dark: "داكن",
            theme_light: "فاتح",
            language_label: "اللغة",
            thumb_cache: "ذاكرة الصور المصغرة",
            clear_cache: "مسح الذاكرة",
            cache_cleared: "تم مسح ذاكرة الصور المصغرة.",
            search_history_label: "سجل البحث",
            clear_search_history: "مسح سجل البحث",
            search_history_cleared: "تم مسح سجل البحث.",
            settings_saved: "تم حفظ الإعدادات.",
            tool_installed: "تم تثبيت الأداة وهي جاهزة.",
            tool_install_failed: "تعذر تثبيت الأداة. تحقق من الاتصال.",
            tool_up_to_date: "محدّثة بالفعل. لا حاجة للتحميل.",
            tool_approval_needed: "يلزم تحميل. اضغط مرة أخرى للموافقة.",
            updates_section: "التحديثات",
            check_updates_label: "التحقق من تحديثات الأدوات عند البدء وفي الإعدادات",
            auto_update_ytdlp_label: "تحديث yt-dlp تلقائيًا (أداة حرجة)",
            check_updates_now: "تحقق الآن",
            update_available: "يوجد تحديث",
            updates_available_toast: "توجد تحديثات أدوات في الإعدادات.",
            on_label: "تشغيل",
            off_label: "إيقاف",
            tool_timed_out: "انتهت مهلة البدء. قد تعمل رغم ذلك؛ جرّب إعادة التحقق.",
            error_disk_space: "لا توجد مساحة قرص كافية لهذا التحميل.",
            error_stalled: "توقف التحميل. تحقق من الاتصال وحاول مجددًا.",
            checking: "جارٍ التحقق...",
            updating: "جارٍ التحديث...",
            installing: "جارٍ التثبيت...",
            confirm_download: "تأكيد التحميل",
            added_short: "تمت الإضافة ✓",
            all_up_to_date: "جميع الأدوات محدّثة.",
            toolchain_rechecked: "تمت إعادة فحص الأدوات.",
            tool_updated: "تم تحديث الأداة بنجاح.",
            search_filters: ["الكل", "فيديوهات", "قنوات", "قوائم تشغيل"],
            categories: [
                "الرائج",
                "موسيقى",
                "ألعاب",
                "تقنية",
                "أخبار",
                "رياضة",
                "تعليم",
            ],
            is_arabic: true,
        }
    }

    /// Every catalog value, for completeness tests.
    pub fn all_values(&self) -> Vec<&'static str> {
        let mut values = vec![
            self.app_name,
            self.app_tagline,
            self.omnibar_placeholder,
            self.omnibar_go,
            self.refresh,
            self.menu,
            self.nav_home,
            self.nav_downloads,
            self.nav_library,
            self.nav_settings,
            self.paste_any_link,
            self.paste_any_link_hint,
            self.setup_banner,
            self.setup_now,
            self.refresh_toast,
            self.download,
            self.download_added,
            self.download_failed,
            self.load_failed,
            self.retry,
            self.load_more,
            self.loading_more,
            self.subscribe,
            self.subscribed,
            self.download_all,
            self.no_results,
            self.loading_video,
            self.watch_in_browser,
            self.inspect_formats,
            self.probing_formats,
            self.related_videos,
            self.description,
            self.show_more,
            self.show_less,
            self.inspecting_url,
            self.try_direct_download,
            self.exact_formats,
            self.downloads_title,
            self.open_downloads_folder,
            self.tab_all,
            self.tab_active,
            self.tab_completed,
            self.downloads_empty,
            self.status_queued,
            self.status_downloading,
            self.status_merging,
            self.status_paused,
            self.status_completed,
            self.status_cancelled,
            self.status_failed,
            self.merging_message,
            self.pause,
            self.resume,
            self.retry_download,
            self.cancel,
            self.play,
            self.open_folder,
            self.remove,
            self.library_title,
            self.tab_history,
            self.tab_subscriptions,
            self.clear_history,
            self.history_empty,
            self.subscriptions_empty,
            self.unsubscribe,
            self.history_cleared,
            self.unsubscribed,
            self.settings_title,
            self.section_engines,
            self.section_downloads,
            self.section_appearance,
            self.section_maintenance,
            self.tool_ready,
            self.tool_missing,
            self.install,
            self.update,
            self.install_missing,
            self.recheck,
            self.source_managed,
            self.source_system,
            self.default_quality,
            self.simultaneous,
            self.download_folder,
            self.apply,
            self.reset_default,
            self.theme_label,
            self.theme_dark,
            self.theme_light,
            self.language_label,
            self.thumb_cache,
            self.clear_cache,
            self.cache_cleared,
            self.search_history_label,
            self.clear_search_history,
            self.search_history_cleared,
            self.settings_saved,
            self.tool_installed,
            self.tool_install_failed,
            self.tool_up_to_date,
            self.tool_approval_needed,
            self.updates_section,
            self.check_updates_label,
            self.auto_update_ytdlp_label,
            self.check_updates_now,
            self.update_available,
            self.updates_available_toast,
            self.on_label,
            self.off_label,
            self.tool_timed_out,
            self.error_disk_space,
            self.error_stalled,
            self.checking,
            self.updating,
            self.installing,
            self.confirm_download,
            self.added_short,
            self.all_up_to_date,
            self.toolchain_rechecked,
            self.tool_updated,
        ];
        values.extend(self.categories);
        values.extend(self.search_filters);
        values
    }

    pub fn global(cx: &App) -> &Self {
        cx.global::<Self>()
    }

    // Templates with values stay in the catalog too, so word
    // order can change per language.
    pub fn results_for(&self, query: &str) -> String {
        if self.is_arabic {
            format!("نتائج البحث عن \u{201c}{query}\u{201d}")
        } else {
            format!("Results for \u{201c}{query}\u{201d}")
        }
    }
    pub fn tab_count(&self, label: &str, count: usize) -> String {
        format!("{label} ({count})")
    }
    pub fn download_telemetry(
        &self,
        pct: f32,
        speed: &str,
        downloaded: &str,
        total: &str,
        eta_secs: u64,
    ) -> String {
        format!("{pct:.1}% \u{b7} {speed} \u{b7} {downloaded} / {total} \u{b7} ETA {eta_secs}s")
    }
    pub fn download_preset(&self, label: &str) -> String {
        if self.is_arabic {
            format!("تحميل {label}")
        } else {
            format!("Download {label}")
        }
    }
    pub fn subscribers(&self, count: &str) -> String {
        if self.is_arabic {
            format!("{count} مشترك")
        } else {
            format!("{count} subscribers")
        }
    }
    pub fn likes(&self, count: &str) -> String {
        if self.is_arabic {
            format!("{count} إعجاب")
        } else {
            format!("{count} likes")
        }
    }
    pub fn videos_count(&self, count: usize) -> String {
        if self.is_arabic {
            format!("{count} فيديو")
        } else {
            format!("{count} videos")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_is_complete_and_templates_render() {
        let strings = Strings::en();
        assert!(!strings.app_name.is_empty());
        assert_eq!(strings.categories.len(), 7);
        assert!(strings.results_for("rust").contains("rust"));
        assert_eq!(Language::from_code("ar"), Language::Ar);
        for catalog in [Strings::en(), Strings::ar()] {
            assert!(
                catalog
                    .all_values()
                    .iter()
                    .all(|value| !value.trim().is_empty())
            );
        }
    }
}
