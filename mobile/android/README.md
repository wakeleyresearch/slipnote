# Android Adapter

Use an Android app as the runtime host. Do not assume Chrome for Android can run the desktop extension.

Planned surfaces:

- Native Share Target for selected text from Chrome, Firefox, and other apps.
- Optional Firefox Android WebExtension adapter after API feasibility testing.
- Android Keystore/native secure storage for wrapped local DB keys.
- FFI binding to `../../rust-core` for pairing, encryption, envelopes, and transport.

For browsers without extension support, the user flow is `select text -> share -> HiBeams`; the app still applies the active recipient/group defaults and sends encrypted messages through the same protocol.
