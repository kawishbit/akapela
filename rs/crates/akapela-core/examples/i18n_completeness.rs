//! How complete each Language other than English is: the keys it has yet to
//! translate, and the keys it still carries that English no longer has. It
//! reports and never fails: a Language that lags behind still works, in
//! English where it has gaps.
//!
//! cargo i18n-completeness

use akapela_core::i18n::{Language, completeness};

fn main() {
    for language in Language::ALL.into_iter().filter(|language| *language != Language::En) {
        println!("{}", completeness(language).report(language));
    }
}
