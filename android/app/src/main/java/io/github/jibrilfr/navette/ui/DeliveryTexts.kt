package io.github.jibrilfr.navette.ui

import android.content.res.Resources
import androidx.annotation.PluralsRes
import androidx.compose.runtime.Composable
import androidx.compose.ui.platform.LocalResources
import io.github.jibrilfr.navette.R
import io.github.jibrilfr.navette.core.Delivery

/** Says how far something that was sent went. It is null when nobody knows. */
fun Delivery.sentence(): Sentence? =
    when (this) {
        Delivery.Unknown -> null
        is Delivery.Sending -> Sentence.Named(R.string.delivery_sending, devices)
        is Delivery.Waiting -> Sentence.Counted(waitingText(isStored), devices)
        Delivery.Arrived -> Sentence.Plain(R.string.delivery_arrived)
        Delivery.Replaced -> Sentence.Plain(R.string.delivery_replaced)
        is Delivery.Missed -> Sentence.Counted(R.plurals.delivery_missed, devices)
        is Delivery.Refused -> Sentence.Named(R.string.delivery_refused, devices)
        Delivery.Cancelled -> Sentence.Plain(R.string.delivery_cancelled)
    }

/** What the relay has can arrive even if this phone is turned off. */
@PluralsRes
private fun waitingText(isStored: Boolean) = if (isStored) R.plurals.delivery_stored else R.plurals.delivery_waiting

fun Resources.read(sentence: Sentence): String =
    when (sentence) {
        is Sentence.Plain -> getString(sentence.text)
        is Sentence.Named -> getString(sentence.text, names(sentence.devices))
        is Sentence.Counted -> getQuantityString(sentence.text, sentence.devices.size, names(sentence.devices))
    }

/** The names of devices, as they are written in a sentence. */
fun Resources.names(devices: List<String>): String {
    val names = devices.map { it.ifEmpty { getString(R.string.device_without_name) } }
    return inSentence(names) { first, last -> getString(R.string.names_and, first, last) }
}

/** "A", "A and B", "A, B and C". */
internal fun inSentence(
    names: List<String>,
    and: (first: String, last: String) -> String,
): String =
    if (names.size < 2) names.firstOrNull().orEmpty() else and(names.dropLast(1).joinToString(", "), names.last())

/** How far it went, in words. It is null when nobody knows. */
@Composable
fun Delivery.read(): String? = sentence()?.let(LocalResources.current::read)
