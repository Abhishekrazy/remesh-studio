// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Abhishek Razy
// This program is free software: you can redistribute it and/or modify it under
// the terms of the GNU General Public License as published by the Free Software
// Foundation, either version 3 of the License, or (at your option) any later
// version. See LICENSE for the full text.
//! Library surface shared by the native binary and the web (wasm) shell.
//!
//! Keeping the module tree here means the same engine, UI and tests compile for
//! both targets. Platform-specific code lives behind the `native` feature.

#![cfg_attr(target_arch = "wasm32", allow(dead_code))]

pub mod agent;
pub mod app;
pub mod bake;
pub mod batch;
pub mod blender;
pub mod camera;
pub mod export;
pub mod field;
pub mod gltf;
pub mod gpu;
#[cfg(not(target_arch = "wasm32"))]
pub mod gpu_bake;
pub mod import;
pub mod llm;
pub mod math;
pub mod mesh;
pub mod remesh;
pub mod retopo;
pub mod style;
pub mod time;
pub mod usd;
pub mod uv;
pub mod zipread;

#[cfg(not(target_arch = "wasm32"))]
pub mod mcp;

#[cfg(target_arch = "wasm32")]
mod web;

#[cfg(target_arch = "wasm32")]
pub use web::WebHandle;
