/*

&str    -> String  | String::from(s) or s.to_string() or s.to_owned()
&str    -> &[u8]   | s.as_bytes()
&str    -> Vec<u8> | s.as_bytes().to_vec() or s.as_bytes().to_owned()
String  -> &str    | &s if possible* else s.as_str()
String  -> &[u8]   | s.as_bytes()
String  -> Vec<u8> | s.into_bytes()
&[u8]   -> &str    | s.to_vec() or s.to_owned()
&[u8]   -> String  | std::str::from_utf8(s).unwrap(), but don't**
&[u8]   -> Vec<u8> | String::from_utf8(s).unwrap(), but don't**
Vec<u8> -> &str    | &s if possible* else s.as_slice()
Vec<u8> -> String  | std::str::from_utf8(&s).unwrap(), but don't**
Vec<u8> -> &[u8]   | String::from_utf8(s).unwrap(), but don't**

* target should have explicit type (i.e., checker can't infer that)

** handle the error properly instead
*/

const BIT_USERNAME: u8 = 7;
const BIT_PASSWORD: u8 = 6;
const BIT_WILL_RETAIN: u8 = 5;
const BIT_WILL: u8 = 2;
const BIT_CLEAN_SESSION: u8 = 1;

const MQTT_VER: u8 = 4;

pub const PINGREQ: [u8; 2] = [0xC0, 0x00];
// Not used by the gateway loop: publishing state every interval is the
// keep-alive, and a broken connection is handled by reconnecting. Kept for
// the live tests and future use (commands, graceful shutdown).
#[allow(dead_code)]
pub const DISCONNECT: [u8; 2] = [0xE0, 0x00];

use std::io::{self, Read, Write};

use std::net::{SocketAddr, TcpStream};

use std::time::Duration;

pub fn connect(addr: &str, c: &Connect, timeout: Duration) -> io::Result<Client> {
    let sadr: SocketAddr = addr
        .parse()
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;

    let mut stream = TcpStream::connect_timeout(&sadr, timeout)?;
    stream.set_read_timeout(Some(timeout))?;
    let mut buf = Vec::new();
    encode_connect(c, &mut buf);
    stream.write_all(&buf)?;
    let code = read_connack(&mut stream)?;
    if code != 0 {
        return Err(io::Error::other(format!(
            "broker refused connection: code {code}"
        )));
    }

    Ok(Client { stream })
    // Ok(stream)
}

/// MQTT 3.1.1, 3.2: read a CONNACK and return its return code (0 = accepted).
pub fn read_connack<R: Read>(r: &mut R) -> io::Result<u8> {
    let mut buf = [0u8; 4];
    r.read_exact(&mut buf)?;

    if buf[0] != 0x20 || buf[1] != 0x02 {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "not a CONNACK"));
    }

    Ok(buf[3])
}

/// MQTT 3.1.1, 2.2.3: Remaining Length, 1-4 bytes, 7 bits per byte,
/// high bit set means "more bytes follow".
pub fn encode_remaining_length(len: usize, out: &mut Vec<u8>) {
    let mut x: usize = len;
    loop {
        let mut enc_byte: u8 = (x % 0x80) as u8;
        x /= 128;
        if x > 0 {
            enc_byte |= 0x80;
        }
        out.push(enc_byte);

        if x == 0 {
            break;
        }
    }
}

/// MQTT 3.1.1, 1.5.3: 2-byte big-endian length, then the UTF-8 bytes.
pub fn encode_str(s: &str, out: &mut Vec<u8>) {
    assert!(s.len() <= u16::MAX as usize);
    let len: u16 = s.len() as u16;
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(s.as_bytes());
}

/// MQTT 3.1.1, 1.5.3: 2-byte big-endian length, then the UTF-8 bytes.
pub fn encode_bytes<T: AsRef<[u8]>>(data: T, out: &mut Vec<u8>) {
    assert!(data.as_ref().len() <= u16::MAX as usize);
    let len: u16 = data.as_ref().len() as u16;
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(data.as_ref());
}

pub struct Will<'a> {
    pub topic: &'a str,
    pub message: &'a [u8],
    pub retain: bool,
}

pub struct Connect<'a> {
    pub client_id: &'a str,
    pub keep_alive_secs: u16,
    pub username: Option<&'a str>,
    pub password: Option<&'a [u8]>,
    pub will: Option<Will<'a>>,
}

pub fn encode_connect(c: &Connect, out: &mut Vec<u8>) {
    // client id, will topic, will message, username, password.
    out.push(0x10);

    let mut buf: Vec<u8> = Vec::new();

    // we fill later
    encode_str("MQTT", &mut buf);
    buf.push(MQTT_VER); // Ver.

    let will = c.will.as_ref();
    let mut flag: u8 = 1 << BIT_CLEAN_SESSION;
    flag |= u8::from(c.username.is_some()) << BIT_USERNAME;
    flag |= u8::from(c.password.is_some()) << BIT_PASSWORD;
    flag |= u8::from(will.is_some()) << BIT_WILL;
    flag |= u8::from(will.is_some_and(|w| w.retain)) << BIT_WILL_RETAIN;

    buf.push(flag);

    buf.extend_from_slice(&c.keep_alive_secs.to_be_bytes());

    encode_str(c.client_id, &mut buf);

    if let Some(w) = &c.will {
        encode_bytes(w.topic, &mut buf);
        encode_bytes(w.message, &mut buf);
    }

    if let Some(u) = &c.username {
        encode_bytes(u, &mut buf);
    }

    if let Some(p) = &c.password {
        encode_bytes(p, &mut buf);
    }

    let buf_len = buf.len();
    // out.push(buf_len as u8);
    encode_remaining_length(buf_len, out);
    out.extend_from_slice(&buf);
}

/// MQTT 3.1.1, 3.3: PUBLISH with QoS 0 (no packet identifier).
pub fn encode_publish(topic: &str, payload: &[u8], retain: bool, out: &mut Vec<u8>) {
    let publish_byte = 0x30 | u8::from(retain);
    let mut temp_buf = Vec::new();
    encode_bytes(topic, &mut temp_buf);
    temp_buf.extend_from_slice(payload);
    out.push(publish_byte);
    encode_remaining_length(temp_buf.len(), out);
    out.extend_from_slice(&temp_buf);
}

pub struct Client {
    stream: TcpStream,
}

impl Client {
    pub fn publish(&mut self, topic: &str, payload: &[u8], retain: bool) -> io::Result<()> {
        let mut buf = Vec::new();
        encode_publish(topic, payload, retain, &mut buf);
        self.stream.write_all(&buf)
    }

    // Same reason as DISCONNECT: exercised by the live tests, not by the loop.
    #[allow(dead_code)]
    pub fn ping(&mut self) -> io::Result<()> {
        self.stream.write_all(&PINGREQ)
    }

    #[allow(dead_code)]
    pub fn disconnect(mut self) -> io::Result<()> {
        self.stream.write_all(&DISCONNECT)
    }
}

#[cfg(test)]
mod connect_tests {
    use super::*;

    fn minimal(client_id: &str) -> Connect<'_> {
        Connect {
            client_id,
            keep_alive_secs: 60,
            username: None,
            password: None,
            will: None,
        }
    }

    fn encode(c: &Connect) -> Vec<u8> {
        let mut out = Vec::new();
        encode_connect(c, &mut out);
        out
    }

    /// Byte 9 is the connect flags byte when the remaining length fits in one byte:
    /// [0] type, [1] length, [2..8] "MQTT", [8] level, [9] flags.
    fn flags(c: &Connect) -> u8 {
        encode(c)[9]
    }

    #[test]
    fn connect_minimal() {
        assert_eq!(
            encode(&minimal("app")),
            vec![
                0x10, 0x0F, 0x00, 0x04, 0x4D, 0x51, 0x54, 0x54, 0x04, 0x02, 0x00, 0x3C, 0x00, 0x03,
                0x61, 0x70, 0x70
            ]
        );
    }

    #[test]
    fn connect_long_client_id_uses_two_byte_length() {
        let id = "a".repeat(200);
        let out = encode(&minimal(&id));
        // remaining length = 10 + 2 + 200 = 212 -> [0xD4, 0x01]
        assert_eq!(&out[..3], &[0x10, 0xD4, 0x01]);
        assert_eq!(out.len(), 3 + 212);
    }

    #[test]
    fn flags_clean_session_only() {
        assert_eq!(flags(&minimal("app")), 0b0000_0010);
    }

    #[test]
    fn flags_username() {
        let c = Connect {
            username: Some("u"),
            ..minimal("app")
        };
        assert_eq!(flags(&c), 0b1000_0010);
    }

    #[test]
    fn flags_username_and_password() {
        let c = Connect {
            username: Some("u"),
            password: Some(b"p"),
            ..minimal("app")
        };
        assert_eq!(flags(&c), 0b1100_0010);
    }

    #[test]
    fn flags_will_without_retain() {
        let w = Will {
            topic: "t",
            message: b"x",
            retain: false,
        };
        let c = Connect {
            will: Some(w),
            ..minimal("app")
        };
        assert_eq!(flags(&c), 0b0000_0110);
    }

    #[test]
    fn flags_will_with_retain() {
        let w = Will {
            topic: "t",
            message: b"x",
            retain: true,
        };
        let c = Connect {
            will: Some(w),
            ..minimal("app")
        };
        assert_eq!(flags(&c), 0b0010_0110);
    }

    #[test]
    fn flags_everything() {
        let w = Will {
            topic: "t",
            message: b"x",
            retain: true,
        };
        let c = Connect {
            username: Some("u"),
            password: Some(b"p"),
            will: Some(w),
            ..minimal("app")
        };
        assert_eq!(flags(&c), 0xE6);
    }

    #[test]
    fn full_packet_field_order() {
        // Payload order per 3.1.3: client id, will topic, will message, username, password.
        let c = Connect {
            client_id: "c",
            keep_alive_secs: 10,
            username: Some("u"),
            password: Some(b"p"),
            will: Some(Will {
                topic: "t",
                message: b"x",
                retain: true,
            }),
        };
        assert_eq!(
            encode(&c),
            vec![
                0x10, 0x19, // CONNECT, remaining length 25
                0x00, 0x04, 0x4D, 0x51, 0x54, 0x54, // "MQTT"
                0x04, // protocol level 3.1.1
                0xE6, // flags: user, password, will retain, will, clean session
                0x00, 0x0A, // keep alive 10 s
                0x00, 0x01, 0x63, // client id "c"
                0x00, 0x01, 0x74, // will topic "t"
                0x00, 0x01, 0x78, // will message "x"
                0x00, 0x01, 0x75, // username "u"
                0x00, 0x01, 0x70, // password "p"
            ]
        );
    }

    #[test]
    fn password_is_binary() {
        let c = Connect {
            username: Some("u"),
            password: Some(&[0xFF, 0x00]),
            ..minimal("app")
        };
        let out = encode(&c);
        assert_eq!(&out[out.len() - 4..], &[0x00, 0x02, 0xFF, 0x00]);
    }
}

#[cfg(test)]
mod encoding_tests {
    use super::*;

    fn rl(len: usize) -> Vec<u8> {
        let mut out = Vec::new();
        encode_remaining_length(len, &mut out);
        out
    }

    fn bytes<T: AsRef<[u8]>>(data: T) -> Vec<u8> {
        let mut out = Vec::new();
        encode_bytes(data, &mut out);
        out
    }

    // Remaining Length (2.2.3): every boundary where the byte count changes.

    #[test]
    fn remaining_length_one_byte() {
        assert_eq!(rl(0), vec![0x00]);
        assert_eq!(rl(127), vec![0x7F]);
    }

    #[test]
    fn remaining_length_two_bytes() {
        assert_eq!(rl(128), vec![0x80, 0x01]);
        assert_eq!(rl(321), vec![0xC1, 0x02]); // example from the spec
        assert_eq!(rl(16_383), vec![0xFF, 0x7F]);
    }

    #[test]
    fn remaining_length_three_and_four_bytes() {
        assert_eq!(rl(16_384), vec![0x80, 0x80, 0x01]);
        assert_eq!(rl(2_097_151), vec![0xFF, 0xFF, 0x7F]);
        assert_eq!(rl(2_097_152), vec![0x80, 0x80, 0x80, 0x01]);
        assert_eq!(rl(268_435_455), vec![0xFF, 0xFF, 0xFF, 0x7F]); // spec maximum
    }

    #[test]
    fn remaining_length_appends() {
        let mut out = vec![0x10];
        encode_remaining_length(15, &mut out);
        assert_eq!(out, vec![0x10, 0x0F]);
    }

    // Length-prefixed fields (1.5.3): the same rule for strings and binary data.

    #[test]
    fn bytes_from_str() {
        assert_eq!(bytes("MQTT"), vec![0x00, 0x04, 0x4D, 0x51, 0x54, 0x54]);
    }

    #[test]
    fn bytes_from_any_byte_container() {
        // The generic accepts every type that is AsRef<[u8]>, with the same result.
        let expected = vec![0x00, 0x02, 0x61, 0x62];
        assert_eq!(bytes(String::from("ab")), expected);
        assert_eq!(bytes(&b"ab"[..]), expected);
        assert_eq!(bytes(vec![0x61u8, 0x62]), expected);
        assert_eq!(bytes([0x61u8, 0x62]), expected);
    }

    #[test]
    fn bytes_empty() {
        assert_eq!(bytes(""), vec![0x00, 0x00]);
    }

    #[test]
    fn bytes_length_is_big_endian() {
        let out = bytes("a".repeat(300));
        assert_eq!(&out[..2], &[0x01, 0x2C]); // 300 = 0x012C, high byte first
        assert_eq!(out.len(), 2 + 300);
    }

    #[test]
    fn bytes_counts_bytes_not_chars() {
        // One character, two bytes in UTF-8.
        assert_eq!(bytes("\u{00e9}"), vec![0x00, 0x02, 0xC3, 0xA9]);
    }

    #[test]
    fn bytes_binary_is_not_utf8() {
        assert_eq!(bytes([0xFFu8, 0x00]), vec![0x00, 0x02, 0xFF, 0x00]);
    }

    #[test]
    fn bytes_maximum_length() {
        let out = bytes(vec![0u8; 65_535]);
        assert_eq!(&out[..2], &[0xFF, 0xFF]);
    }

    #[test]
    #[should_panic]
    fn bytes_too_long_panics() {
        bytes(vec![0u8; 65_536]);
    }

    #[test]
    fn bytes_appends() {
        let mut out = vec![0xAA];
        encode_bytes("ab", &mut out);
        assert_eq!(out, vec![0xAA, 0x00, 0x02, 0x61, 0x62]);
    }
}

#[cfg(test)]
mod connack_tests {
    use super::*;
    use std::io::ErrorKind;

    #[test]
    fn connack_accepted() {
        let mut input: &[u8] = &[0x20, 0x02, 0x00, 0x00];
        assert_eq!(read_connack(&mut input).unwrap(), 0);
    }

    #[test]
    fn connack_bad_credentials() {
        let mut input: &[u8] = &[0x20, 0x02, 0x00, 0x04];
        assert_eq!(read_connack(&mut input).unwrap(), 4);
    }

    #[test]
    fn connack_wrong_packet_type() {
        let mut input: &[u8] = &[0x30, 0x02, 0x00, 0x00];
        assert_eq!(
            read_connack(&mut input).unwrap_err().kind(),
            ErrorKind::InvalidData
        );
    }

    #[test]
    fn connack_wrong_length() {
        let mut input: &[u8] = &[0x20, 0x03, 0x00, 0x00];
        assert_eq!(
            read_connack(&mut input).unwrap_err().kind(),
            ErrorKind::InvalidData
        );
    }

    #[test]
    fn connack_truncated() {
        let mut input: &[u8] = &[0x20, 0x02, 0x00];
        assert_eq!(
            read_connack(&mut input).unwrap_err().kind(),
            ErrorKind::UnexpectedEof
        );
    }

    #[test]
    #[ignore]
    fn live_connect() {
        let pass = std::env::var("MQTT_PASS").expect("set MQTT_PASS");
        let c = Connect {
            client_id: "appliance-gw-test",
            keep_alive_secs: 60,
            username: Some("appliance"),
            password: Some(pass.as_bytes()),
            will: Some(Will {
                topic: "appliance/test/availability",
                message: b"offline",
                retain: false,
            }),
        };
        let host = std::env::var("MQTT_HOST").expect("set MQTT_HOST, e.g. 192.168.1.10:1883");
        let _stream = connect(&host, &c, Duration::from_secs(5)).unwrap();
        eprintln!("CONNACK ok");
    }
}

#[cfg(test)]
mod publish_tests {
    use super::*;

    fn publish(topic: &str, payload: &[u8], retain: bool) -> Vec<u8> {
        let mut out = Vec::new();
        encode_publish(topic, payload, retain, &mut out);
        out
    }

    #[test]
    fn publish_minimal() {
        assert_eq!(
            publish("a/b", b"hi", false),
            vec![
                0x30, 0x07, // PUBLISH QoS 0, remaining length 7
                0x00, 0x03, 0x61, 0x2F, 0x62, // topic "a/b"
                0x68, 0x69, // payload "hi", no length prefix
            ]
        );
    }

    #[test]
    fn publish_retain_sets_bit_0() {
        assert_eq!(publish("a/b", b"hi", true)[0], 0x31);
    }

    #[test]
    fn publish_empty_payload() {
        // An empty retained message deletes the retained message on the broker.
        assert_eq!(publish("t", b"", true), vec![0x31, 0x03, 0x00, 0x01, 0x74]);
    }

    #[test]
    fn publish_long_payload_uses_two_byte_length() {
        let payload = vec![0x41u8; 200];
        let out = publish("t", &payload, false);
        // remaining length = 2 + 1 + 200 = 203 -> [0xCB, 0x01]
        assert_eq!(&out[..3], &[0x30, 0xCB, 0x01]);
        assert_eq!(out.len(), 3 + 203);
    }

    #[test]
    fn fixed_packets() {
        assert_eq!(PINGREQ, [0xC0, 0x00]);
        assert_eq!(DISCONNECT, [0xE0, 0x00]);
    }
}

#[test]
#[ignore]
fn live_publish_and_disconnect() {
    let pass = std::env::var("MQTT_PASS").expect("set MQTT_PASS");
    let topic = "appliance/test/availability";
    let c = Connect {
        client_id: "appliance-gw-test",
        keep_alive_secs: 60,
        username: Some("appliance"),
        password: Some(pass.as_bytes()),
        will: Some(Will {
            topic,
            message: b"offline",
            retain: true,
        }),
    };

    let host = std::env::var("MQTT_HOST").expect("set MQTT_HOST, e.g. 192.168.1.10:1883");
    let mut client = connect(&host, &c, Duration::from_secs(5)).unwrap();

    client.publish(topic, b"online", true).unwrap();
    client.ping().unwrap();
    client.disconnect().unwrap();
    eprintln!("published online, disconnected");
}
