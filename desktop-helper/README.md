# Desktop Helper

Native Messaging host for Windows, Linux, and macOS desktop browsers.

Responsibilities:

- Maintain the long-running connection to the shared Rust core.
- Read and write Chrome/Firefox Native Messaging JSON frames over stdio.
- Own desktop OS key-store access through `keyring`.
- Own encrypted SQLite storage for notes, received messages, index cards, capture settings, and AI context metadata.
- Provide explicit/manual desktop selection capture boundaries for Windows and Linux.
- Own desktop packaging and native host manifest installation.

The protocol, pairing, Noise sessions, encrypted message envelopes, and WebRTC transport should live in `../rust-core` so mobile apps can use the same implementation.

Current desktop capture behavior:

- Windows: UI Automation is the intended primary path. The implemented fallback reads the clipboard only when `clipboardFallback` is enabled.
- Linux: X11 primary selection is read through `xclip` or `xsel` when available. Wayland is constrained and may require compositor-specific permission or clipboard fallback.
- No background scraping is performed. Capture is request-driven.
