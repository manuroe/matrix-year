// Library exports for testing
#![recursion_limit = "256"]

// The web app (web/) builds the modules without a cfg for wasm.
#[cfg(not(target_family = "wasm"))]
pub mod account_selector;
pub mod commands;
#[cfg(not(target_family = "wasm"))]
pub mod logging;
pub mod sdk;
#[cfg(not(target_family = "wasm"))]
pub mod secrets;
pub mod stats;
pub mod timefmt;
pub mod window;
