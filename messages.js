const state = {
  activeView: "notes",
  notes: [],
  cards: [],
  messages: [],
  notebooks: [],
  contacts: [],
  groups: [],
  activeTargets: { targets: [], paused: false, updatedAt: 0 },
  receivePreferences: { global: "chat_log", perContact: {}, perGroup: {}, updatedAt: 0 },
  identityFingerprint: "",
  captureSettings: {
    hotkey: "Ctrl+Shift+H",
    clipboardFallback: false
  },
  localProfile: {
    username: ""
  },
  selectedCardIds: new Set(),
  selectedMessageIds: new Set(),
  search: "",
  tag: "",
  notebookFilter: "",
  sectionFilter: ""
};

const elements = {
  helperLine: document.getElementById("helperLine"),
  statusLine: document.getElementById("statusLine"),
  refreshButton: document.getElementById("refreshButton"),
  captureButton: document.getElementById("captureButton"),
  searchInput: document.getElementById("searchInput"),
  tagInput: document.getElementById("tagInput"),
  notebookFilterInput: document.getElementById("notebookFilterInput"),
  sectionFilterInput: document.getElementById("sectionFilterInput"),
  notebookOptions: document.getElementById("notebookOptions"),
  sectionOptions: document.getElementById("sectionOptions"),
  tabs: Array.from(document.querySelectorAll(".tabs button[data-view]")),
  notesView: document.getElementById("notesView"),
  messagesView: document.getElementById("messagesView"),
  cardsView: document.getElementById("cardsView"),
  dataView: document.getElementById("dataView"),
  sendView: document.getElementById("sendView"),
  aiView: document.getElementById("aiView"),
  captureView: document.getElementById("captureView"),
  aiPrompt: document.getElementById("aiPrompt"),
  aiPreviewButton: document.getElementById("aiPreviewButton"),
  aiSendButton: document.getElementById("aiSendButton"),
  aiOutput: document.getElementById("aiOutput"),
  localUsernameInput: document.getElementById("localUsernameInput"),
  saveProfileButton: document.getElementById("saveProfileButton"),
  sendOutput: document.getElementById("sendOutput"),
  hotkeyInput: document.getElementById("hotkeyInput"),
  clipboardFallbackToggle: document.getElementById("clipboardFallbackToggle"),
  saveCaptureSettingsButton: document.getElementById("saveCaptureSettingsButton"),
  captureNowButton: document.getElementById("captureNowButton"),
  identityFingerprint: document.getElementById("identityFingerprint"),
  acceptInviteInput: document.getElementById("acceptInviteInput"),
  acceptInviteButton: document.getElementById("acceptInviteButton"),
  acceptInviteOutput: document.getElementById("acceptInviteOutput"),
  targetsPauseToggle: document.getElementById("targetsPauseToggle"),
  activeTargetsList: document.getElementById("activeTargetsList"),
  recipientPicker: document.getElementById("recipientPicker"),
  contactsList: document.getElementById("contactsList"),
  newGroupNameInput: document.getElementById("newGroupNameInput"),
  createGroupButton: document.getElementById("createGroupButton"),
  groupsList: document.getElementById("groupsList"),
  receiveGlobalSelect: document.getElementById("receiveGlobalSelect"),
  receivePreferencesOutput: document.getElementById("receivePreferencesOutput")
};

bootstrap();

async function bootstrap() {
  bindEvents();
  const focusMessageId = new URLSearchParams(location.search).get("messageId");
  await loadAll();
  if (focusMessageId) {
    state.activeView = "messages";
  }
  render();
}

function bindEvents() {
  elements.refreshButton.addEventListener("click", loadAndRender);
  elements.captureButton.addEventListener("click", captureDesktopSelection);
  elements.captureNowButton.addEventListener("click", captureDesktopSelection);
  elements.saveCaptureSettingsButton.addEventListener("click", saveCaptureSettings);

  elements.searchInput.addEventListener("input", () => {
    state.search = elements.searchInput.value.trim().toLowerCase();
    renderCurrentView();
  });

  elements.tagInput.addEventListener("input", () => {
    state.tag = elements.tagInput.value.trim().toLowerCase();
    renderCurrentView();
  });

  elements.notebookFilterInput.addEventListener("input", () => {
    state.notebookFilter = elements.notebookFilterInput.value.trim().toLowerCase();
    renderCurrentView();
  });

  elements.sectionFilterInput.addEventListener("input", () => {
    state.sectionFilter = elements.sectionFilterInput.value.trim().toLowerCase();
    renderCurrentView();
  });

  for (const tab of elements.tabs) {
    tab.addEventListener("click", () => {
      state.activeView = tab.dataset.view;
      render();
    });
  }

  elements.notesView.addEventListener("click", handleNotesAction);
  elements.cardsView.addEventListener("click", handleCardsAction);
  elements.messagesView.addEventListener("click", handleMessagesAction);
  elements.messagesView.addEventListener("change", handleMessageSelection);
  elements.cardsView.addEventListener("change", handleCardSelection);
  elements.sendView.addEventListener("click", handleSendSetupAction);
  elements.saveProfileButton.addEventListener("click", saveLocalProfile);
  elements.aiPreviewButton.addEventListener("click", previewAiContext);
  elements.aiSendButton.addEventListener("click", askAi);

  elements.acceptInviteButton.addEventListener("click", acceptInvite);
  elements.targetsPauseToggle.addEventListener("change", () => updatePauseState(elements.targetsPauseToggle.checked));
  elements.createGroupButton.addEventListener("click", createGroup);
  elements.recipientPicker.addEventListener("change", handleRecipientPickerChange);
  elements.contactsList.addEventListener("click", handleContactsAction);
  elements.groupsList.addEventListener("click", handleGroupsAction);
  elements.groupsList.addEventListener("change", handleGroupMembershipChange);
  elements.receiveGlobalSelect.addEventListener("change", () => updateReceiveGlobal(elements.receiveGlobalSelect.value));
}

async function loadAndRender() {
  await loadAll();
  render();
}

async function loadAll() {
  const [
    helperStatus,
    notesResponse,
    cardsResponse,
    notebooksResponse,
    messagesResponse,
    captureResponse,
    profileResponse,
    contactsResponse,
    groupsResponse,
    targetsResponse,
    receiveResponse,
    stateResponse
  ] = await Promise.all([
    sendMessage({ type: "helper.status" }),
    sendMessage({ type: "list-notes" }),
    sendMessage({ type: "cards.list", filter: {} }),
    sendMessage({ type: "notebooks.list" }),
    sendMessage({ type: "messages.list" }),
    sendMessage({ type: "capture.settings.get" }),
    sendMessage({ type: "identity.profile.get" }),
    sendMessage({ type: "contacts.list" }),
    sendMessage({ type: "groups.list" }),
    sendMessage({ type: "targets.get" }),
    sendMessage({ type: "receivePreferences.get" }),
    sendMessage({ type: "state.get" })
  ]);

  renderHelperLine(helperStatus);
  state.notes = notesResponse.ok ? notesResponse.notes : [];
  state.cards = cardsResponse.ok ? cardsResponse.cards || [] : [];
  state.notebooks = notebooksResponse.ok ? notebooksResponse.notebooks || [] : deriveNotebooks(state.cards);
  state.messages = messagesResponse.ok ? messagesResponse.messages || [] : [];
  if (captureResponse.ok && captureResponse.settings) {
    state.captureSettings = captureResponse.settings;
  }
  if (profileResponse.ok && profileResponse.profile) {
    state.localProfile = profileResponse.profile;
  }
  state.contacts = contactsResponse.ok ? contactsResponse.contacts || [] : [];
  state.groups = groupsResponse.ok ? groupsResponse.groups || [] : [];
  if (targetsResponse.ok && targetsResponse.activeTargets) {
    state.activeTargets = targetsResponse.activeTargets;
  }
  if (receiveResponse.ok && receiveResponse.preferences) {
    state.receivePreferences = receiveResponse.preferences;
  }
  if (stateResponse.ok && stateResponse.fingerprint) {
    state.identityFingerprint = stateResponse.fingerprint;
  }
  elements.hotkeyInput.value = state.captureSettings.hotkey || "Ctrl+Shift+H";
  elements.clipboardFallbackToggle.checked = Boolean(state.captureSettings.clipboardFallback);
  elements.localUsernameInput.value = state.localProfile.username || "";
  if (elements.identityFingerprint) {
    elements.identityFingerprint.textContent = state.identityFingerprint || "unknown";
  }
  if (elements.targetsPauseToggle) {
    elements.targetsPauseToggle.checked = Boolean(state.activeTargets.paused);
  }
  if (elements.receiveGlobalSelect) {
    elements.receiveGlobalSelect.value = state.receivePreferences.global || "chat_log";
  }
  renderNotebookOptions();
  renderSendSetup();

  if (!cardsResponse.ok) {
    setStatus(cardsResponse.error || "Cards unavailable until the private helper is installed.");
  }
}

function render() {
  for (const tab of elements.tabs) {
    tab.classList.toggle("active", tab.dataset.view === state.activeView);
  }

  for (const view of [elements.notesView, elements.messagesView, elements.cardsView, elements.dataView, elements.sendView, elements.aiView, elements.captureView]) {
    view.classList.remove("active");
  }

  document.getElementById(`${state.activeView}View`).classList.add("active");
  renderCurrentView();
}

function renderCurrentView() {
  if (state.activeView === "notes") {
    renderNotes();
  } else if (state.activeView === "messages") {
    renderMessages();
  } else if (state.activeView === "cards") {
    renderCards();
  } else if (state.activeView === "data") {
    renderDataViews();
  }
}

function renderHelperLine(response) {
  if (response?.connected) {
    elements.helperLine.textContent = "Private helper connected";
  } else {
    elements.helperLine.textContent = response?.lastError || "Private helper is not connected";
  }
}

function renderNotes() {
  const notes = filterItems(state.notes);
  elements.notesView.replaceChildren();

  if (notes.length === 0) {
    elements.notesView.append(empty("No notes match the current filters."));
    return;
  }

  for (const note of notes) {
    const item = itemShell(note.pageTitle || "Browser highlight", note.text, [
      note.origin || note.url || "Browser",
      note.captureType || "text",
      describeSecretFields(note),
      formatDate(note.createdAt)
    ], note);
    item.querySelector(".item-actions").append(
      actionButton("card", note.id, "Make Card"),
      actionButton("copy", note.id, "Copy")
    );
    elements.notesView.append(item);
  }
}

function renderMessages() {
  const messages = filterItems(state.messages);
  elements.messagesView.replaceChildren();

  if (messages.length === 0) {
    elements.messagesView.append(empty("No received messages yet."));
    return;
  }

  for (const message of messages) {
    const item = itemShell(message.title || message.direction || "Message", message.body || message.text || "", [
      message.sourceApp || message.source || "Private helper",
      message.replyToMessageId ? `Reply to ${message.replyToMessageId}` : "",
      formatDate(message.createdAt)
    ], message);
    const selector = checkbox("message", message.id, state.selectedMessageIds.has(message.id));
    item.querySelector(".item-actions").prepend(selector);
    item.querySelector(".item-actions").append(actionButton("card", message.id, "Make Card"));
    item.append(replyBox(message.id));
    elements.messagesView.append(item);
  }
}

function renderCards() {
  const cards = filterCards(state.cards);
  elements.cardsView.replaceChildren();

  if (cards.length === 0) {
    elements.cardsView.append(empty("No cards match the current filters."));
    return;
  }

  for (const card of cards) {
    const tags = Array.isArray(card.tags) ? card.tags : [];
    const item = itemShell(card.title || "Index card", card.body || card.excerpt || "", [
      card.sourceApp || card.sourceTitle || card.sourceUrl || "Private helper",
      card.captureType || "",
      `${card.notebook || "Inbox"} / ${card.section || "Unsorted"}`,
      formatDate(card.updatedAt || card.createdAt)
    ], card);
    item.dataset.cardId = card.id;
    const selector = checkbox("card", card.id, state.selectedCardIds.has(card.id));
    item.querySelector(".item-actions").prepend(selector);
    if (tags.length > 0) {
      const meta = item.querySelector(".meta");
      for (const tag of tags) {
        const tagEl = document.createElement("span");
        tagEl.className = "tag";
        tagEl.textContent = tag;
        meta.append(tagEl);
      }
    }
    item.append(cardEditor(card));
    elements.cardsView.append(item);
  }
}

function renderDataViews() {
  elements.dataView.replaceChildren();
  const allItems = [
    ...state.notes.map((item) => ({ ...item, kind: "note" })),
    ...state.messages.map((item) => ({ ...item, kind: "message" })),
    ...state.cards.map((item) => ({ ...item, kind: "card" }))
  ];

  const panel = document.createElement("div");
  panel.className = "panel";
  const title = document.createElement("h2");
  title.textContent = "Notebook Data Views";
  const summary = document.createElement("div");
  summary.className = "data-grid";
  summary.append(
    statCard("Notes", state.notes.length),
    statCard("Messages", state.messages.length),
    statCard("Cards", state.cards.length),
    statCard("Sources", countUnique(allItems, (item) => item.sourceApp || item.origin || item.sourceTitle || "Unknown"))
  );
  panel.append(title, summary);
  elements.dataView.append(
    panel,
    breakdownPanel("Capture Types", groupCounts(allItems, (item) => item.captureType || item.kind)),
    breakdownPanel("Sources", groupCounts(allItems, (item) => item.sourceApp || item.origin || item.sourceTitle || "Unknown")),
    breakdownPanel("Notebooks", groupCounts(state.cards, (item) => item.notebook || "Inbox")),
    breakdownPanel("Sections", groupCounts(state.cards, (item) => `${item.notebook || "Inbox"} / ${item.section || "Unsorted"}`))
  );
}

function statCard(label, value) {
  const card = document.createElement("div");
  card.className = "stat";
  const valueEl = document.createElement("strong");
  valueEl.textContent = String(value);
  const labelEl = document.createElement("span");
  labelEl.textContent = label;
  card.append(valueEl, labelEl);
  return card;
}

function breakdownPanel(titleText, counts) {
  const panel = document.createElement("div");
  panel.className = "panel";
  const title = document.createElement("h2");
  title.textContent = titleText;
  panel.append(title);

  const entries = Object.entries(counts).sort((a, b) => b[1] - a[1]);
  if (entries.length === 0) {
    panel.append(empty("No data yet."));
    return panel;
  }

  for (const [label, count] of entries) {
    const row = document.createElement("div");
    row.className = "bar-row";
    const name = document.createElement("span");
    name.textContent = label;
    const bar = document.createElement("div");
    bar.className = "bar";
    bar.style.width = `${Math.max(8, Math.min(100, count * 16))}%`;
    const value = document.createElement("strong");
    value.textContent = String(count);
    row.append(name, bar, value);
    panel.append(row);
  }
  return panel;
}

function itemShell(titleText, bodyText, metaItems, rawItem = null) {
  const item = document.createElement("article");
  item.className = "item";

  const header = document.createElement("div");
  header.className = "item-header";

  const title = document.createElement("h2");
  title.className = "item-title";
  title.textContent = titleText || "Untitled";

  const actions = document.createElement("div");
  actions.className = "item-actions";

  header.append(title, actions);

  const body = document.createElement("p");
  body.className = "item-body";
  body.textContent = bodyText || "";

  const meta = document.createElement("div");
  meta.className = "meta";
  for (const value of metaItems.filter(Boolean)) {
    const span = document.createElement("span");
    span.textContent = value;
    meta.append(span);
  }

  item.append(header);
  if (rawItem?.imageUrl) {
    const image = document.createElement("img");
    image.className = "image-highlight";
    image.src = rawItem.imageUrl;
    image.alt = titleText || "Saved image highlight";
    item.append(image);
  }
  item.append(body, meta);

  if (rawItem) {
    const details = document.createElement("details");
    details.className = "metadata";
    const summary = document.createElement("summary");
    summary.textContent = "More metadata";
    const pre = document.createElement("pre");
    pre.textContent = JSON.stringify(cleanMetadata(rawItem), null, 2);
    details.append(summary, pre);
    item.append(details);
  }
  return item;
}

function actionButton(action, id, label) {
  const button = document.createElement("button");
  button.type = "button";
  button.dataset.action = action;
  button.dataset.id = id;
  button.textContent = label;
  return button;
}

function checkbox(kind, id, checked) {
  const label = document.createElement("label");
  label.className = "check";
  const input = document.createElement("input");
  input.type = "checkbox";
  input.dataset.kind = kind;
  input.dataset.id = id;
  input.checked = checked;
  const span = document.createElement("span");
  span.textContent = "Use";
  label.append(input, span);
  return label;
}

function replyBox(messageId) {
  const box = document.createElement("div");
  box.className = "reply-box";
  const input = document.createElement("input");
  input.type = "text";
  input.placeholder = "Reply referencing this message";
  input.dataset.replyInput = messageId;
  const button = actionButton("reply", messageId, "Reply");
  box.append(input, button);
  return box;
}

function cardEditor(card) {
  const details = document.createElement("details");
  details.className = "card-editor";

  const summary = document.createElement("summary");
  summary.textContent = "Edit card";

  const grid = document.createElement("div");
  grid.className = "card-editor-grid";
  grid.append(
    editorField("Title", "title", card.title || ""),
    editorField("Notebook", "notebook", card.notebook || "Inbox"),
    editorField("Section", "section", card.section || "Unsorted"),
    editorField("Tags", "tags", Array.isArray(card.tags) ? card.tags.join(", ") : ""),
    editorField("Body", "body", card.body || card.excerpt || "", "textarea", true)
  );

  const row = document.createElement("div");
  row.className = "button-row";
  const save = actionButton("save-card", card.id, "Save Card");
  save.className = "primary";
  row.append(save);

  details.append(summary, grid, row);
  return details;
}

function editorField(labelText, field, value, kind = "input", full = false) {
  const label = document.createElement("label");
  label.className = full ? "field full" : "field";

  const span = document.createElement("span");
  span.textContent = labelText;

  const control = kind === "textarea" ? document.createElement("textarea") : document.createElement("input");
  if (kind === "textarea") {
    control.rows = 5;
  } else {
    control.type = "text";
  }
  control.dataset.cardField = field;
  control.value = value;

  label.append(span, control);
  return label;
}

async function handleNotesAction(event) {
  const button = event.target.closest("button[data-action]");
  if (!button) {
    return;
  }

  const note = state.notes.find((item) => item.id === button.dataset.id);
  if (!note) {
    return;
  }

  if (button.dataset.action === "copy") {
    await navigator.clipboard.writeText(note.text || "");
    setStatus("Copied note text.");
    return;
  }

  if (button.dataset.action === "card") {
    const response = await sendMessage({
      type: "cards.createFromNote",
      noteId: note.id,
      note
    });
    setStatus(response.ok ? "Created index card." : response.error);
    await loadAndRender();
  }
}

async function handleCardsAction(event) {
  const button = event.target.closest("button[data-action='save-card']");
  if (!button) {
    return;
  }

  const editor = button.closest(".card-editor");
  const updates = {};
  for (const field of editor.querySelectorAll("[data-card-field]")) {
    updates[field.dataset.cardField] = field.value.trim();
  }
  updates.tags = parseTags(updates.tags || "");

  const response = await sendMessage({
    type: "cards.update",
    cardId: button.dataset.id,
    updates
  });
  setStatus(response.ok ? "Saved index card." : response.error);
  if (response.ok) {
    await loadAndRender();
  }
}

async function handleSendSetupAction(event) {
  const button = event.target.closest("button[data-invite-mode]");
  if (!button) {
    return;
  }

  const response = await sendMessage({
    type: "pairing.invite.create",
    mode: button.dataset.inviteMode
  });
  elements.sendOutput.textContent = JSON.stringify(response, null, 2);
}

async function saveLocalProfile() {
  const response = await sendMessage({
    type: "identity.profile.update",
    profile: {
      username: elements.localUsernameInput.value.trim()
    }
  });
  elements.sendOutput.textContent = JSON.stringify(response, null, 2);
  if (response.ok) {
    state.localProfile = response.profile;
  }
}

async function handleMessagesAction(event) {
  const button = event.target.closest("button[data-action]");
  if (!button) {
    return;
  }

  if (button.dataset.action === "card") {
    const message = state.messages.find((item) => item.id === button.dataset.id);
    if (!message) {
      return;
    }

    const response = await sendMessage({
      type: "cards.createFromMessage",
      messageId: button.dataset.id,
      message
    });
    setStatus(response.ok ? "Created card from message." : response.error);
    if (response.ok) {
      await loadAndRender();
    }
    return;
  }

  if (button.dataset.action !== "reply") {
    return;
  }

  const input = elements.messagesView.querySelector(`input[data-reply-input="${CSS.escape(button.dataset.id)}"]`);
  const body = input?.value.trim();
  if (!body) {
    setStatus("Write a reply first.");
    return;
  }

  const response = await sendMessage({
    type: "messages.reply",
    replyToMessageId: button.dataset.id,
    body
  });
  setStatus(response.ok ? "Reply stored locally." : response.error);
  if (response.ok) {
    input.value = "";
    await loadAndRender();
  }
}

function handleCardSelection(event) {
  const input = event.target.closest("input[data-kind='card']");
  if (!input) {
    return;
  }

  toggleSet(state.selectedCardIds, input.dataset.id, input.checked);
}

function handleMessageSelection(event) {
  const input = event.target.closest("input[data-kind='message']");
  if (!input) {
    return;
  }

  toggleSet(state.selectedMessageIds, input.dataset.id, input.checked);
}

async function previewAiContext() {
  const response = await sendMessage({
    type: "ai.contextPreview",
    scope: currentAiScope()
  });
  elements.aiOutput.textContent = JSON.stringify(response, null, 2);
}

async function askAi() {
  const response = await sendMessage({
    type: "ai.chat",
    scope: currentAiScope(),
    message: elements.aiPrompt.value.trim()
  });
  elements.aiOutput.textContent = JSON.stringify(response, null, 2);
}

function currentAiScope() {
  return {
    cardIds: Array.from(state.selectedCardIds),
    messageIds: Array.from(state.selectedMessageIds)
  };
}

async function captureDesktopSelection() {
  const response = await sendMessage({
    type: "capture.currentSelection",
    source: "desktop"
  });
  setStatus(response.ok ? "Captured desktop selection." : response.error);
  await loadAndRender();
}

async function saveCaptureSettings() {
  const settings = {
    hotkey: elements.hotkeyInput.value.trim() || "Ctrl+Shift+H",
    clipboardFallback: elements.clipboardFallbackToggle.checked
  };
  const response = await sendMessage({
    type: "capture.settings.update",
    settings
  });
  setStatus(response.ok ? "Saved capture settings." : response.error);
  await loadAll();
}

function filterItems(items) {
  if (!state.search) {
    return items;
  }

  return items.filter((item) => JSON.stringify(item).toLowerCase().includes(state.search));
}

function filterCards(cards) {
  return filterItems(cards).filter((card) => {
    if (state.tag) {
      const tags = Array.isArray(card.tags) ? card.tags : [];
      if (!tags.some((tag) => String(tag).toLowerCase().includes(state.tag))) {
        return false;
      }
    }

    if (state.notebookFilter && !String(card.notebook || "Inbox").toLowerCase().includes(state.notebookFilter)) {
      return false;
    }

    if (state.sectionFilter && !String(card.section || "Unsorted").toLowerCase().includes(state.sectionFilter)) {
      return false;
    }

    return true;
  });
}

function parseTags(value) {
  return value
    .split(",")
    .map((tag) => tag.trim())
    .filter(Boolean)
    .filter((tag, index, tags) => tags.indexOf(tag) === index)
    .slice(0, 32);
}

function renderNotebookOptions() {
  elements.notebookOptions.replaceChildren();
  elements.sectionOptions.replaceChildren();

  const notebooks = state.notebooks.length > 0 ? state.notebooks : deriveNotebooks(state.cards);
  const sectionNames = new Set();

  for (const notebook of notebooks) {
    const notebookOption = document.createElement("option");
    notebookOption.value = notebook.name || "Inbox";
    elements.notebookOptions.append(notebookOption);

    for (const section of notebook.sections || []) {
      sectionNames.add(section.name || "Unsorted");
    }
  }

  for (const name of Array.from(sectionNames).sort((a, b) => a.localeCompare(b))) {
    const sectionOption = document.createElement("option");
    sectionOption.value = name;
    elements.sectionOptions.append(sectionOption);
  }
}

function deriveNotebooks(cards) {
  const map = new Map();
  for (const card of cards) {
    const notebook = card.notebook || "Inbox";
    const section = card.section || "Unsorted";
    if (!map.has(notebook)) {
      map.set(notebook, new Map());
    }
    const sections = map.get(notebook);
    sections.set(section, (sections.get(section) || 0) + 1);
  }

  if (map.size === 0) {
    map.set("Inbox", new Map([["Unsorted", 0]]));
  }

  return Array.from(map.entries()).map(([name, sections]) => ({
    name,
    count: Array.from(sections.values()).reduce((total, count) => total + count, 0),
    sections: Array.from(sections.entries()).map(([sectionName, count]) => ({
      name: sectionName,
      count
    }))
  }));
}

// Notes are stored already redacted; this only names the fields that were.
function describeSecretFields(note) {
  if (!Array.isArray(note.secrets) || note.secrets.length === 0) {
    return "";
  }

  const fields = Array.from(new Set(note.secrets.map((secret) => secret.field).filter(Boolean)));
  return `Redacted: ${fields.join(", ") || "unnamed"}`;
}

function cleanMetadata(item) {
  const {
    text,
    body,
    excerpt,
    ...metadata
  } = item;
  return metadata;
}

function groupCounts(items, getLabel) {
  const counts = {};
  for (const item of items) {
    const label = String(getLabel(item) || "Unknown");
    counts[label] = (counts[label] || 0) + 1;
  }
  return counts;
}

function countUnique(items, getLabel) {
  return new Set(items.map(getLabel).filter(Boolean)).size;
}

function empty(text) {
  const div = document.createElement("div");
  div.className = "empty";
  div.textContent = text;
  return div;
}

function toggleSet(set, id, enabled) {
  if (enabled) {
    set.add(id);
  } else {
    set.delete(id);
  }
}

function setStatus(message) {
  elements.statusLine.textContent = message || "";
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

function formatDate(value) {
  if (!value) {
    return "";
  }

  const date = new Date(value);
  if (Number.isNaN(date.getTime())) {
    return String(value);
  }

  return new Intl.DateTimeFormat(undefined, {
    dateStyle: "medium",
    timeStyle: "short"
  }).format(date);
}

function renderSendSetup() {
  if (!elements.activeTargetsList) {
    return;
  }
  renderActiveTargets();
  renderRecipientPicker();
  renderContactsList();
  renderGroupsList();
}

function renderActiveTargets() {
  const list = elements.activeTargetsList;
  list.replaceChildren();
  const targets = state.activeTargets.targets || [];
  if (targets.length === 0) {
    list.append(empty("No active recipients. Pick contacts or groups below."));
    return;
  }
  for (const target of targets) {
    const tag = document.createElement("span");
    tag.className = `target-chip target-chip-${target.kind}`;
    tag.textContent = describeTarget(target);
    list.append(tag);
  }
}

function describeTarget(target) {
  if (target.kind === "contact") {
    const contact = state.contacts.find((entry) => entry.id === target.id);
    return contact ? `Contact: ${contact.displayName || contact.id}` : `Contact: ${target.id}`;
  }
  const group = state.groups.find((entry) => entry.id === target.id);
  return group ? `Group: ${group.name || group.id}` : `Group: ${target.id}`;
}

function renderRecipientPicker() {
  const picker = elements.recipientPicker;
  picker.replaceChildren();
  const activeKey = (target) => `${target.kind}:${target.id}`;
  const activeKeys = new Set((state.activeTargets.targets || []).map(activeKey));

  if (state.contacts.length === 0 && state.groups.length === 0) {
    picker.append(empty("Add a contact or group to begin sending."));
    return;
  }

  for (const contact of state.contacts) {
    const checked = activeKeys.has(`contact:${contact.id}`);
    picker.append(
      pickerRow("contact", contact.id, `${contact.displayName || contact.id} ${trustBadge(contact.trust)}`, checked)
    );
  }
  for (const group of state.groups) {
    const checked = activeKeys.has(`group:${group.id}`);
    const memberCount = (group.contactIds || []).length;
    picker.append(
      pickerRow("group", group.id, `${group.name || group.id} (${memberCount} member${memberCount === 1 ? "" : "s"})`, checked)
    );
  }
}

function pickerRow(kind, id, label, checked) {
  const row = document.createElement("label");
  row.className = `picker-row picker-row-${kind}`;
  const input = document.createElement("input");
  input.type = "checkbox";
  input.dataset.targetKind = kind;
  input.dataset.targetId = id;
  input.checked = checked;
  const span = document.createElement("span");
  span.textContent = label;
  row.append(input, span);
  return row;
}

function trustBadge(trust) {
  if (trust === "verified") return "✓";
  if (trust === "blocked") return "⛔";
  return "⚠ unverified";
}

function renderContactsList() {
  const list = elements.contactsList;
  list.replaceChildren();
  if (state.contacts.length === 0) {
    list.append(empty("No contacts yet. Accept an invite from another HiBeams device."));
    return;
  }
  for (const contact of state.contacts) {
    const row = document.createElement("div");
    row.className = "contact-row";

    const heading = document.createElement("div");
    heading.className = "contact-heading";
    const name = document.createElement("strong");
    name.textContent = contact.displayName || "Unnamed peer";
    const trust = document.createElement("span");
    trust.className = `trust-badge trust-${contact.trust}`;
    trust.textContent = trustBadge(contact.trust);
    heading.append(name, trust);

    const fingerprint = document.createElement("code");
    fingerprint.className = "fingerprint";
    fingerprint.textContent = contact.fingerprint || "no-fingerprint";

    const actions = document.createElement("div");
    actions.className = "contact-actions";
    if (contact.trust !== "verified") {
      actions.append(actionButton("verify-contact", contact.id, "Mark Verified"));
    }
    actions.append(actionButton("delete-contact", contact.id, "Remove"));

    row.append(heading, fingerprint, actions);
    list.append(row);
  }
}

function renderGroupsList() {
  const list = elements.groupsList;
  list.replaceChildren();
  if (state.groups.length === 0) {
    list.append(empty("No groups yet. Create one above and add contacts to it."));
    return;
  }
  for (const group of state.groups) {
    const row = document.createElement("div");
    row.className = "group-row";

    const heading = document.createElement("strong");
    heading.textContent = group.name || group.id;
    row.append(heading);

    if (state.contacts.length > 0) {
      const memberPicker = document.createElement("div");
      memberPicker.className = "group-members";
      const members = new Set(group.contactIds || []);
      for (const contact of state.contacts) {
        const label = document.createElement("label");
        label.className = "picker-row";
        const input = document.createElement("input");
        input.type = "checkbox";
        input.dataset.groupId = group.id;
        input.dataset.contactId = contact.id;
        input.checked = members.has(contact.id);
        const span = document.createElement("span");
        span.textContent = contact.displayName || contact.id;
        label.append(input, span);
        memberPicker.append(label);
      }
      row.append(memberPicker);
    } else {
      row.append(empty("Add contacts before assigning members."));
    }

    const actions = document.createElement("div");
    actions.className = "group-actions";
    actions.append(actionButton("delete-group", group.id, "Delete Group"));
    row.append(actions);

    list.append(row);
  }
}

async function acceptInvite() {
  const compact = (elements.acceptInviteInput.value || "").trim();
  if (!compact) {
    elements.acceptInviteOutput.textContent = "Paste a compact invite first.";
    return;
  }
  const response = await sendMessage({ type: "pairing.acceptInvite", compact });
  elements.acceptInviteOutput.textContent = JSON.stringify(response, null, 2);
  if (response.ok) {
    setStatus("Invite accepted. Confirm safety words before marking verified.");
    elements.acceptInviteInput.value = "";
    await loadAndRender();
  } else {
    setStatus(response.error || "Failed to accept invite.");
  }
}

async function updatePauseState(paused) {
  const response = await sendMessage({ type: "targets.pause", paused });
  if (response.ok && response.activeTargets) {
    state.activeTargets = response.activeTargets;
    renderActiveTargets();
  } else {
    setStatus(response.error || "Failed to update pause state.");
  }
}

async function setActiveTargets(targets) {
  const response = await sendMessage({ type: "targets.setActive", targets });
  if (response.ok && response.activeTargets) {
    state.activeTargets = response.activeTargets;
    renderActiveTargets();
    renderRecipientPicker();
  } else {
    setStatus(response.error || "Failed to update active recipients.");
  }
}

function handleRecipientPickerChange(event) {
  const input = event.target.closest("input[data-target-kind]");
  if (!input) {
    return;
  }
  const targets = Array.from(elements.recipientPicker.querySelectorAll("input:checked")).map((entry) => ({
    kind: entry.dataset.targetKind,
    id: entry.dataset.targetId
  }));
  setActiveTargets(targets);
}

async function handleContactsAction(event) {
  const button = event.target.closest("button[data-action]");
  if (!button) {
    return;
  }
  const id = button.dataset.id;
  if (button.dataset.action === "verify-contact") {
    const response = await sendMessage({ type: "contacts.verify", contactId: id });
    setStatus(response.ok ? "Contact marked verified." : response.error);
    if (response.ok) await loadAndRender();
  } else if (button.dataset.action === "delete-contact") {
    if (!confirm("Remove this contact? Active sends to them will stop.")) return;
    const response = await sendMessage({ type: "contacts.delete", contactId: id });
    setStatus(response.ok ? "Contact removed." : response.error);
    if (response.ok) await loadAndRender();
  }
}

async function createGroup() {
  const name = (elements.newGroupNameInput.value || "").trim();
  if (!name) {
    setStatus("Enter a group name.");
    return;
  }
  const response = await sendMessage({
    type: "groups.upsert",
    group: { name, contactIds: [] }
  });
  if (response.ok) {
    elements.newGroupNameInput.value = "";
    await loadAndRender();
  } else {
    setStatus(response.error || "Failed to create group.");
  }
}

async function handleGroupsAction(event) {
  const button = event.target.closest("button[data-action='delete-group']");
  if (!button) {
    return;
  }
  if (!confirm("Delete this group? Active sends to it will stop.")) return;
  const response = await sendMessage({ type: "groups.delete", groupId: button.dataset.id });
  setStatus(response.ok ? "Group deleted." : response.error);
  if (response.ok) await loadAndRender();
}

async function handleGroupMembershipChange(event) {
  const input = event.target.closest("input[data-group-id]");
  if (!input) {
    return;
  }
  const groupId = input.dataset.groupId;
  const group = state.groups.find((entry) => entry.id === groupId);
  if (!group) return;
  const members = new Set(group.contactIds || []);
  if (input.checked) {
    members.add(input.dataset.contactId);
  } else {
    members.delete(input.dataset.contactId);
  }
  const response = await sendMessage({
    type: "groups.upsert",
    group: { id: group.id, name: group.name, contactIds: Array.from(members) }
  });
  if (response.ok) {
    await loadAndRender();
  } else {
    setStatus(response.error || "Failed to update group.");
  }
}

async function updateReceiveGlobal(mode) {
  const response = await sendMessage({
    type: "receivePreferences.update",
    scope: { kind: "global" },
    mode
  });
  elements.receivePreferencesOutput.textContent = JSON.stringify(response, null, 2);
  if (response.ok && response.preferences) {
    state.receivePreferences = response.preferences;
  } else {
    setStatus(response.error || "Failed to update receive preferences.");
  }
}
