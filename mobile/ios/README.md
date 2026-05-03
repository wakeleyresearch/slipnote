# iOS Adapter

Use an iOS app as the runtime host. There is no Chrome Native Messaging helper process on iPhone.

Planned surfaces:

- Safari Web Extension for the closest desktop-like highlight flow.
- Share Extension fallback for selected text from other browsers and apps.
- iOS Keychain or Protected Data storage for wrapped local DB keys.
- FFI binding to `../../rust-core` for pairing, encryption, envelopes, and transport.

The Safari extension should use the same active recipient/group model as desktop: the user chooses targets once, then selected text captured by Safari is sent to those targets until paused or changed.
