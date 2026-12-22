use neurovault_core::{ClaimVerdict, NodeKind, ReviewDecision, VerificationStatus};

/// Supported UI languages for Kon.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Lang {
    #[default]
    En,
    My,
}

impl Lang {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::En => "en",
            Self::My => "my",
        }
    }

    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    pub fn from_str_lossy(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "my" | "my-mm" | "mm" | "burmese" | "myanmar" => Self::My,
            _ => Self::En,
        }
    }

    pub fn toggle(self) -> Self {
        match self {
            Self::En => Self::My,
            Self::My => Self::En,
        }
    }

    pub fn is_my(self) -> bool {
        matches!(self, Self::My)
    }

    /// Pick the English or Burmese (Myanmar Unicode) copy for the active language.
    #[inline]
    pub fn t(self, en: &'static str, my: &'static str) -> &'static str {
        match self {
            Self::En => en,
            Self::My => my,
        }
    }

    pub fn theme_label(self, theme_attr: &str) -> &'static str {
        match (self, theme_attr) {
            (Self::En, "cyberpunk") => "Cyberpunk",
            (Self::My, "cyberpunk") => "ဆိုက်ဘာ",
            (Self::En, "light") => "Light",
            (Self::My, "light") => "အလင်း",
            (Self::En, _) => "Midnight",
            (Self::My, _) => "ညအမှောင်",
        }
    }

    pub fn status_label(self, status: VerificationStatus) -> &'static str {
        match (self, status) {
            (Self::En, VerificationStatus::Verified) => "Verified",
            (Self::My, VerificationStatus::Verified) => "အတည်ပြုပြီး",
            (Self::En, VerificationStatus::Disputed) => "Disputed",
            (Self::My, VerificationStatus::Disputed) => "ကွဲလွဲချက်ရှိ",
            (Self::En, VerificationStatus::Unchecked) => "Unchecked",
            (Self::My, VerificationStatus::Unchecked) => "မစစ်ဆေးရသေး",
        }
    }

    pub fn verdict_label(self, verdict: ClaimVerdict) -> &'static str {
        match (self, verdict) {
            (Self::En, ClaimVerdict::Supported) => "Supported",
            (Self::My, ClaimVerdict::Supported) => "ထောက်ခံမှုရှိ",
            (Self::En, ClaimVerdict::Disputed) => "Disputed",
            (Self::My, ClaimVerdict::Disputed) => "ကွဲလွဲချက်ရှိ",
            (Self::En, ClaimVerdict::Unverified) => "Unverified",
            (Self::My, ClaimVerdict::Unverified) => "အတည်မပြုနိုင်သေး",
        }
    }

    pub fn node_kind_label(self, kind: NodeKind) -> &'static str {
        match (self, kind) {
            (Self::En, NodeKind::Note) => "Note",
            (Self::My, NodeKind::Note) => "မှတ်စု",
            (Self::En, NodeKind::Concept) => "Concept",
            (Self::My, NodeKind::Concept) => "အယူအဆ",
            (Self::En, NodeKind::Source) => "Source",
            (Self::My, NodeKind::Source) => "ရင်းမြစ်",
        }
    }

    pub fn review_decision_label(self, decision: ReviewDecision) -> &'static str {
        match (self, decision) {
            (Self::En, ReviewDecision::Pending) => "Pending",
            (Self::My, ReviewDecision::Pending) => "စောင့်ဆိုင်းဆဲ",
            (Self::En, ReviewDecision::Accepted) => "Accepted",
            (Self::My, ReviewDecision::Accepted) => "လက်ခံပြီး",
            (Self::En, ReviewDecision::Edited) => "Edited",
            (Self::My, ReviewDecision::Edited) => "ပြင်ဆင်ပြီး",
            (Self::En, ReviewDecision::Rejected) => "Rejected",
            (Self::My, ReviewDecision::Rejected) => "ပယ်ချပြီး",
        }
    }
}

#[cfg(target_arch = "wasm32")]
pub fn sync_document_lang(lang: Lang) {
    if let Some(win) = web_sys::window() {
        if let Some(doc) = win.document() {
            if let Some(root) = doc.document_element() {
                let _ = root.set_attribute("lang", lang.as_str());
            }
        }
        if let Ok(Some(storage)) = win.local_storage() {
            let _ = storage.set_item("nv_lang", lang.as_str());
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub fn sync_document_lang(_lang: Lang) {}

#[cfg(test)]
mod tests {
    use super::Lang;

    #[test]
    fn lang_roundtrip_and_toggle() {
        assert_eq!(Lang::from_str_lossy("my"), Lang::My);
        assert_eq!(Lang::from_str_lossy("my-MM"), Lang::My);
        assert_eq!(Lang::from_str_lossy("burmese"), Lang::My);
        assert_eq!(Lang::from_str_lossy("en"), Lang::En);
        assert_eq!(Lang::from_str_lossy("unknown"), Lang::En);
        assert_eq!(Lang::En.toggle(), Lang::My);
        assert_eq!(Lang::My.toggle(), Lang::En);
        assert_eq!(Lang::My.t("Home", "ပင်မ"), "ပင်မ");
        assert_eq!(Lang::En.t("Home", "ပင်မ"), "Home");
    }
}
