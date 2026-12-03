//! Compile-time embedded project MIT license and third-party open-source notices.

/// Project root `LICENSE` embedded at compile time.
pub const PROJECT_LICENSE: &str = include_str!("../../../LICENSE");

/// Full third-party copyright and license notices embedded at compile time.
pub const THIRD_PARTY_NOTICES: &str = include_str!("../../../THIRD-PARTY-NOTICES.txt");

/// Formats `LICENSE` followed by `THIRD-PARTY-NOTICES.txt` for `lp-agent licenses`.
pub fn combined_text() -> String {
    format!(
        "label-printer-platform / lp-agent — LICENSE\n\
         ================================================================================\n\n\
         {}\n\n\
         ================================================================================\n\
         THIRD-PARTY NOTICES\n\
         ================================================================================\n\n\
         {}\n",
        PROJECT_LICENSE.trim(),
        THIRD_PARTY_NOTICES.trim(),
    )
}
