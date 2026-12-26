//! The public web UI and the software releases served by a self-hosted primary.
use super::*;
use futures_util::TryStreamExt;
use http_body_util::Full;
use hyper::header::{HeaderMap, HeaderValue};
use std::{
    borrow::Cow,
    path::{Path, PathBuf},
};
use tokio::fs::File;
use tokio_util::io::ReaderStream;

/// A file of the browser build the binary holds, with the forms the
/// build compressed.
#[derive(Debug)]
pub struct Held {
    pub name: &'static str,
    pub plain: &'static [u8],
    pub brotli: Option<&'static [u8]>,
    pub gzip: Option<&'static [u8]>,
}

/// The browser build the binary holds. A release build holds one, so an
/// upgrade of the node replaces it with the node.
pub static EMBEDDED: &[Held] = include!(concat!(env!("OUT_DIR"), "/web.rs"));

const FOREVER: &str = "public, max-age=31536000, immutable";

#[derive(Debug)]
pub struct Site {
    /// The browser-facing origin may terminate TLS at a reverse proxy.
    pub public_origin: Option<String>,
    /// A directory served in place of the browser build the binary holds.
    pub web: Option<PathBuf>,
    pub releases: Option<PathBuf>,
    /// Where the files of every published release are. A request for the
    /// node of an architecture the directory does not hold is sent there.
    pub published: &'static str,
}

/// Whether a request takes an answer in a content coding.
fn takes(headers: &HeaderMap, coding: &str) -> bool {
    headers
        .get_all(header::ACCEPT_ENCODING)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .any(|item| {
            let mut parts = item.split(';').map(str::trim);
            parts.next() == Some(coding)
                && !parts.any(|p| {
                    p.strip_prefix("q=")
                        .and_then(|q| q.parse::<f32>().ok())
                        .is_some_and(|q| q == 0.0)
                })
        })
}

/// How long a browser keeps a file of the browser build. The build names a
/// file under `assets/` by its content, so the file of a name never changes.
fn kept(name: &str) -> &'static str {
    if name.starts_with("assets/") {
        FOREVER
    } else {
        "no-cache"
    }
}

fn file(held: &'static Held, head: bool, headers: &HeaderMap) -> Response<Body> {
    let (bytes, coding) = match (held.brotli, held.gzip) {
        (Some(bytes), _) if takes(headers, "br") => (bytes, Some("br")),
        (_, Some(bytes)) if takes(headers, "gzip") => (bytes, Some("gzip")),
        _ => (held.plain, None),
    };
    let body = if head {
        empty()
    } else {
        Full::new(Bytes::from_static(bytes))
            .map_err(|e| match e {})
            .boxed_unsync()
    };
    let mut response = Response::builder()
        .header(header::CONTENT_TYPE, mime(Path::new(held.name)))
        .header(header::CONTENT_LENGTH, bytes.len())
        .header(header::CACHE_CONTROL, kept(held.name))
        .header(header::VARY, "accept-encoding")
        .body(body)
        .unwrap();
    if let Some(coding) = coding {
        response
            .headers_mut()
            .insert(header::CONTENT_ENCODING, HeaderValue::from_static(coding));
    }
    response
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
    /// The path of a file of the browser build in the directory, or the
    /// answer from the build the binary holds.
    fn page(&self, name: &str, head: bool, headers: &HeaderMap) -> Result<PathBuf, Response<Body>> {
        match &self.web {
            Some(dir) => Ok(dir.join(name)),
            None => Err(EMBEDDED.iter().find(|held| held.name == name).map_or_else(
                || status(StatusCode::NOT_FOUND),
                |held| file(held, head, headers),
            )),
        }
    }

    pub(super) async fn respond(&self, req: &Request<Incoming>) -> Response<Body> {
        if !matches!(*req.method(), Method::GET | Method::HEAD) {
            return status(StatusCode::METHOD_NOT_ALLOWED);
        }
        let path = req.uri().path();
        let head = req.method() == Method::HEAD;
        let mut page = None;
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
        if let Some(page) = agent_pages::page(path) {
            let length = page.body.len();
            let body = if head {
                empty()
            } else {
                let bytes = match page.body {
                    Cow::Borrowed(bytes) => Bytes::from_static(bytes),
                    Cow::Owned(bytes) => Bytes::from(bytes),
                };
                Full::new(bytes).map_err(|e| match e {}).boxed_unsync()
            };
            return Response::builder()
                .header(header::CONTENT_TYPE, page.media)
                .header(header::CONTENT_LENGTH, length)
                .header(header::CACHE_CONTROL, "no-cache")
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
            let name = format!("opendeploy-node-{version}-linux-{arch}");
            if !root.join(&name).is_file() {
                return Response::builder()
                    .status(StatusCode::FOUND)
                    .header(
                        header::LOCATION,
                        format!("{}/{version}/{name}", self.published),
                    )
                    .body(empty())
                    .unwrap();
            }
            root.join(name)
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
            page = Some("index.html");
            match self.page("index.html", head, req.headers()) {
                Ok(path) => path,
                Err(response) => return response,
            }
        } else {
            let name = path.trim_start_matches('/');
            page = Some(name);
            match self.page(name, head, req.headers()) {
                Ok(path) => path,
                Err(response) => return response,
            }
        };
        let mut compressed = None;
        if page.is_some() {
            for (coding, suffix) in [("br", ".br"), ("gzip", ".gz")] {
                if !takes(req.headers(), coding) {
                    continue;
                }
                let mut form = path.clone().into_os_string();
                form.push(suffix);
                if let Ok(file) = File::open(form).await {
                    compressed = Some((file, coding));
                    break;
                }
            }
        }
        let (file, coding) = match compressed {
            Some((file, coding)) => (file, Some(coding)),
            None => match File::open(&path).await {
                Ok(file) => (file, None),
                Err(_) => return status(StatusCode::NOT_FOUND),
            },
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
        let mut response = Response::builder()
            .header(header::CONTENT_TYPE, mime(&path))
            .header(header::CONTENT_LENGTH, info.len())
            .header(header::CACHE_CONTROL, page.map_or("no-cache", kept))
            .body(body)
            .unwrap();
        if page.is_some() {
            response
                .headers_mut()
                .insert(header::VARY, HeaderValue::from_static("accept-encoding"));
        }
        if let Some(coding) = coding {
            response
                .headers_mut()
                .insert(header::CONTENT_ENCODING, HeaderValue::from_static(coding));
        }
        response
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
                let version = negotiated(&stream);
                let _ = connection(
                    stream,
                    gateway,
                    remote.ip(),
                    route,
                    Some(site),
                    "https",
                    version,
                )
                .await;
            } else {
                drop(permit);
                let _ = connection(
                    socket,
                    gateway,
                    remote.ip(),
                    route,
                    Some(site),
                    "http",
                    Version::Http1,
                )
                .await;
            }
        });
    }
}
