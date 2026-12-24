package io.github.jibrilfr.navette.platform

import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.io.File

class OldFilesTest {
    @get:Rule val folder = TemporaryFolder()
    private val now = 1_800_000_000_000L
    private val minute = 60_000L

    @Test
    fun `only what is recent stays`() {
        write("old", now - 61 * minute)
        write("recent", now - 59 * minute)
        write("from-later", now + minute)
        folder.root.eraseOldFiles(now)
        assertEquals(
            listOf("recent"),
            folder.root
                .list()
                .orEmpty()
                .toList(),
        )
    }

    @Test
    fun `a folder that is not there is already empty`() = File(folder.root, "none").eraseOldFiles(now)

    private fun write(
        name: String,
        time: Long,
    ) = folder.newFile(name).setLastModified(time)
}
