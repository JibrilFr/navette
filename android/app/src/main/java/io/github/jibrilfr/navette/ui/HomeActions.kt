package io.github.jibrilfr.navette.ui

import io.github.jibrilfr.navette.core.Device

/** What the home screen can open. */
class HomeActions(
    val onDevice: (Device) -> Unit,
    val onAdd: () -> Unit,
    val onRecent: () -> Unit,
    val onSettings: () -> Unit,
    val onSendClipboard: () -> Unit,
    val onSendFile: () -> Unit,
    val onRecover: () -> Unit,
    val onJoinAgain: () -> Unit,
    val onLeave: () -> Unit,
)
