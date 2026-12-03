//! End-to-end integration tests for Brother VC-500W (full-color ZINK), Brother QL-8xx
//! (62 mm black/red two-color), Brother next-generation QL2 (62 mm black/red two-color),
//! and route-level 40 MiB color payload limits.
mod color_models_sim;

#[path = "color_models_cases/vc500w.rs"]
mod vc500w;

#[path = "color_models_cases/ql_bicolor.rs"]
mod ql_bicolor;

#[path = "color_models_cases/ql2_bicolor.rs"]
mod ql2_bicolor;

#[path = "color_models_cases/payload_limits.rs"]
mod payload_limits;

#[path = "color_models_cases/acceptance.rs"]
mod acceptance;
