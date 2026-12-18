//! Machine information captured alongside every benchmark report.

use serde_json::{Value, json};

/// Static description of the machine that produced a report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MachineInfo {
    /// Operating system (`std::env::consts::OS`).
    pub os: String,
    /// CPU architecture (`std::env::consts::ARCH`).
    pub arch: String,
    /// OS family (`unix` / `windows` / `wasm` / `other`).
    pub family: String,
    /// `arch-os` target shorthand.
    pub target: String,
    /// Logical CPU count, or 1 when unavailable.
    pub logical_cpus: usize,
    /// Best-effort CPU model string.
    pub cpu_model: String,
}

impl MachineInfo {
    /// Detects information about the current machine.
    #[must_use]
    pub fn detect() -> Self {
        let os = std::env::consts::OS.to_owned();
        let arch = std::env::consts::ARCH.to_owned();
        let family = std::env::consts::FAMILY.to_owned();
        let target = format!("{arch}-{os}");
        let logical_cpus = std::thread::available_parallelism()
            .map(std::num::NonZeroUsize::get)
            .unwrap_or(1);
        let cpu_model = cpu_model();
        Self {
            os,
            arch,
            family,
            target,
            logical_cpus,
            cpu_model,
        }
    }

    /// Serializes the machine block as JSON.
    #[must_use]
    pub fn to_json(&self) -> Value {
        json!({
            "os": self.os,
            "arch": self.arch,
            "family": self.family,
            "target": self.target,
            "logical_cpus": self.logical_cpus,
            "cpu_model": self.cpu_model,
        })
    }
}

fn cpu_model() -> String {
    #[cfg(target_os = "macos")]
    {
        if let Ok(output) = std::process::Command::new("sysctl")
            .args(["-n", "machdep.cpu.brand_string"])
            .output()
        {
            if output.status.success() {
                let text = String::from_utf8_lossy(&output.stdout).trim().to_owned();
                if !text.is_empty() {
                    return text;
                }
            }
        }
    }
    #[cfg(target_os = "linux")]
    {
        if let Ok(text) = std::fs::read_to_string("/proc/cpuinfo") {
            for line in text.lines() {
                if let Some(rest) = line.strip_prefix("model name") {
                    if let Some((_, value)) = rest.split_once(':') {
                        let value = value.trim();
                        if !value.is_empty() {
                            return value.to_owned();
                        }
                    }
                }
            }
        }
    }
    #[cfg(target_os = "windows")]
    {
        if let Ok(value) = std::env::var("PROCESSOR_IDENTIFIER") {
            if !value.trim().is_empty() {
                return value;
            }
        }
    }
    "unknown".to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detect_is_non_empty() {
        let info = MachineInfo::detect();
        assert!(!info.os.is_empty());
        assert!(!info.arch.is_empty());
        assert!(info.logical_cpus >= 1);
    }
}
