//! Remote pictures (people's pictures, images in messages) as an egui
//! bytes loader: `egui::Image::new("https://...")` fetches on first use.
//! Teams' pictures load with the middle tier's cookie and the images people
//! send with the Skype token, each only on its own hosts.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use egui::load::{BytesLoadResult, BytesLoader, BytesPoll, LoadError};

enum Entry {
    Pending,
    Ready(egui::load::Bytes, Option<String>),
    Failed(String),
}

#[derive(Clone)]
pub struct RemoteImages {
    inner: Arc<Inner>,
}

#[derive(Default)]
struct Credentials {
    /// For `teams.live.com/api/mt/…` (pictures of people).
    cookie: Option<String>,
    /// For the media service (`*.asm.skype.com`) holding sent images.
    skype_token: Option<String>,
}

struct Inner {
    cache: Mutex<HashMap<String, Entry>>,
    credentials: Mutex<Credentials>,
    http: reqwest::Client,
    runtime: tokio::runtime::Handle,
}

impl RemoteImages {
    pub fn new(runtime: tokio::runtime::Handle) -> Self {
        Self {
            inner: Arc::new(Inner {
                cache: Mutex::default(),
                credentials: Mutex::default(),
                http: crate::auth::http(),
                runtime,
            }),
        }
    }

    /// The credentials pictures load with; pictures that failed for want
    /// of them are tried again.
    pub fn set_credentials(&self, cookie: String, skype_token: String) {
        *self.inner.credentials.lock().expect("credentials") = Credentials {
            cookie: Some(cookie),
            skype_token: Some(skype_token),
        };
        self.inner
            .cache
            .lock()
            .expect("image cache")
            .retain(|_, entry| !matches!(entry, Entry::Failed(_)));
    }

    pub fn install(&self, ctx: &egui::Context) {
        ctx.add_bytes_loader(Arc::new(self.clone()));
    }

    /// Whether any picture is still on its way.
    pub fn pending(&self) -> bool {
        self.has_pending()
    }

    /// Whether pictures of people can load yet.
    pub fn ready(&self) -> bool {
        self.inner.credentials.lock().expect("credentials").cookie.is_some()
    }

    fn headers_for(&self, url: &str) -> Vec<(reqwest::header::HeaderName, String)> {
        let host = url.trim_start_matches("https://").split('/').next().unwrap_or_default();
        let credentials = self.inner.credentials.lock().expect("credentials");
        let mut headers = Vec::new();
        if host == "teams.live.com"
            && url.contains("/api/mt/")
            && let Some(cookie) = &credentials.cookie
        {
            // The cookie only counts coming from Teams' page.
            headers.push((reqwest::header::COOKIE, cookie.clone()));
            headers.push((reqwest::header::ORIGIN, "https://teams.live.com".into()));
            headers.push((reqwest::header::REFERER, "https://teams.live.com/v2/".into()));
        }
        if host.ends_with(".asm.skype.com")
            && let Some(token) = &credentials.skype_token
        {
            headers.push((reqwest::header::AUTHORIZATION, format!("skype_token {token}")));
        }
        headers
    }
}

impl BytesLoader for RemoteImages {
    fn id(&self) -> &str {
        "rteams::RemoteImages"
    }

    fn load(&self, ctx: &egui::Context, uri: &str) -> BytesLoadResult {
        if !uri.starts_with("https://") {
            return Err(LoadError::NotSupported);
        }
        let mut cache = self.inner.cache.lock().expect("image cache");
        match cache.get(uri) {
            Some(Entry::Ready(bytes, mime)) => {
                return Ok(BytesPoll::Ready {
                    size: None,
                    bytes: bytes.clone(),
                    mime: mime.clone(),
                });
            }
            Some(Entry::Pending) => return Ok(BytesPoll::Pending { size: None }),
            Some(Entry::Failed(error)) => return Err(LoadError::Loading(error.clone())),
            None => {}
        }
        // People's pictures wait for their cookie.
        if uri.contains("/profilepicturev2") && !self.ready() {
            return Ok(BytesPoll::Pending { size: None });
        }
        cache.insert(uri.to_owned(), Entry::Pending);
        drop(cache);

        let this = self.clone();
        let ctx = ctx.clone();
        let url = uri.to_owned();
        let headers = self.headers_for(uri);
        self.inner.runtime.spawn(async move {
            let mut request = this.inner.http.get(&url);
            for (name, value) in headers {
                request = request.header(name, value);
            }
            let entry = match request.send().await.and_then(|r| r.error_for_status()) {
                Ok(response) => {
                    let mime = response
                        .headers()
                        .get(reqwest::header::CONTENT_TYPE)
                        .and_then(|value| value.to_str().ok())
                        .map(|value| value.split(';').next().unwrap_or(value).trim().to_owned())
                        .filter(|mime| mime.starts_with("image/"));
                    match response.bytes().await {
                        Ok(bytes) => Entry::Ready(egui::load::Bytes::Shared(bytes.to_vec().into()), mime),
                        Err(error) => Entry::Failed(error.to_string()),
                    }
                }
                Err(error) => Entry::Failed(error.to_string()),
            };
            if let Entry::Failed(error) = &entry {
                log::debug!("picture {url}: {error}");
            }
            this.inner.cache.lock().expect("image cache").insert(url, entry);
            ctx.request_repaint();
        });
        Ok(BytesPoll::Pending { size: None })
    }

    fn forget(&self, uri: &str) {
        self.inner.cache.lock().expect("image cache").remove(uri);
    }

    fn forget_all(&self) {
        self.inner.cache.lock().expect("image cache").clear();
    }

    fn byte_size(&self) -> usize {
        self.inner
            .cache
            .lock()
            .expect("image cache")
            .values()
            .map(|entry| match entry {
                Entry::Ready(bytes, _) => bytes.len(),
                _ => 0,
            })
            .sum()
    }

    fn has_pending(&self) -> bool {
        self.inner
            .cache
            .lock()
            .expect("image cache")
            .values()
            .any(|entry| matches!(entry, Entry::Pending))
    }
}
