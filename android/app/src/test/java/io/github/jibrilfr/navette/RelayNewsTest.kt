package io.github.jibrilfr.navette

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import kotlin.time.Duration.Companion.hours

class RelayNewsTest {
    private val hour = 1.hours.inWholeMilliseconds

    @Test
    fun `something is due once the time has passed`() {
        assertTrue(isDue(0, 100 * hour, 4.hours))
        assertFalse(isDue(100 * hour, 100 * hour, 4.hours))
        assertFalse(isDue(100 * hour, 104 * hour - 1, 4.hours))
        assertTrue(isDue(100 * hour, 104 * hour, 4.hours))
    }

    @Test
    fun `something done in the future is due`() = assertTrue(isDue(100 * hour, 99 * hour, 4.hours))

    @Test
    fun `only the relay of this network is said to be old`() {
        val news = RelayNews(old = "https://a")
        assertTrue(news.isAnnounced("https://a"))
        assertFalse(news.isAnnounced("https://b"))
        assertFalse(RelayNews().isAnnounced(null))
    }

    @Test
    fun `once closed, it only stays in the settings`() {
        val news = RelayNews(old = "https://a", isClosed = true)
        assertFalse(news.isAnnounced("https://a"))
        assertTrue(news.isOld("https://a"))
    }
}
