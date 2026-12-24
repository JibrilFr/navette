package io.github.jibrilfr.navette.platform

/** The received files that nobody looked at yet, from the newest. If there are [MOST] at most, each one is shown. */
internal class Unseen(
    files: List<One> = emptyList(),
    others: Int = 0,
) {
    data class One(
        val tag: String,
        val name: String,
        val time: Long,
    )

    /** The last ones. */
    var files = files
        private set

    /** How many came before them. */
    private var others = others

    val count get() = files.size + others

    /** One notification is then enough for all of them. */
    val areMany get() = others > 0

    /** Adds the [newest] one, now that Android displays those that have these tags. */
    fun add(
        newest: One,
        displayed: Set<String>,
    ) {
        val left = files.filter { it.tag != newest.tag && (it.tag in displayed || newest.time - it.time < MOMENT) }
        val all = listOf(newest) + left
        others = if (left.isEmpty()) 0 else others + maxOf(all.size - MOST, 0)
        files = all.take(MOST)
    }

    companion object {
        /** In milliseconds. What was shown for less than that may not be displayed yet. */
        const val MOMENT = 2_000L
    }
}
