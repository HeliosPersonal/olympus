//! Running a claimed role attempt as one isolated Kubernetes Job.

pub mod ports;
mod reap;
mod run;

pub use reap::{JobReaper, ReapReport};
pub use run::{JobEnd, JobPace, JobRunner};
