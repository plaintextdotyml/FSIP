//! # fsip-profiles
//!
//! Country profiles in the `country@1` format (change 2027-01-I, appendix B4): one file per
//! country or group (`EU`), signed by the client's publisher and shipped with the
//! client. Store servers do not distribute profiles.
//!
//! **Not legal advice.** Profiles are an offer to store operators: displays
//! (age ratings, operator details, prices, privacy links) are always shown by the client;
//! blocks and mandatory flows only apply if the store declares the profile in
//! `legal.profiles` or the device policy requires it.
//!
//! * [`bundled`]: the bundled, verified profiles (signature, hash, schema).
//! * [`ProfileSet::resolve`]: a country's profile with inheritance (`inherits`).
//! * [`Profile`]: button texts, withdrawal, cancellation, price type, rules, questions.
#![forbid(unsafe_code)]
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

mod bundle;
mod model;
mod validate;

pub use bundle::{
    FILES, INDEX, INDEX_PAYLOAD_TYPE, Index, IndexEntry, OFFICIAL_HOSTS, PUBLISHER_KEYS,
    ProfileError, ProfileSet, bundled, sign_dir,
};
pub use model::{
    FunctionLabels, HighRisk, Hint, Label, LicenseDisclosure, Profile, Question, RequiredField,
    Rule, SourceInfo, TaxIdSpec, Withdrawal, conditions_hold, field_present, merge, tax_id_matches,
};
pub use validate::{hint_sentence_problems, is_profile_code, validate_profile};

/// Notice every UI makes accessible when profiles are applied (4.1 item 6).
pub const NOT_LEGAL_ADVICE: &str = "Not legal advice";
