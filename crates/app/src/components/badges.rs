use dioxus::prelude::*;
use neurovault_core::{ClaimVerdict, VerificationStatus};

#[component]
pub fn StatusBadge(status: VerificationStatus) -> Element {
    let (cls, dot_color, label) = match status {
        VerificationStatus::Verified => ("nv-badge nv-badge-verified", "#10B981", "Verified"),
        VerificationStatus::Disputed => ("nv-badge nv-badge-disputed", "#F59E0B", "Disputed"),
        VerificationStatus::Unchecked => ("nv-badge nv-badge-unchecked", "#94A3B8", "Unchecked"),
    };
    rsx! {
        span { class: "{cls}",
            span { class: "nv-dot", style: "background: {dot_color};" }
            "{label}"
        }
    }
}

#[component]
pub fn VerdictBadge(verdict: ClaimVerdict) -> Element {
    let (cls, dot_color, label) = match verdict {
        ClaimVerdict::Supported => ("nv-badge nv-badge-verified", "#10B981", "Supported"),
        ClaimVerdict::Disputed => ("nv-badge nv-badge-disputed", "#F59E0B", "Disputed"),
        ClaimVerdict::Unverified => ("nv-badge nv-badge-unchecked", "#94A3B8", "Unverified"),
    };
    rsx! {
        span { class: "{cls}",
            span { class: "nv-dot", style: "background: {dot_color};" }
            "{label}"
        }
    }
}
