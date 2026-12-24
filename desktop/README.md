# `navette-desktop`

Navette for Windows, written in Rust with [Slint](https://slint.dev) (Skia renderer, Direct3D on Windows). It is an icon near the clock and one window. The keys, the network and the encryption are in [`client/`](../client): this crate only shows what the core says, and does what belongs to Windows.

```sh
cargo run -p navette-desktop
cargo test -p navette-desktop
```

## Where things are

| Place | What |
|---|---|
| `ui/main.slint` | The window, and the icon near the clock |
| `ui/home.slint`, `ui/details.slint`, `ui/start.slint`, `ui/relay.slint`, `ui/pairing.slint` | The screens |
| `ui/tabs.slint`, `ui/accounts.slint` | The two ways to install the relay, and the accounts that they need |
| `ui/updates.slint` | The message about a new version, and its settings |
| `ui/quick.slint` | The small window of the recent exchanges, that a shortcut opens near the mouse |
| `ui/model.slint` | All that goes between the screens and Rust |
| `ui/motion.slint`, `ui/sky.slint` | How things move, and the shuttle |
| `ui/theme.slint`, `ui/components.slint`, `ui/field.slint`, `ui/texts.slint` | The colors, the pieces of the screens, the shared texts |
| `src/session.rs` | What links the core to the window |
| `src/show.rs`, `src/sent.rs`, `src/moves.rs` | Give the state of the core to the window |
| `src/incoming.rs`, `src/received.rs`, `src/links.rs`, `src/codes.rs` | What arrives, and what a notification offers |
| `src/outgoing.rs`, `src/preparing.rs`, `src/folder.rs` | What the person sends |
| `src/sendings.rs`, `src/notices.rs` | How far it went, in the window and in the notifications |
| `src/first_steps.rs` | The order of the screens when this device enters a network |
| `src/relay.rs` | Installs and updates the relay, with a key of Cloudflare |
| `src/updates.rs`, `src/replace.rs` | Finds a new version, and puts it in the place of this one |
| `src/integration.rs` | The place of Navette in Windows, and the choices of the person |

## Rules

- **Texts** are only in `ui/`, with `@tr()`. They are translated in `lang/<language>/LC_MESSAGES/navette-desktop.po`, and a test fails when one is missing.
- **The shuttle only moves when something really goes from one device to another.** Only the stars turn, while Navette is connecting. Nothing is only said by a movement: when animations are off in Windows, every change is made at once.
- **Nothing is opened by itself**: a file or a photo waits for a click. Only a link that the person shared with this computer opens in the browser, unless they turned it off.
- **The key of Cloudflare is never written**, and never leaves this computer but to Cloudflare.
- **The logos of Cloudflare and GitHub** belong to them. They are only on the buttons that open their sites, and are shown as they were published, in their own colors.
- No `unsafe` here: what Windows offers is used through crates that have a safe interface.

## Orders

Only one Navette runs. Starting it again gives it an order:

| Command | What it does |
|---|---|
| `navette` | Shows the window |
| `navette --background` | Only the icon near the clock |
| `navette --send <files and folders>` | Sends them |
| `navette --send-clipboard` | Sends the last copy |
| `navette --history` | Shows the recent exchanges |
| `navette --quit` | Stops the one that runs, and waits for its end. The installer does it |
| `navette --quick` | Shows them in the small window, near the mouse |
| `navette --updated <order>` | Waits for the previous version to close. Only an update uses it |

## Several on one computer

A development version can run next to the real one. With `NAVETTE_DIRECTORY`, it keeps everything in that directory: its data, its choices, its downloads, and a file instead of the clipboard. Windows itself is not changed, and `outside.log` says what would have been done there.

```sh
NAVETTE_DIRECTORY=C:/trials/one NAVETTE_LANGUAGE=en NAVETTE_COLORS=dark navette
```

| Variable | Value |
|---|---|
| `NAVETTE_DIRECTORY` | Where this one lives |
| `NAVETTE_LANGUAGE` | `en` or `fr` |
| `NAVETTE_COLORS` | `dark` or `light` |
| `NAVETTE_KIND` | `phone`, to see what is only offered with one |
| `NAVETTE_TOASTS` | Set, it really shows the notifications |
| `NAVETTE_RELAY` | The address of a relay, a space, and its setup code: it plays the one that a key installs |
| `NAVETTE_RELAY_AGE` | `old`, to see the update of the relay. The key `trial` then plays a good one |
| `NAVETTE_UPDATE` | A program that plays the next version. Without this file, GitHub does not answer |

`SLINT_SLOW_ANIMATIONS=4` makes everything four times slower, to look at how it moves.

## Installer

`installer/navette.iss` makes `Navette-Setup.exe` with [Inno Setup](https://jrsoftware.org/isinfo.php), for one account of Windows and without an administrator, so that Navette can still update itself. GitHub makes the published one. To try it:

```powershell
ISCC.exe /DVersion=1.2.3 /DProgram=<full path of navette.exe> /O<folder> desktop\installer\navette.iss
```

The removal asks whether to erase what Navette keeps. The files that were received always stay.
