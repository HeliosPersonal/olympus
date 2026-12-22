//! Running a claimed role attempt as one isolated Kubernetes Job.

pub mod ports;
mod run;

pub use run::{JobEnd, JobPace, JobRunner};
