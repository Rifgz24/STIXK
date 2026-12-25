package com.rifgz.stixk

import android.app.Activity
import android.content.Intent
import android.os.Build
import android.webkit.JavascriptInterface
import androidx.core.content.FileProvider
import org.json.JSONObject
import java.io.File

/**
 * Exposed to WebView as `window.StixkAndroid`.
 * Fires WhatsApp ENABLE_STICKER_PACK intent, Android Share sheet, and background conversion service.
 */
class WhatsAppBridge(private val activity: MainActivity) {

    @JavascriptInterface
    fun consumePendingImportUrl(): String = activity.consumePendingImportUrl()

    @JavascriptInterface
    fun startBackgroundConvert(title: String, total: Int) {
        try {
            val intent = Intent(activity, ConversionForegroundService::class.java).apply {
                action = ConversionForegroundService.ACTION_START
                putExtra(ConversionForegroundService.EXTRA_TITLE, title)
                putExtra(ConversionForegroundService.EXTRA_TOTAL, total)
            }
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                activity.startForegroundService(intent)
            } else {
                activity.startService(intent)
            }
        } catch (_: Exception) {
            // Degrade gracefully if OEM restricts foreground service start.
        }
    }

    @JavascriptInterface
    fun updateBackgroundConvert(title: String, done: Int, total: Int) {
        try {
            val intent = Intent(activity, ConversionForegroundService::class.java).apply {
                action = ConversionForegroundService.ACTION_UPDATE
                putExtra(ConversionForegroundService.EXTRA_TITLE, title)
                putExtra(ConversionForegroundService.EXTRA_DONE, done)
                putExtra(ConversionForegroundService.EXTRA_TOTAL, total)
            }
            activity.startService(intent)
        } catch (_: Exception) {
        }
    }

    @JavascriptInterface
    fun stopBackgroundConvert() {
        try {
            val intent = Intent(activity, ConversionForegroundService::class.java).apply {
                action = ConversionForegroundService.ACTION_STOP
            }
            activity.startService(intent)
        } catch (_: Exception) {
        }
    }

    @JavascriptInterface
    fun addPackToWhatsApp(packId: String, packTitle: String): String {
        return try {
            val baseIntent = Intent("com.whatsapp.intent.action.ENABLE_STICKER_PACK").apply {
                putExtra("sticker_pack_id", packId)
                putExtra("sticker_pack_authority", StickerContentProvider.AUTHORITY)
                putExtra("sticker_pack_name", packTitle)
            }
            val pm = activity.packageManager
            val packages = listOf("com.whatsapp", "com.whatsapp.w4b")
            var launched = false
            for (pkg in packages) {
                val targeted = Intent(baseIntent).setPackage(pkg)
                if (targeted.resolveActivity(pm) != null) {
                    activity.runOnUiThread {
                        activity.startActivityForResult(targeted, 2001)
                    }
                    launched = true
                    break
                }
            }
            if (!launched) {
                if (baseIntent.resolveActivity(pm) != null) {
                    activity.runOnUiThread {
                        activity.startActivityForResult(baseIntent, 2001)
                    }
                    launched = true
                }
            }
            if (launched) {
                JSONObject().put("ok", true).put("message", "Membuka dialog WhatsApp untuk menambah '$packTitle'...").toString()
            } else {
                JSONObject().put("ok", false).put("error", "WhatsApp tidak terpasang di perangkat ini. Gunakan Ekspor .wastickers.").toString()
            }
        } catch (e: Exception) {
            JSONObject().put("ok", false).put("error", e.message ?: "Gagal mengirim intent ke WhatsApp").toString()
        }
    }

    @JavascriptInterface
    fun shareFile(filePath: String, mimeType: String): String {
        return try {
            val file = File(filePath)
            if (!file.isFile) {
                return JSONObject().put("ok", false).put("error", "File tidak ditemukan: $filePath").toString()
            }
            val uri = FileProvider.getUriForFile(activity, "com.rifgz.stixk.fileprovider", file)
            val intent = Intent(Intent.ACTION_SEND).apply {
                type = mimeType
                putExtra(Intent.EXTRA_STREAM, uri)
                addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            }
            activity.runOnUiThread {
                activity.startActivity(Intent.createChooser(intent, "Simpan atau kirim file stiker"))
            }
            JSONObject().put("ok", true).put("message", "Menu bagikan dibuka untuk ${file.name}").toString()
        } catch (e: Exception) {
            JSONObject().put("ok", false).put("error", e.message ?: "Gagal membagikan file").toString()
        }
    }
}
