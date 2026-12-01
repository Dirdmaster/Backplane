package dev.backplane.mobile
import org.junit.Assert.*
import org.junit.Test
import java.util.Base64
class SilkWebPolicyTest {
    private val base = "https://studio.tail.ts.net:8449/overprint-pane/?thread=one"
    @Test fun editorOriginAndPathAreRequired() {
        assertTrue(SilkWebPolicy.allows("https://STUDIO.tail.ts.net:8449/overprint-pane/editor.js", base))
        for (url in listOf("https://other.example/overprint-pane/", "https://studio.tail.ts.net:8450/overprint-pane/", "http://studio.tail.ts.net:8449/overprint-pane/", "https://user@studio.tail.ts.net:8449/overprint-pane/", "https://studio.tail.ts.net:8449/settings", "file:///overprint-pane/")) assertFalse(url, SilkWebPolicy.allows(url, base))
    }
    @Test fun onlyBoundedPortableExportsReachDownloads() {
        val zip = Base64.getEncoder().encodeToString(byteArrayOf(80,75,3,4,1))
        assertNotNull(SilkWebPolicy.download("board.jlcpcb-colour.zip", "application/zip", zip))
        for (name in listOf("../private.zip", "/private.zip", "a\\private.zip", ".hidden.zip", "a\n.zip", "board.apk")) assertNull(SilkWebPolicy.download(name, "application/zip", zip))
        assertNull(SilkWebPolicy.download("board.zip", "application/zip", "broken"))
        val json=Base64.getEncoder().encodeToString("{\"version\":1,\"artwork\":[]}".toByteArray())
        assertNotNull(SilkWebPolicy.download("board.overprint", "application/json", json))
        assertNull(SilkWebPolicy.download("board.zip", "application/zip", json))
    }
    @Test fun silkRailUsesHubCapabilityWithoutPlotWatch() {
        val tabs=ViewerRail.phoneTabs(listOf(ViewerRailEntry("overprint","silk","design","off")),false)
        assertEquals("Silk",tabs.single().tab)
        assertFalse(ViewerRail.watchesPlot("Silk"))
        assertTrue(ViewerRailHas(true,false,false,false,true).available("Silk"))
        assertFalse(ViewerRailHas(true,false,false,false,false).available("Silk"))
    }
}
