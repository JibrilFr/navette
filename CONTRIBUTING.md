# Contributing to Navette

Thank you for your interest. This document lists the rules every change follows. Most of them are enforced by automated checks: a pull request cannot be merged until they all pass.

**Security issues are never reported in public.** See [SECURITY.md](SECURITY.md).

## Principles

1. **Security before features.** Navette carries passwords, codes and private files. A feature that weakens the encryption is not built.
2. **Nothing is true without an automated check.** Every rule below is verified by a tool, not by goodwill.
3. **Light and sober.** No feature for show, no dependency for three lines of code.
4. **No data comes to us.** No telemetry, no usage analytics, no crash reports sent anywhere.
5. **Readable by a stranger.** Someone new should be able to build, test and understand the architecture in an hour.

## Repository layout

```text
core/      Rust: protocol, encryption, devices, sync (no UI)
ffi/       Rust: the bridge to Kotlin (UniFFI); the only place where generated unsafe code is allowed
desktop/   Rust + Slint: the Windows app (Linux later)
android/   Kotlin + Jetpack Compose: the Android app
server/    TypeScript: the Cloudflare Worker (a blind relay)
docs/      architecture, protocol, threat model, decision records
```

- The core depends on no UI and no platform: it is tested on its own.
- **Encryption is implemented once, in `core/`.** No app reimplements it.
- Files stay reasonably small (split beyond about 400 lines); a function fits on a screen.

## Language and naming

- Everything in this repository is in **English**: code, comments, file names, commit messages, issues and documentation.
- The apps are translated (English is the reference, French is also shipped). **No user-facing text is written in code**: it lives in the translation files, and a test enforces it.
- Names say what a thing does. Avoid empty words such as `Manager`, `Service`, `Helper` or `Util`.
- No magic values: name them, and say where they come from.
- Anything already stored on users' devices (protocol fields, settings keys, database names) is never renamed.

## Rust (core and desktop)

Lints are declared once, in `[workspace.lints]` of the root `Cargo.toml`.

- Edition 2024, with a declared minimum Rust version (`rust-version`) that CI tests.
- `unsafe_code = "forbid"` everywhere except `ffi/`, where it is isolated and each block states its invariant.
- `rustfmt` and Clippy run in strict mode; any warning fails the build.
- No hidden panics in the core: `unwrap`, `panic!`, `todo!`, `unimplemented!`, unchecked indexing and `mem::forget` are denied; lossy numeric casts are flagged.
- Errors are types with clear messages (`thiserror`). No error is silently swallowed.
- Exceptions to a lint use `#[expect(..., reason = "...")]`, never `#[allow]`.
- Overflow checks are on in tests; arithmetic that matters is explicit (`checked_*`, `saturating_*`).
- Every public item is documented (`missing_docs`); doc examples run as tests.
- Structured logging with `tracing`, stable event names (`sync.send.failed`). **Never log clipboard contents, keys or addresses.**
- Types holding a secret have a redacting `Debug` implementation, and a test checks the secret does not leak.

## Kotlin and Android

- Kotlin, Jetpack Compose and Material 3. Formatting with `ktlint` (Compose rules included) and analysis with `detekt`.
- Android Lint in strict mode, with an empty baseline.
- **No dependency on Google Play Services**: Navette must work on devices without Google and be eligible for F-Droid.
- Minimal permissions, each justified in code and explained to the user when it is needed. Sensitive permissions are only for features that are off by default.
- Device keys live in the Android Keystore, never in a readable file.
- Layered architecture: Compose screens, ViewModels, repositories, and the Rust core behind them. A screen never talks to the network.
- Accessibility: TalkBack descriptions, touch targets of at least 48 dp, text that follows the system font size, WCAG AA contrast, and every animation respects the system's "remove animations" setting.
- Background work is measured: battery use, wake-ups, and no wake lock left open.

## Relay (Cloudflare Worker)

- TypeScript in strict mode, formatted and linted with Biome.
- **The relay is blind**: it receives, stores and logs only encrypted packets and what it needs to route them. It never sees a key or any content. A test inspects everything it stores to prove it.
- As few dependencies as possible, ideally none at runtime.
- Every input is validated: maximum sizes, format, and rate limits per device and per IP address.
- Tested against Cloudflare's real runtime locally (workerd, through `wrangler`), including dropped connections and duplicate messages.
- The free-plan quota is budgeted and tested: a permanently connected device must stay far below the daily limit.
- An older relay keeps working with newer apps, unless a documented protocol change requires an update.

## Security and cryptography

- **No home-made cryptography.** We use standard, well-studied constructions and audited libraries. Choices are documented in `docs/` before they are implemented.
- A written threat model (`docs/threat-model.md`), updated with every feature.
- A versioned protocol specification (`docs/protocol.md`): every message, field and pairing step.
- Secrets are compared in constant time (`subtle`) and wiped from memory after use (`zeroize`).
- Every cryptographic operation has test vectors, using the official ones from the relevant RFC when they exist.
- Property tests (`proptest`) and fuzzing (`cargo-fuzz`) of everything that parses network input.
- Nothing sensitive appears in logs, notifications or screenshots.

## Tests

- No feature without tests: unit tests for logic, UI tests for important flows.
- Every fixed bug gets a test that would have caught it.
- Tests are deterministic: no real clock, no outside network, no order-dependent results.
- End-to-end tests run several simulated devices against a local relay.
- Coverage is measured, not targeted.

## Dependencies and supply chain

- Lock files are committed (`Cargo.lock`, `package-lock.json`, Gradle locking).
- `cargo-deny` blocks dependencies with known vulnerabilities, incompatible licenses or unexpected sources; `cargo-audit` also runs.
- Gradle dependencies are verified by checksum, and so is the Gradle wrapper.
- Every new dependency is justified in its pull request: purpose, maintainers, license, size. Cryptographic dependencies must be audited.
- Updates are proposed automatically and grouped, and only merged when everything passes.

## Git and GitHub

- One branch and one pull request per change, merged when all checks pass, then deleted.
- `main` is protected: no direct or force push, no deletion, pull requests and checks required.
- Commit messages follow [Conventional Commits](https://www.conventionalcommits.org/): `feat(core): add device revocation`, `fix(android): ...`.
- Commits are signed.
- No secret is ever committed. GitHub secret scanning and push protection are on.
- Small pull requests that do one thing.

## Continuous integration

- Every pull request runs formatting, linting and tests for every part of the project.
- Workflow tokens are read-only by default; write access is granted per job only where required.
- Third-party actions are pinned by commit hash and updated by Dependabot.

## Releases

- Semantic versioning, with a human-readable `CHANGELOG.md`.
- Releases are built by GitHub Actions only, never on a personal computer.
- Each released file comes with checksums and a build provenance attestation.
- Builds aim to be reproducible.
- Apps and relay announce their protocol version; compatibility is documented.

## Documentation

`README.md`, `LICENSE`, `SECURITY.md`, this file, `CODE_OF_CONDUCT.md`, and in `docs/`: architecture, protocol, threat model and short decision records (one per important choice).

## User experience

- Show instead of explain: offer *Undo* rather than asking *Are you sure?*
- Simple settings; advanced options are grouped and collapsed.
- Animations run at the display refresh rate, and stop when the system asks for less motion.
- When nothing moves, the desktop app uses no CPU and draws nothing.

## Code of conduct

This project follows the [Contributor Covenant](CODE_OF_CONDUCT.md).
