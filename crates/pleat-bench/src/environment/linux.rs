//! The environment manifest of a Linux machine.

use super::{
    Manifest, linux_os_build, or_unavailable, output, parse_kscreen, parse_lspci, parse_os_release,
    parse_vulkaninfo,
};

fn read(path: &str) -> Option<String> {
    std::fs::read_to_string(path).ok()
}

fn first_value(text: &str, key: &str) -> Option<String> {
    text.lines()
        .find(|line| line.starts_with(key))
        .and_then(|line| line.split_once(':'))
        .map(|(_, value)| value.trim().to_owned())
}

fn power_profile() -> Option<String> {
    output("powerprofilesctl", &["get"])
        .or_else(|| {
            output("tuned-adm", &["active"])
                .and_then(|text| text.lines().next().map(str::to_owned))
                .map(|line| format!("tuned: {}", line.rsplit(": ").next().unwrap_or(&line)))
        })
        .or_else(|| read("/sys/firmware/acpi/platform_profile").map(|text| text.trim().to_owned()))
}

pub(super) fn detect() -> Manifest {
    let session = [
        std::env::var("XDG_CURRENT_DESKTOP").ok(),
        std::env::var("XDG_SESSION_TYPE").ok(),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(" ");
    Manifest {
        os_build: or_unavailable(
            read("/etc/os-release").and_then(|text| linux_os_build(&parse_os_release(&text))),
        ),
        kernel: or_unavailable(
            read("/proc/sys/kernel/osrelease").map(|text| text.trim().to_owned()),
        ),
        cpu: or_unavailable(
            read("/proc/cpuinfo").and_then(|text| first_value(&text, "model name")),
        ),
        memory: or_unavailable(
            read("/proc/meminfo").and_then(|text| first_value(&text, "MemTotal")),
        ),
        gpu: or_unavailable(output("lspci", &["-mm"]).and_then(|text| parse_lspci(&text))),
        gpu_driver: or_unavailable(
            output("vulkaninfo", &["--summary"]).and_then(|text| parse_vulkaninfo(&text)),
        ),
        compositor: or_unavailable((!session.is_empty()).then_some(session)),
        power_profile: or_unavailable(power_profile()),
        display_mode: or_unavailable(
            output("kscreen-doctor", &["-j"]).and_then(|json| parse_kscreen(&json)),
        ),
        ..Manifest::default()
    }
}
