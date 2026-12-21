//! Cloud sync logic for Halo: everything that can be decided without a
//! network. The app does the HTTP and keeps tokens in the Keychain.

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

pub mod auth;
pub mod encode;
pub mod google;
