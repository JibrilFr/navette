# Navette for Android

Kotlin, Jetpack Compose and Material 3. No Google Play Services: the app is meant for F-Droid too.

Requires JDK 25, the Android SDK (platform 37.2) with NDK 30.0.16248370, and Rust:

```sh
rustup target add aarch64-linux-android x86_64-linux-android
cargo install cargo-ndk --version 4.1.2 --locked
```

Gradle builds the Rust core and writes its Kotlin side (`buildCoreDebug`, `generateBindingsDebug`): there is nothing to
run by hand.

| Folder      | What is inside                                                                      |
| ----------- | ----------------------------------------------------------------------------------- |
| `ui/`       | the screens and how they move from one to another. Every color is in `Palette.kt`   |
| `platform/` | what Android does: clipboard, files, links, photos, notifications, tile, share menu |
| `phone/`    | what a computer can do with the phone: calls, notifications, ringing                |
| `updates/`  | finds the new versions of the app, and installs them                                |
| `Session`   | runs the core, shared by all of them                                                |

```sh
./gradlew ktlintCheck detekt   # formatting and static analysis
./gradlew testDebugUnitTest    # unit tests
./gradlew lintDebug            # Android Lint, strict
./gradlew assembleDebug        # debug APK (installed next to a release, as "io.github.jibrilfr.navette.dev")
```

Displayed texts live in `app/src/main/res/values/strings.xml` (English) and `values-fr/` (French), never in the code.

Dependencies are verified against the checksums of `gradle/verification-metadata.xml`. After adding or updating one:

```sh
GRADLE_USER_HOME=/tmp/gradle-clean ./gradlew --refresh-dependencies --no-configuration-cache \
  --write-verification-metadata sha256 ktlintCheck detekt testDebugUnitTest lintDebug assembleDebug
```

Use an empty Gradle home as above: with a warm cache, Gradle leaves some metadata files out. `aapt2` is
platform-specific: keep the Linux and macOS entries next to the one Gradle writes for your system.

## Try it with a relay on your computer

`node scripts/end-to-end.mjs --serve` starts a relay and shows its port, its setup code and its certificate. A
development build trusts the certificate that you put in its files:

```sh
adb reverse tcp:PORT tcp:PORT
adb push certificate.pem /data/local/tmp/test-relay.pem
adb shell run-as io.github.jibrilfr.navette.dev sh -c 'mkdir -p files; cp /data/local/tmp/test-relay.pem files/'
```

Then use the address `localhost:PORT`.

## Try an update

A development build does not look for new versions by itself, unless you put one in its files: the app itself, built
with a higher `versionCode`, and its version number.

```sh
adb push new.apk /data/local/tmp/new.apk
adb shell run-as io.github.jibrilfr.navette.dev sh -c \
  'cp /data/local/tmp/new.apk files/test-update.apk; echo 0.2.0-dev > files/test-update.txt'
```

Then close the app and open it again.
