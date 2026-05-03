# HiBeams P2P Plan

## Target

HiBeams is a no-account peer-to-peer sender evolved from the highlight-notes extension: choose one recipient or a group from an extension menu, then every new highlight is sent to that active target set like a text message stream without copy/paste into another app.

Plaintext rules:

- Highlight text is captured by the extension.
- The active recipient/group selection is local sender state and can be changed or turned off at any time.
- Encryption and network sending happen on the local Rust helper.
- On mobile, the same Rust protocol core is embedded in the native app because Chrome Native Messaging helper processes are a desktop-extension mechanism.
- The signaling relay, STUN, TURN, and WebRTC path carry only encrypted app payloads or connection metadata.
- Private identity keys, Noise session state, local DB keys, and decrypted note bodies stay on device.

## Cross-Platform Strategy

The product should be protocol-compatible across Linux, Windows, macOS, iPhone, and Android, but the capture/host layer must differ by platform.

```mermaid
flowchart TB
  CORE["Shared Rust protocol core\nidentity, pairing, Noise, encrypted DB, WebRTC transport"]

  WIN["Windows\nChrome/Edge/Firefox extension\nNative Messaging helper"]
  LINUX["Linux\nChrome/Edge/Firefox extension\nNative Messaging helper"]
  MAC["macOS\nChrome/Edge/Firefox extension helper\nSafari Web Extension app adapter"]
  IOS["iPhone/iPad\nSafari Web Extension + iOS app\nShare Extension fallback"]
  ANDROID["Android\nnative app + share target\nFirefox extension optional adapter"]

  CORE --> WIN
  CORE --> LINUX
  CORE --> MAC
  CORE --> IOS
  CORE --> ANDROID
```

Platform matrix:

| Platform | Capture surface | Runtime host | Secure key store | Notes |
| --- | --- | --- | --- | --- |
| Windows | Chromium/Firefox extension | Native Messaging Rust helper process | Windows Credential Manager via `keyring` | Primary desktop path. |
| Linux | Chromium/Firefox extension | Native Messaging Rust helper process | Secret Service or Linux keyutils via `keyring` | Package helper as `.deb`/AppImage first. |
| macOS | Chromium/Firefox extension; Safari Web Extension variant | Native Messaging helper for Chromium/Firefox; containing macOS app for Safari | macOS Keychain via `keyring` | Safari requires an app-packaged extension path. |
| iPhone/iPad | Safari Web Extension where possible; Share Extension fallback | Embedded Rust core inside iOS app, not a helper process | iOS Keychain / Protected Data via `keyring` or native wrapper | Chrome on iOS is not the extension target; Safari is the realistic extension target. |
| Android | Native share target and selected-text share action; Firefox/WebExtension adapter if viable | Embedded Rust core inside Android app, not a helper process | Android Keystore/native credential store; use `keyring` only if target support is proven | Chrome Android is not the reliable extension target; native app/share flow is required. |

Cross-platform rule:

- All platforms use the same wire format, pairing invite payload, Noise handshake pattern, message envelopes, delivery receipts, group fan-out semantics, and encrypted local record schema.
- Platform adapters only translate capture/UI/storage-host details into the shared Rust core API.

Mobile capture reality:

- iOS: implement Safari Web Extension for the closest desktop-like highlight flow. Add an iOS Share Extension so selected text from other apps/browsers can still be sent to active recipients.
- Android: implement a native Share Target for selected text first. Add a Firefox Android extension adapter only after confirming required WebExtension APIs and app-bridge constraints on target devices. Do not assume Chrome Android can run this extension.
- On mobile browsers that cannot run the extension, the flow becomes `select text -> share -> HiBeams`, with the same active recipient/group defaults.

Mobile build gates:

- Verify `rust-core` builds for `aarch64-apple-ios`, iOS simulator, and Android NDK targets.
- Verify the selected WebRTC.rs version can create reliable DataChannels on each mobile target.
- If WebRTC.rs is blocked on a mobile target, keep the same Noise/envelope/storage protocol and isolate the platform WebRTC implementation behind the same transport trait rather than changing the wire protocol.
- Verify OS key-store behavior on locked/unlocked devices before claiming at-rest protection.

## Architecture Diagram

```mermaid
flowchart LR
  subgraph Chrome["Chrome Extension"]
    CS["contentScript.js\ncapture highlight"]
    UI["popup / context menu\nactive recipients + groups"]
    BG["background.js\nNative Messaging bridge"]
    STORE["chrome.storage.local\nsmall UI settings only"]
  end

  subgraph HelperA["Rust Helper - Sender Device"]
    NM["native-messaging stdio\nJSON frames"]
    ID["Identity manager\nlong-term device key"]
    PAIR["Pairing manager\nQR / pair code"]
    ROUTER["Send router\nactive targets + groups"]
    NOISE["Noise session\nsnow"]
    DB["Encrypted local DB\nXChaCha20-Poly1305 records"]
    KEYCHAIN["OS keychain\nkeyring DB key wrap"]
    RTC["WebRTC.rs runtime\nreliable DataChannel"]
  end

  subgraph Network["Untrusted Network"]
    SIGNAL["Signaling WebSocket relay\npairing ID + SDP + ICE"]
    STUN["STUN\nNAT discovery"]
    TURN["TURN fallback\nrelay encrypted packets"]
  end

  subgraph HelperB["Rust Helper - Recipient Device"]
    RRTC["WebRTC.rs runtime\nreliable DataChannel"]
    RNOISE["Noise session\nsnow"]
    RDB["Encrypted local DB\ninbox records"]
    RPREF["Recipient preferences\ntoast / chat log / mute"]
    RNOTIFY["toast window\noptional"]
    RCHAT["chat log\noptional"]
  end

  CS --> UI
  UI --> BG
  BG <-->|"chrome.runtime.connectNative"| NM
  NM --> ID
  NM --> PAIR
  NM --> ROUTER
  ROUTER --> NOISE
  NOISE --> DB
  DB --> KEYCHAIN
  NOISE --> RTC
  RTC <-->|"SDP / ICE only"| SIGNAL
  RTC --> STUN
  RTC -.fallback.-> TURN
  RTC <-->|"reliable WebRTC DataChannel\nNoise-encrypted envelopes only"| RRTC
  RRTC --> RNOISE
  RNOISE --> RDB
  RDB --> RPREF
  RPREF --> RNOTIFY
  RPREF --> RCHAT
```

## User Flow

Sender flow:

1. User opens the extension popup, side panel, or context menu.
2. User selects one recipient, multiple recipients, or a saved group.
3. Selection becomes the active target set. The extension shows a clear active state such as `Sending highlights to: Alex, Research Group`.
4. Every new highlight captured by `contentScript.js` is sent automatically to the active target set.
5. Sender can pause sending, clear targets, or switch targets from the same menu.
6. Sender can still save local-only notes when no target is selected.

Recipient flow:

1. Recipient helper receives and decrypts each highlight note.
2. Recipient-side preferences decide what happens next:
   - `toast`: show a temporary toast/window and optionally discard after timeout.
   - `chat_log`: save into the encrypted conversation history without interrupting.
   - `toast_and_chat_log`: show the toast and persist it.
   - `mute`: receive and optionally count the message without showing UI.
3. Recipient can set defaults globally, per sender, or per group.
4. Chat logs are local encrypted records; the sender cannot force the recipient to persist plaintext.

Sender menu requirements:

- Contact/group picker with checkboxes.
- Clear visual state for active targets.
- One-click `Pause sending`.
- Group editor: create group, add/remove contacts, rename group.
- Delivery badges: queued, sent, delivered, failed.

Recipient menu requirements:

- Global receive mode.
- Per-contact overrides.
- Per-group overrides.
- `Save to chat log` default.
- `Show toast/window` default.
- Mute controls.

## Pairing

No accounts. Pairing is explicit and device-to-device.

Invite payload:

```json
{
  "v": 1,
  "relay": "wss://relay.example.net/pair",
  "pairingId": "base64url-128-bit-random",
  "identityPublicKey": "base64url-device-static-public-key",
  "expiresAt": "2026-05-03T03:45:00Z"
}
```

Pairing flow:

1. Sender helper creates a random one-time `pairingId` and expiry.
2. Extension shows invite as QR code and copyable pair code.
3. Recipient scans or enters the pair code.
4. Recipient connects to the signaling relay with `pairingId`.
5. Devices exchange only:
   - device identity public keys
   - WebRTC SDP offers/answers
   - ICE candidates
   - Noise handshake frames
6. Both devices show a safety number/fingerprint before the contact is marked verified.
7. Pairing ID is burned after first success or expiry.

Trust model:

- First contact import is `unverified`.
- User can mark verified after comparing QR/safety number.
- Any later identity-key change creates a blocking warning.

## Transport

Primary implementation reference:

- `webrtc-rs/webrtc` for the Rust WebRTC stack.
- `webrtc::data_channel` for bidirectional arbitrary binary payloads.

Transport design:

- The Chrome extension does not own WebRTC sockets.
- `background.js` uses Chrome Native Messaging to keep a port to the Rust helper.
- The helper owns WebSocket signaling, STUN/TURN config, WebRTC peer connection, DataChannel state, reconnects, and outbox retry.
- The helper owns expansion from active group IDs into concrete recipient device IDs.
- The helper treats each captured highlight as a fan-out job: one encrypted message per recipient device, with independent delivery state.
- Use a reliable ordered DataChannel for note messages and delivery receipts.
- Chunk app frames so each Noise frame fits inside a single SCTP message (target ≤16 KB; absolute ceiling 256 KB per the SCTP message-size limit). Note that ordered + reliable channels intrinsically have head-of-line blocking — chunking does not avoid HOL, it only avoids hitting the SCTP size cap. If independent-message HOL becomes a real cost (large image captures, slow links), open a second DataChannel configured `ordered: false, maxRetransmits: null` for those payloads rather than re-architecting the wire format.

Relay contents:

- `pairingId`
- authenticated helper session token after pairing
- SDP offer/answer blobs
- ICE candidates
- presence ping timestamps if enabled

Relay never sees:

- highlighted note plaintext
- local DB key
- private identity keys
- unencrypted Noise transport payloads

## Encryption

Application-layer encryption is mandatory even though WebRTC has transport encryption.

Identity:

- Rust helper generates one long-term device identity keypair on first run.
- Private identity key is stored by the helper, encrypted locally.
- Public identity key is included in pair invites and contact records.

Session:

- Use `snow` for Noise.
- First-contact pairing uses `Noise_XX_25519_ChaChaPoly_BLAKE2s` so both sides learn each other's static keys during the handshake.
- Reconnects between already-paired devices use `Noise_IK_25519_ChaChaPoly_BLAKE2s` (the initiator already has the responder's static key from pairing). IK gives 0-RTT data after the first message and avoids re-running the heavier XX exchange on every session.
- Convert the completed handshake into `TransportState` because the reliable DataChannel provides ordered delivery.
- Every app payload sent over WebRTC is a Noise transport message.
- `snow` uses 64-bit counter nonces; rekey before the counter approaches 2^32 messages or every 24h, whichever comes first.
- Note that `snow`'s `rekey()` derives a new symmetric key from the old key and is **not post-compromise secure** — a leaked session key compromises all subsequent messages until the next full handshake. v1 ships without a Double Ratchet; revisit if forward-secrecy past session boundaries becomes a requirement.

Message envelope before Noise encryption:

```json
{
  "v": 1,
  "type": "highlight.note",
  "messageId": "uuid-v7-or-random",
  "conversationId": "base64url",
  "senderDeviceId": "base64url",
  "targetContext": {
    "kind": "direct_or_group",
    "id": "base64url",
    "displayName": "optional display name"
  },
  "createdAt": "2026-05-02T23:45:00-04:00",
  "body": {
    "text": "highlighted text",
    "title": "optional page title",
    "url": "optional page url"
  }
}
```

Replay protection:

- Reject duplicate `(senderDeviceId, messageId)` pairs (not `messageId` alone — `messageId` is sender-chosen and could collide across senders, accidentally or maliciously).
- Persist the seen-set per conversation with a sliding window (e.g. last 30 days or last 10 000 ids per peer, whichever is larger) so it cannot grow unbounded.
- Track Noise session counters and rekey at the thresholds in the Session bullets above.
- Re-handshake (not just rekey) on reconnect, on `senderDeviceId` mismatch, or after the rekey time/count threshold.

## Local Storage

The helper owns durable storage, not the extension.

Storage model:

- SQLite or sled as a local DB.
- Each record value encrypted with `XChaCha20Poly1305`.
- Each record gets a fresh 192-bit nonce.
- Additional authenticated data includes table name, record id, schema version, and device id.
- DB master key is random 256-bit material generated on first run.
- DB master key is stored/wrapped in OS keychain via `keyring`.

Suggested stores:

- `device_identity`: encrypted private key material and public fingerprint.
- `contacts`: verified/unverified public keys, display names, relay preferences.
- `groups`: local group names and member contact IDs.
- `active_targets`: sender-side selected recipients/groups and paused state.
- `receive_preferences`: global, per-contact, and per-group toast/chat-log/mute settings.
- `pairing_invites`: one-time pairing IDs and expiry.
- `conversations`: peer id, session metadata, unread count.
- `messages`: encrypted note records and delivery state.
- `outbox`: encrypted pending sends and retry schedule.

## Dependencies

### Repository Layout

Use one protocol implementation with thin platform adapters:

```text
extension/
  manifest.json
  background.js
  contentScript.js
  popup.html
rust-core/
  src/lib.rs              # identity, pairing, Noise, envelopes, encrypted DB API
desktop-helper/
  src/main.rs             # Native Messaging stdio host for Windows/Linux/macOS
mobile/
  ios/                    # iOS app, Safari Web Extension, Share Extension
  android/                # Android app, Share Target, optional browser adapter
relay/
  src/main.rs             # WebSocket signaling relay, no plaintext storage
```

### Rust Helper

```toml
[package]
name = "highlight-notes-helper"
version = "0.1.0"
edition = "2021"

[dependencies]
anyhow = "1"
base64ct = { version = "1", features = ["alloc"] }
chacha20poly1305 = "0.10"
keyring = "4"
rand_core = { version = "0.6", features = ["getrandom"] }
rusqlite = { version = "0.37", features = ["bundled"] }
serde = { version = "1", features = ["derive"] }
serde_json = "1"
snow = "0.10"
thiserror = "2"
tokio = { version = "1", features = ["macros", "rt-multi-thread", "sync", "time"] }
tokio-tungstenite = { version = "0.28", features = ["native-tls"] }
tracing = "0.1"
tracing-subscriber = "0.3"
uuid = { version = "1", features = ["v4", "v7", "serde"] }
webrtc = "0.17"
zeroize = "1"
```

Notes:

- Use `webrtc = "0.17"` until the WebRTC.rs `0.20+` line is stable.
- `chacha20poly1305` exposes `XChaCha20Poly1305` and 192-bit nonces.
- `keyring` 4 covers Linux, Windows, macOS, and iOS credential stores; Android secure storage should be treated as a platform adapter until build support is confirmed on the target Android toolchain.
- Add `qrcode` or `rqrr` only if QR generation/scanning moves into the helper; otherwise keep QR rendering in extension UI.

### Extension

Manifest additions for the P2P version:

```json
{
  "permissions": [
    "nativeMessaging",
    "notifications",
    "storage",
    "activeTab",
    "scripting"
  ]
}
```

Native host manifest shape:

```json
{
  "name": "com.wakeley.highlight_notes_helper",
  "description": "HiBeams helper",
  "path": "C:\\Program Files\\HiBeams\\highlight-notes-helper.exe",
  "type": "stdio",
  "allowed_origins": [
    "chrome-extension://EXTENSION_ID/"
  ]
}
```

Chrome Native Messaging requires length-prefixed UTF-8 JSON over stdin/stdout, with a hard **1 MB cap on extension→host messages** and 4 GB on host→extension responses. Keep large encrypted payloads in the helper DB and pass IDs/status through the extension bridge. Cap any inline `note.text` / `note.body` field at 256 KB on the extension side; for anything larger, store the payload in the extension's `chrome.storage.local` (or a Blob URL) and have the helper retrieve it via a `helper.fetchById` request once it has the id.

## Native Messaging Protocol

Extension to helper:

```json
{ "id": "req-1", "type": "targets.setActive", "targets": [{ "kind": "contact", "id": "peer-123" }, { "kind": "group", "id": "group-456" }] }
{ "id": "req-2", "type": "targets.pause", "paused": true }
{ "id": "req-3", "type": "highlight.captured", "note": { "text": "...", "title": "...", "url": "..." } }
{ "id": "req-4", "type": "pairing.createInvite", "ttlSeconds": 900 }
{ "id": "req-5", "type": "pairing.acceptInvite", "invite": "..." }
{ "id": "req-6", "type": "contacts.list" }
{ "id": "req-7", "type": "groups.list" }
{ "id": "req-8", "type": "groups.upsert", "group": { "id": "group-456", "name": "Research Group", "contactIds": ["peer-123"] } }
{ "id": "req-9", "type": "receivePreferences.update", "scope": { "kind": "contact", "id": "peer-123" }, "mode": "toast_and_chat_log" }
{ "id": "req-10", "type": "messages.list", "conversationId": "peer-123" }
{ "id": "req-11", "type": "cards.createFromNote", "noteId": "note-123" }
{ "id": "req-12", "type": "cards.createFromMessage", "messageId": "message-123" }
{ "id": "req-13", "type": "cards.update", "cardId": "card-123", "updates": { "notebook": "Research", "section": "Quotes", "tags": ["privacy"] } }
{ "id": "req-14", "type": "notebooks.list" }
```

Helper to extension:

```json
{ "id": "req-1", "ok": true, "activeTargets": [{ "kind": "contact", "id": "peer-123" }, { "kind": "group", "id": "group-456" }] }
{ "id": "req-3", "ok": true, "queued": true, "messageId": "...", "recipientCount": 4 }
{ "type": "event.messageReceived", "conversationId": "peer-123", "messageId": "...", "receiveMode": "toast_and_chat_log" }
{ "type": "event.deliveryUpdated", "messageId": "...", "state": "delivered" }
{ "type": "event.peerState", "contactId": "peer-123", "state": "connected" }
{ "type": "event.activeTargetsChanged", "activeTargets": [] }
```

## Implementation Phases

1. Duplicate and rename extension.
2. Add Native Messaging permission and bridge module in `background.js`.
3. Build Rust helper skeleton with stdio JSON framing, config loading, and `contacts.list` smoke test.
4. Add helper identity generation and keyring-backed DB key creation.
5. Add encrypted SQLite record store using `XChaCha20Poly1305`.
6. Add QR/pair-code invite creation with relay URL, one-time pairing ID, public identity key, and expiry.
7. Add signaling WebSocket relay protocol and helper client.
8. Add WebRTC.rs reliable DataChannel connection.
9. Add `snow` Noise handshake over the DataChannel.
10. Add sender active-target menu for contacts and groups.
11. Send every captured highlight to active targets as encrypted fan-out jobs.
12. Add recipient receive preferences: toast, chat log, toast plus chat log, and mute.
13. Split the Rust code into `rust-core` and `desktop-helper` so the protocol is reusable from mobile apps.
14. Add outbox retry, receipts, notifications, and key-change warnings.
15. Add iOS app shell with Safari Web Extension and Share Extension adapters.
16. Add Android app shell with Share Target adapter and evaluate Firefox Android WebExtension feasibility.
17. Add cross-platform interop tests: Windows to Linux, macOS to Windows, iPhone to desktop, Android to desktop, and mobile-to-mobile.
18. Add security tests: decrypt failure on modified AAD, nonce uniqueness, duplicate message rejection, pairing expiry, key-change blocking, group fan-out, pause-state enforcement, recipient preference routing, and platform key-store lock/unlock behavior.

## Source Notes

- Chrome Native Messaging uses a registered native host and stdin/stdout JSON frames; content scripts must route through extension pages/service worker for native app access: https://developer.chrome.com/docs/extensions/develop/concepts/native-messaging
- Chrome Help describes Chrome Web Store extensions as desktop customization and phone install as `Add to Desktop`, so mobile Chrome is not the base extension target: https://support.google.com/chrome/answer/2664769
- Apple documents Safari extensions for iPhone, iPad, and Mac, with WebExtensions built in Xcode and able to communicate/share data with native apps: https://developer.apple.com/safari/extensions/
- WebRTC.rs `webrtc` is the Rust WebRTC implementation; its repo currently recommends the `0.17.x` branch for production while newer lines stabilize: https://github.com/webrtc-rs/webrtc
- WebRTC.rs DataChannel docs describe peer-to-peer arbitrary binary transfer: https://docs.rs/webrtc/latest/webrtc/data_channel/index.html
- `snow` 0.10 is a Noise Protocol implementation with `HandshakeState` and reliable-transport `TransportState`: https://docs.rs/snow/latest/snow/
- `chacha20poly1305` includes `XChaCha20Poly1305` with 192-bit nonces: https://docs.rs/chacha20poly1305/latest/chacha20poly1305/
- `keyring` 4 provides connections to native credential stores, including Windows Credential store: https://docs.rs/keyring/latest/keyring/

## QOL Additions

- The notebook is a primary product surface, not only a message log: notes can branch into index cards, received messages, AI context packs, and later P2P send jobs.
- Organization should support tags, source/capture filters, compact metadata, expandable metadata, notebook-style sections, and data views such as capture-type/source breakdowns.
- Image highlights are in scope. Browser image capture is implemented through the image context menu; richer image region annotation can be added later.
- Send setup should support QR, NFC, local username, and Wi-Fi/local-network invite flows. These are invite/pairing surfaces first; actual message transport still must preserve encrypted private handling.
- Voice training and TTS messages are future opt-in branches. No voice model training should run without explicit user action and local privacy controls.

Third-party programs such as Discord are only examples of potential integrations. They are not part of the implementation plan because the strict privacy/encryption policy is the product boundary: any integration must either preserve private end-to-end/local handling or clearly mark plaintext export outside the private system.
