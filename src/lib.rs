//! `cgsx`, media excel: tables (`table.sheet`) and financial models (`table.model`).

#![forbid(unsafe_code)]

pub mod brief;
pub mod checks;
pub mod eval;
pub mod generator;
pub mod plan;
pub mod style;
pub mod tone;
pub mod usual;

pub use cgs::{Refusal, Result};
