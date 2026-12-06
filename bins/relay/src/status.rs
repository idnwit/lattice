//! Status page: one HTML table of the live registrations (bins/relay/README.md, Status page).
//!
//! The engine lives in the serve loop, so a request crosses to it on a channel and back.
//! Read only: the page changes no relay state.

use lattice_relay_proto::PeerInfo;
use std::net::SocketAddr;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, oneshot};

/// A request for the live registrations: the serve loop answers on `reply`.
pub(crate) type Request = oneshot::Sender<Vec<PeerInfo>>;

/// Longest request head read (rule 3). Larger heads are refused.
const MAX_HEAD: usize = 2048;
/// Time allowed to send a request head before the connection is dropped (rule 4).
const HEAD_TIMEOUT: Duration = Duration::from_secs(5);

/// Facts shown above the table.
pub(crate) struct Header {
    pub(crate) version: String,
    pub(crate) udp: SocketAddr,
}

/// Accepts connections on `listen` and answers each one from the serve loop.
pub(crate) async fn serve(
    listen: SocketAddr,
    header: Header,
    requests: mpsc::Sender<Request>,
) -> anyhow::Result<()> {
    let listener = TcpListener::bind(listen)
        .await
        .map_err(|e| anyhow::anyhow!("bind status {listen}: {e}"))?;
    tracing::info!(addr = %listener.local_addr()?, "status page listening");
    let header = std::sync::Arc::new(header);
    loop {
        let (stream, _) = match listener.accept().await {
            Ok(got) => got,
            Err(e) => {
                tracing::debug!(error = %e, "status accept failed");
                continue;
            }
        };
        let requests = requests.clone();
        let header = header.clone();
        tokio::spawn(async move {
            if let Err(e) = answer(stream, &header, &requests).await {
                tracing::debug!(error = %e, "status request failed");
            }
        });
    }
}

/// Reads one request head, answers `GET /` with the table, anything else with an error code.
async fn answer(
    mut stream: TcpStream,
    header: &Header,
    requests: &mpsc::Sender<Request>,
) -> anyhow::Result<()> {
    let head = match tokio::time::timeout(HEAD_TIMEOUT, read_head(&mut stream)).await {
        Ok(Ok(head)) => head,
        Ok(Err(_)) | Err(_) => {
            return respond(&mut stream, 400, "text/plain", "bad request\n").await;
        }
    };
    let line = head.lines().next().unwrap_or_default();
    let mut parts = line.split_whitespace();
    let (method, path) = (parts.next(), parts.next());
    match (method, path) {
        (Some("GET"), Some("/" | "/status")) => {
            let (tx, rx) = oneshot::channel();
            requests
                .send(tx)
                .await
                .map_err(|_| anyhow::anyhow!("serve loop gone"))?;
            let peers = rx.await.map_err(|_| anyhow::anyhow!("serve loop gone"))?;
            let body = render(header, &peers);
            respond(&mut stream, 200, "text/html; charset=utf-8", &body).await
        }
        (Some("GET"), _) => respond(&mut stream, 404, "text/plain", "not found\n").await,
        _ => respond(&mut stream, 405, "text/plain", "method not allowed\n").await,
    }
}

/// Reads until the blank line that ends the head, at most [`MAX_HEAD`] bytes.
async fn read_head(stream: &mut TcpStream) -> std::io::Result<String> {
    let mut buf = Vec::with_capacity(512);
    let mut chunk = [0u8; 512];
    loop {
        let n = stream.read(&mut chunk).await?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
        if buf.windows(4).any(|w| w == b"\r\n\r\n") || buf.len() > MAX_HEAD {
            break;
        }
    }
    if buf.len() > MAX_HEAD {
        return Err(std::io::Error::other("head too large"));
    }
    String::from_utf8(buf).map_err(|_| std::io::Error::other("head is not UTF-8"))
}

async fn respond(stream: &mut TcpStream, code: u16, kind: &str, body: &str) -> anyhow::Result<()> {
    let reason = match code {
        200 => "OK",
        400 => "Bad Request",
        404 => "Not Found",
        _ => "Method Not Allowed",
    };
    let out = format!(
        "HTTP/1.1 {code} {reason}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(out.as_bytes()).await?;
    stream.shutdown().await?;
    Ok(())
}

/// The page: header facts, then one row per live registration.
pub(crate) fn render(header: &Header, peers: &[PeerInfo]) -> String {
    let mut out = String::new();
    out.push_str("<!doctype html><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width\">");
    out.push_str("<title>lattice relay</title><style>body{font:14px ui-monospace,monospace;margin:16px}table{border-collapse:collapse}td,th{padding:4px 10px;border-bottom:1px solid #8884;text-align:left}</style>");
    out.push_str(&format!(
        "<h1>lattice relay</h1><p>version {} · udp {} · {} registration(s)</p>",
        esc(&header.version),
        header.udp,
        peers.len()
    ));
    out.push_str("<table><tr><th>node id</th><th>address</th><th>registered</th><th>last keepalive</th><th>expires in</th></tr>");
    for p in peers {
        out.push_str(&format!(
            "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
            p.node_id,
            p.addr,
            secs(p.since),
            secs(p.last_keepalive),
            secs(p.expires_in),
        ));
    }
    out.push_str("</table><p>Latency is not measured here: the relay sees keepalives only. Each node measures its own RTT (Test relay).</p>");
    out
}

fn secs(d: Duration) -> String {
    format!("{}s", d.as_secs())
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

#[cfg(test)]
mod tests {
    use super::*;
    use lattice_key::{NodeKey, SecretKeyBytes};

    #[test]
    fn render_shows_the_header_and_one_row_per_registration() {
        let header = Header {
            version: "0.1.0".to_owned(),
            udp: SocketAddr::from(([127, 0, 0, 1], 7400)),
        };
        let node = NodeKey::from_secret(SecretKeyBytes::new([1; 32])).node_id();
        let peer = PeerInfo {
            node_id: node,
            addr: SocketAddr::from(([192, 0, 2, 1], 5555)),
            since: Duration::from_secs(12),
            last_keepalive: Duration::from_secs(3),
            expires_in: Duration::from_secs(80),
        };
        let page = render(&header, std::slice::from_ref(&peer));
        assert!(page.contains("<th>node id</th>"), "case=table header");
        assert!(page.contains("1 registration(s)"), "case=count");
        assert!(
            page.contains(&format!("<td>{node}</td>")),
            "case=node id row"
        );
        assert!(page.contains("<td>192.0.2.1:5555</td>"), "case=addr row");
        assert!(
            page.contains("<td>12s</td><td>3s</td><td>80s</td>"),
            "case=ages row"
        );
    }

    #[test]
    fn render_escapes_the_header_version() {
        let header = Header {
            version: "<x>".to_owned(),
            udp: SocketAddr::from(([127, 0, 0, 1], 7400)),
        };
        let page = render(&header, &[]);
        assert!(page.contains("version &lt;x&gt;"), "case=escaped");
        assert!(page.contains("0 registration(s)"), "case=empty");
    }
}
