//! The web app: the CLI's render, in the browser.
//!
//! `app.js` drives it through wasm-bindgen (docs/web.md).
#![cfg(target_family = "wasm")]
#![recursion_limit = "256"]

use anyhow::Context;
use wasm_bindgen::prelude::*;

#[wasm_bindgen(start)]
fn start() {
    // Panics reach the browser console instead of a bare "unreachable".
    std::panic::set_hook(Box::new(|info| {
        web_sys::console::error_1(&info.to_string().into())
    }));
}

/// Renders a stats JSON document as the Markdown report.
///
/// Seam for the html renderer: once `commands::render::html` is merged, call
/// it here and let app.js show the result in a sandboxed iframe.
#[wasm_bindgen]
pub fn render_report(stats_json: &str) -> Result<String, JsError> {
    let stats: my::stats::Stats = serde_json::from_str(stats_json)
        .context("Not a stats file")
        .map_err(js_err)?;
    my::commands::render::md::render(&stats).map_err(js_err)
}

fn js_err(e: anyhow::Error) -> JsError {
    JsError::new(&format!("{e:#}"))
}
