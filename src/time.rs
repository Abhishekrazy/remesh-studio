// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Abhishek Razy
// This program is free software: you can redistribute it and/or modify it under
// the terms of the GNU General Public License as published by the Free Software
// Foundation, either version 3 of the License, or (at your option) any later
// version. See LICENSE for the full text.
//! Monotonic timing that works on both native and wasm.
//!
//! `std::time::Instant::now()` panics on `wasm32-unknown-unknown`, so engine
//! code must use this wrapper instead.

#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone, Copy, Debug)]
pub struct Timer(std::time::Instant);

#[cfg(not(target_arch = "wasm32"))]
impl Timer {
    pub fn now() -> Timer {
        Timer(std::time::Instant::now())
    }

    pub fn seconds(&self) -> f32 {
        self.0.elapsed().as_secs_f32()
    }
}

#[cfg(target_arch = "wasm32")]
#[derive(Clone, Copy, Debug)]
pub struct Timer(f64);

#[cfg(target_arch = "wasm32")]
impl Timer {
    pub fn now() -> Timer {
        Timer(js_sys::Date::now())
    }

    pub fn seconds(&self) -> f32 {
        ((js_sys::Date::now() - self.0) / 1000.0) as f32
    }
}
