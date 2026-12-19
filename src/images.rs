//! Remote pictures (people's pictures, images in messages) as an egui
//! bytes loader: `egui::Image::new("https://...")` fetches on first use.
//! Teams' pictures load from the middle tier (with its cookie, or its
//! token where there is no cookie) and the images people send with the
//! Skype token, each only on its own hosts.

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
    /// Where pictures of people are (the middle tier), and the page they
    /// load from.
    middle_tier: Option<String>,
    origin: String,
    cookie: Option<String>,
    /// The middle tier's token, without a cookie.
    bearer: String,
    /// For the media service (`*.asm.skype.com`) holding sent images, and
    /// the middle tier along with its token.
    skype_token: Option<String>,
}

/// What pictures load with, as the backend gets it.
#[derive(Debug)]
pub struct ImageAuth {
    pub middle_tier: String,
    /// Teams' web client's address.
    pub origin: String,
    /// The middle tier's pictures cookie, where it hands one out.
    pub cookie: Option<String>,
    pub bearer: String,
    pub skype_token: String,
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
    pub fn set_credentials(&self, auth: ImageAuth) {
        *self.inner.credentials.lock().expect("credentials") = Credentials {
            middle_tier: Some(auth.middle_tier),
            origin: auth.origin,
            cookie: auth.cookie,
            bearer: auth.bearer,
            skype_token: Some(auth.skype_token),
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
        self.inner.credentials.lock().expect("credentials").middle_tier.is_some()
    }

    fn headers_for(&self, url: &str) -> Vec<(reqwest::header::HeaderName, String)> {
        let host = url.trim_start_matches("https://").split('/').next().unwrap_or_default();
        let credentials = self.inner.credentials.lock().expect("credentials");
        let mut headers = Vec::new();
        if credentials.middle_tier.as_ref().is_some_and(|middle_tier| url.starts_with(middle_tier.as_str())) {
            match &credentials.cookie {
                Some(cookie) => {
                    // The cookie only counts coming from Teams' page.
                    headers.push((reqwest::header::COOKIE, cookie.clone()));
                    headers.push((reqwest::header::ORIGIN, credentials.origin.clone()));
                    headers.push((reqwest::header::REFERER, format!("{}/v2/", credentials.origin)));
                }
                None => {
                    headers.push((reqwest::header::AUTHORIZATION, format!("Bearer {}", credentials.bearer)));
                    if let Some(token) = &credentials.skype_token {
                        headers.push((reqwest::header::HeaderName::from_static("x-skypetoken"), token.clone()));
                    }
                }
            }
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
