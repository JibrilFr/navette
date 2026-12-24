package io.github.jibrilfr.navette.ui

import android.content.Context
import android.text.format.DateUtils
import androidx.annotation.StringRes
import androidx.compose.runtime.Composable
import androidx.compose.ui.res.stringResource
import io.github.jibrilfr.navette.R
import io.github.jibrilfr.navette.core.Device
import io.github.jibrilfr.navette.core.Failure
import io.github.jibrilfr.navette.core.Language
import io.github.jibrilfr.navette.core.Problem

/** Says what went wrong, and what to do about it. */
@StringRes
@Suppress("CyclomaticComplexMethod")
fun Failure.message(): Int =
    when (this) {
        is Failure.Unreachable -> R.string.failure_unreachable
        is Failure.NoLocalNetwork -> R.string.failure_no_local_network
        is Failure.NotARelay -> R.string.failure_not_a_relay
        is Failure.InvalidAddress -> R.string.failure_invalid_address
        is Failure.NoSetupCode -> R.string.failure_no_setup_code
        is Failure.NotSetUp -> R.string.failure_not_set_up
        is Failure.Refused -> R.string.failure_refused
        is Failure.Removed -> R.string.problem_removed
        is Failure.Busy -> R.string.failure_busy
        is Failure.OtherDeviceLeft -> R.string.failure_other_device_left
        is Failure.InvalidCode -> R.string.failure_invalid_code
        is Failure.ExpiredCode -> R.string.failure_expired_code
        is Failure.CodeNotFound -> R.string.failure_code_not_found
        is Failure.InvalidWords -> R.string.failure_invalid_words
        is Failure.InvalidName -> R.string.failure_invalid_name
        is Failure.TooLarge -> R.string.failure_too_large
        is Failure.TooManyItems -> R.string.failure_too_many_items
        is Failure.NoRecipient -> R.string.failure_no_recipient
        is Failure.NoNetwork -> R.string.failure_no_network
        is Failure.NotFound -> R.string.failure_not_found
        is Failure.NotAllowed -> R.string.failure_not_allowed
        is Failure.Storage -> R.string.problem_storage
        is Failure.Cancelled -> R.string.failure_cancelled
        is Failure.InvalidKey -> R.string.failure_invalid_key
        is Failure.KeyRights -> R.string.failure_key_rights
        is Failure.SeveralAccounts -> R.string.failure_several_accounts
        is Failure.OtherAccount -> R.string.failure_other_account
        is Failure.Damaged -> R.string.failure_damaged
        is Failure.Unexpected -> R.string.failure_unexpected
    }

/** While a key is used, Cloudflare answers, not the relay. */
@StringRes
fun Failure.cloudflareMessage(): Int =
    when (this) {
        is Failure.Unreachable -> R.string.cloudflare_unreachable

        is Failure.Busy -> R.string.cloudflare_busy

        is Failure.TooManyItems -> R.string.cloudflare_full

        // Navette chose the setup code itself: the person cannot check it.
        is Failure.Refused -> R.string.installed_refused

        else -> message()
    }

/** The updates of the app come from GitHub. */
@StringRes
fun Failure.updateMessage(): Int = if (this is Failure.Unreachable) R.string.github_unreachable else message()

/** For the clipboard, no recipient means that the person turned the sharing off. */
@StringRes
fun Failure.clipboardMessage(): Int = if (this is Failure.NoRecipient) R.string.clipboard_not_shared_help else message()

@StringRes
fun Problem.message(): Int =
    when (this) {
        Problem.CONFLICT -> R.string.problem_conflict
        Problem.REMOVED -> R.string.problem_removed
        Problem.REFUSED -> R.string.problem_refused
        Problem.WRONG_RECOVERY_KEY -> R.string.problem_wrong_recovery_key
        Problem.RELAY_FULL -> R.string.problem_relay_full
        Problem.NEEDS_UPDATE -> R.string.problem_needs_update
        Problem.STORAGE -> R.string.problem_storage
    }

@Composable
fun Device.shownName(): String = name.ifEmpty { stringResource(R.string.device_without_name) }

@Composable
fun Device.status(context: Context): String =
    when {
        isThis -> {
            stringResource(R.string.this_device)
        }

        isConnected -> {
            stringResource(R.string.connected)
        }

        else -> {
            lastSeen?.let { seen(context, it.toLong()) } ?: stringResource(R.string.not_connected)
        }
    }

private fun seen(
    context: Context,
    time: Long,
) = if (isJustNow(time, System.currentTimeMillis())) {
    context.getString(R.string.seen_just_now)
} else {
    context.getString(R.string.last_seen, moment(context, time.toULong()))
}

/** When it happened. The clock of the phone may have been set back since: that is just now too. */
fun moment(
    context: Context,
    time: ULong,
    now: Long = System.currentTimeMillis(),
): String =
    if (isJustNow(time.toLong(), now)) {
        context.getString(R.string.just_now)
    } else {
        DateUtils
            .getRelativeDateTimeString(
                context,
                time.toLong(),
                DateUtils.MINUTE_IN_MILLIS,
                DateUtils.WEEK_IN_MILLIS,
                0,
            ).toString()
    }

internal fun isJustNow(
    time: Long,
    now: Long,
) = now - time < DateUtils.MINUTE_IN_MILLIS

/** The language of the words that people read, compare or keep. */
fun wordLanguage(context: Context): Language {
    val locale = context.resources.configuration.locales[0]
    return if (locale.language == "fr") Language.FRENCH else Language.ENGLISH
}
