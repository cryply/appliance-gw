//! appliance-gw: samples load, memory and CPU temperature, and serves a
//! status page, Prometheus metrics and a health endpoint over HTTP.
//!
//! Configuration through environment variables:
//!   GW_LISTEN        address to bind, default 0.0.0.0:8080
//!   GW_INTERVAL_SECS sampling interval, default 5
//!   GW_ROOT          root for /proc, /sys and /etc/os-release, default /
//!                    (only useful for tests and development)

mod config;
mod mqtt;
mod render;
mod sensors;

use render::{Health, Info, State};
use std::env;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use tiny_http::{Header, Response, Server};

struct Shared {
    reading: sensors::Reading,
    samples_total: u64,
    last_sample: Option<Instant>,
}

fn main() {
    let listen = env::var("GW_LISTEN").unwrap_or_else(|_| "0.0.0.0:8080".to_string());
    let interval_secs: u64 = env::var("GW_INTERVAL_SECS")
        .ok()
        .and_then(|v| v.parse().ok())
        .filter(|v| *v > 0)
        .unwrap_or(5);
    let root = PathBuf::from(env::var("GW_ROOT").unwrap_or_else(|_| "/".to_string()));

    let os_release = std::fs::read_to_string(root.join("etc/os-release")).unwrap_or_default();
    let (version, pretty) = sensors::parse_os_release(&os_release);
    let info = Info {
        firmware_version: version.unwrap_or_else(|| "unknown".to_string()),
        firmware_name: pretty.unwrap_or_else(|| "unknown system".to_string()),
        gw_version: env!("CARGO_PKG_VERSION"),
        interval_secs,
    };

    let shared = Arc::new(Mutex::new(Shared {
        reading: sensors::Reading::default(),
        samples_total: 0,
        last_sample: None,
    }));

    {
        let shared = Arc::clone(&shared);
        let root = root.clone();
        thread::spawn(move || loop {
            let reading = sensors::read_all(&root);
            if let Ok(mut s) = shared.lock() {
                s.reading = reading;
                s.samples_total += 1;
                s.last_sample = Some(Instant::now());
            }
            thread::sleep(Duration::from_secs(interval_secs));
        });
    }

    let server = match Server::http(&listen) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("appliance-gw: cannot listen on {}: {}", listen, e);
            std::process::exit(1);
        }
    };
    eprintln!(
        "appliance-gw {} listening on {}, firmware {}, interval {}s",
        info.gw_version, listen, info.firmware_version, interval_secs
    );

    for request in server.incoming_requests() {
        let state = snapshot(&shared);
        let path = request.url().split('?').next().unwrap_or("/").to_string();
        let (code, body, content_type) = match path.as_str() {
            "/" => (
                200,
                render::status_page(&state, &info),
                "text/html; charset=utf-8",
            ),
            "/metrics" => (
                200,
                render::metrics(&state, &info),
                "text/plain; version=0.0.4",
            ),
            "/health" => {
                let h = render::health(&state, &info);
                let code = if h == Health::Ok { 200 } else { 503 };
                (code, render::health_json(&h, &info), "application/json")
            }
            _ => (404, "not found\n".to_string(), "text/plain"),
        };
        let header = Header::from_bytes(&b"Content-Type"[..], content_type.as_bytes())
            .expect("static header is valid");
        let response = Response::from_string(body)
            .with_status_code(code)
            .with_header(header);
        if let Err(e) = request.respond(response) {
            eprintln!("appliance-gw: respond failed: {}", e);
        }
    }
}

fn snapshot(shared: &Mutex<Shared>) -> State {
    let s = match shared.lock() {
        Ok(s) => s,
        Err(poisoned) => poisoned.into_inner(),
    };
    State {
        reading: s.reading.clone(),
        samples_total: s.samples_total,
        sample_age_secs: s.last_sample.map(|t| t.elapsed().as_secs_f64()),
    }
}
