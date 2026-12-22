# Architecture decision records

One short page per important decision: the context, the decision, and what it costs. A decision is never edited
after it is accepted; a later record replaces it and says so.

| # | Decision | Status |
|---|---|---|
| [0001](0001-rust-core-shared-by-every-app.md) | One Rust core, shared by every app | Accepted |
| [0002](0002-slint-with-skia-for-windows.md) | Slint with Skia (Direct3D) for the Windows app | Accepted |
| [0003](0003-standard-cryptography-only.md) | Standard cryptography only: Ed25519, HPKE, XChaCha20-Poly1305, Noise | Accepted |
| [0004](0004-deterministic-cbor.md) | Deterministic CBOR for every signed structure | Accepted |
| [0005](0005-device-book-instead-of-shared-vault.md) | A signed device book instead of a shared vault key | Accepted |
| [0006](0006-self-hosted-relay-and-local-only-mode.md) | A relay each person deploys, and a local-only mode | Accepted |
| [0007](0007-android-foreground-service.md) | An Android foreground service for the permanent connection | Accepted |
