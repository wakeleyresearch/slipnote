const state = {
  notes: [],
  settings: {
    autoSave: true,
    minChars: 3,
    showToast: true
  },
  filter: ""
};

const elements = {
  noteCount: document.getElementById("noteCount"),
  autoSaveToggle: document.getElementById("autoSaveToggle"),
  toastToggle: document.getElementById("toastToggle"),
  minCharsInput: document.getElementById("minCharsInput"),
  searchInput: document.getElementById("searchInput"),
  saveSelectionButton: document.getElementById("saveSelectionButton"),
  helperStatusText: document.getElementById("helperStatusText"),
  openMessagesButton: document.getElementById("openMessagesButton"),
  captureDesktopButton: document.getElementById("captureDesktopButton"),
  statusText: document.getElementById("statusText"),
  exportJsonButton: document.getElementById("exportJsonButton"),
  exportTextButton: document.getElementById("exportTextButton"),
  clearButton: document.getElementById("clearButton"),
  notesList: document.getElementById("notesList")
};

let saveSettingsTimer = 0;

bootstrap();

async function bootstrap() {
  bindEvents();
  await loadState();
  render();
}

function bindEvents() {
  elements.saveSelectionButton.addEventListener("click", saveCurrentSelection);
  elements.openMessagesButton.addEventListener("click", () => {
    sendMessage({ type: "open-messages-page" });
  });
  elements.captureDesktopButton.addEventListener("click", captureDesktopSelection);

  elements.searchInput.addEventListener("input", () => {
    state.filter = elements.searchInput.value.trim().toLowerCase();
    renderNotes();
  });

  elements.autoSaveToggle.addEventListener("change", () => {
    state.settings.autoSave = elements.autoSaveToggle.checked;
    saveSettings();
  });

  elements.toastToggle.addEventListener("change", () => {
    state.settings.showToast = elements.toastToggle.checked;
    saveSettings();
  });

  elements.minCharsInput.addEventListener("input", () => {
    state.settings.minChars = elements.minCharsInput.value;
    window.clearTimeout(saveSettingsTimer);
    saveSettingsTimer = window.setTimeout(saveSettings, 250);
  });

  elements.exportJsonButton.addEventListener("click", () => {
    downloadFile(
      `hibeams-${todayStamp()}.json`,
      JSON.stringify(state.notes, null, 2),
      "application/json"
    );
  });

  elements.exportTextButton.addEventListener("click", () => {
    const text = state.notes.map(formatNoteForTextExport).join("\n\n---\n\n");
    downloadFile(`hibeams-${todayStamp()}.txt`, text, "text/plain");
  });

  elements.clearButton.addEventListener("click", async () => {
    if (state.notes.length === 0 || !confirm("Delete all saved highlight notes?")) {
      return;
    }

    const response = await sendMessage({ type: "clear-notes" });
    if (response.ok) {
      state.notes = [];
      render();
    }
  });

  elements.notesList.addEventListener("click", async (event) => {
    const button = event.target.closest("button[data-action]");
    if (!button) {
      return;
    }

    const note = state.notes.find((item) => item.id === button.dataset.id);
    if (!note) {
      return;
    }

    if (button.dataset.action === "copy") {
      await copyToClipboard(note.text);
      button.textContent = "Copied";
      window.setTimeout(() => {
        button.textContent = "Copy";
      }, 900);
      return;
    }

    if (button.dataset.action === "delete") {
      const response = await sendMessage({ type: "delete-note", id: note.id });
      if (response.ok) {
        state.notes = response.notes;
        render();
      }
    }
  });
}

async function loadState() {
  try {
    const [notesResponse, settingsResponse, helperResponse] = await Promise.all([
      sendMessage({ type: "list-notes" }),
      sendMessage({ type: "get-settings" }),
      sendMessage({ type: "helper.status" })
    ]);

    state.notes = notesResponse.ok ? notesResponse.notes : [];
    state.settings = settingsResponse.ok ? settingsResponse.settings : state.settings;
    renderHelperStatus(helperResponse);
  } catch (error) {
    setStatus(error instanceof Error ? error.message : "Could not load extension state.");
  }
}

function render() {
  renderSettings();
  renderNotes();
}

function renderSettings() {
  elements.autoSaveToggle.checked = Boolean(state.settings.autoSave);
  elements.toastToggle.checked = Boolean(state.settings.showToast);
  elements.minCharsInput.value = state.settings.minChars;
}

function renderHelperStatus(response) {
  if (!elements.helperStatusText) {
    return;
  }

  if (response?.connected) {
    elements.helperStatusText.textContent = "Connected";
    return;
  }

  elements.helperStatusText.textContent = response?.lastError || "Not connected";
}

function renderNotes() {
  const filteredNotes = filterNotes();
  elements.notesList.replaceChildren();

  elements.noteCount.textContent = `${state.notes.length} saved ${state.notes.length === 1 ? "note" : "notes"}`;

  if (filteredNotes.length === 0) {
    const empty = document.createElement("div");
    empty.className = "empty";
    empty.textContent = state.notes.length === 0 ? "Highlight text on a web page to save your first note." : "No notes match the current search.";
    elements.notesList.append(empty);
    return;
  }

  const fragment = document.createDocumentFragment();
  for (const note of filteredNotes) {
    fragment.append(createNoteElement(note));
  }
  elements.notesList.append(fragment);
}

function createNoteElement(note) {
  const article = document.createElement("article");
  article.className = "note";

  const text = document.createElement("p");
  text.className = "note-text";
  text.textContent = note.text;

  const meta = document.createElement("div");
  meta.className = "note-meta";

  const link = document.createElement("a");
  link.href = note.url || "#";
  link.target = "_blank";
  link.rel = "noopener noreferrer";
  link.textContent = note.pageTitle || note.origin || "Source page";
  meta.append(link);

  const time = document.createElement("time");
  time.dateTime = note.createdAt;
  time.textContent = formatDate(note.createdAt);
  meta.append(time);

  const actions = document.createElement("div");
  actions.className = "note-actions";
  actions.append(
    createActionButton("copy", note.id, "Copy"),
    createActionButton("delete", note.id, "Delete", "danger")
  );

  article.append(text);
  const secretSummary = describeSecrets(note);
  if (secretSummary) {
    const secret = document.createElement("p");
    secret.className = "note-secret";
    secret.textContent = secretSummary;
    article.append(secret);
  }
  article.append(meta, actions);
  return article;
}

// The stored note holds only the redacted text and a description of each
// detected secret, so there is no raw value here to mask.
function describeSecrets(note) {
  if (!Array.isArray(note.secrets) || note.secrets.length === 0) {
    return "";
  }

  const fields = Array.from(new Set(note.secrets.map((secret) => secret.field).filter(Boolean)));
  return `Secret redacted: ${fields.join(", ") || "unnamed"}`;
}

function createActionButton(action, id, label, extraClass = "") {
  const button = document.createElement("button");
  button.type = "button";
  button.dataset.action = action;
  button.dataset.id = id;
  button.textContent = label;
  if (extraClass) {
    button.className = extraClass;
  }
  return button;
}

function filterNotes() {
  if (!state.filter) {
    return state.notes;
  }

  return state.notes.filter((note) => {
    const haystack = `${note.text} ${note.pageTitle || ""} ${note.url || ""}`.toLowerCase();
    return haystack.includes(state.filter);
  });
}

async function saveSettings() {
  try {
    const response = await sendMessage({
      type: "update-settings",
      settings: {
        autoSave: elements.autoSaveToggle.checked,
        showToast: elements.toastToggle.checked,
        minChars: elements.minCharsInput.value
      }
    });

    if (response.ok) {
      state.settings = response.settings;
      renderSettings();
    }
  } catch (error) {
    setStatus(error instanceof Error ? error.message : "Could not save settings.");
  }
}

async function saveCurrentSelection() {
  elements.saveSelectionButton.disabled = true;
  setStatus("Saving current highlight...");

  try {
    const response = await captureCurrentSelection();
    await loadState();
    render();
    setStatus(describeSaveResponse(response));
  } catch (error) {
    setStatus(error instanceof Error ? error.message : "Could not save the current highlight.");
  } finally {
    elements.saveSelectionButton.disabled = false;
  }
}

async function captureDesktopSelection() {
  elements.captureDesktopButton.disabled = true;
  setStatus("Capturing desktop selection...");

  try {
    const response = await sendMessage({
      type: "capture.currentSelection",
      source: "desktop"
    });
    setStatus(describeCaptureResponse(response));
  } catch (error) {
    setStatus(error instanceof Error ? error.message : "Could not capture desktop selection.");
  } finally {
    elements.captureDesktopButton.disabled = false;
  }
}

function describeCaptureResponse(response) {
  if (!response?.ok) {
    return response?.error || "Desktop capture is not available.";
  }

  if (response.note?.text) {
    return "Captured desktop selection into encrypted helper storage.";
  }

  return "No desktop selection captured.";
}

async function captureCurrentSelection() {
  const tab = await getActiveTab();
  if (!tab?.id) {
    throw new Error("No active tab found.");
  }

  try {
    return await sendTabMessage(tab.id, { type: "capture-current-selection" });
  } catch (error) {
    if (!isMissingContentScriptError(error)) {
      throw error;
    }
  }

  await injectContentScript(tab.id);
  return sendTabMessage(tab.id, { type: "capture-current-selection" });
}

function getActiveTab() {
  return new Promise((resolve, reject) => {
    chrome.tabs.query({ active: true, currentWindow: true }, (tabs) => {
      const error = chrome.runtime.lastError;
      if (error) {
        reject(new Error(error.message));
        return;
      }

      resolve(tabs[0] || null);
    });
  });
}

function sendTabMessage(tabId, message) {
  return new Promise((resolve, reject) => {
    chrome.tabs.sendMessage(tabId, message, (response) => {
      const error = chrome.runtime.lastError;
      if (error) {
        reject(new Error(error.message));
        return;
      }

      resolve(response || { ok: false, error: "No response" });
    });
  });
}

function injectContentScript(tabId) {
  if (!chrome.scripting?.executeScript) {
    throw new Error("Chrome scripting API is unavailable.");
  }

  return chrome.scripting.executeScript({
    target: {
      tabId,
      allFrames: true
    },
    files: ["contentScript.js"]
  });
}

function isMissingContentScriptError(error) {
  const message = String(error?.message || "");
  return message.includes("Receiving end does not exist") ||
    message.includes("Could not establish connection");
}

function describeSaveResponse(response) {
  if (!response?.ok) {
    return response?.error || "Could not save the current highlight.";
  }

  if (response.saved) {
    return response.secretsRedacted
      ? "Saved current highlight with the detected secret redacted."
      : "Saved current highlight.";
  }

  if (response.duplicate) {
    return "That highlight is already saved.";
  }

  if (response.reason === "empty") {
    return "No highlighted text found on this page.";
  }

  if (response.reason === "too-short") {
    return "Highlight is shorter than the minimum length.";
  }

  return "No highlight saved.";
}

function setStatus(message) {
  elements.statusText.textContent = message || "";
}

function sendMessage(message) {
  return new Promise((resolve, reject) => {
    chrome.runtime.sendMessage(message, (response) => {
      const error = chrome.runtime.lastError;
      if (error) {
        reject(new Error(error.message));
        return;
      }

      resolve(response || { ok: false, error: "No response" });
    });
  });
}

async function copyToClipboard(text) {
  if (navigator.clipboard?.writeText) {
    await navigator.clipboard.writeText(text);
    return;
  }

  const textarea = document.createElement("textarea");
  textarea.value = text;
  textarea.style.position = "fixed";
  textarea.style.left = "-9999px";
  document.body.append(textarea);
  textarea.select();
  document.execCommand("copy");
  textarea.remove();
}

function downloadFile(filename, contents, type) {
  const blob = new Blob([contents], { type });
  const url = URL.createObjectURL(blob);
  const anchor = document.createElement("a");
  anchor.href = url;
  anchor.download = filename;
  document.body.append(anchor);
  anchor.click();
  anchor.remove();
  URL.revokeObjectURL(url);
}

function formatDate(value) {
  const date = new Date(value);
  if (Number.isNaN(date.getTime())) {
    return "";
  }

  return new Intl.DateTimeFormat(undefined, {
    dateStyle: "medium",
    timeStyle: "short"
  }).format(date);
}

function todayStamp() {
  return new Date().toISOString().slice(0, 10);
}

function formatNoteForTextExport(note) {
  return [
    note.text,
    note.pageTitle ? `Source: ${note.pageTitle}` : "",
    note.url ? `URL: ${note.url}` : "",
    note.createdAt ? `Saved: ${formatDate(note.createdAt)}` : ""
  ].filter(Boolean).join("\n");
}
