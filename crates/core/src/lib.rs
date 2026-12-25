//! Core konversi stiker Telegram <-> WhatsApp. Dipakai CLI, web (WASM), dan app.

#[cfg(feature = "animated")]
pub mod animated;
pub mod convert;
pub mod link;
pub mod pack;
#[cfg(feature = "telegram")]
pub mod telegram;
pub mod tg_out;
#[cfg(feature = "animated")]
pub mod video;
pub mod wa;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("link/nama pack Telegram tidak valid: {0}")]
    BadLink(String),
    #[error("gambar tidak bisa dibaca: {0}")]
    Image(#[from] image::ImageError),
    #[error("stiker tidak muat {limit} byte walau kualitas diturunkan (hasil terkecil {got} byte)")]
    TooLarge { limit: usize, got: usize },
    #[error("animasi: {0}")]
    Animation(String),
    #[error("telegram: {0}")]
    Telegram(String),
    #[error("pack tidak valid: {0}")]
    Pack(String),
    #[error("gagal menulis zip: {0}")]
    Zip(#[from] zip::result::ZipError),
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
}

pub type Result<T> = std::result::Result<T, Error>;
