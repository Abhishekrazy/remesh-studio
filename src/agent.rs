// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Abhishek Razy
// This program is free software: you can redistribute it and/or modify it under
// the terms of the GNU General Public License as published by the Free Software
// Foundation, either version 3 of the License, or (at your option) any later
// version. See LICENSE for the full text.
//! Parameter agent: natural-language intent -> plan -> remesh -> measure ->
//! revise, until the result passes or we run out of iterations.
//!
//! The model never touches geometry. It only picks numbers; the engine and the
//! metrics decide whether the result is accepted.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::llm::{self, LlmConfig};
use crate::mesh::Mesh;
use crate::remesh::{self, Params, QuadMesh, Stats};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Plan {
    pub target_quads: u32,
    #[serde(default)]
    pub resolution: u32,
    #[serde(default = "default_smooth")]
    pub smooth_iterations: u32,
    #[serde(default)]
    pub rationale: String,
}

fn default_smooth() -> u32 {
    2
}

impl Plan {
    pub fn params(&self) -> Params {
        Params {
            target_quads: self.target_quads.clamp(50, 400_000),
            resolution: self.resolution.min(320),
            smooth_iterations: self.smooth_iterations.min(8),
            symmetry: None,
            adaptive: false,
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Facts {
    pub triangles: usize,
    pub vertices: usize,
    pub surface_area: f32,
    pub diagonal: f32,
    pub boundary_edges: usize,
    pub nonmanifold_edges: usize,
}

#[derive(Clone, Debug)]
pub struct Step {
    pub iteration: u32,
    pub planner: String,
    pub note: String,
    pub plan: Plan,
    pub stats: Option<Stats>,
    pub verdict: String,
    pub accepted: bool,
}

#[derive(Clone, Debug)]
pub enum Planner {
    /// No model needed: keyword and number parsing.
    Heuristic,
    /// Any OpenAI-compatible endpoint.
    Llm(LlmConfig),
}

impl Planner {
    pub fn label(&self) -> String {
        match self {
            Planner::Heuristic => "heuristic".to_string(),
            Planner::Llm(cfg) => format!("llm ({})", cfg.model),
        }
    }

    fn initial(&self, request: &str, facts: &Facts) -> (Plan, String) {
        match self {
            Planner::Heuristic => (heuristic_plan(request), "keyword plan".to_string()),
            Planner::Llm(cfg) => match ask_llm(cfg, request, facts, None) {
                Ok(plan) => (plan, "model plan".to_string()),
                Err(err) => (
                    heuristic_plan(request),
                    format!("model unavailable, fell back to keywords: {err}"),
                ),
            },
        }
    }

    fn revise(&self, request: &str, facts: &Facts, last: &Step) -> (Plan, String) {
        match self {
            Planner::Heuristic => (heuristic_revise(last), "rule-based adjust".to_string()),
            Planner::Llm(cfg) => match ask_llm(cfg, request, facts, Some(last)) {
                Ok(plan) => (plan, "model revised".to_string()),
                Err(err) => (
                    heuristic_revise(last),
                    format!("model unavailable, rule-based adjust: {err}"),
                ),
            },
        }
    }
}

pub fn run(
    mesh: &Mesh,
    request: &str,
    planner: &Planner,
    max_iterations: u32,
    mut on_step: impl FnMut(&Step),
) -> Result<(QuadMesh, Vec<Step>), String> {
    let facts = facts_for(mesh);
    let mut steps: Vec<Step> = Vec::new();
    let (mut plan, mut note) = planner.initial(request, &facts);
    let iterations = max_iterations.max(1);

    let mut last_result: Option<QuadMesh> = None;

    for iteration in 1..=iterations {
        let quad = remesh::remesh(&mesh.positions, &mesh.tris, &plan.params())?;
        let (accepted, verdict) = evaluate(&quad.stats, plan.target_quads);

        let step = Step {
            iteration,
            planner: planner.label(),
            note: note.clone(),
            plan: plan.clone(),
            stats: Some(quad.stats.clone()),
            verdict: verdict.clone(),
            accepted,
        };
        on_step(&step);
        steps.push(step);

        last_result = Some(quad);

        if accepted || iteration == iterations {
            break;
        }

        let (next, next_note) = planner.revise(request, &facts, steps.last().expect("step exists"));
        plan = next;
        note = next_note;
    }

    Ok((last_result.expect("at least one iteration"), steps))
}

pub fn facts_for(mesh: &Mesh) -> Facts {
    let (min, max) = mesh.bounds();
    let diagonal = (max - min).length();
    let mut area = 0.0f32;
    let mut edges: HashMap<(u32, u32), u32> = HashMap::new();
    for t in &mesh.tris {
        let a = mesh.positions[t[0] as usize];
        let b = mesh.positions[t[1] as usize];
        let c = mesh.positions[t[2] as usize];
        area += 0.5 * (b - a).cross(c - a).length();
        for i in 0..3 {
            let p = t[i];
            let q = t[(i + 1) % 3];
            let key = if p < q { (p, q) } else { (q, p) };
            *edges.entry(key).or_insert(0) += 1;
        }
    }
    let boundary_edges = edges.values().filter(|count| **count == 1).count();
    let nonmanifold_edges = edges.values().filter(|count| **count > 2).count();
    Facts {
        triangles: mesh.tri_count(),
        vertices: mesh.vert_count(),
        surface_area: area,
        diagonal,
        boundary_edges,
        nonmanifold_edges,
    }
}

pub fn evaluate(stats: &Stats, target_quads: u32) -> (bool, String) {
    let mut issues: Vec<String> = Vec::new();

    if stats.boundary_edges > 0 || stats.nonmanifold_edges > 0 {
        issues.push(format!(
            "{} boundary / {} non-manifold edges",
            stats.boundary_edges, stats.nonmanifold_edges
        ));
    }

    let ratio = stats.quads as f32 / target_quads.max(1) as f32;
    if ratio > 1.35 {
        issues.push(format!(
            "{:.0}% over the quad budget",
            (ratio - 1.0) * 100.0
        ));
    } else if ratio < 0.65 {
        issues.push(format!(
            "{:.0}% under the quad budget",
            (1.0 - ratio) * 100.0
        ));
    }

    if stats.quads > 0 && stats.degenerate_quads * 100 > stats.quads {
        issues.push(format!("{} degenerate quads", stats.degenerate_quads));
    }

    if issues.is_empty() {
        (true, "accept".to_string())
    } else {
        (false, issues.join("; "))
    }
}

fn heuristic_plan(request: &str) -> Plan {
    let lower = request.to_lowercase();
    let target = parse_quads(&lower).unwrap_or_else(|| {
        if lower.contains("scan") {
            60_000
        } else if lower.contains("low") || lower.contains("game") || lower.contains("mobile") {
            8_000
        } else if lower.contains("hero") || lower.contains("high") || lower.contains("detail") {
            30_000
        } else {
            20_000
        }
    });
    let smooth = if lower.contains("crisp") || lower.contains("sharp") {
        1
    } else if lower.contains("smooth") || lower.contains("soft") {
        3
    } else {
        2
    };
    Plan {
        target_quads: target,
        resolution: 0,
        smooth_iterations: smooth,
        rationale: format!("keyword plan: {target} quads, {smooth} relax passes"),
    }
}

fn heuristic_revise(last: &Step) -> Plan {
    let mut plan = last.plan.clone();
    let Some(stats) = last.stats.as_ref() else {
        return plan;
    };

    if stats.boundary_edges > 0 || stats.nonmanifold_edges > 0 {
        plan.resolution = ((stats.resolution as f32 * 1.5) as u32).clamp(16, 320);
        plan.rationale = "raise resolution to close holes".to_string();
    } else if (stats.quads as f32) > (plan.target_quads as f32) * 1.35 {
        plan.resolution = ((stats.resolution as f32 * 0.8) as u32).clamp(16, 320);
        plan.rationale = "coarsen to hit the quad budget".to_string();
    } else if (stats.quads as f32) < (plan.target_quads as f32) * 0.65 {
        plan.resolution = ((stats.resolution as f32 * 1.25) as u32).clamp(16, 320);
        plan.rationale = "refine to hit the quad budget".to_string();
    } else if stats.deviation_mean > stats.mean_edge * 0.25 {
        plan.resolution = ((stats.resolution as f32 * 1.25) as u32).clamp(16, 320);
        plan.rationale = "refine to reduce surface deviation".to_string();
    } else if stats.degenerate_quads > 0 {
        plan.smooth_iterations = (plan.smooth_iterations + 1).min(6);
        plan.rationale = "extra relaxation for slivers".to_string();
    }
    plan
}

fn parse_quads(text: &str) -> Option<u32> {
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_digit() {
            let start = i;
            while i < bytes.len() && (bytes[i].is_ascii_digit() || bytes[i] == b',') {
                i += 1;
            }
            let digits: String = text[start..i]
                .chars()
                .filter(|c| c.is_ascii_digit())
                .collect();
            let mut multiplier = 1u32;
            if i < bytes.len() && (bytes[i] == b'k' || bytes[i] == b'K') {
                multiplier = 1_000;
                i += 1;
            } else if i < bytes.len() && (bytes[i] == b'm' || bytes[i] == b'M') {
                multiplier = 1_000_000;
                i += 1;
            }
            if let Ok(value) = digits.parse::<u32>() {
                if multiplier > 1 || value >= 100 {
                    return Some((value.saturating_mul(multiplier)).clamp(100, 400_000));
                }
            }
        } else {
            i += 1;
        }
    }
    None
}

const SYSTEM_PROMPT: &str = "\
You plan parameters for a quad remesher. The engine builds a signed distance \
field on a voxel grid and extracts quads with surface nets, then relaxes them.

Fields:
- target_quads: desired quad count (100..400000). Quads scale with resolution^2.
- resolution: voxels on the longest axis (16..320). 0 means auto from target_quads.
- smooth_iterations: Laplacian passes (0..8). Higher rounds sharp detail.
- rationale: one short sentence.

Return ONLY a JSON object with these four fields.";

fn ask_llm(
    cfg: &LlmConfig,
    request: &str,
    facts: &Facts,
    last: Option<&Step>,
) -> Result<Plan, String> {
    let facts_json = serde_json::to_string(facts).map_err(|e| e.to_string())?;

    let user = match last {
        None => format!("Artist request: {request}\nMesh facts: {facts_json}\nPick parameters."),
        Some(step) => {
            let stats = step
                .stats
                .as_ref()
                .ok_or_else(|| "previous step has no stats".to_string())?;
            let stats_json = serde_json::to_string(stats).map_err(|e| e.to_string())?;
            format!(
                "Artist request: {request}\nMesh facts: {facts_json}\n\
                 Previous plan: {}\nPrevious result: {}\nVerdict: {}\n\
                 Adjust the parameters to fix the verdict.",
                serde_json::to_string(&step.plan).map_err(|e| e.to_string())?,
                stats_json,
                step.verdict
            )
        }
    };

    let reply = llm::chat(cfg, SYSTEM_PROMPT, &user)?;
    let json = llm::extract_json(&reply).ok_or_else(|| {
        format!(
            "model reply contained no JSON object: {}",
            reply.chars().take(200).collect::<String>()
        )
    })?;

    let plan: Plan = serde_json::from_str(json)
        .map_err(|e| format!("model JSON did not match the plan schema: {e}"))?;
    Ok(plan)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::v3;

    fn sphere() -> Mesh {
        let (segments, rings, radius) = (48u32, 24u32, 0.5f32);
        let mut positions = Vec::new();
        for r in 0..=rings {
            let phi = r as f32 / rings as f32 * std::f32::consts::PI;
            for s in 0..segments {
                let theta = s as f32 / segments as f32 * std::f32::consts::TAU;
                positions.push(v3(
                    phi.sin() * theta.cos() * radius,
                    phi.cos() * radius,
                    phi.sin() * theta.sin() * radius,
                ));
            }
        }
        let mut tris = Vec::new();
        for r in 0..rings {
            for s in 0..segments {
                let a = r * segments + s;
                let b = r * segments + (s + 1) % segments;
                let c = (r + 1) * segments + (s + 1) % segments;
                let d = (r + 1) * segments + s;
                tris.push([a, b, c]);
                tris.push([a, c, d]);
            }
        }
        Mesh {
            label: "sphere".into(),
            positions,
            tris,
            quad_faces: Vec::new(),
            ..Default::default()
        }
    }

    #[test]
    fn reads_quad_budgets_from_prose() {
        assert_eq!(parse_quads("game-ready 8k quads"), Some(8_000));
        assert_eq!(parse_quads("about 25,000 quads"), Some(25_000));
        assert_eq!(parse_quads("1.5 million"), None);
        assert_eq!(heuristic_plan("scan of a statue").target_quads, 60_000);
        assert_eq!(heuristic_plan("low poly mobile prop").target_quads, 8_000);
        assert_eq!(heuristic_plan("something nice").target_quads, 20_000);
    }

    #[test]
    fn heuristic_agent_converges_without_a_model() {
        let mesh = sphere();
        let mut seen = 0;
        let (quad, steps) = run(
            &mesh,
            "game-ready prop, about 8k quads",
            &Planner::Heuristic,
            3,
            |_| seen += 1,
        )
        .expect("agent run");

        assert!(seen >= 1);
        assert_eq!(steps.len(), seen);
        assert!(
            steps.last().expect("last step").accepted,
            "should be accepted"
        );
        assert_eq!(quad.stats.boundary_edges, 0);
        assert!(quad.stats.quads > 5_000 && quad.stats.quads < 11_000);
    }

    #[test]
    fn evaluate_flags_bad_results() {
        let mut stats = Stats {
            quads: 1000,
            verts: 1000,
            resolution: 32,
            voxel_size: 0.03,
            seconds: 0.0,
            boundary_edges: 4,
            nonmanifold_edges: 0,
            volume: 1.0,
            mean_edge: 0.03,
            max_edge: 0.04,
            regular_quads: 900,
            degenerate_quads: 0,
            deviation_mean: 0.001,
            deviation_max: 0.002,
            field_alignment: 0.9,
            field_singularities: 0,
            field_creases: 0,
            symmetry_error: 0.0,
        };
        let (ok, why) = evaluate(&stats, 1000);
        assert!(!ok);
        assert!(why.contains("boundary"));

        stats.boundary_edges = 0;
        stats.quads = 3000;
        let (ok, why) = evaluate(&stats, 1000);
        assert!(!ok);
        assert!(why.contains("over"));

        stats.quads = 1000;
        let (ok, why) = evaluate(&stats, 1000);
        assert!(ok, "{why}");
    }
}
