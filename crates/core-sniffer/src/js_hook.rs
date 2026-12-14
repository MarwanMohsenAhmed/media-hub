//! Injected WebView initialization script for zero-CA network & DOM media sniffing.

/// JavaScript injected into every WebView document via `with_initialization_script`.
///
/// Wraps `fetch`, `XMLHttpRequest`, `PerformanceObserver`, `<video>/<audio>/<source>` DOM nodes,
/// and SPA history navigation, posting compact JSON payloads via `window.ipc.postMessage`.
pub const SNIFFER_INIT_SCRIPT: &str = r##"(function() {
  if (!window.location || (location.protocol !== "http:" && location.protocol !== "https:")) return;
  if (window.__mediahubSnifferInstalled) return;
  window.__mediahubSnifferInstalled = true;

  var seen = new Set();
  var MAX_SEEN = 512;

  function post(payload) {
    try {
      if (window.ipc && typeof window.ipc.postMessage === "function") {
        window.ipc.postMessage(JSON.stringify(payload));
      }
    } catch (_) {}
  }

  function looksMediaUrl(url, mime) {
    if (!url || typeof url !== "string") return false;
    var lower = url.toLowerCase();
    if (!lower.startsWith("http://") && !lower.startsWith("https://")) return false;
    if (mime && typeof mime === "string") {
      var m = mime.toLowerCase();
      if (
        m.indexOf("video/") !== -1 ||
        m.indexOf("audio/") !== -1 ||
        m.indexOf("mpegurl") !== -1 ||
        m.indexOf("dash+xml") !== -1
      ) {
        return true;
      }
    }
    var pathOnly = lower.split("?")[0].split("#")[0];
    return (
      pathOnly.endsWith(".m3u8") ||
      pathOnly.endsWith(".mpd") ||
      pathOnly.endsWith(".mp4") ||
      pathOnly.endsWith(".webm") ||
      pathOnly.endsWith(".mkv") ||
      pathOnly.endsWith(".m4a") ||
      pathOnly.endsWith(".mp3") ||
      pathOnly.endsWith(".aac") ||
      lower.indexOf(".m3u8?") !== -1 ||
      lower.indexOf(".mpd?") !== -1 ||
      lower.indexOf(".mp4?") !== -1 ||
      lower.indexOf("mime=video") !== -1 ||
      lower.indexOf("mime=audio") !== -1
    );
  }

  function emitMedia(url, mime) {
    try {
      if (!looksMediaUrl(url, mime)) return;
      var key = url + "|" + (mime || "");
      if (seen.has(key)) return;
      if (seen.size >= MAX_SEEN) seen.clear();
      seen.add(key);
      post({
        kind: "media_detected",
        url: url,
        mime: mime || null,
        title: document.title || "",
        page_url: location.href,
        cookies: document.cookie || ""
      });
    } catch (_) {}
  }

  // 1. Wrap window.fetch defensively
  try {
    if (typeof window.fetch === "function") {
      var origFetch = window.fetch;
      window.fetch = function(input, init) {
        var reqUrl = typeof input === "string" ? input : (input && input.url) || "";
        if (reqUrl) emitMedia(reqUrl, null);
        return origFetch.apply(this, arguments).then(function(resp) {
          try {
            var ct = resp && resp.headers ? resp.headers.get("content-type") : null;
            var finalUrl = (resp && resp.url) || reqUrl;
            if (finalUrl) emitMedia(finalUrl, ct);
          } catch (_) {}
          return resp;
        });
      };
    }
  } catch (_) {}

  // 2. Wrap XMLHttpRequest defensively
  try {
    if (window.XMLHttpRequest && XMLHttpRequest.prototype) {
      var origOpen = XMLHttpRequest.prototype.open;
      var origSend = XMLHttpRequest.prototype.send;
      XMLHttpRequest.prototype.open = function(method, url) {
        try {
          this.__mhUrl = typeof url === "string" ? new URL(url, location.href).href : "";
        } catch (_) {
          this.__mhUrl = typeof url === "string" ? url : "";
        }
        return origOpen.apply(this, arguments);
      };
      XMLHttpRequest.prototype.send = function() {
        var xhr = this;
        try {
          if (xhr.__mhUrl) emitMedia(xhr.__mhUrl, null);
          xhr.addEventListener("readystatechange", function() {
            if (xhr.readyState >= 2) {
              try {
                var ct = xhr.getResponseHeader("content-type");
                var u = xhr.responseURL || xhr.__mhUrl;
                if (u) emitMedia(u, ct);
              } catch (_) {}
            }
          });
        } catch (_) {}
        return origSend.apply(this, arguments);
      };
    }
  } catch (_) {}

  // 3. Scan DOM <video>, <audio>, <source>
  function scanDomMedia() {
    try {
      var els = document.querySelectorAll("video, audio, source");
      for (var i = 0; i < els.length; i++) {
        var el = els[i];
        var src = el.currentSrc || el.src || (el.getAttribute && el.getAttribute("src"));
        var type = el.type || (el.getAttribute && el.getAttribute("type")) || null;
        if (src) emitMedia(src, type);
      }
    } catch (_) {}
  }

  // 4. PerformanceObserver for worker / third-party resource loads
  try {
    if (typeof PerformanceObserver === "function") {
      var po = new PerformanceObserver(function(list) {
        var entries = list.getEntries();
        for (var i = 0; i < entries.length; i++) {
          if (entries[i] && entries[i].name) {
            emitMedia(entries[i].name, null);
          }
        }
      });
      po.observe({ entryTypes: ["resource"] });
    }
  } catch (_) {}

  // 5. SPA navigation & title updates
  var lastNavKey = "";
  function emitNav() {
    var key = location.href + "|" + (document.title || "");
    if (key === lastNavKey) return;
    lastNavKey = key;
    post({
      kind: "nav_update",
      url: location.href,
      title: document.title || ""
    });
  }

  if (window.history) {
    ["pushState", "replaceState"].forEach(function(fn) {
      var orig = history[fn];
      if (typeof orig === "function") {
        history[fn] = function() {
          var res = orig.apply(this, arguments);
          setTimeout(emitNav, 50);
          return res;
        };
      }
    });
  }
  window.addEventListener("popstate", emitNav);
  window.addEventListener("hashchange", emitNav);

  if (document.documentElement && typeof MutationObserver === "function") {
    var moTimer = null;
    var mo = new MutationObserver(function() {
      if (moTimer) return;
      moTimer = setTimeout(function() {
        moTimer = null;
        scanDomMedia();
        emitNav();
      }, 400);
    });
    mo.observe(document.documentElement, {
      childList: true,
      subtree: true,
      attributes: true,
      attributeFilter: ["src"]
    });
  }

  window.addEventListener("DOMContentLoaded", function() {
    scanDomMedia();
    emitNav();
  });
  setInterval(function() {
    scanDomMedia();
    emitNav();
  }, 2000);
})();"##;
