# 0007. An Android foreground service for the permanent connection

Status: accepted (December 2026).

## Context

Navette must receive items and put them on the clipboard while the app is closed and the screen is locked. Push
services (Firebase Cloud Messaging) would tie the app to Google Play Services, which F-Droid users may not have, and a
deep-sleeping app does not receive them on some brands anyway.

## Decision

The Android app keeps its connection in a **foreground service** of type `specialUse`, with a discreet permanent
notification that the person can hide. A prototype on a Galaxy S26 (Android 17, One UI 9), screen locked, received and
copied every item, including during 1 h 40 of forced Doze (10 items out of 10, 0.6 to 1 s), after the process was
killed (back in 1.2 s), and after a reboot (back 9 s after unlocking), without any battery exemption.

The app asks once, during onboarding, for the battery-optimisation exemption: on One UI it sets the app to
"Unrestricted", which protects it from Samsung's sleeping apps. Refusing is fine. A settings line shows the state, and
brand-specific guidance covers what no app can change itself (Xiaomi's autostart).

## Consequences

- No dependency on Google Play Services.
- `specialUse` would need a justification on Google Play; distribution starts outside it (GitHub, Obtainium, F-Droid).
- Battery use must be measured on a real night, unplugged, before the first release.
