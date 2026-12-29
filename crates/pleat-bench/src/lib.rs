//! Benchmark harness for the Pleat benchmark protocol (spec §5).
//!
//! The launcher (`pleat-bench`) starts the measured program with the
//! environment of [`events`], reads the events it writes, samples its memory
//! and CPU, and writes a JSON [`report::Report`] with the environment
//! manifest. `pleat-bench-target` is a test program that writes the same
//! events, so the harness can be tested before the editor exists.

pub mod compare;
pub mod environment;
pub mod events;
pub mod report;
pub mod runner;
pub mod sampler;
pub mod stats;
