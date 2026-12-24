package io.github.jibrilfr.navette.ui

import io.github.jibrilfr.navette.core.Device
import io.github.jibrilfr.navette.core.Transfer

/** What the home screen can open or do. */
class HomeActions(
    val onDevice: (Device) -> Unit,
    val onAdd: () -> Unit,
    val onRecent: () -> Unit,
    val onSettings: () -> Unit,
    val onSendClipboard: () -> Unit,
    val onSendFile: () -> Unit,
    val onCancel: (Transfer) -> Unit,
    val onRecover: () -> Unit,
    val onJoinAgain: () -> Unit,
    val onLeave: () -> Unit,
    val onUpdateRelay: () -> Unit,
    val onCloseRelay: () -> Unit,
)
