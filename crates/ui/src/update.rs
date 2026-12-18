//! The HTTP fetch layer. Lives in the UI crate because its transport is
//! `ureq` (rustls for `https`, plain TCP for `http`); the policy and the
//! version rules stay in `manyproxy_core`.

mod fetch;

pub use fetch::*;
