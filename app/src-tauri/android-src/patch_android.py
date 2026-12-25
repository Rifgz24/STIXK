#!/usr/bin/env python3
"""Overlay STIXK Kotlin WhatsApp StickerContentProvider and Manifest entries into Tauri's gen/android."""
import pathlib
import shutil
import xml.etree.ElementTree as ET

ROOT = pathlib.Path(__file__).resolve().parent.parent
SRC_KT = ROOT / "android-src"
ANDROID_MAIN = ROOT / "gen" / "android" / "app" / "src" / "main"
PKG_DIR = ANDROID_MAIN / "java" / "com" / "rifgz" / "stixk"
XML_DIR = ANDROID_MAIN / "res" / "xml"
MANIFEST = ANDROID_MAIN / "AndroidManifest.xml"

PKG_DIR.mkdir(parents=True, exist_ok=True)
XML_DIR.mkdir(parents=True, exist_ok=True)

for kt in ("MainActivity.kt", "StickerContentProvider.kt", "WhatsAppBridge.kt"):
    shutil.copy2(SRC_KT / kt, PKG_DIR / kt)

(XML_DIR / "stixk_file_paths.xml").write_text(
    """<?xml version="1.0" encoding="utf-8"?>
<paths>
    <files-path name="stixk_exports" path="exports/" />
    <files-path name="stixk_packs" path="packs/" />
</paths>
""",
    encoding="utf-8",
)

ANDROID_NS = "http://schemas.android.com/apk/res/android"
ET.register_namespace("android", ANDROID_NS)
tree = ET.parse(MANIFEST)
root = tree.getroot()

# Ensure <queries> for WhatsApp and WhatsApp Business (Android 11+)
queries = root.find("queries")
if queries is None:
    queries = ET.SubElement(root, "queries")
existing_pkgs = {p.attrib.get(f"{{{ANDROID_NS}}}name") for p in queries.findall("package")}
for pkg in ("com.whatsapp", "com.whatsapp.w4b"):
    if pkg not in existing_pkgs:
        ET.SubElement(queries, "package", {f"{{{ANDROID_NS}}}name": pkg})

app = root.find("application")
assert app is not None, "<application> missing in AndroidManifest.xml"

existing_providers = {p.attrib.get(f"{{{ANDROID_NS}}}authorities") for p in app.findall("provider")}

if "com.rifgz.stixk.stickercontentprovider" not in existing_providers:
    ET.SubElement(
        app,
        "provider",
        {
            f"{{{ANDROID_NS}}}name": ".StickerContentProvider",
            f"{{{ANDROID_NS}}}authorities": "com.rifgz.stixk.stickercontentprovider",
            f"{{{ANDROID_NS}}}enabled": "true",
            f"{{{ANDROID_NS}}}exported": "true",
            f"{{{ANDROID_NS}}}readPermission": "com.whatsapp.sticker.READ",
        },
    )

if "com.rifgz.stixk.fileprovider" not in existing_providers:
    fp = ET.SubElement(
        app,
        "provider",
        {
            f"{{{ANDROID_NS}}}name": "androidx.core.content.FileProvider",
            f"{{{ANDROID_NS}}}authorities": "com.rifgz.stixk.fileprovider",
            f"{{{ANDROID_NS}}}exported": "false",
            f"{{{ANDROID_NS}}}grantUriPermissions": "true",
        },
    )
    ET.SubElement(
        fp,
        "meta-data",
        {
            f"{{{ANDROID_NS}}}name": "android.support.FILE_PROVIDER_PATHS",
            f"{{{ANDROID_NS}}}resource": "@xml/stixk_file_paths",
        },
    )

tree.write(MANIFEST, encoding="utf-8", xml_declaration=True)
print("Patched AndroidManifest.xml and copied Kotlin sources successfully.")
