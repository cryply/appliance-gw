//! Turning the current state into HTTP responses. No I/O here.

use crate::sensors::Reading;
use std::fmt::Write;

pub struct State {
    pub reading: Reading,
    pub samples_total: u64,
    /// Seconds since the last successful sample; None before the first one.
    pub sample_age_secs: Option<f64>,
}

pub struct Info {
    pub firmware_version: String,
    pub firmware_name: String,
    pub gw_version: &'static str,
    pub interval_secs: u64,
}

#[derive(Debug, PartialEq)]
pub enum Health {
    Ok,
    NoSampleYet,
    Stale,
}

/// Healthy while the sampler keeps running: the last sample must be
/// younger than three intervals.
pub fn health(state: &State, info: &Info) -> Health {
    match state.sample_age_secs {
        None => Health::NoSampleYet,
        Some(age) if age > (3 * info.interval_secs) as f64 => Health::Stale,
        Some(_) => Health::Ok,
    }
}

pub fn health_json(h: &Health, info: &Info) -> String {
    let status = match h {
        Health::Ok => "ok",
        Health::NoSampleYet => "starting",
        Health::Stale => "stale",
    };
    format!(
        "{{\"status\":\"{}\",\"firmware\":\"{}\",\"gw\":\"{}\"}}\n",
        status,
        json_escape(&info.firmware_version),
        info.gw_version
    )
}

fn json_num(v: Option<f64>) -> String {
    match v {
        Some(x) => x.to_string(),
        None => "null".to_string(),
    }
}

/// JSON published to appliance/<id>/state.
/// Missing values are JSON null, so Home Assistant shows them as unknown.
pub fn state_json(state: &State) -> String {
    let load1 = json_num(state.reading.load.map(|l| l.one));
    let load5 = json_num(state.reading.load.map(|l| l.five));
    let load15 = json_num(state.reading.load.map(|l| l.fifteen));

    let memtotal = json_num(state.reading.memory.map(|l| l.total_bytes as f64));
    let mem_avail = json_num(state.reading.memory.map(|l| l.available_bytes as f64));

    let cpu_temp = json_num(state.reading.cpu_temp_celsius);
    let samples = state.samples_total;

    format!(
        r#"{{"load1":{load1},"load5":{load5},"load15":{load15},"mem_total":{memtotal},"mem_available":{mem_avail},"cpu_temp":{cpu_temp},"samples":{samples}}}"#
    )
}

pub fn metrics(state: &State, info: &Info) -> String {
    let mut out = String::new();
    gauge_header(
        &mut out,
        "appliance_build_info",
        "Firmware and gateway versions.",
    );
    let _ = writeln!(
        out,
        "appliance_build_info{{firmware=\"{}\",gw=\"{}\"}} 1",
        label_escape(&info.firmware_version),
        info.gw_version
    );
    let _ = writeln!(
        out,
        "# HELP appliance_samples_total Samples taken since start."
    );
    let _ = writeln!(out, "# TYPE appliance_samples_total counter");
    let _ = writeln!(out, "appliance_samples_total {}", state.samples_total);
    if let Some(age) = state.sample_age_secs {
        gauge(
            &mut out,
            "appliance_sample_age_seconds",
            "Age of the last sample.",
            age,
        );
    }
    if let Some(l) = state.reading.load {
        gauge(
            &mut out,
            "appliance_load1",
            "Load average over 1 minute.",
            l.one,
        );
        gauge(
            &mut out,
            "appliance_load5",
            "Load average over 5 minutes.",
            l.five,
        );
        gauge(
            &mut out,
            "appliance_load15",
            "Load average over 15 minutes.",
            l.fifteen,
        );
    }
    if let Some(m) = state.reading.memory {
        gauge(
            &mut out,
            "appliance_memory_total_bytes",
            "Total memory.",
            m.total_bytes as f64,
        );
        gauge(
            &mut out,
            "appliance_memory_available_bytes",
            "Memory available for new work.",
            m.available_bytes as f64,
        );
    }
    if let Some(t) = state.reading.cpu_temp_celsius {
        gauge(
            &mut out,
            "appliance_cpu_temp_celsius",
            "CPU temperature.",
            t,
        );
    }
    out
}

pub fn status_page(state: &State, info: &Info) -> String {
    let h = health(state, info);
    let fmt = |v: Option<f64>, unit: &str| match v {
        Some(x) => format!("{:.2}{}", x, unit),
        None => "n/a".to_string(),
    };
    let load = state
        .reading
        .load
        .map(|l| format!("{:.2} {:.2} {:.2}", l.one, l.five, l.fifteen))
        .unwrap_or_else(|| "n/a".to_string());
    let mem = state
        .reading
        .memory
        .map(|m| {
            format!(
                "{} MiB available of {} MiB",
                m.available_bytes / 1024 / 1024,
                m.total_bytes / 1024 / 1024
            )
        })
        .unwrap_or_else(|| "n/a".to_string());
    format!(
        "<!DOCTYPE html>\n<html><head><meta charset=\"utf-8\"><title>appliance-gw</title>\
<meta http-equiv=\"refresh\" content=\"{refresh}\"></head><body>\n\
<h1>{name}</h1>\n<table>\n\
<tr><td>Firmware</td><td><b>{fw}</b></td></tr>\n\
<tr><td>Gateway</td><td>{gw}</td></tr>\n\
<tr><td>Health</td><td>{health:?}</td></tr>\n\
<tr><td>Load</td><td>{load}</td></tr>\n\
<tr><td>Memory</td><td>{mem}</td></tr>\n\
<tr><td>CPU temperature</td><td>{temp}</td></tr>\n\
<tr><td>Samples</td><td>{samples}</td></tr>\n\
</table>\n<p><a href=\"/metrics\">/metrics</a> <a href=\"/health\">/health</a></p>\n</body></html>\n",
        refresh = info.interval_secs,
        name = html_escape(&info.firmware_name),
        fw = html_escape(&info.firmware_version),
        gw = info.gw_version,
        health = h,
        load = load,
        mem = mem,
        temp = fmt(state.reading.cpu_temp_celsius, " C"),
        samples = state.samples_total,
    )
}

fn gauge_header(out: &mut String, name: &str, help: &str) {
    let _ = writeln!(out, "# HELP {} {}", name, help);
    let _ = writeln!(out, "# TYPE {} gauge", name);
}

fn gauge(out: &mut String, name: &str, help: &str, value: f64) {
    gauge_header(out, name, help);
    let _ = writeln!(out, "{} {}", name, value);
}

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn label_escape(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
}

fn json_escape(s: &str) -> String {
    s.chars()
        .flat_map(|c| match c {
            '"' => vec!['\\', '"'],
            '\\' => vec!['\\', '\\'],
            c if (c as u32) < 0x20 => format!("\\u{:04x}", c as u32).chars().collect(),
            c => vec![c],
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sensors::{LoadAvg, Memory};

    fn info() -> Info {
        Info {
            firmware_version: "0.1.0".into(),
            firmware_name: "Appliance Linux 0.1.0".into(),
            gw_version: "0.1.0",
            interval_secs: 5,
        }
    }

    fn state(age: Option<f64>) -> State {
        State {
            reading: Reading {
                load: Some(LoadAvg {
                    one: 0.5,
                    five: 0.25,
                    fifteen: 0.125,
                }),
                memory: Some(Memory {
                    total_bytes: 2048,
                    available_bytes: 1024,
                }),
                cpu_temp_celsius: None,
            },
            samples_total: 3,
            sample_age_secs: age,
        }
    }

    #[test]
    fn health_states() {
        assert_eq!(health(&state(None), &info()), Health::NoSampleYet);
        assert_eq!(health(&state(Some(1.0)), &info()), Health::Ok);
        assert_eq!(health(&state(Some(15.0)), &info()), Health::Ok);
        assert_eq!(health(&state(Some(15.1)), &info()), Health::Stale);
    }

    #[test]
    fn metrics_contain_values_and_skip_missing_temp() {
        let m = metrics(&state(Some(1.0)), &info());
        assert!(m.contains("appliance_build_info{firmware=\"0.1.0\",gw=\"0.1.0\"} 1"));
        assert!(m.contains("appliance_load1 0.5\n"));
        assert!(m.contains("appliance_memory_available_bytes 1024\n"));
        assert!(m.contains("appliance_samples_total 3\n"));
        assert!(!m.contains("appliance_cpu_temp_celsius"));
    }

    #[test]
    fn health_json_escapes() {
        let mut i = info();
        i.firmware_version = "1\"2".into();
        assert_eq!(
            health_json(&Health::Ok, &i),
            "{\"status\":\"ok\",\"firmware\":\"1\\\"2\",\"gw\":\"0.1.0\"}\n"
        );
    }

    #[test]
    fn status_page_shows_version_and_escapes() {
        let mut i = info();
        i.firmware_name = "<b>x</b>".into();
        let page = status_page(&state(Some(1.0)), &i);
        assert!(page.contains("<b>0.1.0</b>"));
        assert!(page.contains("&lt;b&gt;x&lt;/b&gt;"));
        assert!(page.contains("n/a"));
    }

    #[test]
    fn state_json_all_values() {
        let mut s = state(Some(1.0));
        s.reading.cpu_temp_celsius = Some(45.5);
        assert_eq!(
        state_json(&s),
        "{\"load1\":0.5,\"load5\":0.25,\"load15\":0.125,\"mem_total\":2048,\"mem_available\":1024,\"cpu_temp\":45.5,\"samples\":3}"
    );
    }

    #[test]
    fn state_json_missing_values_are_null() {
        let mut s = state(None);
        s.reading.load = None;
        s.reading.memory = None;
        assert_eq!(
        state_json(&s),
        "{\"load1\":null,\"load5\":null,\"load15\":null,\"mem_total\":null,\"mem_available\":null,\"cpu_temp\":null,\"samples\":3}"
    );
    }
}
