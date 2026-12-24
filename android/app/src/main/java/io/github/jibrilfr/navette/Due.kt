package io.github.jibrilfr.navette

import kotlin.time.Duration

/** Whether something done at [last] must be done again. The clock may have been set back since: then it must too. */
internal fun isDue(
    last: Long,
    now: Long,
    every: Duration,
) = now - last !in 0..<every.inWholeMilliseconds
