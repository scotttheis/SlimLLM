//! A tiny fake HTTP server for the get tests.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// One answer of the fake server.
#[derive(Clone)]
pub struct Reply {
    pub status: u16,
    pub body: Vec<u8>,
    pub delay: Duration,
}

/// A tiny HTTP server: `routes` maps a path to a reply; honours `Range: bytes=N-`.
pub async fn serve(routes: Vec<(String, Reply)>) -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&seen);
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
            let routes = routes.clone();
            let log = Arc::clone(&log);
            tokio::spawn(async move {
                let mut buffer = vec![0u8; 8192];
                let n = socket.read(&mut buffer).await.unwrap_or(0);
                let text = String::from_utf8_lossy(&buffer[..n]).to_string();
                let path = text.split_whitespace().nth(1).unwrap_or("/").to_owned();
                let range = text
                    .lines()
                    .find_map(|l| {
                        l.to_ascii_lowercase()
                            .strip_prefix("range: bytes=")
                            .map(str::to_owned)
                    })
                    .and_then(|r| r.trim_end_matches('-').trim().parse::<usize>().ok());
                log.lock().unwrap().push(format!("{path} range={range:?}"));
                let Some((_, reply)) = routes.iter().find(|(p, _)| *p == path) else {
                    let _ = socket
                        .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                        .await;
                    return;
                };
                tokio::time::sleep(reply.delay).await;
                let (code, text, body) = match (reply.status, range) {
                    (200, Some(from)) => (206, "Partial Content", reply.body[from..].to_vec()),
                    (200, None) => (200, "OK", reply.body.clone()),
                    (other, _) => (other, "No", Vec::new()),
                };
                let head = format!(
                    "HTTP/1.1 {code} {text}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = socket.write_all(head.as_bytes()).await;
                let _ = socket.write_all(&body).await;
            });
        }
    });
    (format!("http://{address}"), seen)
}

pub fn ok(body: &[u8]) -> Reply {
    Reply {
        status: 200,
        body: body.to_vec(),
        delay: Duration::ZERO,
    }
}
