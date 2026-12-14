//! MediaHub router engine.
//!
//! Standalone by design: this crate must never depend on any other
//! workspace crate. Only apps may compose engines together.
//!
//! Routing logic lands in a later phase; this is the workspace scaffold.
