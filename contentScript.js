(() => {
  const GLOBAL_STATE_KEY = "__highlightNotesExtensionState";
  const SETTINGS_KEY = "highlightNotes.settings";
  const RECENT_SELECTION_MS = 30000;
  const DEFAULT_SETTINGS = {
    autoSave: true,
    minChars: 3,
    showToast: true
  };
  const previousState = window[GLOBAL_STATE_KEY];
  if (typeof previousState?.cleanup === "function") {
    try {
      previousState.cleanup();
    } catch {
      // Old extension contexts may already be invalidated after reload.
    }
  }

  const cleanupCallbacks = [];
  let settings = { ...DEFAULT_SETTINGS };
  let captureTimer = 0;
  let toastTimer = 0;
  let lastSentFingerprint = "";
  let lastSentAt = 0;
  let lastSelectionSnapshot = null;
  let lastSelectionAt = 0;

  window[GLOBAL_STATE_KEY] = {
    cleanup() {
      window.clearTimeout(captureTimer);
      window.clearTimeout(toastTimer);
      for (const cleanup of cleanupCallbacks.splice(0)) {
        try {
          cleanup();
        } catch {
          // Ignore cleanup failures from invalidated extension contexts.
        }
      }
    }
  };

  loadSettings();
  installListeners();

  function loadSettings() {
    chrome.storage.sync.get(SETTINGS_KEY, (stored) => {
      settings = sanitizeSettings(stored[SETTINGS_KEY]);
    });

    const handleStorageChange = (changes, areaName) => {
      if (areaName !== "sync" || !changes[SETTINGS_KEY]) {
        return;
      }

      settings = sanitizeSettings(changes[SETTINGS_KEY].newValue);
    };

    chrome.storage.onChanged.addListener(handleStorageChange);
    cleanupCallbacks.push(() => chrome.storage.onChanged.removeListener(handleStorageChange));
  }

  function installListeners() {
    addDomListener(document, "selectionchange", () => {
      rememberSelection();
      scheduleCapture(500);
    }, true);

    addDomListener(document, "pointerup", () => {
      rememberSelection();
      scheduleCapture(100);
    }, true);

    addDomListener(document, "keyup", (event) => {
      if (event.key === "Escape") {
        return;
      }

      rememberSelection();
      scheduleCapture(120);
    }, true);

    addDomListener(window, "blur", () => {
      rememberSelection();
      scheduleCapture(0);
    });

    const handleRuntimeMessage = (message, _sender, sendResponse) => {
      if (message?.type !== "capture-current-selection") {
        return false;
      }

      captureSelection({ force: true, useCachedSelection: true })
        .then(sendResponse)
        .catch((error) => {
          sendResponse({
            ok: false,
            error: error instanceof Error ? error.message : String(error)
          });
      });

      return true;
    };

    chrome.runtime.onMessage.addListener(handleRuntimeMessage);
    cleanupCallbacks.push(() => chrome.runtime.onMessage.removeListener(handleRuntimeMessage));
  }

  function addDomListener(target, type, handler, options) {
    target.addEventListener(type, handler, options);
    cleanupCallbacks.push(() => target.removeEventListener(type, handler, options));
  }

  function scheduleCapture(delay) {
    if (!settings.autoSave) {
      return;
    }

    window.clearTimeout(captureTimer);
    captureTimer = window.setTimeout(() => {
      captureSelection({ useCachedSelection: true });
    }, delay);
  }

  async function captureSelection({ force = false, useCachedSelection = false } = {}) {
    if (!force && !settings.autoSave) {
      return { ok: true, saved: false, reason: "disabled" };
    }

    const snapshot = readSelectionSnapshot() || (useCachedSelection ? getRecentSelectionSnapshot() : null);
    if (!snapshot?.text) {
      return { ok: true, saved: false, reason: "empty" };
    }

    const text = normalizeSelectionText(snapshot.text);
    if (!text || text.length < settings.minChars) {
      return { ok: true, saved: false, reason: "too-short" };
    }

    const now = Date.now();
    const fingerprint = `${snapshot.url}\n${text}`;
    if (!force && fingerprint === lastSentFingerprint && now - lastSentAt < 15000) {
      return { ok: true, saved: false, duplicate: true };
    }

    const response = await sendSaveHighlight({
      ...snapshot,
      text
    }, { force });

    if (response?.ok && (response.saved || response.duplicate)) {
      lastSentFingerprint = fingerprint;
      lastSentAt = now;
    }

    if (response?.saved && settings.showToast) {
      showToast(response.secretsRedacted ? "Secret detected: saved redacted" : "Highlight saved");
    }

    return response || { ok: false, error: "No response" };
  }

  function rememberSelection() {
    const snapshot = readSelectionSnapshot();
    if (!snapshot?.text) {
      return;
    }

    lastSelectionSnapshot = snapshot;
    lastSelectionAt = Date.now();
  }

  function getRecentSelectionSnapshot() {
    if (!lastSelectionSnapshot || Date.now() - lastSelectionAt > RECENT_SELECTION_MS) {
      return null;
    }

    return lastSelectionSnapshot;
  }

  function readSelectionSnapshot() {
    const text = normalizeSelectionText(readSelectionText());
    if (!text) {
      return null;
    }

    return {
      text,
      title: document.title,
      url: location.href
    };
  }

  function readSelectionText() {
    const formText = readFormSelectionText();
    if (formText) {
      return formText;
    }

    const selection = window.getSelection();
    if (!selection || selection.isCollapsed || selection.rangeCount === 0) {
      return "";
    }

    return selection.toString();
  }

  function readFormSelectionText() {
    const element = getDeepActiveElement();
    if (!element || !["INPUT", "TEXTAREA"].includes(element.tagName)) {
      return "";
    }

    const type = String(element.type || "").toLowerCase();
    const allowedInputTypes = new Set(["", "email", "number", "search", "tel", "text", "url"]);
    if (element.tagName === "INPUT" && !allowedInputTypes.has(type)) {
      return "";
    }

    if (typeof element.selectionStart !== "number" || typeof element.selectionEnd !== "number") {
      return "";
    }

    if (element.selectionStart === element.selectionEnd) {
      return "";
    }

    return element.value.slice(element.selectionStart, element.selectionEnd);
  }

  function getDeepActiveElement(root = document) {
    const activeElement = root.activeElement;
    if (activeElement?.shadowRoot?.activeElement) {
      return getDeepActiveElement(activeElement.shadowRoot);
    }

    return activeElement;
  }

  function sendSaveHighlight(snapshot, { force }) {
    return new Promise((resolve) => {
      chrome.runtime.sendMessage({
        type: "save-highlight",
        text: snapshot.text,
        title: snapshot.title,
        url: snapshot.url,
        force
      }, (response) => {
        const error = chrome.runtime.lastError;
        if (error) {
          resolve({ ok: false, error: error.message });
          return;
        }

        resolve(response || { ok: false, error: "No response" });
      });
    });
  }

  function normalizeSelectionText(value) {
    return String(value || "")
      .replace(/\s+/g, " ")
      .trim();
  }

  function sanitizeSettings(value) {
    const rawMinChars = Number(value?.minChars);
    return {
      autoSave: typeof value?.autoSave === "boolean" ? value.autoSave : DEFAULT_SETTINGS.autoSave,
      minChars: Number.isFinite(rawMinChars) ? Math.min(500, Math.max(1, Math.round(rawMinChars))) : DEFAULT_SETTINGS.minChars,
      showToast: typeof value?.showToast === "boolean" ? value.showToast : DEFAULT_SETTINGS.showToast
    };
  }

  function showToast(message) {
    let host = document.getElementById("highlight-notes-extension-toast");
    if (!host) {
      host = document.createElement("div");
      host.id = "highlight-notes-extension-toast";
      host.style.all = "initial";

      const shadow = host.attachShadow({ mode: "open" });
      shadow.innerHTML = `
        <style>
          .toast {
            position: fixed;
            right: 18px;
            bottom: 18px;
            z-index: 2147483647;
            max-width: 280px;
            padding: 10px 12px;
            border-radius: 8px;
            background: #111827;
            color: #ffffff;
            box-shadow: 0 10px 24px rgba(17, 24, 39, 0.24);
            font: 13px/1.35 system-ui, -apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif;
            opacity: 0;
            transform: translateY(6px);
            transition: opacity 150ms ease, transform 150ms ease;
            pointer-events: none;
          }

          .toast.visible {
            opacity: 1;
            transform: translateY(0);
          }
        </style>
        <div class="toast" role="status" aria-live="polite"></div>
      `;

      document.documentElement.appendChild(host);
    }

    const toast = host.shadowRoot.querySelector(".toast");
    toast.textContent = message;
    toast.classList.add("visible");

    window.clearTimeout(toastTimer);
    toastTimer = window.setTimeout(() => {
      toast.classList.remove("visible");
    }, 1400);
  }
})();
