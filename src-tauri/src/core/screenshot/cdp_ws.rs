use std::sync::atomic::{AtomicU64, Ordering};

use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine;
use chrono::Utc;
use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

const MAX_WS_FRAME_BYTES: usize = 64 * 1024 * 1024;

pub(crate) fn extract_devtools_ws_url(line: &str) -> Option<String> {
    let marker = "DevTools listening on ";
    let idx = line.find(marker)?;
    let url = line[idx + marker.len()..].trim();
    if url.starts_with("ws://") {
        Some(url.to_string())
    } else {
        None
    }
}

pub(crate) fn parse_loopback_ws_url(ws_url: &str) -> Result<(String, u16, String), String> {
    let rest = ws_url
        .strip_prefix("ws://")
        .ok_or_else(|| format!("Expected ws:// URL, got {ws_url:?}"))?;
    let (authority, path) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, "/"),
    };
    let (host, port_str) = authority
        .rsplit_once(':')
        .ok_or_else(|| format!("Missing port in WebSocket URL {ws_url:?}"))?;
    if host != "127.0.0.1" && host != "localhost" && host != "[::1]" {
        return Err(format!("Refusing non-loopback CDP host: {host:?}"));
    }
    let port: u16 = port_str
        .parse()
        .map_err(|_| format!("Invalid port in WebSocket URL {ws_url:?}"))?;
    Ok((host.to_string(), port, path.to_string()))
}

fn next_mask_bytes() -> [u8; 4] {
    static COUNTER: AtomicU64 = AtomicU64::new(1);
    let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = Utc::now().timestamp_nanos_opt().unwrap_or(0) as u64;
    let mixed = nanos
        .wrapping_mul(0x9E37_79B9_7F4A_7C15)
        .wrapping_add(seq.wrapping_mul(0xBF58_476D_1CE4_E5B9));
    let b = mixed.to_le_bytes();
    [b[0] ^ b[4], b[1] ^ b[5], b[2] ^ b[6], b[3] ^ b[7]]
}

pub(crate) fn encode_client_frame(opcode: u8, payload: &[u8], mask: [u8; 4]) -> Vec<u8> {
    let len = payload.len();
    let header_len = 2 + if len < 126 {
        0
    } else if len <= u16::MAX as usize {
        2
    } else {
        8
    } + 4;
    let mut out = Vec::with_capacity(header_len + len);
    out.push(0x80 | (opcode & 0x0f));
    if len < 126 {
        out.push(0x80 | (len as u8));
    } else if len <= u16::MAX as usize {
        out.push(0x80 | 126);
        out.extend_from_slice(&(len as u16).to_be_bytes());
    } else {
        out.push(0x80 | 127);
        out.extend_from_slice(&(len as u64).to_be_bytes());
    }
    out.extend_from_slice(&mask);
    for (i, &b) in payload.iter().enumerate() {
        out.push(b ^ mask[i & 3]);
    }
    out
}

/// Minimal RFC 6455 loopback-only WebSocket client for Chrome DevTools Protocol.
pub(crate) struct CdpWs {
    stream: TcpStream,
    read_buf: Vec<u8>,
}

impl CdpWs {
    pub(crate) async fn connect(ws_url: &str) -> Result<Self, String> {
        let (host, port, path) = parse_loopback_ws_url(ws_url)?;
        let dial_host = host.trim_start_matches('[').trim_end_matches(']');
        let mut stream = TcpStream::connect((dial_host, port))
            .await
            .map_err(|e| format!("CDP TCP connect failed: {e}"))?;
        let _ = stream.set_nodelay(true);

        let mut key_raw = [0u8; 16];
        for chunk in key_raw.chunks_exact_mut(4) {
            chunk.copy_from_slice(&next_mask_bytes());
        }
        let ws_key = BASE64.encode(key_raw);
        let req = format!(
            "GET {path} HTTP/1.1\r\n\
             Host: {host}:{port}\r\n\
             Upgrade: websocket\r\n\
             Connection: Upgrade\r\n\
             Sec-WebSocket-Key: {ws_key}\r\n\
             Sec-WebSocket-Version: 13\r\n\r\n"
        );
        stream
            .write_all(req.as_bytes())
            .await
            .map_err(|e| format!("CDP WS handshake write failed: {e}"))?;
        stream
            .flush()
            .await
            .map_err(|e| format!("CDP WS handshake flush failed: {e}"))?;

        let mut buf = Vec::with_capacity(1024);
        let mut tmp = [0u8; 1024];
        let header_end = loop {
            let n = stream
                .read(&mut tmp)
                .await
                .map_err(|e| format!("CDP WS handshake read failed: {e}"))?;
            if n == 0 {
                return Err("CDP WS closed during handshake".to_string());
            }
            buf.extend_from_slice(&tmp[..n]);
            if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                break pos + 4;
            }
            if buf.len() > 16 * 1024 {
                return Err("CDP WS handshake response too large".to_string());
            }
        };
        let header_str = String::from_utf8_lossy(&buf[..header_end]);
        let status_line = header_str.lines().next().unwrap_or("");
        if !status_line.contains(" 101 ") {
            return Err(format!("CDP WS upgrade rejected: {status_line}"));
        }
        Ok(Self {
            stream,
            read_buf: buf[header_end..].to_vec(),
        })
    }

    async fn read_exact_buffered(&mut self, n: usize) -> Result<Vec<u8>, String> {
        while self.read_buf.len() < n {
            let mut chunk = [0u8; 16 * 1024];
            let got = self
                .stream
                .read(&mut chunk)
                .await
                .map_err(|e| format!("CDP WS read error: {e}"))?;
            if got == 0 {
                return Err("CDP WS connection closed".to_string());
            }
            self.read_buf.extend_from_slice(&chunk[..got]);
        }
        Ok(self.read_buf.drain(..n).collect())
    }

    async fn send_frame(&mut self, opcode: u8, payload: &[u8]) -> Result<(), String> {
        let frame = encode_client_frame(opcode, payload, next_mask_bytes());
        self.stream
            .write_all(&frame)
            .await
            .map_err(|e| format!("CDP WS write error: {e}"))?;
        self.stream
            .flush()
            .await
            .map_err(|e| format!("CDP WS flush error: {e}"))
    }

    pub(crate) async fn send_json(&mut self, value: &Value) -> Result<(), String> {
        let text = serde_json::to_string(value)
            .map_err(|e| format!("CDP JSON serialize error: {e}"))?;
        self.send_frame(0x1, text.as_bytes()).await
    }

    pub(crate) async fn recv_json(&mut self) -> Result<Value, String> {
        let mut assembled: Vec<u8> = Vec::new();
        loop {
            let hdr = self.read_exact_buffered(2).await?;
            let fin = (hdr[0] & 0x80) != 0;
            let opcode = hdr[0] & 0x0f;
            let masked = (hdr[1] & 0x80) != 0;
            let len_code = hdr[1] & 0x7f;
            let payload_len: usize = match len_code {
                0..=125 => len_code as usize,
                126 => {
                    let b = self.read_exact_buffered(2).await?;
                    u16::from_be_bytes([b[0], b[1]]) as usize
                }
                127 => {
                    let b = self.read_exact_buffered(8).await?;
                    u64::from_be_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]) as usize
                }
                _ => unreachable!(),
            };
            if assembled.len().saturating_add(payload_len) > MAX_WS_FRAME_BYTES {
                return Err("CDP WS frame exceeded size limit".to_string());
            }
            let mask_key = if masked {
                let m = self.read_exact_buffered(4).await?;
                Some([m[0], m[1], m[2], m[3]])
            } else {
                None
            };
            let mut payload = self.read_exact_buffered(payload_len).await?;
            if let Some(mk) = mask_key {
                for (i, b) in payload.iter_mut().enumerate() {
                    *b ^= mk[i & 3];
                }
            }
            match opcode {
                0x8 => return Err("CDP WS received close frame".to_string()),
                0x9 => {
                    let _ = self.send_frame(0xA, &payload).await;
                    continue;
                }
                0xA => continue,
                0x0 | 0x1 | 0x2 => {
                    assembled.extend_from_slice(&payload);
                    if fin {
                        return serde_json::from_slice(&assembled)
                            .map_err(|e| format!("CDP JSON parse error: {e}"));
                    }
                }
                other => return Err(format!("Unsupported CDP WS opcode: {other}")),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_loopback_ws_urls_and_rejects_remote_hosts() {
        let (h, p, path) =
            parse_loopback_ws_url("ws://127.0.0.1:9222/devtools/browser/abc").unwrap();
        assert_eq!(
            (h.as_str(), p, path.as_str()),
            ("127.0.0.1", 9222, "/devtools/browser/abc")
        );

        assert!(parse_loopback_ws_url("ws://example.com:9222/devtools").is_err());
        assert!(parse_loopback_ws_url("http://127.0.0.1:9222/devtools").is_err());
        assert_eq!(
            extract_devtools_ws_url(
                "\nDevTools listening on ws://127.0.0.1:51234/devtools/browser/xyz\r\n"
            ),
            Some("ws://127.0.0.1:51234/devtools/browser/xyz".to_string())
        );
    }

    #[test]
    fn encodes_masked_rfc6455_frames_for_small_and_medium_payloads() {
        let mask = [0x11, 0x22, 0x33, 0x44];
        let frame = encode_client_frame(0x1, b"hello", mask);
        assert_eq!(frame[0], 0x81);
        assert_eq!(frame[1], 0x80 | 5);
        assert_eq!(&frame[2..6], &mask);
        let unmasked: Vec<u8> = frame[6..]
            .iter()
            .enumerate()
            .map(|(i, b)| b ^ mask[i & 3])
            .collect();
        assert_eq!(unmasked, b"hello");

        let medium = vec![b'a'; 300];
        let med_frame = encode_client_frame(0x1, &medium, mask);
        assert_eq!(med_frame[0], 0x81);
        assert_eq!(med_frame[1], 0x80 | 126);
        assert_eq!(u16::from_be_bytes([med_frame[2], med_frame[3]]), 300);
        assert_eq!(med_frame.len(), 2 + 2 + 4 + 300);
    }
}
