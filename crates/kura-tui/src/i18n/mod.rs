mod board;
mod chrome;
mod enums;
mod inbox;
mod modals;
mod notifications;
mod timeline;
mod toasts;
mod tree;
mod usage;

pub use modals::HelpSection;

use kura_core::Language;

/// Typed UI string localizer backed by `kura_core::Language`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Text {
    pub(super) lang: Language,
}

impl Text {
    pub const fn new(lang: Language) -> Self {
        Self { lang }
    }

    #[inline]
    pub(super) const fn pick(self, en: &'static str, ja: &'static str) -> &'static str {
        match self.lang {
            Language::En => en,
            Language::Ja => ja,
        }
    }
}
