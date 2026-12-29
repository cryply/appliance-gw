# appliance-gw

Small sensor gateway for the
[yocto-rust-appliance](https://github.com/cryply/yocto-rust-appliance) image.

Every few seconds it samples load average, memory and CPU temperature from
/proc and /sys and serves them over HTTP:

- `/` status page with the firmware version (VERSION_ID from /etc/os-release)
- `/metrics` Prometheus text format
- `/health` 200 with `{"status":"ok",...}` while sampling works, 503 otherwise

The health endpoint is what the appliance uses after an A/B update to decide
whether the new slot is good or the system rolls back.

## MQTT / Home Assistant

When `GW_MQTT_HOST` is set the gateway also publishes to an MQTT broker:

- `appliance/{client_id}/availability` — retained `online` on connect; the
  broker marks the device offline via the will message if the connection drops
- `appliance/{client_id}/state` — non-retained JSON with load, memory, CPU
  temperature and hwmon disk temperatures, published every interval
- `homeassistant/device/appliance-{client_id}/config` — retained Home
  Assistant discovery message; re-published whenever the set of hwmon sensors
  changes (e.g. a disk is hot-plugged)

## Configuration

Environment variables:

| Variable            | Default         | Meaning                                    |
|---------------------|-----------------|--------------------------------------------|
| `GW_LISTEN`         | `0.0.0.0:8080` | address to bind                             |
| `GW_INTERVAL_SECS`  | `5`             | sampling interval                            |
| `GW_ROOT`           | `/`             | root for /proc, /sys and /etc/os-release    |
| `GW_MQTT_HOST`      | _(unset)_       | broker as `host:port`; unset disables MQTT   |
| `GW_MQTT_CLIENT_ID` | `appliance-gw`  | client id; must differ between devices       |
| `GW_MQTT_USER`      | _(unset)_       | MQTT username                                |
| `GW_MQTT_PASS_FILE` | _(unset)_       | path to a file containing the MQTT password  |

## Development

    cargo test
    GW_LISTEN=127.0.0.1:8080 cargo run
    curl -s localhost:8080/health
    curl -s localhost:8080/metrics

Dependencies are kept minimal (only `tiny_http`) because every crate becomes a
separate download in the Yocto recipe and an entry in the image SBOM.
`Cargo.lock` is committed; the recipe is generated from it.

## License

MIT
