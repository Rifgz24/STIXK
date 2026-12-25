package com.rifgz.stixk

import android.content.ContentProvider
import android.content.ContentValues
import android.content.UriMatcher
import android.content.res.AssetFileDescriptor
import android.database.Cursor
import android.database.MatrixCursor
import android.net.Uri
import android.os.ParcelFileDescriptor
import org.json.JSONObject
import java.io.File
import java.io.FileNotFoundException

/**
 * Official WhatsApp Android Sticker ContentProvider for STIXK.
 * Serves converted packs stored in `context.filesDir/packs/<packId>/`.
 */
class StickerContentProvider : ContentProvider() {

    companion object {
        const val AUTHORITY = "com.rifgz.stixk.stickercontentprovider"
        private const val METADATA_CODE = 1
        private const val METADATA_ITEM_CODE = 2
        private const val STICKERS_CODE = 3
        private const val STICKERS_ASSET_CODE = 4

        private val MATCHER = UriMatcher(UriMatcher.NO_MATCH).apply {
            addURI(AUTHORITY, "metadata", METADATA_CODE)
            addURI(AUTHORITY, "metadata/*", METADATA_ITEM_CODE)
            addURI(AUTHORITY, "stickers/*", STICKERS_CODE)
            addURI(AUTHORITY, "stickers_asset/*/*", STICKERS_ASSET_CODE)
        }

        private val METADATA_COLUMNS = arrayOf(
            "sticker_pack_identifier",
            "sticker_pack_name",
            "sticker_pack_publisher",
            "sticker_pack_icon",
            "android_play_store_link",
            "ios_app_download_link",
            "sticker_pack_publisher_email",
            "sticker_pack_publisher_website",
            "sticker_pack_privacy_policy_website",
            "sticker_pack_license_agreement_website",
            "image_data_version",
            "whatsapp_will_not_cache_stickers",
            "animated_sticker_pack"
        )

        private val STICKER_COLUMNS = arrayOf(
            "sticker_file_name",
            "sticker_emoji"
        )

        private val SAFE_ID = Regex("^[A-Za-z0-9_-]{1,64}$")
        private val SAFE_FILE = Regex("^[A-Za-z0-9_.-]{1,64}$")
    }

    override fun onCreate(): Boolean = true

    private fun candidateRoots(): List<File> {
        val ctx = context ?: throw IllegalStateException("Context missing")
        val list = mutableListOf(File(ctx.filesDir, "packs"))
        if (android.os.Build.VERSION.SDK_INT >= android.os.Build.VERSION_CODES.N) {
            list.add(File(File(ctx.dataDir, ctx.packageName), "packs"))
        }
        return list
    }

    private fun findPackDir(id: String): File? {
        for (root in candidateRoots()) {
            val d = File(root, id)
            if (File(d, "meta.json").isFile) return d
        }
        return null
    }

    private fun readMeta(packDir: File): JSONObject? {
        val file = File(packDir, "meta.json")
        if (!file.isFile) return null
        return try {
            JSONObject(file.readText())
        } catch (_: Exception) {
            null
        }
    }

    private fun appendPackRow(cursor: MatrixCursor, meta: JSONObject) {
        val animated = if (meta.optBoolean("animated_sticker_pack", false)) 1 else 0
        cursor.newRow()
            .add(meta.optString("identifier"))
            .add(meta.optString("name"))
            .add(meta.optString("publisher", "STIXK"))
            .add(meta.optString("tray_image_file", "tray.png"))
            .add("")
            .add("")
            .add("")
            .add("")
            .add("")
            .add("")
            .add(meta.optString("image_data_version", "1"))
            .add(0)
            .add(animated)
    }

    override fun query(
        uri: Uri,
        projection: Array<out String>?,
        selection: String?,
        selectionArgs: Array<out String>?,
        sortOrder: String?
    ): Cursor? {
        return when (MATCHER.match(uri)) {
            METADATA_CODE -> {
                val cursor = MatrixCursor(METADATA_COLUMNS)
                val seen = mutableSetOf<String>()
                for (root in candidateRoots()) {
                    root.listFiles()?.filter { it.isDirectory }?.forEach { dir ->
                        readMeta(dir)?.let { meta ->
                            val id = meta.optString("identifier")
                            if (id.isNotEmpty() && seen.add(id)) {
                                appendPackRow(cursor, meta)
                            }
                        }
                    }
                }
                cursor
            }
            METADATA_ITEM_CODE -> {
                val id = uri.lastPathSegment ?: return null
                if (!SAFE_ID.matches(id)) return null
                val cursor = MatrixCursor(METADATA_COLUMNS)
                findPackDir(id)?.let { readMeta(it) }?.let { appendPackRow(cursor, it) }
                cursor
            }
            STICKERS_CODE -> {
                val id = uri.lastPathSegment ?: return null
                if (!SAFE_ID.matches(id)) return null
                val meta = findPackDir(id)?.let { readMeta(it) } ?: return MatrixCursor(STICKER_COLUMNS)
                val cursor = MatrixCursor(STICKER_COLUMNS)
                val arr = meta.optJSONArray("stickers") ?: return cursor
                for (i in 0 until arr.length()) {
                    val st = arr.getJSONObject(i)
                    val fileName = st.optString("image_file")
                    val emojisArr = st.optJSONArray("emojis")
                    val emojis = mutableListOf<String>()
                    if (emojisArr != null) {
                        for (j in 0 until emojisArr.length()) {
                            emojis.add(emojisArr.getString(j))
                        }
                    }
                    cursor.newRow().add(fileName).add(emojis.joinToString(","))
                }
                cursor
            }
            else -> throw IllegalArgumentException("Unknown URI: $uri")
        }
    }

    override fun openAssetFile(uri: Uri, mode: String): AssetFileDescriptor? {
        if (MATCHER.match(uri) != STICKERS_ASSET_CODE) {
            throw FileNotFoundException("Unsupported asset URI: $uri")
        }
        val segs = uri.pathSegments
        if (segs.size < 3) throw FileNotFoundException("Invalid path: $uri")
        val id = segs[segs.size - 2]
        val fileName = segs[segs.size - 1]
        if (!SAFE_ID.matches(id) || !SAFE_FILE.matches(fileName) || fileName.contains("..")) {
            throw SecurityException("Invalid sticker asset path")
        }
        val packDir = findPackDir(id) ?: throw FileNotFoundException("Pack not found: $id")
        val file = File(packDir, fileName)
        if (!file.isFile) throw FileNotFoundException("Asset not found: $id/$fileName")
        val pfd = ParcelFileDescriptor.open(file, ParcelFileDescriptor.MODE_READ_ONLY)
        return AssetFileDescriptor(pfd, 0, file.length())
    }

    override fun getType(uri: Uri): String = when (MATCHER.match(uri)) {
        METADATA_CODE -> "vnd.android.cursor.dir/vnd.$AUTHORITY.metadata"
        METADATA_ITEM_CODE -> "vnd.android.cursor.item/vnd.$AUTHORITY.metadata"
        STICKERS_CODE -> "vnd.android.cursor.dir/vnd.$AUTHORITY.stickers"
        STICKERS_ASSET_CODE -> {
            if (uri.lastPathSegment?.endsWith(".png", ignoreCase = true) == true) "image/png" else "image/webp"
        }
        else -> throw IllegalArgumentException("Unknown URI: $uri")
    }

    override fun insert(uri: Uri, values: ContentValues?): Uri? = throw UnsupportedOperationException()
    override fun delete(uri: Uri, selection: String?, selectionArgs: Array<out String>?): Int = throw UnsupportedOperationException()
    override fun update(uri: Uri, values: ContentValues?, selection: String?, selectionArgs: Array<out String>?): Int = throw UnsupportedOperationException()
}
