//! MediaHub storage engine: SQLite-backed settings, downloads,
//! watch history, subscriptions, and search history.
//!
//! Standalone by design: this crate must never depend on any other
//! workspace crate. Only apps may compose engines together.
//!
//! All queries use runtime `sqlx::query(...)`, never compile-time
//! `sqlx::query!` macros, so builds never require a `DATABASE_URL`
//! or a `.sqlx` cache. Task 3.1 defines the schema migration and
//! record types; database access lands in later tasks.

pub mod types;
