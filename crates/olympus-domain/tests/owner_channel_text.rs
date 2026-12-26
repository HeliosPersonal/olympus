//! Message catalogue of the owner channel (owner-channel T2, AC-02).

use olympus_domain::owner_channel::{Locale, Msg, render};

#[test]
fn catalog_has_both_locales() {
    let catalog = [
        Msg::BindingRequested,
        Msg::CodeInvalid,
        Msg::PendingConfirmation,
        Msg::Unlinked,
        Msg::AlreadyBound,
        Msg::UnknownCommand,
    ];
    for (index, msg) in catalog.iter().enumerate() {
        let en = render(msg, Locale::En);
        let uk = render(msg, Locale::Uk);
        assert!(!en.trim().is_empty(), "message {index}: En is empty");
        assert!(!uk.trim().is_empty(), "message {index}: Uk is empty");
        assert_ne!(en, uk, "message {index}: the locales do not differ");
    }
}
