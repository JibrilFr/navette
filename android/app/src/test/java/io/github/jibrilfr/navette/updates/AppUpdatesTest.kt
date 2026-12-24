package io.github.jibrilfr.navette.updates

import io.github.jibrilfr.navette.core.Failure
import io.github.jibrilfr.navette.core.Update
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.job
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.IOException
import kotlin.time.Duration.Companion.hours
import kotlin.time.Duration.Companion.minutes

class AppUpdatesTest {
    private val scope = CoroutineScope(Dispatchers.Default + Job())
    private val source = FakeSource()
    private val memory = FakeMemory()
    private val device = FakeDevice()
    private var now = 1_000.hours.inWholeMilliseconds
    private var updates = app()

    private fun app() = AppUpdates(scope, source, memory, device) { now }

    private val news get() = updates.updates.value

    private fun settle(action: () -> Unit) {
        action()
        runBlocking {
            scope.coroutineContext.job.children
                .forEach { it.join() }
        }
    }

    private fun open() = settle { updates.opened() }

    private fun install() = settle { updates.installation.start() }

    @Test
    fun `it looks at most every four hours when the app is opened`() {
        source.found = null
        open()
        open()
        assertEquals(1, source.checks)
        now += 4.hours.inWholeMilliseconds
        open()
        assertEquals(2, source.checks)
    }

    @Test
    fun `it looks once a day behind`() {
        settle { updates.search.passing() }
        now += 23.hours.inWholeMilliseconds
        settle { updates.search.passing() }
        assertEquals(1, source.checks)
        now += 1.hours.inWholeMilliseconds
        settle { updates.search.passing() }
        assertEquals(2, source.checks)
    }

    @Test
    fun `a failure says nothing, and does not count`() {
        source.failure = Failure.Unreachable()
        open()
        assertEquals(Check.None, news.check)
        open()
        assertEquals(2, source.checks)
    }

    @Test
    fun `nothing looks when the person turned it off, or for a development build`() {
        settle { updates.search.setAutomatic(false) }
        open()
        updates = app()
        assertFalse(news.isAutomatic)
        source.isAutomatic = false
        settle { updates.search.setAutomatic(true) }
        assertEquals(0, source.checks)
    }

    @Test
    fun `the person is told about a version only once`() {
        device.isSeen = false
        repeat(3) {
            settle { updates.search.passing() }
            now += 24.hours.inWholeMilliseconds
        }
        assertEquals(listOf("found 0.2.0"), device.told)
        source.found = version("0.3.0")
        settle { updates.search.passing() }
        assertEquals(listOf("found 0.2.0", "found 0.3.0"), device.told)
    }

    @Test
    fun `the banner is enough for who looks at the app`() {
        open()
        assertTrue(news.isAnnounced)
        assertEquals(emptyList<String>(), device.told)
    }

    @Test
    fun `once closed, the banner comes back four hours later`() {
        open()
        updates.close()
        open()
        updates = app()
        assertFalse(news.isAnnounced)
        now += 4.hours.inWholeMilliseconds
        open()
        assertTrue(news.isAnnounced)
    }

    @Test
    fun `who asks gets an answer`() {
        source.found = null
        settle { updates.search.checkNow() }
        assertEquals(Check.UpToDate, news.check)
        source.failure = Failure.Unreachable()
        settle { updates.search.checkNow() }
        assertTrue(news.check is Check.Failed)
        source.failure = null
        source.found = version("0.2.0")
        settle { updates.search.checkNow() }
        assertEquals(Check.None, news.check)
        assertTrue(news.isAnnounced)
    }

    @Test
    fun `it is downloaded, given to Android, and erased`() {
        open()
        install()
        assertEquals(Step.Installing, news.step)
        assertEquals(listOf("installed", "erased"), device.done)
    }

    @Test
    fun `the answer of Android is not lost if it comes at once`() {
        open()
        device.onInstall = { updates.installation.refused(isByPerson = true) }
        install()
        assertEquals(Step.Ready, news.step)
    }

    @Test
    fun `the person can stop the download`() {
        open()
        source.onDownload = { updates.installation.cancel() }
        install()
        assertEquals(Step.Ready, news.step)
        assertEquals(listOf("erased"), device.done)
        source.onDownload = {}
        install()
        assertEquals(Step.Installing, news.step)
    }

    @Test
    fun `it says when it fails`() {
        open()
        device.onInstall = { throw IOException() }
        install()
        assertEquals(Step.Failed(null), news.step)
        updates.installation.refused(isByPerson = false)
        assertEquals(Step.Failed(null), news.step)
    }

    @Test
    fun `it goes on once Android allows it, even if the app was stopped meanwhile`() {
        open()
        device.isAllowed = false
        install()
        assertEquals(Step.NeedsRight, news.step)
        updates.installation.allow()
        open()
        assertEquals("not allowed yet", Step.NeedsRight, news.step)
        updates.installation.allow()
        device.isAllowed = true
        updates = app()
        open()
        assertEquals(Step.Installing, news.step)
    }

    @Test
    fun `nothing is installed long after the person left`() {
        open()
        device.isAllowed = false
        updates.installation.allow()
        device.isAllowed = true
        now += 11.minutes.inWholeMilliseconds
        open()
        assertEquals(Step.Ready, news.step)
    }

    @Test
    fun `the new version says that it is there, once`() {
        open()
        install()
        device.version = "0.2.0"
        device.isSeen = false
        updates = app()
        updates.installation.replaced()
        updates.installation.replaced()
        assertEquals(listOf("installed 0.2.0"), device.told)
    }

    @Test
    fun `what an older version had found is forgotten, not the choices`() {
        val before = Remembered(5, version("0.2.0"), true, false, "0.2.0", 6, "0.2.0")
        assertEquals(Remembered(isAutomatic = false, told = "0.2.0", installing = "0.2.0"), before.afterUpdate())
    }

    @Test
    fun `the percentage stays between nothing and all`() {
        assertEquals(0, percent(0uL, 0uL))
        assertEquals(33, percent(1uL, 3uL))
        assertEquals(100, percent(4uL, 3uL))
    }
}

private fun version(number: String) = Update(number, "https://example.org", 10uL, "hash")

private class FakeSource : UpdateSource {
    override var isAutomatic = true
    var found: Update? = version("0.2.0")
    var failure: Failure? = null
    var checks = 0
    var onDownload: () -> Unit = {}

    override fun check(): Update? {
        checks++
        failure?.let { throw it }
        return found
    }

    override fun download(
        update: Update,
        path: String,
        onProgress: (done: ULong) -> Boolean,
    ) {
        onDownload()
        if (!onProgress(update.length)) throw Failure.Cancelled()
    }
}

private class FakeMemory : UpdateMemory {
    override var remembered = Remembered()
}

private class FakeDevice :
    UpdateDevice,
    UpdateNotices {
    override val notices = this
    override val path = "update"
    override var version = "0.1.0"
    var isSeen = true
    var isAllowed = true
    var onInstall: () -> Unit = {}
    val told = mutableListOf<String>()
    val done = mutableListOf<String>()

    override fun isVisible() = isSeen

    override fun canInstall() = isAllowed

    override fun askToInstall() = Unit

    override fun install() {
        onInstall()
        done += "installed"
    }

    override fun showQuestion() = Unit

    override fun hide() = Unit

    override fun found(version: String) {
        told += "found $version"
    }

    override fun installed(version: String) {
        told += "installed $version"
    }

    override fun erase() {
        done += "erased"
    }
}
