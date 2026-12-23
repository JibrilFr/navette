package io.github.jibrilfr.navette.platform

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class LinksTest {
    @Test
    fun `it says where a link leads`() {
        assertEquals("example.org", hostOf("https://example.org/a?b=c#d"))
        assertEquals("example.org", hostOf("HTTP://Example.org:8080"))
        assertEquals("[::1]", hostOf("http://[::1]:80/"))
    }

    @Test
    fun `it says where a link really leads`() {
        assertEquals("evil.example", hostOf("https://bank.example@evil.example/"))
        assertEquals("evil.example", hostOf("https://evil.example\\@bank.example/"))
        // The first letter is Cyrillic.
        assertEquals("xn--pple-43d.com", hostOf("https://\u0430pple.com/"))
    }

    @Test
    fun `only the web can be opened`() {
        val others = listOf("intent://x#Intent;end", "file:///etc", "tel:112", "javascript:alert(1)", "example.org")
        for (other in others) assertNull(other, hostOf(other))
        assertNull(hostOf("https://"))
        assertNull(hostOf("https://example.org/a b"))
    }
}
