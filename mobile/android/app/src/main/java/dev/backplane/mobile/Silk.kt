package dev.backplane.mobile

import android.net.Uri
import android.os.Handler
import android.os.Looper
import android.webkit.*
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.viewinterop.AndroidView
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import java.util.concurrent.atomic.AtomicBoolean

internal class SilkWebView(context: android.content.Context) : WebView(context) {
    var released = false
        private set
    fun releaseEditor() {
        if (released) return
        stopLoading()
        removeJavascriptInterface("BackplaneSilk")
        (parent as? android.view.ViewGroup)?.removeView(this)
        destroy()
        released = true
    }
}

@Composable
fun SilkTab(thread: String, path: String) {
    val launch = DataClient.silkWebLaunch(thread, path, !appDark())
    if (launch == null) { DMono(Msg.android_link_offline, dcs.error, 12); return }
    key(launch) { SilkWeb(launch) }
}

@Composable
private fun SilkWeb(launch: Triple<String, String, String>) {
    val (url, origin, token) = launch
    val context = LocalContext.current
    val owner = LocalLifecycleOwner.current
    val main = remember { Handler(Looper.getMainLooper()) }
    var view by remember { mutableStateOf<SilkWebView?>(null) }
    var chooser by remember { mutableStateOf<ValueCallback<Array<Uri>>?>(null) }
    val finished = remember { AtomicBoolean(false) }
    val finish = {
        if (finished.compareAndSet(false, true)) {
            chooser?.onReceiveValue(null); chooser = null
            view?.releaseEditor(); view = null
        }
        Unit
    }
    val picker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        val accepted = uri?.takeIf { it.scheme == "content" }
        chooser?.onReceiveValue(accepted?.let { arrayOf(it) }); chooser = null
    }
    DisposableEffect(owner, url) {
        val observer = LifecycleEventObserver { _, event -> if (event == Lifecycle.Event.ON_PAUSE) view?.evaluateJavascript("window.__backplaneSilk?.checkpoint()", null) }
        owner.lifecycle.addObserver(observer)
        onDispose {
            owner.lifecycle.removeObserver(observer)
            view?.evaluateJavascript("(async()=>{try{await window.__backplaneSilk?.close()}finally{window.BackplaneSilk.closed()}})()", null)
            main.postDelayed({ finish() }, 35_000)
        }
    }
    AndroidView(modifier = Modifier.fillMaxSize().testTag("silk.web.view"), factory = { ctx ->
        SilkWebView(ctx).apply {
            settings.javaScriptEnabled = true; settings.domStorageEnabled = true
            settings.allowFileAccess = false; settings.allowContentAccess = false
            settings.mixedContentMode = WebSettings.MIXED_CONTENT_NEVER_ALLOW
            addJavascriptInterface(object {
                @JavascriptInterface fun download(name: String, mime: String, encoded: String, share: Boolean): Boolean {
                    if (finished.get()) return false
                    val bytes = SilkWebPolicy.download(name, mime, encoded) ?: return false
                    return runCatching {
                        val row = Downloads.storeLocal(context, bytes, name, share)
                        main.post { Downloads.showLocal(context, row, share) }
                        true
                    }.getOrElse { main.post { DataClient.say(Msg.android_file_bad) }; false }
                }
                @JavascriptInterface fun closed() { main.post { finish() } }
            }, "BackplaneSilk")
            webChromeClient = object : WebChromeClient() {
                override fun onShowFileChooser(webView: WebView?, callback: ValueCallback<Array<Uri>>?, params: FileChooserParams?): Boolean {
                    chooser?.onReceiveValue(null); chooser = callback
                    return runCatching { picker.launch(arrayOf("image/svg+xml", "application/octet-stream", "text/xml")); true }.getOrElse { chooser?.onReceiveValue(null); chooser = null; false }
                }
            }
            webViewClient = object : WebViewClient() {
                override fun shouldOverrideUrlLoading(view: WebView?, request: WebResourceRequest?): Boolean = request?.url?.toString()?.let { !SilkWebPolicy.allows(it, url) } ?: true
                override fun shouldInterceptRequest(view: WebView?, request: WebResourceRequest?): WebResourceResponse? {
                    val uri = request?.url ?: return null
                    if (uri.scheme in listOf("blob", "data") || SilkWebPolicy.sameOrigin(uri.toString(), origin)) return null
                    return WebResourceResponse("text/plain", "utf-8", 403, "Forbidden", emptyMap(), byteArrayOf().inputStream())
                }
                override fun onReceivedError(view: WebView?, request: WebResourceRequest?, error: WebResourceError?) { if (request?.isForMainFrame == true) DataClient.say(Msg.android_file_bad) }
            }
            view = this
            val cookies = CookieManager.getInstance(); cookies.setAcceptCookie(true)
            val secure = if (url.startsWith("https://")) "; Secure" else ""
            cookies.setCookie(origin, "bp_token=$token; Path=/; HttpOnly$secure") { ok ->
                main.post { if (!finished.get() && ok) loadUrl(url, mapOf("Authorization" to "Bearer $token")) else if (!finished.get()) DataClient.say(Msg.android_file_bad) }
            }
        }
    })
}
