//! Ambil nama pack dari link sticker Telegram.

use crate::{Error, Result};

/// Terima `https://t.me/addstickers/NAMA`, `tg://addstickers?set=NAMA`, atau `NAMA` polos.
pub fn parse_pack_name(input: &str) -> Result<String> {
    let s = input.trim();
    let name = if let Some(i) = s.find("set=") {
        s[i + 4..].split(['&', '#']).next().unwrap_or("")
    } else if let Some(i) = s.find("addstickers/") {
        s[i + 12..].split(['?', '#', '/']).next().unwrap_or("")
    } else {
        s
    };
    let ok = (1..=64).contains(&name.len()) && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    if ok {
        Ok(name.to_string())
    } else {
        Err(Error::BadLink(input.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_known_forms() {
        for s in [
            "https://t.me/addstickers/Animals",
            "http://telegram.me/addstickers/Animals/",
            "t.me/addstickers/Animals?foo=1",
            "tg://addstickers?set=Animals",
            "  Animals ",
        ] {
            assert_eq!(parse_pack_name(s).unwrap(), "Animals", "{s}");
        }
    }

    #[test]
    fn rejects_garbage() {
        for s in ["", "https://example.com/x y", "a b", "../etc/passwd", "tg://addstickers?set="] {
            assert!(parse_pack_name(s).is_err(), "{s}");
        }
    }
}
