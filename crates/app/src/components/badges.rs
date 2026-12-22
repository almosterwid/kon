use dioxus::prelude::*;
use neurovault_core::{ClaimVerdict, VerificationStatus};

use crate::state::UiState;

#[component]
pub fn StatusBadge(status: VerificationStatus) -> Element {
    let ui = use_context::<UiState>();
    let lang = ui.lang();
    let (cls, dot_color) = match status {
        VerificationStatus::Verified => ("nv-badge nv-badge-verified", "#10B981"),
        VerificationStatus::Disputed => ("nv-badge nv-badge-disputed", "#F59E0B"),
        VerificationStatus::Unchecked => ("nv-badge nv-badge-unchecked", "#94A3B8"),
    };
    let label = lang.status_label(status);
    rsx! {
        span { class: "{cls}",
            span { class: "nv-dot", style: "background: {dot_color};" }
            "{label}"
        }
    }
}

#[component]
pub fn VerdictBadge(verdict: ClaimVerdict) -> Element {
    let ui = use_context::<UiState>();
    let lang = ui.lang();
    let (cls, dot_color) = match verdict {
        ClaimVerdict::Supported => ("nv-badge nv-badge-verified", "#10B981"),
        ClaimVerdict::Disputed => ("nv-badge nv-badge-disputed", "#F59E0B"),
        ClaimVerdict::Unverified => ("nv-badge nv-badge-unchecked", "#94A3B8"),
    };
    let label = lang.verdict_label(verdict);
    rsx! {
        span { class: "{cls}",
            span { class: "nv-dot", style: "background: {dot_color};" }
            "{label}"
        }
    }
}
