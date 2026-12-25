//! Paket `.wastickers` (zip yang dibuka app Sticker Maker lalu "Add to WhatsApp").
//! Isi: `title.txt`, `author.txt`, `tray.png`, dan `1.webp`, `2.webp`, dst.

use crate::{wa, Error, Result};
use std::io::{Cursor, Write};
use zip::{write::SimpleFileOptions, CompressionMethod, ZipWriter};

pub struct Pack {
    pub title: String,
    pub author: String,
    pub tray_png: Vec<u8>,
    pub stickers: Vec<Vec<u8>>,
}

impl Pack {
    /// Aturan WA: 3-30 stiker, semuanya statis atau semuanya animasi, batas ukuran per jenis.
    pub fn validate(&self) -> Result<()> {
        let bad = |m: String| Err(Error::Pack(m));
        if self.title.trim().is_empty() || self.author.trim().is_empty() {
            return bad("judul dan author wajib diisi".into());
        }
        let n = self.stickers.len();
        if !(wa::MIN_PER_PACK..=wa::MAX_PER_PACK).contains(&n) {
            return bad(format!("jumlah stiker {n}, harus {}-{}", wa::MIN_PER_PACK, wa::MAX_PER_PACK));
        }
        let animated = wa::is_animated_webp(&self.stickers[0]);
        for (i, s) in self.stickers.iter().enumerate() {
            if wa::is_animated_webp(s) != animated {
                return bad("stiker statis dan animasi tidak boleh dicampur".into());
            }
            let limit = if animated { wa::MAX_ANIMATED_BYTES } else { wa::MAX_STATIC_BYTES };
            if s.len() > limit {
                return bad(format!("stiker #{} {} byte, batas {limit}", i + 1, s.len()));
            }
        }
        if self.tray_png.len() > wa::MAX_TRAY_BYTES {
            return bad("tray icon lebih dari 50 KB".into());
        }
        Ok(())
    }

    pub fn to_wastickers(&self) -> Result<Vec<u8>> {
        self.validate()?;
        let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        let mut put = |name: &str, data: &[u8]| -> Result<()> {
            zip.start_file(name, opts)?;
            zip.write_all(data)?;
            Ok(())
        };
        put("title.txt", self.title.as_bytes())?;
        put("author.txt", self.author.as_bytes())?;
        put("tray.png", &self.tray_png)?;
        for (i, s) in self.stickers.iter().enumerate() {
            put(&format!("{}.webp", i + 1), s)?;
        }
        Ok(zip.finish()?.into_inner())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    fn pack(n: usize) -> Pack {
        Pack { title: "T".into(), author: "A".into(), tray_png: vec![1], stickers: vec![b"RIFFxxxxWEBPVP8 ".to_vec(); n] }
    }

    #[test]
    fn rejects_bad_counts() {
        assert!(pack(2).to_wastickers().is_err());
        assert!(pack(31).to_wastickers().is_err());
    }

    #[test]
    fn rejects_mixed_kinds() {
        let mut p = pack(3);
        p.stickers[1] = b"RIFF\0\0\0\0WEBPVP8X\x0a\0\0\0\x02".to_vec();
        assert!(p.validate().is_err());
    }

    #[test]
    fn writes_expected_entries() {
        let bytes = pack(3).to_wastickers().unwrap();
        let mut z = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
        let names: Vec<_> = z.file_names().map(String::from).collect();
        for n in ["title.txt", "author.txt", "tray.png", "1.webp", "2.webp", "3.webp"] {
            assert!(names.contains(&n.to_string()), "{n}");
        }
        let mut t = String::new();
        z.by_name("title.txt").unwrap().read_to_string(&mut t).unwrap();
        assert_eq!(t, "T");
    }
}
