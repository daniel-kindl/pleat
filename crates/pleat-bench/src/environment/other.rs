//! Other systems: nothing is detected.

use super::Manifest;
use crate::report::UNAVAILABLE;

pub(super) fn detect() -> Manifest {
    let unavailable = || UNAVAILABLE.to_owned();
    Manifest {
        os_build: unavailable(),
        kernel: unavailable(),
        cpu: unavailable(),
        memory: unavailable(),
        gpu: unavailable(),
        gpu_driver: unavailable(),
        compositor: unavailable(),
        power_profile: unavailable(),
        display_mode: unavailable(),
        ..Manifest::default()
    }
}
