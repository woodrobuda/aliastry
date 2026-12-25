// Copyright 2026 Roy Woods
// Research and non-clinical use only. Synthetic data only.
#![forbid(unsafe_code)]

pub mod ai;
pub mod broker;
pub mod error;
pub mod html;
pub mod httpapi;
pub mod pages;
pub mod ssn;
pub mod util;
pub mod webui;

pub use broker::{migrate_legacy, IdentityBroker, Principal, REVIEW_STATES, ROLES, WEIGHTS};
pub use error::BrokerError;
pub use util::Clock;
