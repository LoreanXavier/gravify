//! What Connect needs from the network: an address, a token and requests. Tests bring their own.

use gravify_api::{ApiError, AuthMode, HttpMethod, SecretString, SessionManager, SpotifyClient, TransportRequest};
use serde_json::Value;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

const RESOLVE: &str = "https://apresolve.spotify.com/?type=dealer-g2&type=spclient";

/// So long an answer of a Jam is waited for.
const JAM_ANSWERS: Duration = Duration::from_secs(5);

/// Why something did not work. Nothing in here names the account.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Refused {
    /// `None` when there was no answer.
    pub status: Option<u16>,
    pub retry_after: Option<Duration>,
    /// The session itself was revoked or removed; refreshing cannot recover it.
    pub revoked: bool,
}

impl Refused {
    /// The login is gone, trying again cannot help.
    pub fn is_final(&self) -> bool {
        self.revoked
    }

    /// Spotify asked to be left alone for a while.
    pub fn wants_rest(&self) -> bool {
        matches!(self.status, Some(403 | 429))
    }
}

pub type Reply<'a, T> = Pin<Box<dyn Future<Output = Result<T, Refused>> + Send + 'a>>;

/// One request to `connect-state`.
#[derive(Clone, Debug, PartialEq)]
pub struct Call {
    pub method: HttpMethod,
    /// Without the host, begins with a slash.
    pub path: String,
    pub body: Option<Value>,
    pub connection: Option<Arc<str>>,
}

pub trait Net: Send + Sync + 'static {
    /// The address of a dealer, with `wss://`.
    fn dealer(&self) -> Reply<'_, String>;
    /// A token. `refused` is one that was not accepted and has to be replaced.
    fn token(&self, refused: Option<String>) -> Reply<'_, String>;
    fn send(&self, call: Call) -> Reply<'_, Vec<u8>>;
}

pub struct LiveNet {
    pub session: SessionManager,
    pub client: SpotifyClient,
}

fn refused(e: ApiError) -> Refused {
    match e {
        ApiError::SessionRevoked | ApiError::MissingSession => {
            Refused { status: Some(401), retry_after: None, revoked: true }
        }
        ApiError::Unauthorized => Refused { status: Some(401), retry_after: None, revoked: false },
        ApiError::Forbidden { .. } => Refused { status: Some(403), retry_after: None, revoked: false },
        ApiError::RateLimited { retry_after } => Refused { status: Some(429), retry_after, revoked: false },
        ApiError::HttpStatus { status, .. } => Refused { status: Some(status), retry_after: None, revoked: false },
        _ => Refused::default(),
    }
}

fn request(base: &str, call: Call) -> TransportRequest {
    let mut request = TransportRequest::get(format!("{}{}", base.trim_end_matches('/'), call.path))
        .with_header("Accept", "application/json")
        .with_coalesce(false);
    request.method = call.method;
    if call.path.starts_with("/social-connect/") {
        // Whoever clicked is told soon that it did not work, and clicks again. Nothing may come after that.
        request.once = true;
        request = request.with_timeout(JAM_ANSWERS);
    }
    if let Some(body) = call.body {
        request.body = Some(body.to_string().into_bytes());
        request = request.with_header("Content-Type", "application/json");
    } else if matches!(call.method, HttpMethod::Put | HttpMethod::Post) {
        // Spotify answers 411 without it.
        request = request.with_header("Content-Length", "0");
    }
    if let Some(id) = call.connection {
        request = request.with_header("X-Spotify-Connection-Id", &*id);
    }
    request
}

impl Net for LiveNet {
    fn dealer(&self) -> Reply<'_, String> {
        Box::pin(async move {
            let request = TransportRequest::get(RESOLVE).with_auth(AuthMode::None).with_client_token(false);
            let answer = self.client.transport().send(request).await.map_err(refused)?;
            let host = answer.json().ok().and_then(|v| Some(v.get("dealer-g2")?.get(0)?.as_str()?.to_owned()));
            // The name the official client falls back to.
            Ok(format!("wss://{}", host.as_deref().unwrap_or("dealer.g2.spotify.com:443")))
        })
    }

    fn token(&self, old: Option<String>) -> Reply<'_, String> {
        Box::pin(async move {
            let token = match old {
                Some(old) => self.session.refresh_after_unauthorized(&SecretString::new(old)).await,
                None => self.session.access_token().await,
            };
            token.map(|t| t.expose().to_owned()).map_err(refused)
        })
    }

    fn send(&self, call: Call) -> Reply<'_, Vec<u8>> {
        Box::pin(async move {
            let request = request(&self.client.endpoints().spclient_base, call);
            let answer = self.client.transport().send(request).await.map_err(refused)?;
            if !answer.is_success() {
                let retry_after = answer
                    .headers
                    .iter()
                    .find(|(k, _)| k.eq_ignore_ascii_case("retry-after"))
                    .and_then(|(_, v)| v.trim().parse::<u64>().ok())
                    .map(Duration::from_secs);
                return Err(Refused { status: Some(answer.status), retry_after, revoked: false });
            }
            Ok(answer.body)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gravify_api::{LiveConfig, LiveTransport, Transport};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    /// A click that was told as failed must not be carried out half a minute later.
    #[test]
    fn a_command_for_a_jam_is_not_held_back_and_sent_later() {
        let next = || serde_json::json!({ "endpoint": "skip_next" });
        let jam = request("https://x", crate::connect::command::send_to_jam("me", "room", next()));
        assert!(jam.once && !jam.coalesce && jam.timeout.is_some_and(|t| t <= Duration::from_secs(5)));
        let other = request("https://x", crate::connect::command::send("me", "far", next()));
        assert!(!other.once && other.timeout.is_none());
    }

    #[tokio::test]
    async fn a_request_without_a_body_says_so() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let read = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut got = vec![0; 4096];
            let n = stream.read(&mut got).await.unwrap();
            stream.write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 0\r\n\r\n").await.unwrap();
            String::from_utf8_lossy(&got[..n]).to_lowercase()
        });
        let transport = LiveTransport::new(LiveConfig::default(), None).unwrap();
        let call = crate::connect::command::send_logout("me", "far");
        let request = request(&base, call).with_auth(AuthMode::None).with_client_token(false);
        assert!(transport.send(request).await.unwrap().is_success());
        let head = read.await.unwrap();
        assert!(head.starts_with("post /connect-state/v1/connect/logout/from/me/to/far http/1.1"), "{head}");
        assert!(head.contains("content-length: 0\r\n"), "Spotify answers 411 without it: {head}");
    }
}
