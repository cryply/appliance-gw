#![allow(dead_code)]
use std::fs::{self, File};

use std::io::Read;
use std::path::{Path, PathBuf};
#[derive(Debug, Clone, PartialEq)]
pub struct TempSensor {
    pub id: String,    // stable, for MQTT/HA: "disk_wd_test0001", "coretemp"
    pub label: String, // for humans: "Disk WD-TEST0001", "coretemp"
    pub celsius: f64,
}

fn disk_id(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        // println!(">>{c:?} {:04X}", c as u8);
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('_') && !out.is_empty() {
            out.push('_');
        }
    }
    out
}

fn child_dirs(dir: &Path) -> std::io::Result<Vec<PathBuf>> {
    let mut dirs = Vec::new();
    for entry in fs::read_dir(dir)? {
        let Ok(entry) = entry else { continue };

        if entry.path().is_dir() {
            dirs.push(entry.path());
        }
    }
    Ok(dirs)
}

pub fn read_file(path: &Path) -> String {
    let mut content = String::new();

    if let Ok(mut file) = File::open(path) {
        let _ = file.read_to_string(&mut content);
    };

    content
}

pub fn read_serial(path: &Path) -> Option<String> {
    if let Ok(buf) = fs::read(path) {
        if buf.len() <= 4 {
            return None;
        }

        let n = u16::from_be_bytes([buf[2], buf[3]]);
        let end = (4 + n as usize).min(buf.len());

        let serial = String::from_utf8_lossy(&buf[4..end])
            .trim_matches(|c: char| c.is_whitespace() || c == '\0')
            .to_owned();

        if serial.is_empty() {
            return None;
        }
        return Some(serial);
    }
    None
}

pub fn read_temp(sub_dir: &Path) -> Option<TempSensor> {
    let name_path = sub_dir.join("name");
    let name = read_file(&name_path).trim().to_owned();
    if name.is_empty() {
        return None;
    }

    // println!("$$$ Name({})", name);
    // let mut label: String = "".to_owned();
    let (id, label) = if name == "drivetemp" {
        let label;
        if let Some(serial) = read_serial(&sub_dir.join("device/vpd_pg80")) {
            label = serial.trim().to_owned();
        } else {
            label = read_file(&sub_dir.join("device/wwid")).trim().to_owned();
            if label.is_empty() {
                return None;
            }
        }

        // println!("L:{} N:{}", &label, &name);
        // println!("L[{}] id:[{}]", label, disk_id(&format!("Disk {}", label)));
        (
            disk_id(&format!("Disk {}", label)),
            format!("Disk {}", label),
        )
    } else {
        (disk_id(&name), name.clone())
    };

    // println!(">>>id({}) label({})", id, label);

    let temp = read_file(&sub_dir.join("temp1_input")).trim().to_owned();
    if temp.is_empty() {
        return None;
    }
    let celsius;
    if let Ok(tp) = temp.parse::<f64>() {
        celsius = tp / 1000.0;
    } else {
        return None;
    }

    Some(TempSensor { id, label, celsius })
}

pub fn read_temps(root: &Path) -> Vec<TempSensor> {
    let mut ret = Vec::new();
    if root.is_dir() {
        if let Ok(mut dirs) = child_dirs(root) {
            dirs.sort();
            for entry in dirs {
                // println!("Path: {}", &path.display());
                if let Some(t) = read_temp(&entry) {
                    ret.push(t);
                }
            }
        } else {
            return ret;
        };
    };

    ret
}

// fn main() {
//     let root = Path::new("/sys/class/hwmon");
//     read_temps(root);
// }

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;

    fn fake_root(test: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("hwmon-test-{}-{}", test, std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        root
    }

    fn add(root: &Path, dir: &str, files: &[(&str, &[u8])]) {
        for (name, data) in files {
            let p = root.join(dir).join(name);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, data).unwrap();
        }
    }

    #[test]
    fn disk_uses_serial_from_vpd_pg80() {
        let root = fake_root("pg80");
        add(
            &root,
            "hwmon5",
            &[
                ("name", b"drivetemp\n"),
                ("temp1_input", b"42000\n"),
                (
                    "device/vpd_pg80",
                    b"\x00\x80\x00\x14         WD-TEST0001\x00",
                ),
            ],
        );
        let t = read_temps(&root);
        assert_eq!(t.len(), 1);
        assert_eq!(t[0].id, "disk_wd_test0001");
        assert_eq!(t[0].label, "Disk WD-TEST0001");
        assert_eq!(t[0].celsius, 42.0);
    }

    #[test]
    fn disk_falls_back_to_wwid() {
        let root = fake_root("wwid");
        add(
            &root,
            "hwmon5",
            &[
                ("name", b"drivetemp\n"),
                ("temp1_input", b"38500\n"),
                ("device/wwid", b"naa.0000000000000001\n"),
            ],
        );
        let t = read_temps(&root);
        assert_eq!(t[0].id, "disk_naa_0000000000000001");
        assert_eq!(t[0].celsius, 38.5);
    }

    #[test]
    fn other_sensors_use_name_and_are_sorted() {
        let root = fake_root("other");
        add(
            &root,
            "hwmon4",
            &[("name", b"coretemp\n"), ("temp1_input", b"36000\n")],
        );
        add(
            &root,
            "hwmon1",
            &[("name", b"nvme\n"), ("temp1_input", b"38850\n")],
        );
        let t = read_temps(&root);
        let ids: Vec<&str> = t.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, ["nvme", "coretemp"]);
        assert_eq!(t[0].celsius, 38.85);
    }

    #[test]
    fn broken_sensors_are_skipped() {
        let root = fake_root("broken");
        add(&root, "hwmon0", &[("name", b"acpitz\n")]);
        add(
            &root,
            "hwmon1",
            &[("name", b"nvme\n"), ("temp1_input", b"garbage\n")],
        );
        add(
            &root,
            "hwmon2",
            &[("name", b"drivetemp\n"), ("temp1_input", b"40000\n")],
        );
        assert!(read_temps(&root).is_empty());
    }

    #[test]
    fn symlinked_entries_like_real_sysfs() {
        let base = fake_root("symlink");
        let dev = base.join("devices/x");
        let root = base.join("class");
        fs::create_dir_all(&dev).unwrap();
        fs::create_dir_all(&root).unwrap();
        fs::write(dev.join("name"), b"coretemp\n").unwrap();
        fs::write(dev.join("temp1_input"), b"36000\n").unwrap();
        std::os::unix::fs::symlink(&dev, root.join("hwmon4")).unwrap();
        assert_eq!(read_temps(&root).len(), 1);
    }

    #[test]
    #[ignore]
    fn print_real_sysfs() {
        for t in read_temps(Path::new("/sys/class/hwmon")) {
            println!("{:<24} {:<28} {:6.1}", t.id, t.label, t.celsius);
        }
    }
}
