// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Abhishek Razy
// This program is free software: you can redistribute it and/or modify it under
// the terms of the GNU General Public License as published by the Free Software
// Foundation, either version 3 of the License, or (at your option) any later
// version. See LICENSE for the full text.
//! Orbit camera and software projection.

use eframe::egui::{Pos2, Rect};

use crate::math::{v3, Vec3};

pub struct OrbitCamera {
    pub target: Vec3,
    pub yaw: f32,
    pub pitch: f32,
    pub distance: f32,
    pub fov_y: f32,
}

impl Default for OrbitCamera {
    fn default() -> Self {
        Self {
            target: Vec3::ZERO,
            yaw: 0.6,
            pitch: 0.3,
            distance: 3.0,
            fov_y: 45f32.to_radians(),
        }
    }
}

impl OrbitCamera {
    pub fn fit(&mut self, min: Vec3, max: Vec3) {
        self.target = (min + max) * 0.5;
        let radius = 0.5 * (max - min).length().max(1e-4);
        self.distance = radius / (self.fov_y * 0.5).tan() * 1.15;
    }

    /// Pan the view in the camera plane. `delta` is in screen points, positive
    /// to the right and down (egui convention).
    pub fn pan(&mut self, delta_x: f32, delta_y: f32, viewport_height: f32) {
        let (_, right, up) = self.basis();
        let world_per_point =
            2.0 * self.distance * (self.fov_y * 0.5).tan() / viewport_height.max(1.0);
        self.target =
            self.target - right * (delta_x * world_per_point) + up * (delta_y * world_per_point);
    }

    pub fn eye(&self) -> Vec3 {
        let dir = v3(
            self.pitch.cos() * self.yaw.sin(),
            self.pitch.sin(),
            self.pitch.cos() * self.yaw.cos(),
        );
        self.target + dir * self.distance
    }

    fn basis(&self) -> (Vec3, Vec3, Vec3) {
        let eye = self.eye();
        let forward = (self.target - eye).normalize();
        let mut right = forward.cross(v3(0.0, 1.0, 0.0));
        if right.length() < 1e-5 {
            right = v3(1.0, 0.0, 0.0);
        }
        right = right.normalize();
        let up = right.cross(forward).normalize();
        (eye, right, up)
    }

    /// Screen position plus view-space depth (larger = farther).
    #[allow(dead_code)]
    pub fn project(&self, p: Vec3, rect: Rect) -> Option<(Pos2, f32)> {
        let (eye, right, up) = self.basis();
        let forward = (self.target - eye).normalize();
        let rel = p - eye;
        let x = rel.dot(right);
        let y = rel.dot(up);
        let z = rel.dot(forward);
        if z <= 0.01 {
            return None;
        }
        let f = (rect.height() * 0.5) / (self.fov_y * 0.5).tan();
        let sx = rect.center().x + f * x / z;
        let sy = rect.center().y - f * y / z;
        Some((Pos2::new(sx, sy), z))
    }

    #[allow(dead_code)]
    pub fn view_direction(&self, point: Vec3) -> Vec3 {
        (point - self.eye()).normalize()
    }

    /// Camera ray through a screen point: origin and unit direction.
    pub fn ray(&self, screen: Pos2, rect: Rect) -> (Vec3, Vec3) {
        let (eye, right, up) = self.basis();
        let forward = (self.target - eye).normalize();
        let f = (rect.height() * 0.5) / (self.fov_y * 0.5).tan();
        let x = (screen.x - rect.center().x) / f;
        let y = (rect.center().y - screen.y) / f;
        (eye, (forward + right * x + up * y).normalize())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pan_moves_target_in_the_view_plane() {
        let mut camera = OrbitCamera::default();
        camera.distance = 10.0;
        camera.yaw = 0.0;
        camera.pitch = 0.0;

        let expected = 2.0 * 10.0 * (camera.fov_y * 0.5).tan() / 800.0 * 100.0;

        camera.pan(100.0, 0.0, 800.0);
        assert!(
            (camera.target.x + expected).abs() < 1e-3,
            "dragging right should pull the target left: {:?}",
            camera.target
        );
        assert!(camera.target.y.abs() < 1e-5);

        camera.target = Vec3::ZERO;
        camera.pan(0.0, 100.0, 800.0);
        assert!(
            (camera.target.y - expected).abs() < 1e-3,
            "dragging down should lift the target: {:?}",
            camera.target
        );
    }
}
