use sha2::{Digest, Sha256};

pub struct PrivacyFilter {
    blocklist: Vec<String>,
    paused: bool,
    salt: String,
}

impl PrivacyFilter {
    pub fn new(blocklist: Vec<String>, salt: String) -> Self {
        Self {
            blocklist,
            paused: false,
            salt,
        }
    }

    pub fn set_paused(&mut self, paused: bool) {
        self.paused = paused;
    }

    pub fn is_paused(&self) -> bool {
        self.paused
    }

    pub fn update_blocklist(&mut self, patterns: Vec<String>) {
        self.blocklist = patterns;
    }

    /// Fails closed: if the active window can't be identified we can't check
    /// it against the blocklist, so nothing is captured.
    pub fn should_capture(&self, window_title: Option<&str>) -> bool {
        if self.paused {
            return false;
        }
        let Some(title) = window_title else {
            return false;
        };
        let lower = title.to_lowercase();
        !self
            .blocklist
            .iter()
            .any(|p| lower.contains(&p.to_lowercase()))
    }

    /// Salted SHA-256 of the window title, hex-encoded and truncated to 16
    /// chars. The per-install salt keeps hashes of common titles from being
    /// reversed with a precomputed table.
    pub fn hash_title(&self, title: &str) -> String {
        let mut hasher = Sha256::new();
        hasher.update(self.salt.as_bytes());
        hasher.update(title.as_bytes());
        hasher.finalize()[..8]
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn filter() -> PrivacyFilter {
        PrivacyFilter::new(vec!["1Password".into(), "password".into()], "salt-a".into())
    }

    #[test]
    fn unknown_window_is_not_captured() {
        assert!(!filter().should_capture(None));
    }

    #[test]
    fn ordinary_window_is_captured() {
        assert!(filter().should_capture(Some("notes.md - Visual Studio Code")));
    }

    #[test]
    fn blocklist_match_is_case_insensitive() {
        let f = filter();
        assert!(!f.should_capture(Some("1PASSWORD — Vault")));
        assert!(!f.should_capture(Some("Change your Password | Example")));
    }

    #[test]
    fn paused_captures_nothing() {
        let mut f = filter();
        f.set_paused(true);
        assert!(f.is_paused());
        assert!(!f.should_capture(Some("notes.md")));
        f.set_paused(false);
        assert!(f.should_capture(Some("notes.md")));
    }

    #[test]
    fn update_blocklist_takes_effect() {
        let mut f = filter();
        assert!(f.should_capture(Some("Incognito window")));
        f.update_blocklist(vec!["incognito".into()]);
        assert!(!f.should_capture(Some("Incognito window")));
    }

    #[test]
    fn hash_is_16_hex_chars_and_deterministic() {
        let f = filter();
        let h = f.hash_title("notes.md");
        assert_eq!(h.len(), 16);
        assert!(h.chars().all(|c| c.is_ascii_hexdigit()));
        assert_eq!(h, f.hash_title("notes.md"));
        assert_ne!(h, f.hash_title("other.md"));
    }

    #[test]
    fn hash_depends_on_salt() {
        let a = PrivacyFilter::new(vec![], "salt-a".into());
        let b = PrivacyFilter::new(vec![], "salt-b".into());
        assert_ne!(a.hash_title("notes.md"), b.hash_title("notes.md"));
    }

    #[test]
    fn hash_matches_salted_sha256() {
        // sha256("salt-a" || "notes.md"), first 8 bytes.
        let expected: String = Sha256::digest(b"salt-anotes.md")[..8]
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        assert_eq!(filter().hash_title("notes.md"), expected);
    }
}
