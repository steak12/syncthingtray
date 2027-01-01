//! Tiny local HTTP proxy that adds the Syncthing user name and password.
//!
//! Browsers no longer send the credentials of `http://user:pass@host` in the
//! page requests (Chromium and Edge strip them). The application listens on
//! `127.0.0.1`, forwards each request to the Syncthing GUI with an
//! `Authorization: Basic` header, and opens the local address in the browser.
//! The real password never appears in the URL, the history or the logs.

use std::net::SocketAddr;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::runtime::Handle;

/// One proxy started for a connection and its credentials.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CachedProxy {
    pub target: String,
    pub username: String,
    pub password: String,
    pub url: String,
}

/// Returns the local address of the proxy for these settings, or starts one.
pub fn url_for(
    cache: &mut Option<CachedProxy>,
    runtime: &Handle,
    target: &str,
    username: &str,
    password: &str,
) -> Result<String, String> {
    if let Some(entry) = cache {
        if entry.target == target && entry.username == username && entry.password == password {
            return Ok(entry.url.clone());
        }
    }
    let url = start(runtime, target, username, password)?;
    *cache = Some(CachedProxy {
        target: target.to_string(),
        username: username.to_string(),
        password: password.to_string(),
        url: url.clone(),
    });
    Ok(url)
}

/// Starts a proxy on a free local port for the HTTP address `target`.
pub fn start(
    runtime: &Handle,
    target: &str,
    username: &str,
    password: &str,
) -> Result<String, String> {
    let parsed = url::Url::parse(target.trim()).map_err(|err| err.to_string())?;
    if parsed.scheme() != "http" {
        return Err(format!("schéma non pris en charge : {}", parsed.scheme()));
    }
    let host = parsed
        .host_str()
        .ok_or_else(|| "adresse sans nom d'hôte".to_string())?
        .trim_matches(['[', ']'])
        .to_string();
    let port = parsed.port_or_known_default().unwrap_or(80);
    let host_header = match parsed.host_str() {
        Some(host) if port != 80 => format!("{host}:{port}"),
        Some(host) => host.to_string(),
        None => host.clone(),
    };
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).map_err(|err| err.to_string())?;
    listener
        .set_nonblocking(true)
        .map_err(|err| err.to_string())?;
    let addr: SocketAddr = listener.local_addr().map_err(|err| err.to_string())?;
    let _guard = runtime.enter();
    let listener = TcpListener::from_std(listener).map_err(|err| err.to_string())?;
    let credentials = base64(format!("{username}:{password}").as_bytes());
    runtime.spawn(async move {
        loop {
            let Ok((client, _)) = listener.accept().await else {
                break;
            };
            let host = host.clone();
            let host_header = host_header.clone();
            let credentials = credentials.clone();
            tokio::spawn(async move {
                let _ = proxy_connection(client, &host, port, &host_header, &credentials).await;
            });
        }
    });
    Ok(format!("http://127.0.0.1:{}/", addr.port()))
}

/// Forwards one browser connection to the Syncthing GUI with credentials.
async fn proxy_connection(
    mut client: TcpStream,
    host: &str,
    port: u16,
    host_header: &str,
    credentials: &str,
) -> std::io::Result<()> {
    let mut buffer = Vec::with_capacity(4096);
    let mut chunk = [0u8; 4096];
    let header_end = loop {
        if let Some(index) = find_bytes(&buffer, b"\r\n\r\n") {
            break index + 4;
        }
        if buffer.len() > 64 * 1024 {
            return Ok(());
        }
        let read = client.read(&mut chunk).await?;
        if read == 0 {
            return Ok(());
        }
        buffer.extend_from_slice(&chunk[..read]);
    };
    let head = String::from_utf8_lossy(&buffer[..header_end]).to_string();
    let mut lines = head.split("\r\n");
    let request_line = lines.next().unwrap_or("");
    if request_line.is_empty() {
        return Ok(());
    }
    let mut kept = String::new();
    let mut upgrade = false;
    let mut connection_value: Option<String> = None;
    for line in lines {
        if line.is_empty() {
            break;
        }
        let lower = line.to_ascii_lowercase();
        if lower.starts_with("host:")
            || lower.starts_with("authorization:")
            || lower.starts_with("proxy-connection:")
        {
            continue;
        }
        if lower.starts_with("connection:") {
            let value = line["connection:".len()..].trim().to_string();
            if lower.contains("upgrade") {
                upgrade = true;
            }
            connection_value = Some(value);
            continue;
        }
        if lower.starts_with("upgrade:") {
            upgrade = true;
        }
        kept.push_str(line);
        kept.push_str("\r\n");
    }
    // One request per browser connection, so every request gets the
    // credentials. WebSocket upgrades keep their connection alive.
    let connection_header = if upgrade {
        connection_value.unwrap_or_else(|| "Upgrade".to_string())
    } else {
        "close".to_string()
    };
    let mut request = String::new();
    request.push_str(request_line);
    request.push_str("\r\n");
    request.push_str(&kept);
    request.push_str(&format!("Host: {host_header}\r\n"));
    request.push_str(&format!("Authorization: Basic {credentials}\r\n"));
    request.push_str(&format!("Connection: {connection_header}\r\n\r\n"));

    let mut upstream = TcpStream::connect((host, port)).await?;
    upstream.write_all(request.as_bytes()).await?;
    upstream.write_all(&buffer[header_end..]).await?;
    tokio::io::copy_bidirectional(&mut upstream, &mut client).await?;
    Ok(())
}

fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

fn base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let first = chunk[0] as u32;
        let second = chunk.get(1).copied().unwrap_or(0) as u32;
        let third = chunk.get(2).copied().unwrap_or(0) as u32;
        let value = (first << 16) | (second << 8) | third;
        out.push(TABLE[((value >> 18) & 63) as usize] as char);
        out.push(TABLE[((value >> 12) & 63) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((value >> 6) & 63) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(value & 63) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_matches_the_standard() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"moi:secret"), "bW9pOnNlY3JldA==");
    }

    #[test]
    fn proxy_adds_the_authorization_header() {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .unwrap();
        // Mock Syncthing GUI that requires basic auth.
        let upstream = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let upstream_port = upstream.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = upstream.accept().unwrap();
            let mut data = Vec::new();
            let mut buf = [0u8; 1024];
            loop {
                let n = std::io::Read::read(&mut stream, &mut buf).unwrap();
                if n == 0 {
                    break;
                }
                data.extend_from_slice(&buf[..n]);
                if data.windows(4).any(|w| w == b"\r\n\r\n") {
                    break;
                }
            }
            let text = String::from_utf8_lossy(&data).to_lowercase();
            assert!(
                text.contains("authorization: basic bw9ponnly3jlda=="),
                "{text}"
            );
            let body = "connecté";
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = std::io::Write::write_all(&mut stream, response.as_bytes());
        });
        let proxy_url = start(
            runtime.handle(),
            &format!("http://127.0.0.1:{upstream_port}"),
            "moi",
            "secret",
        )
        .unwrap();
        let addr = proxy_url
            .trim_start_matches("http://")
            .trim_end_matches('/')
            .to_string();
        let mut client = std::net::TcpStream::connect(addr).unwrap();
        std::io::Write::write_all(&mut client, b"GET / HTTP/1.1\r\nHost: localhost\r\n\r\n")
            .unwrap();
        let mut response = String::new();
        std::io::Read::read_to_string(&mut client, &mut response).unwrap();
        assert!(response.contains("connecté"), "{response}");
        server.join().unwrap();
    }
}
