//! Klien Bot API Telegram: ambil daftar stiker dan file dari nama pack.
//! Token tidak pernah masuk pesan error (disensor).

use crate::{Error, Result};
use serde::Deserialize;
use std::{io::Read, time::Duration};

const API: &str = "https://api.telegram.org";
const MAX_FILE_BYTES: u64 = 5 * 1024 * 1024;

#[derive(Debug, Deserialize)]
pub struct StickerSet {
    pub name: String,
    pub title: String,
    #[serde(default)]
    pub sticker_type: String,
    pub stickers: Vec<Sticker>,
}

#[derive(Debug, Deserialize, Clone)]
pub struct PhotoSize {
    pub file_id: String,
}

#[derive(Debug, Deserialize)]
pub struct Sticker {
    pub file_id: String,
    #[serde(default)]
    pub is_animated: bool,
    #[serde(default)]
    pub is_video: bool,
    pub emoji: Option<String>,
    pub thumbnail: Option<PhotoSize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Static,
    /// `.tgs` (Lottie)
    Animated,
    /// `.webm` (VP9)
    Video,
}

impl Sticker {
    pub fn kind(&self) -> Kind {
        if self.is_animated {
            Kind::Animated
        } else if self.is_video {
            Kind::Video
        } else {
            Kind::Static
        }
    }
}

#[derive(Deserialize)]
struct Reply<T> {
    ok: bool,
    result: Option<T>,
    description: Option<String>,
}

#[derive(Deserialize)]
struct FileInfo {
    file_path: String,
}

pub struct Client {
    token: String,
    agent: ureq::Agent,
}

impl Client {
    pub fn new(token: impl Into<String>) -> Self {
        let agent = ureq::AgentBuilder::new().timeout(Duration::from_secs(30)).build();
        Self { token: token.into().trim().to_string(), agent }
    }

    pub fn from_env() -> Result<Self> {
        match std::env::var("TG_BOT_TOKEN") {
            Ok(t) if !t.trim().is_empty() => Ok(Self::new(t)),
            _ => Err(Error::Telegram("TG_BOT_TOKEN belum diisi (taruh di .env)".into())),
        }
    }

    fn scrub(&self, s: impl ToString) -> Error {
        Error::Telegram(s.to_string().replace(&self.token, "<token>"))
    }

    pub fn get_sticker_set(&self, name: &str) -> Result<StickerSet> {
        let url = format!("{API}/bot{}/getStickerSet", self.token);
        let resp = self.agent.get(&url).query("name", name).call();
        let reply: Reply<StickerSet> = match resp {
            Ok(r) => r.into_json().map_err(|e| self.scrub(e))?,
            Err(ureq::Error::Status(_, r)) => r.into_json().map_err(|e| self.scrub(e))?,
            Err(e) => return Err(self.scrub(e)),
        };
        match (reply.ok, reply.result) {
            (true, Some(set)) => Ok(set),
            _ => Err(Error::Telegram(reply.description.unwrap_or_else(|| "jawaban tidak dikenal".into()))),
        }
    }

    pub fn download(&self, file_id: &str) -> Result<Vec<u8>> {
        let url = format!("{API}/bot{}/getFile", self.token);
        let resp = self.agent.get(&url).query("file_id", file_id).call();
        let reply: Reply<FileInfo> = match resp {
            Ok(r) => r.into_json().map_err(|e| self.scrub(e))?,
            Err(ureq::Error::Status(_, r)) => r.into_json().map_err(|e| self.scrub(e))?,
            Err(e) => return Err(self.scrub(e)),
        };
        let path = match (reply.ok, reply.result) {
            (true, Some(f)) => f.file_path,
            _ => return Err(Error::Telegram(reply.description.unwrap_or_else(|| "getFile gagal".into()))),
        };
        let resp = self.agent.get(&format!("{API}/file/bot{}/{path}", self.token)).call().map_err(|e| self.scrub(e))?;
        let mut buf = Vec::new();
        resp.into_reader().take(MAX_FILE_BYTES).read_to_end(&mut buf)?;
        Ok(buf)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_set_json() {
        let j = r#"{"ok":true,"result":{"name":"a","title":"A","sticker_type":"regular",
            "stickers":[{"file_id":"x","is_animated":true,"is_video":false,"emoji":"😀"},{"file_id":"y"}]}}"#;
        let r: Reply<StickerSet> = serde_json_from(j);
        let set = r.result.unwrap();
        assert_eq!(set.stickers[0].kind(), Kind::Animated);
        assert_eq!(set.stickers[1].kind(), Kind::Static);
    }

    fn serde_json_from(j: &str) -> Reply<StickerSet> {
        ureq::serde_json::from_str(j).unwrap()
    }

    #[test]
    fn errors_never_contain_token() {
        let c = Client::new("123:SECRET");
        let e = c.scrub("GET https://api.telegram.org/bot123:SECRET/getFile failed");
        assert!(!e.to_string().contains("SECRET"));
    }
}
