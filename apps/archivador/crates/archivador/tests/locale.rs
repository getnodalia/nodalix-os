// SPDX-License-Identifier: GPL-3.0-or-later
//! Dates and sizes are written as the person writes them. A process of its own: the locale is
//! global, so it cannot be changed beside other tests.

#[path = "../src/locale.rs"]
mod locale;

#[test]
fn months_and_decimals_follow_the_locale() {
    std::env::set_var("LC_ALL", "es_ES.UTF-8");
    let december = glib::DateTime::from_utc(2026, 12, 8, 0, 0, 0.0).unwrap();
    // Without the Spanish locale on the machine there is nothing to compare with.
    if !locale::use_the_persons() {
        eprintln!("skipped: es_ES.UTF-8 is not installed");
        return;
    }
    let month = december.format("%b").unwrap();
    assert_eq!(month.as_str(), "dic");
    assert!(glib::format_size(12_500_000).starts_with("12,5"));
}
