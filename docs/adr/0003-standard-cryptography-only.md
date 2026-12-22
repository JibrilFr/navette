# 0003. Standard cryptography only

Status: accepted (December 2026).

## Context

Navette carries passwords and private files. Home-made cryptography is the most common source of fatal mistakes.

## Decision

Navette invents no algorithm and assembles standard, widely reviewed building blocks:

| Need | Construction | Rust crate |
|---|---|---|
| Signatures | Ed25519, strict verification | `ed25519-dalek` |
| Encrypting to a device | HPKE, RFC 9180, base mode (X25519, HKDF-SHA256, ChaCha20-Poly1305) | `hpke` |
| Encrypting content | XChaCha20-Poly1305 in the STREAM construction, with a key commitment | `chacha20poly1305` |
| Direct authenticated channels | Noise (`XXpsk3` for pairing, `XX` on the local network) | `snow` |
| Derivation and hashing | HKDF-SHA256, SHA-256 | `hkdf`, `sha2` |

Every signature carries a context label; every derivation starts with `navette/v1/`. Group protocols such as MLS were
considered and rejected: too heavy for a handful of devices of one person, and they still rely on the server to order
messages.

## Consequences

- Each crate must be justified when it is added, and kept up to date (Dependabot, `cargo-deny`).
- Post-quantum protection waits for the HPKE-PQ standard; the suite field and the minimum suite are ready for it.
