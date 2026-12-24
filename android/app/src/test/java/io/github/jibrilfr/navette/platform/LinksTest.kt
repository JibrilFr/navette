package io.github.jibrilfr.navette.platform

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import java.net.IDN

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
        assertEquals("xn--pple-43d.com", hostOf("https://\u0430pple.com/", IDN::toASCII))
    }

    @Test
    fun `it says the name that the browser looks for`() {
        val asked = mutableListOf<String>()
        // The German sharp s: older rules write it "ss", which is another site.
        val host =
            hostOf("https://user@fa\u00DF.example:80/a") {
                asked += it
                "xn--a.example"
            }
        assertEquals("xn--a.example", host)
        assertEquals(listOf("fa\u00DF.example"), asked)
    }

    @Test
    fun `a name that no browser looks for is refused`() = assertNull(hostOf("https://a\u00DF.example/") { null })

    @Test
    fun `only the web can be opened`() {
        val others = listOf("intent://x#Intent;end", "file:///etc", "tel:112", "javascript:alert(1)", "example.org")
        for (other in others) assertNull(other, hostOf(other))
        assertNull(hostOf("https://"))
        assertNull(hostOf("https://example.org/a b"))
    }
}
