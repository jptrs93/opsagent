//! The public web UI and the software releases served by a self-hosted primary.
use super::*;
use futures_util::TryStreamExt;
use http_body_util::Full;
use std::path::{Path, PathBuf};
use tokio::fs::File;
use tokio_util::io::ReaderStream;

#[derive(Debug)]
pub struct Site {
    pub web: PathBuf,
    pub releases: Option<PathBuf>,
}

fn mime(path: &Path) -> &'static str {
    match path.extension().and_then(|v| v.to_str()) {
        Some("html") => "text/html; charset=utf-8",
        Some("js" | "mjs") => "text/javascript; charset=utf-8",
        Some("css") => "text/css",
        Some("wasm") => "application/wasm",
        Some("json") => "application/json",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("woff2") => "font/woff2",
        Some("ico") => "image/x-icon",
        Some("sha256" | "txt") => "text/plain",
        _ => "application/octet-stream",
    }
}

impl Site {
    pub(super) async fn respond(&self, req: &Request<Incoming>) -> Response<Body> {
        if !matches!(*req.method(), Method::GET | Method::HEAD) {
            return status(StatusCode::METHOD_NOT_ALLOWED);
        }
        let path = req.uri().path();
        let head = req.method() == Method::HEAD;
        if path == "/health" {
            let text = "ok\n";
            let body = if head {
                empty()
            } else {
                Full::new(Bytes::from_static(text.as_bytes()))
                    .map_err(|e| match e {})
                    .boxed_unsync()
            };
            return Response::builder()
                .header(header::CONTENT_TYPE, "text/plain")
                .header(header::CONTENT_LENGTH, text.len())
                .body(body)
                .unwrap();
        }
        if path.split('/').any(|p| p.starts_with('.')) {
            return status(StatusCode::NOT_FOUND);
        }
        // Let a fresh host fetch the installer using just uname -m.
        let path = if let Some(machine) = path.strip_prefix("/download/opendeploy-node-") {
            let Some(root) = &self.releases else {
                return status(StatusCode::NOT_FOUND);
            };
            let arch = match machine {
                "aarch64" | "arm64" => "arm64",
                "x86_64" => "amd64",
                _ => return status(StatusCode::NOT_FOUND),
            };
            let version = option_env!("OPENDEPLOY_VERSION").unwrap_or(env!("CARGO_PKG_VERSION"));
            root.join(format!("opendeploy-node-{version}-linux-{arch}"))
        } else if let Some(name) = path.strip_prefix("/releases/") {
            let Some(root) = &self.releases else {
                return status(StatusCode::NOT_FOUND);
            };
            if name.contains('/') || !name.starts_with("opendeploy-") {
                return status(StatusCode::NOT_FOUND);
            }
            root.join(name)
        } else if Path::new(path).extension().is_none()
            || matches!(
                path.split('/').nth(1),
                Some("invite" | "recover" | "node-invite" | "recovery")
            )
            || req
                .headers()
                .get(header::ACCEPT)
                .and_then(|v| v.to_str().ok())
                .is_some_and(|v| v.contains("text/html"))
        {
            self.web.join("index.html")
        } else {
            self.web.join(path.trim_start_matches('/'))
        };
        let Ok(file) = File::open(&path).await else {
            return status(StatusCode::NOT_FOUND);
        };
        let Ok(info) = file.metadata().await else {
            return status(StatusCode::INTERNAL_SERVER_ERROR);
        };
        if !info.is_file() {
            return status(StatusCode::NOT_FOUND);
        }
        let body = if head {
            empty()
        } else {
            let frames = ReaderStream::new(file).map_ok(Frame::data);
            StreamBody::new(frames).boxed_unsync()
        };
        Response::builder()
            .header(header::CONTENT_TYPE, mime(&path))
            .header(header::CONTENT_LENGTH, info.len())
            .header(header::CACHE_CONTROL, "no-cache")
            .body(body)
            .unwrap()
    }
}

pub async fn serve(
    listener: TcpListener,
    tls: Option<TlsAcceptor>,
    gateway: Gateway,
    tenant: [u8; 32],
    site: Arc<Site>,
) -> io::Result<()> {
    let permits = Arc::new(Semaphore::new(256));
    loop {
        let permit = permits.clone().acquire_owned().await.unwrap();
        let (socket, remote) = listener.accept().await?;
        let Some(accepted) = gateway.accept(Listener::Public, remote.ip()) else {
            continue;
        };
        let (tls, site, gateway) = (tls.clone(), site.clone(), gateway.clone());
        tokio::spawn(async move {
            let _accepted = accepted;
            let route = move |_: &str| Some((tenant, Peer::Client));
            if let Some(tls) = tls {
                let Ok(Ok(stream)) = timeout(HANDSHAKE, tls.accept(socket)).await else {
                    return;
                };
                drop(permit);
                let _ = connection(stream, gateway, remote.ip(), route, Some(site), "https").await;
            } else {
                drop(permit);
                let _ = connection(socket, gateway, remote.ip(), route, Some(site), "http").await;
            }
        });
    }
}
