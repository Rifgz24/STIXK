package com.rifgz.stixk

import android.webkit.WebView

class MainActivity : TauriActivity() {
    override fun onWebViewCreate(webView: WebView) {
        super.onWebViewCreate(webView)
        webView.addJavascriptInterface(WhatsAppBridge(this), "StixkAndroid")
    }
}
