//! Batas format stiker WhatsApp.

pub const SIZE: u32 = 512;
pub const TRAY_SIZE: u32 = 96;
// Dipatok desimal (bukan 100*1024) supaya aman dari pembulatan di sisi app impor.
pub const MAX_STATIC_BYTES: usize = 100_000;
pub const MAX_ANIMATED_BYTES: usize = 500_000;
pub const MAX_TRAY_BYTES: usize = 50 * 1024;
pub const MIN_PER_PACK: usize = 3;
pub const MAX_PER_PACK: usize = 30;

/// True kalau WebP punya flag animasi (chunk VP8X, bit 1 dari flags).
pub fn is_animated_webp(b: &[u8]) -> bool {
    b.len() > 20 && &b[0..4] == b"RIFF" && &b[8..12] == b"WEBP" && &b[12..16] == b"VP8X" && b[20] & 0x02 != 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn animated_flag() {
        let mut h = b"RIFF\0\0\0\0WEBPVP8X\x0a\0\0\0\x02".to_vec();
        assert!(is_animated_webp(&h));
        h[20] = 0;
        assert!(!is_animated_webp(&h));
        assert!(!is_animated_webp(b"nope"));
    }
}
