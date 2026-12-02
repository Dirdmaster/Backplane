package dev.backplane.mobile

import android.app.Activity
import android.app.Instrumentation
import android.content.ContentValues
import android.content.Intent
import android.content.IntentFilter
import android.os.Bundle
import android.os.SystemClock
import android.provider.MediaStore
import android.view.View
import android.view.ViewGroup
import android.view.MotionEvent
import android.webkit.WebView
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

/** Opt-in real WebView qualification. Credentials are supplied at runtime in the
 * target app's private files directory, never in an APK or instrumentation args.
 * Run only against a disposable hub/project; this test imports artwork there.
 */
class SilkQualification : Instrumentation() {
    private lateinit var arguments: Bundle
    private val checks = mutableListOf<String>()
    override fun onCreate(arguments: Bundle?) {
        this.arguments = arguments ?: Bundle()
        super.onCreate(arguments)
        start()
    }

    override fun onStart() {
        val result = Bundle()
        try {
            val credential = File(targetContext.filesDir, "silk-qualification-link")
            val link = credential.readText().trim()
            credential.delete()
            require(Pairing.key(link) != null && Pairing.token(link) != null)
            val thread = requireNotNull(arguments.getString("thread"))
            targetContext.getSharedPreferences("data", 0).edit()
                .putString("links", JSONArray(listOf(link)).toString()).commit()
            val launch = addMonitor(DataActivity::class.java.name, null, false)
            runOnMainSync { targetContext.startActivity(Intent(targetContext, DataActivity::class.java)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TASK).putExtra("thread", thread).putExtra("vtab", "Silk")) }
            val activity = requireNotNull(launch.waitForActivityWithTimeout(10000)) { "Native activity did not launch" }
            removeMonitor(launch)
            var web: WebView? = null
            waitFor("native Silk WebView") { runOnMainSync { web = findWeb(activity.window.decorView) }; web != null }
            val view = requireNotNull(web)
            waitFor("authenticated editor and component model") {
                js(view, "!!document.querySelector('overprint-editor')?.controller.getDocument().board.models?.glb") == "true"
            }
            passed("authenticated native WebView with assembled model")
            val count = js(view, "document.querySelector('overprint-editor').controller.getDocument().artwork.length").toInt()
            val values = ContentValues().apply {
                put(MediaStore.Downloads.DISPLAY_NAME, "silk-emulator.svg")
                put(MediaStore.Downloads.MIME_TYPE, "image/svg+xml")
            }
            val uri = requireNotNull(targetContext.contentResolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, values))
            targetContext.contentResolver.openOutputStream(uri)!!.use {
                it.write("<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 10 10\"><path fill=\"#ff6600\" d=\"M0 0h10v10H0z\"/></svg>".toByteArray())
            }
            // Substitute only the user's document selection. The app still
            // launches OpenDocument and consumes its real activity result URI.
            val picker = addMonitor(IntentFilter(Intent.ACTION_OPEN_DOCUMENT).apply {
                addCategory(Intent.CATEGORY_OPENABLE); addDataType("*/*")
            },
                ActivityResult(Activity.RESULT_OK, Intent().setData(uri).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)), true)
            val point = JSONArray(js(view, """(()=>{const walk=r=>[...r.querySelectorAll('*')].flatMap(e=>[e,...(e.shadowRoot?walk(e.shadowRoot):[])]);const b=walk(document).find(e=>e.getAttribute('aria-label')==='Import graphic');if(!b)throw Error('Import control unavailable');b.scrollIntoView({block:'center'});const r=b.getBoundingClientRect();return [r.x+r.width/2,r.y+r.height/2,innerWidth,r.width,r.height]})()"""))
            require(point.getDouble(3) > 0 && point.getDouble(4) > 0) { "Import control is not visible" }
            val location = IntArray(2)
            runOnMainSync { view.getLocationOnScreen(location) }
            val scale = view.width / point.getDouble(2)
            val x = (location[0] + point.getDouble(0) * scale).toFloat()
            val y = (location[1] + point.getDouble(1) * scale).toFloat()
            val time = SystemClock.uptimeMillis()
            sendPointerSync(MotionEvent.obtain(time, time, MotionEvent.ACTION_DOWN, x, y, 0))
            sendPointerSync(MotionEvent.obtain(time, time + 30, MotionEvent.ACTION_UP, x, y, 0))
            waitFor("SVG picker result") { picker.hits > 0 }
            waitFor("SVG imported") { js(view, "document.querySelector('overprint-editor').controller.getDocument().artwork.length").toInt() == count + 1 }
            removeMonitor(picker)
            targetContext.contentResolver.delete(uri, null, null)
            passed("OpenDocument SVG import through content URI")
            waitFor("hub autosave") { hubDocument(link, thread)?.optJSONArray("artwork")?.length() == count + 1 }
            passed("imported artwork persisted at the hub")
            val share = addMonitor(IntentFilter(Intent.ACTION_CHOOSER), ActivityResult(Activity.RESULT_CANCELED, null), true)
            js(view, "document.querySelector('#manufacture').click();true")
            waitFor("manufacturing ZIP share", 90000) {
                check(js(view, "document.querySelector('#error').hidden") == "true") {
                    "Export refused: " + js(view, "document.querySelector('#error-message').textContent")
                }
                share.hits > 0
            }
            removeMonitor(share)
            val zip = Downloads.rows.lastOrNull { it.name.endsWith(".zip") }?.file
            require(zip != null && zip.length() > 0) { "No native ZIP download" }
            java.util.zip.ZipFile(zip).use { archive ->
                val names = archive.entries().asSequence().map { it.name }.toList()
                require(names.any { it.endsWith(".gbr") || it.endsWith(".GTL") }) { "Missing Gerbers" }
                require(names.any { it.endsWith(".FCTS") } && names.any { it.endsWith(".FCBS") }) { "Missing colour artwork" }
                require(names.any { it.endsWith(".FCBM") }) { "Missing registration" }
            }
            passed("actual manufacturing ZIP, native download and share intent")
            val image = uiAutomation.takeScreenshot()
            File(targetContext.filesDir, "silk-qualification.png").outputStream().use { image.compress(android.graphics.Bitmap.CompressFormat.PNG, 100, it) }
            val closeColor = if (hubDocument(link, thread)?.getString("mask") == "#123456") "#654321" else "#123456"
            js(view, """(()=>{const original=fetch;window.__qualificationPending=0;window.fetch=async(...args)=>{if(args[0]==='/overprint'&&JSON.parse(args[1]?.body||'{}').op==='save'){window.__qualificationPending++;try{await new Promise(r=>setTimeout(r,1000));return await original(...args)}finally{window.__qualificationPending--}}return original(...args)};document.querySelector('overprint-editor').controller.setMaskColor('$closeColor');return true})()""")
            waitFor("outstanding save") { js(view, "window.__qualificationPending") == "1" }
            runOnMainSync { activity.finish() }
            val silk = view as SilkWebView
            waitFor("WebView destruction", 40000) { var gone = false; runOnMainSync { gone = silk.released }; gone }
            require(hubDocument(link, thread)?.getString("mask") == closeColor) { "Closing lost the outstanding edit" }
            passed("native destruction after saving an outstanding edit")
            result.putString("stream", "Silk qualification passed: " + checks.joinToString("; "))
            File(targetContext.filesDir, "silk-qualification-result.json").writeText(JSONObject().put("ok", true).put("checks", JSONArray(checks)).toString())
            finish(Activity.RESULT_OK, result)
        } catch (error: Throwable) {
            result.putString("stream", "Silk qualification failed: " + error.stackTraceToString())
            File(targetContext.filesDir, "silk-qualification-result.json").writeText(JSONObject().put("ok", false).put("checks", JSONArray(checks)).put("error", error.toString()).toString())
            finish(Activity.RESULT_CANCELED, result)
        }
    }

    private fun findWeb(view: View): WebView? {
        if (view is WebView) return view
        if (view is ViewGroup) for (i in 0 until view.childCount) findWeb(view.getChildAt(i))?.let { return it }
        return null
    }
    private fun passed(message: String) {
        checks += message
        sendStatus(0, Bundle().apply { putString("stream", message + "\n") })
    }
    private fun hubDocument(link: String, thread: String): JSONObject? {
        val url = requireNotNull(Pairing.http(link, "/overprint", token = false))
        val connection = java.net.URL(url).openConnection() as java.net.HttpURLConnection
        try {
            connection.requestMethod = "POST"
            connection.connectTimeout = 5000; connection.readTimeout = 10000
            connection.instanceFollowRedirects = false
            connection.setRequestProperty("Authorization", "Bearer " + Pairing.token(link))
            connection.setRequestProperty("Content-Type", "application/json")
            connection.doOutput = true
            connection.outputStream.use { it.write(JSONObject().put("op", "open").put("thread", thread).put("path", "board.kicad_pcb").toString().toByteArray()) }
            val response = connection.inputStream.bufferedReader().use { JSONObject(it.readText()) }
            check(response.getBoolean("ok"))
            return response.optJSONObject("document")
        } finally { connection.disconnect() }
    }
    private fun js(web: WebView, code: String): String {
        val done = CountDownLatch(1)
        var value = "null"
        runOnMainSync { web.evaluateJavascript(code) { value = it; done.countDown() } }
        check(done.await(10, TimeUnit.SECONDS)) { "WebView script timed out" }
        return value
    }
    private fun waitFor(name: String, timeout: Long = 60000, check: () -> Boolean) {
        val end = SystemClock.elapsedRealtime() + timeout
        do { if (check()) return; SystemClock.sleep(250) } while (SystemClock.elapsedRealtime() < end)
        error("Timed out: $name")
    }
}
