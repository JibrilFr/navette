package io.github.jibrilfr.navette

import java.security.SecureRandom

/** What a new relay asks for before it serves a network. No letters look alike: it may be typed on a computer. */
internal fun newSetupCode(): String {
    val letters = "abcdefghjkmnpqrstuvwxyz23456789"
    val random = SecureRandom()
    val code = List(LETTERS) { letters[random.nextInt(letters.length)] }
    return code.chunked(GROUP).joinToString("-") { it.joinToString("") }
}

private const val LETTERS = 20
private const val GROUP = 4
