//! Reading system values from /proc and /sys. Parsing is kept in pure
//! functions so it can be tested without the real files.

use std::fs;
use std::path::Path;

use crate::hwmon::{read_temps, TempSensor};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LoadAvg {
    pub one: f64,
    pub five: f64,
    pub fifteen: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Memory {
    pub total_bytes: u64,
    pub available_bytes: u64,
}

#[derive(Debug, Clone, Default)]
pub struct Reading {
    pub load: Option<LoadAvg>,
    pub memory: Option<Memory>,
    /// None when the board has no thermal sensor (typical for QEMU).
    pub cpu_temp_celsius: Option<f64>,
    pub temps: Vec<TempSensor>,
}

pub fn parse_loadavg(text: &str) -> Option<LoadAvg> {
    let mut parts = text.split_whitespace();
    let one = parts.next()?.parse().ok()?;
    let five = parts.next()?.parse().ok()?;
    let fifteen = parts.next()?.parse().ok()?;
    Some(LoadAvg { one, five, fifteen })
}

/// Values in /proc/meminfo are in kB (really KiB).
pub fn parse_meminfo(text: &str) -> Option<Memory> {
    let mut total = None;
    let mut available = None;
    for line in text.lines() {
        let mut parts = line.split_whitespace();
        let key = parts.next();
        let value: Option<u64> = parts.next().and_then(|v| v.parse().ok());
        match key {
            Some("MemTotal:") => total = value,
            Some("MemAvailable:") => available = value,
            _ => {}
        }
    }
    Some(Memory {
        total_bytes: total? * 1024,
        available_bytes: available? * 1024,
    })
}

/// thermal_zone*/temp holds millidegrees Celsius.
pub fn parse_millicelsius(text: &str) -> Option<f64> {
    let milli: i64 = text.trim().parse().ok()?;
    Some(milli as f64 / 1000.0)
}

pub fn read_cpu_temp(thermal_root: &Path) -> Option<f64> {
    let mut zones: Vec<_> = fs::read_dir(thermal_root)
        .ok()?
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("thermal_zone"))
        })
        .collect();
    zones.sort();
    zones.iter().find_map(|z| {
        fs::read_to_string(z.join("temp"))
            .ok()
            .and_then(|t| parse_millicelsius(&t))
    })
}

pub fn read_all(root: &Path) -> Reading {
    let read = |rel: &str| fs::read_to_string(root.join(rel)).ok();
    Reading {
        load: read("proc/loadavg").as_deref().and_then(parse_loadavg),
        memory: read("proc/meminfo").as_deref().and_then(parse_meminfo),
        cpu_temp_celsius: read_cpu_temp(&root.join("sys/class/thermal")),
        temps: read_temps(&root.join("sys/class/hwmon")),
    }
}

/// Returns (VERSION_ID, PRETTY_NAME) from an os-release file.
pub fn parse_os_release(text: &str) -> (Option<String>, Option<String>) {
    let mut version = None;
    let mut pretty = None;
    for line in text.lines() {
        if let Some((key, value)) = line.split_once('=') {
            let value = value.trim().trim_matches('"').to_string();
            match key.trim() {
                "VERSION_ID" => version = Some(value),
                "PRETTY_NAME" => pretty = Some(value),
                _ => {}
            }
        }
    }
    (version, pretty)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loadavg_parses() {
        let l = parse_loadavg("0.52 0.58 0.59 1/467 12345\n").unwrap();
        assert_eq!(
            l,
            LoadAvg {
                one: 0.52,
                five: 0.58,
                fifteen: 0.59
            }
        );
    }

    #[test]
    fn loadavg_rejects_garbage() {
        assert!(parse_loadavg("").is_none());
        assert!(parse_loadavg("x y z").is_none());
    }

    #[test]
    fn meminfo_parses_kib_to_bytes() {
        let text = "MemTotal:        2048 kB\nMemFree:  100 kB\nMemAvailable:    1024 kB\n";
        let m = parse_meminfo(text).unwrap();
        assert_eq!(m.total_bytes, 2048 * 1024);
        assert_eq!(m.available_bytes, 1024 * 1024);
    }

    #[test]
    fn meminfo_needs_both_fields() {
        assert!(parse_meminfo("MemTotal: 2048 kB\n").is_none());
    }

    #[test]
    fn millicelsius() {
        assert_eq!(parse_millicelsius("45500\n"), Some(45.5));
        assert_eq!(parse_millicelsius("-1000"), Some(-1.0));
        assert_eq!(parse_millicelsius("n/a"), None);
    }

    #[test]
    fn os_release() {
        let text = "ID=appliance\nNAME=\"Appliance Linux\"\nVERSION_ID=0.1.0\nPRETTY_NAME=\"Appliance Linux 0.1.0\"\n";
        let (v, p) = parse_os_release(text);
        assert_eq!(v.as_deref(), Some("0.1.0"));
        assert_eq!(p.as_deref(), Some("Appliance Linux 0.1.0"));
    }

    #[test]
    fn read_all_from_fake_root() {
        let root = std::env::temp_dir().join(format!("gw-test-{}", std::process::id()));
        let zone = root.join("sys/class/thermal/thermal_zone0");
        fs::create_dir_all(root.join("proc")).unwrap();
        fs::create_dir_all(&zone).unwrap();
        fs::write(root.join("proc/loadavg"), "1.00 2.00 3.00 1/1 1\n").unwrap();
        fs::write(
            root.join("proc/meminfo"),
            "MemTotal: 4 kB\nMemAvailable: 2 kB\n",
        )
        .unwrap();
        fs::write(zone.join("temp"), "50000\n").unwrap();
        let r = read_all(&root);
        fs::remove_dir_all(&root).unwrap();
        assert_eq!(r.load.unwrap().fifteen, 3.0);
        assert_eq!(r.memory.unwrap().available_bytes, 2048);
        assert_eq!(r.cpu_temp_celsius, Some(50.0));
    }

    #[test]
    fn missing_thermal_is_none() {
        assert_eq!(read_cpu_temp(Path::new("/nonexistent/thermal")), None);
    }
}
