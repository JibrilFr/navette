<h1 align="center">Navette</h1>

<p align="center">
  <b>Your clipboard and files, shuttled between your own devices — end-to-end encrypted, on any network.</b><br>
  Free and open source. No account with us, no tracking. You run your own relay in two clicks.
</p>

> [!WARNING]
> **Navette is young, and has not been audited.** Do not rely on it yet for what would put you at risk.

## Install

Everything is on the [latest release](https://github.com/JibrilFr/navette/releases/latest).

- **Android 10 and later**: download the `.apk`, open it, and allow the installation when Android asks. [Obtainium](https://obtainium.imranr.dev) works too, with the address of this repository.
- **Windows 10 and 11 (64 bits)**: download `Navette-Setup.exe` and open it. No administrator is needed. If you prefer a portable app, download `Navette.exe` instead, and put it in a folder where it can stay. Windows may say that it does not know this app: choose *More info*, then *Run anyway*.

Then open Navette and follow it. For devices that are not on the same network, it helps you create **your own relay**, on a free Cloudflare account. Navette tells you when there is a new version.

`gh attestation verify <file> --repo JibrilFr/navette` proves that GitHub built a file from this repository.

## What Navette does

Navette (French for *shuttle*: something that goes back and forth) links your phone and your computers:

- **Copy on one device, paste on another.** What you copy goes to your other devices automatically, and arrives on their clipboard, even when the app is in the background.
- **Send files** on purpose: from the Android share menu, a right-click or a drop on your computer. Copying a file never sends it.
- **Works anywhere.** Your devices don't need to be on the same Wi-Fi: they talk through a small relay that **you** deploy for free on Cloudflare, in two clicks. On the same network, they talk directly. Prefer no relay at all? A local-only mode works too, and you can add a relay later without pairing your devices again.
- **End-to-end encrypted.** Each device has its own keys. The relay only ever sees encrypted packets: it cannot read what you copy or send.
- **Your devices, your rules.** Every device you add is known to the others; you choose, per device, what goes where. Lose a phone? Remove it from any other device.
- **Native apps.** Android (Kotlin, Jetpack Compose) and Windows (Rust, Slint). No web view, no Electron.
- **Your phone on your computer**, if you turn it on: its notifications, your music that pauses during a call, a phone that rings when you cannot find it. Like KDE Connect, but beyond your local network.

## How it is built

| Part | Technology | Folder |
|---|---|---|
| Core: protocol, encryption, devices, sync | Rust | `core/` |
| Android app | Kotlin, Jetpack Compose, the Rust core through UniFFI | `android/` |
| Windows app | Rust, Slint | `desktop/` |
| Relay | TypeScript on Cloudflare Workers | `server/` |

The encryption lives in a single place, the Rust core, shared by every app.

## Security

Navette carries passwords, codes and private files, so security comes before features. The [protocol](docs/protocol.md), the [threat model](docs/threat-model.md) and the [design decisions](docs/adr/) are public, and written before the code that implements them. **Navette has not been audited.** To report a vulnerability, see [SECURITY.md](SECURITY.md).

## Contributing

Ideas and bug reports are welcome. Read [CONTRIBUTING.md](CONTRIBUTING.md) first: it lists the rules every change follows, and how to report a security issue privately.

## License

- The apps and the core are licensed under the **GNU General Public License v3.0 or later** ([LICENSE](LICENSE)).
- The relay (`server/`) is licensed under the **GNU Affero General Public License v3.0 or later** ([server/LICENSE](server/LICENSE)): if you offer a modified relay as a service, you must publish your changes.
- The check icons shown when you add a device come from [Fluent Emoji](https://github.com/microsoft/fluentui-emoji) by Microsoft, under the [MIT License](LICENSES/FluentEmoji-MIT.txt).
