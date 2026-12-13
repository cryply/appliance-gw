use std::io;
use std::path::Path;

pub struct MqttConfig {
    pub host: String,                  // GW_MQTT_HOST, e.g. "192.168.1.10:1883"
    pub client_id: String,             // GW_MQTT_CLIENT_ID, default "appliance-gw"
    pub username: Option<String>,      // GW_MQTT_USER
    pub password_file: Option<String>, // GW_MQTT_PASS_FILE
}

/// None when GW_MQTT_HOST is not set: MQTT is optional, the device works without it.
/// `get` looks up a variable; main passes |k| std::env::var(k).ok().
pub fn mqtt_config(get: impl Fn(&str) -> Option<String>) -> Option<MqttConfig> {
    let Some(host) = get("GW_MQTT_HOST") else {
        return None;
    };

    let client_id: String = get("GW_MQTT_CLIENT_ID").unwrap_or("appliance-gw".to_owned());

    let username = get("GW_MQTT_USER");
    let password_file = get("GW_MQTT_PASS_FILE");
    return Some(MqttConfig {
        host: host,
        client_id,
        username,
        password_file,
    });
}

/// Read the password from a file and drop the trailing newline that editors add.
pub fn read_password(path: &Path) -> io::Result<Vec<u8>> {
    let mut buf = std::fs::read(path)?;

    while let Some(&b) = buf.last() {
        if b == b'\n' || b == b'\r' {
            buf.pop();
        } else {
            break;
        }
    }

    if buf.is_empty() {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "empty password"));
    }

    Ok(buf)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn env(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let map: HashMap<String, String> = pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        move |k| map.get(k).cloned()
    }

    #[test]
    fn no_host_means_mqtt_disabled() {
        assert!(mqtt_config(env(&[])).is_none());
    }

    #[test]
    fn defaults() {
        let c = mqtt_config(env(&[("GW_MQTT_HOST", "10.0.0.1:1883")])).unwrap();
        assert_eq!(c.host, "10.0.0.1:1883");
        assert_eq!(c.client_id, "appliance-gw");
        assert!(c.username.is_none());
        assert!(c.password_file.is_none());
    }

    #[test]
    fn all_set() {
        let c = mqtt_config(env(&[
            ("GW_MQTT_HOST", "h:1883"),
            ("GW_MQTT_CLIENT_ID", "qemu1"),
            ("GW_MQTT_USER", "appliance"),
            ("GW_MQTT_PASS_FILE", "/etc/appliance-gw/mqtt.pass"),
        ]))
        .unwrap();
        assert_eq!(c.client_id, "qemu1");
        assert_eq!(c.username.as_deref(), Some("appliance"));
        assert_eq!(
            c.password_file.as_deref(),
            Some("/etc/appliance-gw/mqtt.pass")
        );
    }

    #[test]
    fn password_trailing_newline_is_dropped() {
        let path = std::env::temp_dir().join(format!("gw-pass-{}", std::process::id()));
        std::fs::write(&path, "s3cret\n").unwrap();
        let p = read_password(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert_eq!(p, b"s3cret");
    }

    #[test]
    fn missing_password_file_is_an_error() {
        assert!(read_password(Path::new("/nonexistent/gw-pass")).is_err());
    }
}
