use dioxus::prelude::*;
use neurovault_core::{BackgroundJobStatus, KnowledgeItem, ThemePreference, UserProfile};
use uuid::Uuid;

use crate::i18n::Lang;

#[derive(Clone, Debug, PartialEq)]
pub struct PendingClaimFix {
    pub item_id: Uuid,
    pub claim_text: String,
    pub rationale: String,
}

#[derive(Clone, Copy)]
pub struct UiState {
    pub theme: Signal<ThemePreference>,
    pub lang: Signal<Lang>,
    pub system_dark: Signal<bool>,
    pub reduced_motion: Signal<bool>,
    pub current_user: Signal<Option<UserProfile>>,
    pub recent_jobs: Signal<Vec<BackgroundJobStatus>>,
    pub toast: Signal<Option<(String, bool)>>, // (message, is_error)
    pub undo_deleted_item: Signal<Option<KnowledgeItem>>,
    pub command_palette_open: Signal<bool>,
    pub pending_claim_fix: Signal<Option<PendingClaimFix>>,
    pub vault_revision: Signal<u64>,
}

impl UiState {
    pub fn lang(&self) -> Lang {
        *self.lang.read()
    }

    pub fn set_lang(&mut self, next: Lang) {
        self.lang.set(next);
        crate::i18n::sync_document_lang(next);
    }

    pub fn is_dark(&self) -> bool {
        match *self.theme.read() {
            ThemePreference::Light => false,
            ThemePreference::Midnight | ThemePreference::Cyberpunk => true,
            ThemePreference::System => *self.system_dark.read(),
        }
    }

    pub fn is_cyberpunk(&self) -> bool {
        *self.theme.read() == ThemePreference::Cyberpunk
    }

    pub fn theme_attr(&self) -> &'static str {
        match *self.theme.read() {
            ThemePreference::Light => "light",
            ThemePreference::Midnight => "midnight",
            ThemePreference::Cyberpunk => "cyberpunk",
            ThemePreference::System => {
                if *self.system_dark.read() {
                    "midnight"
                } else {
                    "light"
                }
            }
        }
    }

    pub fn theme_label(&self) -> &'static str {
        self.lang().theme_label(self.theme_attr())
    }

    pub fn notify(&mut self, msg: impl Into<String>) {
        self.undo_deleted_item.set(None);
        self.toast.set(Some((msg.into(), false)));
    }

    pub fn notify_with_undo(&mut self, msg: impl Into<String>, deleted: KnowledgeItem) {
        self.undo_deleted_item.set(Some(deleted));
        self.toast.set(Some((msg.into(), false)));
    }

    pub fn notify_error(&mut self, msg: impl Into<String>) {
        self.undo_deleted_item.set(None);
        self.toast.set(Some((msg.into(), true)));
    }

    pub fn bump_vault(&mut self) {
        let next = *self.vault_revision.peek() + 1;
        self.vault_revision.set(next);
    }
}
