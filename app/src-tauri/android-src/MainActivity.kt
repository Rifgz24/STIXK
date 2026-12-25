package com.rifgz.stixk

import android.Manifest
import android.app.Activity
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import android.os.Bundle
import android.webkit.WebView
import android.widget.Toast
import org.json.JSONObject

class MainActivity : TauriActivity() {
    @Volatile
    private var pendingImportUrl: String? = null
    private var activeWebView: WebView? = null

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        handleImportIntent(intent)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            if (checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED) {
                requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS), 2002)
            }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        handleImportIntent(intent)
    }

    override fun onWebViewCreate(webView: WebView) {
        super.onWebViewCreate(webView)
        activeWebView = webView
        webView.addJavascriptInterface(WhatsAppBridge(this), "StixkAndroid")
    }

    private fun handleImportIntent(intent: Intent?) {
        if (intent?.action != Intent.ACTION_VIEW) return
        val uri = intent.data ?: return
        if (uri.scheme != "stixk" || uri.host != "import") return
        val url = uri.toString()
        pendingImportUrl = url
        val wv = activeWebView ?: return
        val quoted = JSONObject.quote(url)
        wv.post {
            wv.evaluateJavascript(
                "window.dispatchEvent(new CustomEvent('stixk-deep-link', { detail: $quoted }));",
                null
            )
        }
    }

    @Synchronized
    fun consumePendingImportUrl(): String {
        val u = pendingImportUrl ?: ""
        pendingImportUrl = null
        return u
    }

    @Deprecated("Required for WhatsApp ENABLE_STICKER_PACK result feedback")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        super.onActivityResult(requestCode, resultCode, data)
        if (requestCode == 2001 && resultCode == Activity.RESULT_CANCELED) {
            val err = data?.getStringExtra("validation_error")
            if (!err.isNullOrBlank()) {
                Toast.makeText(this, "WhatsApp: $err", Toast.LENGTH_LONG).show()
            }
        }
    }
}
