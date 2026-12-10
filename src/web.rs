// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Abhishek Razy
// This program is free software: you can redistribute it and/or modify it under
// the terms of the GNU General Public License as published by the Free Software
// Foundation, either version 3 of the License, or (at your option) any later
// version. See LICENSE for the full text.
//! wasm-bindgen entry point for the browser build.
//!
//! Trunk loads `index.html`, which creates a `<canvas>` and calls
//! `WebHandle::start(canvas)`. The GPU viewport uses wgpu's WebGPU backend
//! (with a WebGL2 fallback in eframe).

use eframe::{WebOptions, WebRunner};
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
pub struct WebHandle {
    runner: WebRunner,
}

#[wasm_bindgen]
impl WebHandle {
    #[wasm_bindgen(constructor)]
    pub fn new() -> Self {
        Self {
            runner: WebRunner::new(),
        }
    }

    /// Start the app on a canvas element. Resolves once the app has terminated.
    #[wasm_bindgen]
    pub async fn start(&self, canvas: web_sys::HtmlCanvasElement) -> Result<(), JsValue> {
        self.runner
            .start(
                canvas,
                WebOptions::default(),
                Box::new(|cc| Ok(Box::new(crate::app::RemeshApp::new(cc)))),
            )
            .await
    }
}

impl Default for WebHandle {
    fn default() -> Self {
        Self::new()
    }
}
