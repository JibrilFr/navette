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
./gradlew --write-verification-metadata sha256 ktlintCheck detekt lintDebug testDebugUnitTest assembleDebug
```

Status: skeleton (a single placeholder screen).
