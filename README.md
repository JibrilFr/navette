<h1 align="center">Navette</h1>

<p align="center">
  <b>Your clipboard and files, shuttled between your own devices — end-to-end encrypted, on any network.</b><br>
  Free and open source. No account with us, no tracking. You run your own relay in two clicks.
</p>

> [!WARNING]
> **Navette is in early development and does not work yet.** Nothing here is ready to install.
> The design is being written first; code follows. Watch the repository to follow along.

## What Navette will do

Navette (French for *shuttle*: something that goes back and forth) links your phone and your computers:

- **Copy on one device, paste on another.** What you copy goes to your other devices automatically, and arrives on their clipboard, even when the app is in the background.
- **Send files** on purpose: from the Android share menu, or with a right-click on your computer. Copying a file never sends it.
- **Works anywhere.** Your devices don't need to be on the same Wi-Fi: they talk through a small relay that **you** deploy for free on Cloudflare, in two clicks. On the same network, they talk directly. Prefer no relay at all? A local-only mode works too, and you can add a relay later without pairing your devices again.
- **End-to-end encrypted.** Each device has its own keys. The relay only ever sees encrypted packets: it cannot read what you copy or send.
- **Your devices, your rules.** Every device you add is known to the others; you choose, per device, what goes where. Lose a phone? Remove it from any other device.
- **Native apps.** Android (Kotlin, Jetpack Compose) and Windows (Rust, Slint). No web view, no Electron.
- **Later:** phone notifications on your computer, pausing your music when a call comes in, and more — the kind of features KDE Connect has, but working beyond your local network.

## How it is built

| Part | Technology | Folder |
|---|---|---|
| Core: protocol, encryption, devices, sync | Rust | `core/` |
| Android app | Kotlin, Jetpack Compose, the Rust core through UniFFI | `android/` |
| Windows app | Rust, Slint | `desktop/` |
| Relay | TypeScript on Cloudflare Workers | `server/` |

The encryption lives in a single place, the Rust core, shared by every app.

## Security

Navette carries passwords, codes and private files, so security comes before features. The [protocol](docs/protocol.md), the [threat model](docs/threat-model.md) and the [design decisions](docs/adr/) are written before the code that implements them; they are drafts for now. **Navette has not been audited.** To report a vulnerability, see [SECURITY.md](SECURITY.md).

## Contributing

Ideas and bug reports are welcome. Read [CONTRIBUTING.md](CONTRIBUTING.md) first: it lists the rules every change follows, and how to report a security issue privately.

## License

- The apps and the core are licensed under the **GNU General Public License v3.0 or later** ([LICENSE](LICENSE)).
- The relay (`server/`) is licensed under the **GNU Affero General Public License v3.0 or later** ([server/LICENSE](server/LICENSE)): if you offer a modified relay as a service, you must publish your changes.
- The check icons shown when you add a device come from [Fluent Emoji](https://github.com/microsoft/fluentui-emoji) by Microsoft, under the [MIT License](LICENSES/FluentEmoji-MIT.txt).
