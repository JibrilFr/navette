# Navette for Android

Kotlin, Jetpack Compose and Material 3. No Google Play Services: the app is meant for F-Droid too.

Requires JDK 25 and the Android SDK (platform 37.2).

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

Status: skeleton (a single placeholder screen).
