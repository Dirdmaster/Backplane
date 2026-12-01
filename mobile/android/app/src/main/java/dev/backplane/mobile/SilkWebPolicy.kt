package dev.backplane.mobile

import java.net.URI
import java.util.Base64
import org.json.JSONObject

/** Credential/bridge origin and local export bounds, testable without a WebView. */
object SilkWebPolicy {
    const val MAX_BYTES = 20 * 1024 * 1024
    fun sameOrigin(value: String, base: String): Boolean = runCatching {
        val a = URI(value); val b = URI(base)
        fun port(u: URI) = if (u.port >= 0) u.port else if (u.scheme.equals("https", true)) 443 else 80
        a.scheme?.lowercase() in listOf("http", "https") && a.scheme.equals(b.scheme, true) && a.host != null && a.host.equals(b.host, true) && port(a) == port(b) && a.userInfo == null
    }.getOrDefault(false)
    fun allows(value: String, base: String): Boolean = sameOrigin(value, base) && runCatching { val path = URI(value).path; path.startsWith("/overprint-pane/") && path.split('/').none { it == ".." || it == "." } }.getOrDefault(false)
    fun download(name: String, mime: String, encoded: String): ByteArray? {
        if (name.isEmpty() || name.toByteArray(Charsets.UTF_8).size > 200 || name.startsWith('.') || name.any { it == '/' || it == '\\' || Character.isISOControl(it) } || encoded.length > (MAX_BYTES + 2) / 3 * 4) return null
        val bytes = runCatching { Base64.getDecoder().decode(encoded) }.getOrNull()?.takeIf { it.isNotEmpty() && it.size <= MAX_BYTES } ?: return null
        if (mime == "application/zip" && name.endsWith(".zip") && bytes.take(4) == listOf<Byte>(80, 75, 3, 4)) return bytes
        if (mime == "application/json" && name.endsWith(".overprint") && runCatching { JSONObject(bytes.toString(Charsets.UTF_8)).optInt("version") == 1 }.getOrDefault(false)) return bytes
        return null
    }
}
