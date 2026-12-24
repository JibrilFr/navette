# Changelog

What changes for the people who use Navette. Versions follow [semantic versioning](https://semver.org).

## 0.1.1

- **Windows has an installer**, `Navette-Setup.exe`: start menu, and a clean removal from the settings of Windows, with or without your data. The portable `Navette.exe` stays.
- **A simpler first run**: the two ways to install your relay are side by side, with a button to create each account that you need. The name of the device comes at the end.
- **On Android, “Join my devices” opens the camera at once.** The code to type has its own page.
- You can add your other devices later.

**Install**

- **Android 10 and later**: download the `.apk`, open it, and allow the installation when Android asks.
- **Windows 10 and 11 (64 bits)**: download `Navette-Setup.exe` and open it. Windows may say that it does not know this app: choose *More info*, then *Run anyway*. `Navette.exe` is the portable version.

`SHA256SUMS` has the fingerprints of the files. `gh attestation verify <file> --repo JibrilFr/navette` proves that GitHub built them from this repository.

## 0.1.0

The first version. It works, but it is young, and **it has not been audited**.

- **What you copy arrives on your other devices**, on Android and Windows, even when the app is closed. You choose what each device sends and receives.
- **Files, folders, photos and links**: from the share menu of Android, a right-click or a drop on Windows. Large files show their progress and go on after a cut. A link that you share opens on the other device.
- **On any network**: directly when the devices are on the same one, otherwise through a small relay that belongs to you, on a free Cloudflare account. Navette can install it by itself. Local only is possible too.
- **End-to-end encrypted.** The relay cannot read anything. 12 words let you get your network back if you lose all your devices.
- **From your phone to your computer**, if you turn it on: notifications, pausing the music during a call, making the phone ring.
- **Updates**: Navette looks for new versions on GitHub, and installs them if you want.
- In English and French.

**Install**

- **Android 10 and later**: download the `.apk`, open it, and allow the installation when Android asks.
- **Windows 10 and 11 (64 bits)**: put `Navette.exe` in a folder where it can stay, then open it. Windows may say that it does not know this app: choose *More info*, then *Run anyway*.

`SHA256SUMS` has the fingerprints of the files. `gh attestation verify <file> --repo JibrilFr/navette` proves that GitHub built them from this repository.
