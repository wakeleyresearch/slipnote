# Slipnote

Slipnote turns your browser into a private, no-account peer-to-peer sender for highlights and notes. Pick one recipient or a group from the extension menu, and every highlight you capture streams to them like a text message — encrypted end-to-end, with all keys and plaintext staying on your devices.

This repo holds:

- A Manifest V3 browser extension (Chrome / Edge / Firefox) for capture and the recipient picker UI.
- A Rust **protocol core** (`rust-core/`) implementing identity, pairing invites, Noise handshake wrappers, message envelopes, replay protection, and at-rest record encryption.
- A Rust **desktop helper** (`desktop-helper/`) that owns long-lived state: encrypted SQLite, OS keychain access, contacts/groups, active recipients, outbox, and the Native Messaging bridge to the extension.
- A Rust **signaling relay** (`relay/`) — a tiny WebSocket server that pairs two devices in a room and forwards opaque encrypted frames. It never sees plaintext, identity keys, or note bodies.
- Mobile shell folders (`mobile/ios`, `mobile/android`) — placeholders for Safari Web Extension / Share Extension and Android Share Target apps that will embed the same `rust-core` protocol library.

The full architectural plan lives in [`P2P_PLAN.md`](./P2P_PLAN.md).

## Privacy boundary

This is the line the project will not cross:

- **Plaintext never leaves the device unencrypted.** The relay, STUN, TURN, and any future signaling transport carry only encrypted Noise frames or connection metadata (SDP / ICE).
- **Long-term identity keys, Noise session state, the local DB key, and decrypted note bodies stay on the device.** The DB master key is wrapped in the OS keychain via [`keyring`](https://docs.rs/keyring/).
- **Records on disk** in the helper's SQLite database are encrypted per-row with `XChaCha20-Poly1305` and bound by AAD (`table:record_id:schema_version:device_id`), so reusing a row's ciphertext under a different table or record id fails authentication.
- **No background scraping.** Desktop selection capture is request-driven and gated; clipboard fallback is opt-in.
- **No automatic AI calls.** The AI surface is a provider adapter, not a hard-coded provider, and runs only on explicit user action.

## Secret detection

Highlights are checked for API keys, access tokens and private keys before
they are stored. The check runs on the device, in the extension's service
worker ([`secretDetector.js`](./secretDetector.js)). Nothing is sent anywhere
to do it.

When a capture contains a secret:

- The value is replaced in the note's `text` and `pageTitle` with a marker
  such as `[redacted: OpenAI API key]`. The raw value is not written to
  `chrome.storage.local`, not sent to the helper, and not returned to the page.
- The note gets `captureType: "secret"` (image captures keep `"image"`) and a
  `secrets` array. Each entry has the rule, kind, provider, a suggested
  destination `field` (for example `OPENAI_API_KEY`), the name the value was
  assigned to in the highlighted text if there was one, and a confidence.
- The toast says that a secret was redacted. The popup and the notebook page
  also name the field.

Known limits:

- **Routing is incomplete. The value is discarded, not kept.** Only its
  description is stored, so nothing can be sent on or filled in later, and a
  false positive removes that piece of text from the note for good. The two
  routing endpoints, a typed field in the helper's encrypted record and an
  input on a web page, are commented out in `background.js`
  (`routeSecretToRecordField`, `routeSecretToPageInput`). Storing the value
  in the helper needs helper-side changes first, so that cards, AI context and
  the outbox do not pick it up.
- **Rules.** Provider token formats adapted from the
  [Gitleaks](https://github.com/gitleaks/gitleaks) default config (MIT, see
  [`THIRD_PARTY_NOTICES.md`](./THIRD_PARTY_NOTICES.md)), plus `NAME=value`
  assignments whose value looks machine-generated. Human-chosen passwords,
  unlabelled random strings and providers without a rule are not detected.
- **Fragments.** A key selected from its start is caught even when the
  selection stops short. A piece taken from the middle of a key has nothing to
  identify it and is stored as it is.
- **Scope.** Only `text` and `pageTitle` are scanned. URLs are stored as they
  are, including any token in a query string.
- **Existing notes.** Notes saved before this was added are not rescanned.
- **Helper capture.** Desktop and clipboard capture goes through the helper,
  not this check.

## Repository layout

```
.
├── manifest.json, background.js, contentScript.js,
│   popup.{html,js}, messages.{html,js}, styles/, icons/
│       ── Manifest V3 extension (capture + UI)
├── secretDetector.js       ── on-device secret detection and redaction
│                              for captures (loaded by background.js)
├── tests/                  ── Node tests for the detector and the
│                              capture path (no dependencies)
├── rust-core/              ── protocol library: identity, pairing,
│                              Noise (XX/IK), envelopes, encrypted
│                              records, replay window, targets/contacts/
│                              groups types, transport trait
├── desktop-helper/         ── Native Messaging host (Win/Mac/Linux)
│                              with encrypted SQLite, keyring DB-key
│                              wrap, and the full request handler set
├── relay/                  ── standalone WebSocket signaling server
├── native-host/            ── example native host manifest
├── mobile/{ios,android}/   ── placeholders for embedded-core mobile apps
└── P2P_PLAN.md             ── architecture and protocol spec
```

## Architecture in one diagram

```text
┌──────── Browser ────────┐   stdio   ┌──── Desktop helper (Rust) ────┐
│ contentScript.js        │ ◄──────► │ Native Messaging frame loop    │
│ background.js           │  4-byte  │ Identity (snow keypair)        │
│ popup.html / messages.* │  length  │ Encrypted SQLite               │
└─────────────────────────┘  prefix  │ Active targets / outbox        │
                                     │ Pairing invites + accept       │
                                     │ Noise XX (pair) / IK (resume)  │
                                     └──────────────┬─────────────────┘
                                                    │
                                          opaque encrypted frames
                                                    │
        ┌────────────── Untrusted network ──────────▼──────────┐
        │  ws:// signaling relay  (this repo: relay/)          │
        │   forwards SDP + ICE + Noise handshake bytes only    │
        │  STUN / TURN  (external, not in this repo yet)       │
        └─────────────────────────┬────────────────────────────┘
                                  ▼
                       (mirror helper on peer device)
```

## Building & verifying

You need a recent stable Rust toolchain (`cargo 1.95+`) and `node` 22 or newer
(for the `node --check` step and the extension tests; there are no npm
dependencies). On Windows the project conventionally uses
`& "$env:USERPROFILE\.cargo\bin\cargo.exe"` if `cargo` is not on PATH.

```powershell
# Extension JS sanity check
node --check background.js
node --check popup.js
node --check messages.js
node --check contentScript.js
node --check secretDetector.js

# Extension tests: secret detector and the capture path
node --test "tests/*.test.js"

# Rust crates (each is standalone — not a workspace, by design)
& "$env:USERPROFILE\.cargo\bin\cargo.exe" test --manifest-path rust-core\Cargo.toml --lib
& "$env:USERPROFILE\.cargo\bin\cargo.exe" test --manifest-path desktop-helper\Cargo.toml --bins
& "$env:USERPROFILE\.cargo\bin\cargo.exe" test --manifest-path relay\Cargo.toml
```

Last green run on `main`:

| Crate | Tests |
| --- | --- |
| `rust-core` | 32 / 32 |
| `desktop-helper` | 11 / 11 |
| `relay` | 22 / 22 |

## Running the extension locally

1. Open Chrome / Chrome Canary / Edge.
2. Visit `chrome://extensions`, toggle **Developer mode**.
3. Click **Load unpacked** and select this folder.
4. (Optional, for the helper) build the helper and update
   `native-host\com.wakeley.highlight_notes_helper.example.json`:
   - Set `path` to the absolute path of the built helper executable.
   - Add the loaded extension's `chrome-extension://EXTENSION_ID/` to
     `allowed_origins`.
   - Copy the file to the platform's native-messaging host directory
     (Windows: registered under `HKCU\Software\Google\Chrome\NativeMessagingHosts`).

```powershell
& "$env:USERPROFILE\.cargo\bin\cargo.exe" build --manifest-path desktop-helper\Cargo.toml
```

## Running the signaling relay

The relay forwards opaque encrypted frames between two paired devices joined
to the same `pairingId` room. It enforces a 2-peer-per-room cap and evicts
idle rooms; it never logs payload contents.

```powershell
# Default: bind 127.0.0.1:7443, max 4096 rooms, 600s idle eviction
& "$env:USERPROFILE\.cargo\bin\cargo.exe" run --manifest-path relay\Cargo.toml -- --bind 127.0.0.1:7443
```

To point invites at a different relay, set `HIGHLIGHT_NOTES_RELAY` before
launching the helper (default is `wss://relay.example.net/pair`).

## Helper request types

The extension talks to the helper over Native Messaging using length-prefixed
JSON frames (extension→host capped at 1 MB; host→extension up to 4 GB).
Implemented requests:

**Notes / cards / capture / AI**

- `helper.ping`, `state.get`
- `notes.upsert`, `highlight.captured`
- `cards.createFromNote`, `cards.createFromMessage`, `cards.list`, `cards.update`
- `notebooks.list`, `messages.list`, `messages.reply`
- `ai.contextPreview`, `ai.chat`
- `capture.currentSelection`, `capture.settings.get`, `capture.settings.update`

**Identity / pairing / discovery**

- `identity.profile.get`, `identity.profile.update`
- `pairing.invite.create` (legacy multi-mode invite — also embeds a compact
  `PairingInvite` for QR / NFC modes)
- `pairing.invite.createCompact` (rust-core `PairingInvite` only)
- `pairing.acceptInvite` (decode compact invite, create unverified contact)
- `discovery.wifi.status`, `voice.training.status`

**Active recipients, contacts, groups, receive preferences, outbox**

- `targets.get`, `targets.setActive`, `targets.pause`
- `contacts.list`, `contacts.upsert`, `contacts.verify`, `contacts.delete`
- `groups.list`, `groups.upsert`, `groups.delete`
- `receivePreferences.get`, `receivePreferences.update`
- `outbox.list`

The helper also pushes events (`event.messageReceived`,
`event.activeTargetsChanged`, `event.deliveryUpdated`, `event.peerState`)
back to the extension service worker.

## Cryptographic details

- **Identity:** a long-term Curve25519 static keypair, generated via `snow` on
  first run and persisted in the encrypted record store. Public-key
  fingerprints use `BLAKE2b-512` truncated to 32 bytes, displayed as
  eight 5-digit safety-words.
- **Pairing handshake:** Noise pattern `Noise_XX_25519_ChaChaPoly_BLAKE2s`
  (mutual key reveal). Reconnects between already-paired peers use
  `Noise_IK_25519_ChaChaPoly_BLAKE2s` for 0-RTT data.
- **At-rest records:** `XChaCha20-Poly1305` with random 192-bit nonces and
  AAD = `table:record_id:schema_version:device_id`.
- **Session counters:** Noise sessions auto-error before the 2³¹ message
  counter cap and expose a 24-hour rekey signal. `snow::TransportState::rekey`
  is **not post-compromise secure** — leaked session keys compromise all
  subsequent traffic until a full handshake.
- **Replay protection:** per-peer sliding window keyed by
  `(senderDeviceId, messageId)`; configurable size (default 10 000) and
  retention (default 30 days).
- **Inline payload cap:** 256 KB per envelope. Larger highlights stay in the
  extension's `chrome.storage.local` until the helper fetches them by id —
  this stays under the 1 MB Native Messaging extension→host limit.

## Mobile

`mobile/ios/` and `mobile/android/` are placeholders today. The plan is to
build the same `rust-core` library through `aarch64-apple-ios` and the Android
NDK, and ship a Safari Web Extension + iOS Share Extension on iOS, and a
native Share Target + optional Firefox-Android adapter on Android. Chrome on
mobile is not a target — Safari and the OS share sheet are the realistic
extension surfaces. Until the protocol library has been validated on those
toolchains, the mobile folders contain intent docs only.

## Development workflow notes

- Each Rust crate is **standalone**, not a Cargo workspace. This keeps build
  trees independent and makes future extraction (e.g. publishing
  `highlight-notes-core` separately, or building `rust-core` for mobile)
  straightforward.
- `target/` directories are gitignored.
- The helper enforces a 1 MB cap on Native Messaging frame length and
  rejects oversize input rather than buffering it.
- All new request handlers should land in `desktop-helper/src/p2p.rs` (free
  functions taking `&EncryptedStore`) with at least one round-trip test, and
  be wired into the `App::handle_request` dispatch in `main.rs`.

## License

Not yet selected. Treat this as **All Rights Reserved** until a license file
appears.
