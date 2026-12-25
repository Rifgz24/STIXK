package com.rifgz.stixk

import android.app.Activity
import android.content.Intent
import android.webkit.WebView
import android.widget.Toast

class MainActivity : TauriActivity() {
    override fun onWebViewCreate(webView: WebView) {
        super.onWebViewCreate(webView)
        webView.addJavascriptInterface(WhatsAppBridge(this), "StixkAndroid")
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
