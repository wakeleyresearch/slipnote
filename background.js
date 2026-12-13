// Defines HiBeamsSecrets. If this fails to load the service worker does not
// start, so nothing can be captured without the guard.
importScripts("secretDetector.js");

const NOTES_KEY = "highlightNotes.notes";
const SETTINGS_KEY = "highlightNotes.settings";
const HELPER_NAME = "com.wakeley.highlight_notes_helper";
const HELPER_TIMEOUT_MS = 5000;
const QUICK_REPLY_MS = 10000;

const DEFAULT_SETTINGS = Object.freeze({
  autoSave: true,
  minChars: 3,
  showToast: true
});

let helperPort = null;
let helperConnected = false;
let helperLastError = "Not connected";
let helperRequestIndex = 0;
const pendingHelperRequests = new Map();
const quickReplyNotifications = new Map();

chrome.runtime.onInstalled.addListener(async () => {
  await initializeSettings();
  installContextMenus();
  await injectIntoOpenTabs();
});

chrome.runtime.onStartup.addListener(() => {
  injectIntoOpenTabs();
});

if (chrome.notifications) {
  chrome.notifications.onClicked.addListener((notificationId) => {
    const messageId = quickReplyNotifications.get(notificationId);
    if (messageId) {
      openMessagesPage({ messageId });
      chrome.notifications.clear(notificationId);
    }
  });

  chrome.notifications.onButtonClicked.addListener((notificationId) => {
    const messageId = quickReplyNotifications.get(notificationId);
    if (messageId) {
      openMessagesPage({ messageId });
      chrome.notifications.clear(notificationId);
    }
  });

  chrome.notifications.onClosed.addListener((notificationId) => {
    quickReplyNotifications.delete(notificationId);
  });
}

if (chrome.contextMenus) {
  chrome.contextMenus.onClicked.addListener((info, tab) => {
    if (info.menuItemId === "highlight-notes-save-image") {
      saveImageHighlight(info, tab);
    }
  });
}

async function initializeSettings() {
  const stored = await chrome.storage.sync.get(SETTINGS_KEY);
  if (!stored[SETTINGS_KEY]) {
    await chrome.storage.sync.set({ [SETTINGS_KEY]: DEFAULT_SETTINGS });
  }
}

function installContextMenus() {
  if (!chrome.contextMenus) {
    return;
  }

  chrome.contextMenus.removeAll(() => {
    chrome.contextMenus.create({
      id: "highlight-notes-save-image",
      title: "Save Image to HiBeams",
      contexts: ["image"]
    });
  });
}

chrome.runtime.onMessage.addListener((message, sender, sendResponse) => {
  if (!message || typeof message.type !== "string") {
    return false;
  }

  handleMessage(message, sender)
    .then(sendResponse)
    .catch((error) => {
      sendResponse({
        ok: false,
        error: error instanceof Error ? error.message : String(error)
      });
    });

  return true;
});

async function handleMessage(message, sender) {
  switch (message.type) {
    case "save-highlight":
      return saveHighlight(message, sender);
    case "list-notes":
      return listNotes();
    case "delete-note":
      return deleteNote(message.id);
    case "clear-notes":
      return clearNotes();
    case "get-settings":
      return { ok: true, settings: await readSettings() };
    case "update-settings":
      return updateSettings(message.settings);
    case "helper.status":
      return getHelperStatus();
    case "helper.request":
      return sendHelperRequest(message.request || {});
    case "open-messages-page":
      return openMessagesPage({ messageId: message.messageId });
    // INCOMPLETE: secret routing is not built. Both endpoints are commented
    // out here and at routeSecretToRecordField / routeSecretToPageInput below.
    // case "secrets.routeToRecordField":
    //   return routeSecretToRecordField(message);
    // case "secrets.fillPageInput":
    //   return routeSecretToPageInput(message);
    default:
      if (isHelperRequestType(message.type)) {
        return sendHelperRequest(message);
      }

      return { ok: false, error: `Unknown message type: ${message.type}` };
  }
}

function isHelperRequestType(type) {
  return type.startsWith("cards.") ||
    type.startsWith("notebooks.") ||
    type.startsWith("messages.") ||
    type.startsWith("ai.") ||
    type.startsWith("capture.") ||
    type.startsWith("identity.") ||
    type.startsWith("pairing.") ||
    type.startsWith("discovery.") ||
    type.startsWith("voice.") ||
    type.startsWith("state.") ||
    type.startsWith("notes.") ||
    type.startsWith("targets.") ||
    type.startsWith("contacts.") ||
    type.startsWith("groups.") ||
    type.startsWith("receivePreferences.") ||
    type.startsWith("outbox.") ||
    type === "helper.ping";
}

async function saveHighlight(message, sender) {
  const settings = await readSettings();
  if (!message.force && !settings.autoSave) {
    return { ok: true, saved: false, reason: "disabled" };
  }

  const text = normalizeText(message.text);
  if (!text || text.length < settings.minChars) {
    return { ok: true, saved: false, reason: "too-short" };
  }

  const url = normalizeUrl(sender.tab?.url || message.url);
  const now = Date.now();
  // From here on only the guarded note exists: detected secrets are redacted
  // before the duplicate check, storage, the helper mirror and the response.
  const { note, secretCount } = HiBeamsSecrets.guardNote({
    id: createId(),
    text,
    pageTitle: normalizeText(sender.tab?.title || message.title || "Untitled page"),
    url,
    origin: getOrigin(url),
    sourceApp: "Browser",
    captureType: "browser",
    createdAt: new Date(now).toISOString()
  });

  const stored = await chrome.storage.local.get({ [NOTES_KEY]: [] });
  const notes = Array.isArray(stored[NOTES_KEY]) ? stored[NOTES_KEY] : [];
  const duplicate = notes.slice(0, 25).some((existing) => {
    const createdAt = Date.parse(existing.createdAt || "");
    return existing.text === note.text &&
      existing.url === note.url &&
      Number.isFinite(createdAt) &&
      now - createdAt < 5000;
  });

  if (duplicate) {
    return { ok: true, saved: false, duplicate: true };
  }

  const nextNotes = [note, ...notes];
  await chrome.storage.local.set({ [NOTES_KEY]: nextNotes });
  mirrorNoteToHelper(note);

  return { ok: true, saved: true, note, count: nextNotes.length, secretsRedacted: secretCount };
}

async function saveImageHighlight(info, tab) {
  const imageUrl = normalizeUrl(info.srcUrl || "");
  if (!imageUrl) {
    return;
  }

  const now = Date.now();
  const pageUrl = normalizeUrl(info.pageUrl || tab?.url || "");
  const { note } = HiBeamsSecrets.guardNote({
    id: createId(),
    text: normalizeText(info.selectionText || tab?.title || "Image highlight"),
    pageTitle: normalizeText(tab?.title || "Image highlight"),
    url: pageUrl,
    origin: getOrigin(pageUrl),
    sourceApp: "Browser",
    captureType: "image",
    imageUrl,
    metadata: {
      mediaType: "image",
      srcUrl: imageUrl,
      frameUrl: info.frameUrl || "",
      pageUrl
    },
    createdAt: new Date(now).toISOString()
  });

  const stored = await chrome.storage.local.get({ [NOTES_KEY]: [] });
  const notes = Array.isArray(stored[NOTES_KEY]) ? stored[NOTES_KEY] : [];
  const nextNotes = [note, ...notes];
  await chrome.storage.local.set({ [NOTES_KEY]: nextNotes });
  mirrorNoteToHelper(note);
}

function mirrorNoteToHelper(note) {
  sendHelperRequest({
    type: "notes.upsert",
    note
  }).catch(() => {
    // Local browser notes remain authoritative when the helper is not installed.
  });
}

// ---------------------------------------------------------------------------
// INCOMPLETE: secret routing endpoints. Not built; commented out on purpose.
//
// HiBeamsSecrets.guardNote() discards a detected value and keeps only its
// description (note.secrets[].field and so on). Neither endpoint below can
// work until the detector hands the value over, which it never does today,
// and which of the two is wanted has not been decided.
//
// 1. Record field: keep the value, encrypted, in a typed field of the helper's
//    record store. Needs a helper request that does not exist yet
//    ("secrets.upsert" is a placeholder name) and that stores the value apart
//    from the note body, so cards, AI context and the outbox cannot pick it up.
//
// async function routeSecretToRecordField({ noteId, field, value }) {
//   return sendHelperRequest({ type: "secrets.upsert", noteId, field, value });
// }
//
// 2. Page input: fill the value into the matching input on the page the user
//    has open. Only on a click in the extension's own UI, only in the top
//    frame, and only on an origin the user has approved for that field. Needs
//    a "fill-secret-field" handler in contentScript.js, which does not exist.
//
// async function routeSecretToPageInput({ tabId, field, value, approvedOrigin }) {
//   const tab = await chrome.tabs.get(tabId);
//   if (getOrigin(tab.url) !== approvedOrigin) {
//     return { ok: false, error: "This page is not approved for that field." };
//   }
//   return chrome.tabs.sendMessage(tabId, { type: "fill-secret-field", field, value }, { frameId: 0 });
// }
// ---------------------------------------------------------------------------

async function listNotes() {
  const stored = await chrome.storage.local.get({ [NOTES_KEY]: [] });
  const notes = Array.isArray(stored[NOTES_KEY]) ? stored[NOTES_KEY] : [];
  return { ok: true, notes };
}

async function deleteNote(id) {
  if (!id) {
    return { ok: false, error: "Missing note id" };
  }

  const stored = await chrome.storage.local.get({ [NOTES_KEY]: [] });
  const notes = Array.isArray(stored[NOTES_KEY]) ? stored[NOTES_KEY] : [];
  const nextNotes = notes.filter((note) => note.id !== id);
  await chrome.storage.local.set({ [NOTES_KEY]: nextNotes });
  return { ok: true, deleted: notes.length - nextNotes.length, notes: nextNotes };
}

async function clearNotes() {
  await chrome.storage.local.set({ [NOTES_KEY]: [] });
  return { ok: true, notes: [] };
}

async function readSettings() {
  const stored = await chrome.storage.sync.get(SETTINGS_KEY);
  return sanitizeSettings(stored[SETTINGS_KEY]);
}

async function updateSettings(nextSettings) {
  const current = await readSettings();
  const settings = sanitizeSettings({ ...current, ...(nextSettings || {}) });
  await chrome.storage.sync.set({ [SETTINGS_KEY]: settings });
  return { ok: true, settings };
}

function sanitizeSettings(settings) {
  const rawMinChars = Number(settings?.minChars);
  return {
    autoSave: typeof settings?.autoSave === "boolean" ? settings.autoSave : DEFAULT_SETTINGS.autoSave,
    minChars: Number.isFinite(rawMinChars) ? Math.min(500, Math.max(1, Math.round(rawMinChars))) : DEFAULT_SETTINGS.minChars,
    showToast: typeof settings?.showToast === "boolean" ? settings.showToast : DEFAULT_SETTINGS.showToast
  };
}

function getHelperStatus() {
  return {
    ok: true,
    connected: helperConnected,
    helperName: HELPER_NAME,
    lastError: helperLastError
  };
}

function sendHelperRequest(request, options = {}) {
  return new Promise((resolve) => {
    const id = request.id || createHelperRequestId();
    const payload = { ...request, id };
    let port;

    try {
      port = ensureHelperPort();
    } catch (error) {
      resolve({
        id,
        ok: false,
        error: `Private helper unavailable: ${error instanceof Error ? error.message : String(error)}`
      });
      return;
    }

    const timer = setTimeout(() => {
      pendingHelperRequests.delete(id);
      resolve({ id, ok: false, error: "Private helper request timed out." });
    }, options.timeoutMs || HELPER_TIMEOUT_MS);

    pendingHelperRequests.set(id, { resolve, timer });

    try {
      port.postMessage(payload);
    } catch (error) {
      clearTimeout(timer);
      pendingHelperRequests.delete(id);
      resetHelperPort(error instanceof Error ? error.message : String(error));
      resolve({ id, ok: false, error: helperLastError });
    }
  });
}

function ensureHelperPort() {
  if (helperPort) {
    return helperPort;
  }

  if (!chrome.runtime.connectNative) {
    throw new Error("Native Messaging API is unavailable.");
  }

  helperPort = chrome.runtime.connectNative(HELPER_NAME);
  helperConnected = true;
  helperLastError = "";
  helperPort.onMessage.addListener(handleHelperMessage);
  helperPort.onDisconnect.addListener(handleHelperDisconnect);
  return helperPort;
}

function handleHelperMessage(message) {
  if (message?.id && pendingHelperRequests.has(message.id)) {
    const pending = pendingHelperRequests.get(message.id);
    pendingHelperRequests.delete(message.id);
    clearTimeout(pending.timer);
    pending.resolve(message);
    return;
  }

  if (typeof message?.type === "string" && message.type.startsWith("event.")) {
    handleHelperEvent(message);
  }
}

function handleHelperDisconnect() {
  const error = chrome.runtime.lastError?.message || "Private helper disconnected.";
  resetHelperPort(error);
}

function resetHelperPort(error) {
  helperPort = null;
  helperConnected = false;
  helperLastError = error || "Not connected";

  for (const [id, pending] of pendingHelperRequests) {
    clearTimeout(pending.timer);
    pending.resolve({ id, ok: false, error: helperLastError });
  }
  pendingHelperRequests.clear();
}

function handleHelperEvent(event) {
  if (event.type === "event.messageReceived" && event.messageId) {
    showQuickReplyNotification(event);
  }
  if (event.type === "event.activeTargetsChanged" || event.type === "event.peerState" || event.type === "event.deliveryUpdated") {
    chrome.runtime.sendMessage(event).catch(() => {});
  }
}

function showQuickReplyNotification(event) {
  if (!chrome.notifications) {
    return;
  }

  const notificationId = `highlight-notes-message-${event.messageId}`;
  quickReplyNotifications.set(notificationId, event.messageId);

  chrome.notifications.create(notificationId, {
    type: "basic",
    iconUrl: "icons/icon.svg",
    title: "HiBeams",
    message: event.preview || "New received message",
    contextMessage: "Click within 10 seconds to reply",
    buttons: [{ title: "Reply" }],
    requireInteraction: false
  });

  setTimeout(() => {
    quickReplyNotifications.delete(notificationId);
    chrome.notifications.clear(notificationId);
  }, QUICK_REPLY_MS);
}

function openMessagesPage({ messageId } = {}) {
  const url = new URL(chrome.runtime.getURL("messages.html"));
  if (messageId) {
    url.searchParams.set("messageId", messageId);
  }

  chrome.tabs.create({ url: url.href });
  return { ok: true };
}

function createHelperRequestId() {
  helperRequestIndex += 1;
  return `ext-${Date.now().toString(36)}-${helperRequestIndex.toString(36)}`;
}

function normalizeText(value) {
  return String(value || "")
    .replace(/\s+/g, " ")
    .trim();
}

function normalizeUrl(value) {
  const raw = String(value || "");
  try {
    const url = new URL(raw);
    url.hash = "";
    return url.href;
  } catch {
    return raw;
  }
}

function getOrigin(value) {
  try {
    return new URL(value).origin;
  } catch {
    return "";
  }
}

function createId() {
  if (crypto.randomUUID) {
    return crypto.randomUUID();
  }

  return `${Date.now().toString(36)}-${Math.random().toString(36).slice(2)}`;
}

async function injectIntoOpenTabs() {
  if (!chrome.tabs?.query || !chrome.scripting?.executeScript) {
    return;
  }

  try {
    const tabs = await chrome.tabs.query({});
    await Promise.allSettled(
      tabs
        .filter((tab) => Number.isInteger(tab.id))
        .map((tab) => chrome.scripting.executeScript({
          target: {
            tabId: tab.id,
            allFrames: true
          },
          files: ["contentScript.js"]
        }))
    );
  } catch {
    // Some Chrome pages and extension pages cannot receive content scripts.
  }
}
