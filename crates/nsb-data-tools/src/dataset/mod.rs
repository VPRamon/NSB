// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Typed, portable dataset pipeline engine.

mod airglow_palace;
mod config;
mod engine;
mod execution;
mod fits;
mod model;
mod moonlight_mie;
mod moonlight_multiscatter;
mod pipeline;
mod slurm;
mod solar_spectrum;

pub use config::{RunConfig, SourceConfig};
pub use engine::{execute, resume, run_worker, status};
pub use model::{
    Artifact, BuildPlan, DatasetName, Executor, Operation, RunManifest, RunStatus, ValidationGate,
    ValidationReport,
};
pub use pipeline::DatasetPipeline;
