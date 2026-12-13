/*
 * Runs the real background.js against a stand-in for the chrome.* APIs and
 * checks what actually reaches storage, the helper and the page when a
 * highlight contains a secret.
 */
"use strict";

const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const vm = require("node:vm");

const { fixtures } = require("./fakeSecrets.js");

const ROOT = path.join(__dirname, "..");
const NOTES_KEY = "highlightNotes.notes";

function loadBackground() {
  const local = {};
  const sync = {};
  const helperMessages = [];
  const listeners = {};
  const ignoredEvent = () => ({ addListener() {} });

  const chrome = {
    runtime: {
      lastError: null,
      onInstalled: ignoredEvent(),
      onStartup: ignoredEvent(),
      onMessage: { addListener: (listener) => { listeners.message = listener; } },
      connectNative: () => ({
        postMessage: (message) => helperMessages.push(JSON.parse(JSON.stringify(message))),
        onMessage: ignoredEvent(),
        onDisconnect: ignoredEvent()
      }),
      getURL: (file) => `chrome-extension://test/${file}`
    },
    contextMenus: {
      onClicked: { addListener: (listener) => { listeners.contextMenu = listener; } },
      removeAll() {},
      create() {}
    },
    storage: {
      local: {
        get: async (defaults) => Object.fromEntries(
          Object.entries(defaults).map(([key, fallback]) => [key, key in local ? structuredClone(local[key]) : fallback])
        ),
        set: async (items) => { Object.assign(local, structuredClone(items)); }
      },
      sync: {
        get: async (key) => ({ [key]: sync[key] }),
        set: async (items) => { Object.assign(sync, items); }
      }
    },
    tabs: { create() {}, query: async () => [] }
  };

  const context = vm.createContext({
    chrome,
    console,
    crypto: globalThis.crypto,
    URL,
    // The helper never answers here; do not keep the process alive for its timeout.
    setTimeout: () => 0,
    clearTimeout() {}
  });
  context.self = context;
  context.importScripts = (...files) => {
    for (const file of files) {
      vm.runInContext(fs.readFileSync(path.join(ROOT, file), "utf8"), context, { filename: file });
    }
  };
  vm.runInContext(fs.readFileSync(path.join(ROOT, "background.js"), "utf8"), context, { filename: "background.js" });

  const send = (message, sender = {}) => new Promise((resolve) => {
    const keptOpen = listeners.message(message, sender, resolve);
    assert.equal(keptOpen, true, "listener answers asynchronously");
  });

  return { local, helperMessages, listeners, send };
}

const settle = () => new Promise((resolve) => setImmediate(resolve));

test("a highlighted secret never reaches storage, the helper or the response", async () => {
  const background = loadBackground();
  const token = fixtures["github-pat"].value;

  const response = await background.send(
    { type: "save-highlight", text: `  export GITHUB_TOKEN=${token}\n`, title: "ignored", url: "https://example.test/x#frag" },
    { tab: { url: "https://example.test/settings/tokens#new", title: "Developer settings" } }
  );

  assert.equal(response.ok, true);
  assert.equal(response.saved, true);
  assert.equal(response.secretsRedacted, 1);

  const stored = background.local[NOTES_KEY];
  assert.equal(stored.length, 1);
  assert.equal(stored[0].text, "export GITHUB_TOKEN=[redacted: GitHub personal access token]");
  assert.equal(stored[0].captureType, "secret");
  assert.equal(stored[0].url, "https://example.test/settings/tokens");
  assert.deepEqual(stored[0].secrets, [{
    rule: "github-pat",
    kind: "access_token",
    provider: "GitHub",
    label: "GitHub personal access token",
    field: "GITHUB_TOKEN",
    confidence: "high",
    assignedName: "GITHUB_TOKEN",
    foundIn: "text"
  }]);

  assert.equal(background.helperMessages.length, 1);
  assert.equal(background.helperMessages[0].type, "notes.upsert");
  assert.deepEqual(background.helperMessages[0].note, stored[0]);

  for (const [where, value] of Object.entries({
    storage: background.local,
    helper: background.helperMessages,
    response
  })) {
    assert.ok(!JSON.stringify(value).includes(token), `raw value absent from ${where}`);
  }
});

test("an ordinary highlight is saved exactly as before", async () => {
  const background = loadBackground();

  const response = await background.send(
    { type: "save-highlight", text: "  Plain   highlighted\ntext about API design. " },
    { tab: { url: "https://example.test/article#section-2", title: "An article" } }
  );

  assert.equal(response.saved, true);
  assert.equal(response.secretsRedacted, 0);

  const [note] = background.local[NOTES_KEY];
  assert.deepEqual(Object.keys(note).sort(), [
    "captureType", "createdAt", "id", "origin", "pageTitle", "sourceApp", "text", "url"
  ]);
  assert.equal(note.text, "Plain highlighted text about API design.");
  assert.equal(note.captureType, "browser");
  assert.equal(note.pageTitle, "An article");
  assert.equal(note.url, "https://example.test/article");
  assert.equal(note.origin, "https://example.test");
  assert.deepEqual(background.helperMessages[0].note, note);
});

test("a secret in the page title is redacted too", async () => {
  const background = loadBackground();
  const key = fixtures["stripe-access-token"].value;

  await background.send(
    { type: "save-highlight", text: "Copy the key shown above." },
    { tab: { url: "https://dashboard.example.test/keys", title: `Key ${key} | Dashboard` } }
  );

  const [note] = background.local[NOTES_KEY];
  assert.equal(note.pageTitle, "Key [redacted: Stripe API key] | Dashboard");
  assert.equal(note.text, "Copy the key shown above.");
  assert.equal(note.secrets[0].foundIn, "pageTitle");
  assert.ok(!JSON.stringify(background.local).includes(key));
  assert.ok(!JSON.stringify(background.helperMessages).includes(key));
});

test("repeating the same secret highlight is still treated as a duplicate", async () => {
  const background = loadBackground();
  const message = { type: "save-highlight", text: `token=${fixtures["npm-access-token"].value}` };
  const sender = { tab: { url: "https://example.test/a", title: "A" } };

  const first = await background.send(message, sender);
  const second = await background.send(message, sender);

  assert.equal(first.saved, true);
  assert.equal(second.saved, false);
  assert.equal(second.duplicate, true);
  assert.equal(background.local[NOTES_KEY].length, 1);
});

test("the image context-menu capture goes through the same guard", async () => {
  const background = loadBackground();
  const token = fixtures["slack-bot-token"].value;

  background.listeners.contextMenu(
    {
      menuItemId: "highlight-notes-save-image",
      srcUrl: "https://images.example.test/diagram.png",
      pageUrl: "https://example.test/post",
      selectionText: `bot token ${token}`
    },
    { title: "A post", url: "https://example.test/post" }
  );
  await settle();
  await settle();

  const [note] = background.local[NOTES_KEY];
  assert.equal(note.captureType, "image");
  assert.equal(note.imageUrl, "https://images.example.test/diagram.png");
  assert.equal(note.text, "bot token [redacted: Slack bot token]");
  assert.equal(note.secrets[0].field, "SLACK_BOT_TOKEN");
  assert.ok(!JSON.stringify(background.local).includes(token));
  assert.ok(!JSON.stringify(background.helperMessages).includes(token));
});
