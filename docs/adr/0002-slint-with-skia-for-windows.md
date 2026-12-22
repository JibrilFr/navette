# 0002. Slint with Skia (Direct3D) for the Windows app

Status: accepted (December 2026).

## Context

The Windows app must feel native and keep animations smooth at the display's refresh rate (165 Hz on the
maintainer's laptop), and use nothing when idle. Web-based toolkits (Electron, Tauri) embed a browser engine, which is
what we want to avoid. GPUI has no stable release yet.

## Decision

The Windows app is written in Rust with **Slint**, using its **Skia** renderer, which draws with **Direct3D** on Windows.
A prototype measured, at 165 Hz, about 161 frames per second with the worst frame at 7.2 ms, against 151 to 157 frames
per second with dropped frames for the default OpenGL renderer.

## Consequences

- Native look (Fluent style), small executable, no web view.
- Skia adds size to the build (prebuilt binaries are downloaded at build time).
- Slint is used under the GPL-3.0, compatible with Navette's license.
