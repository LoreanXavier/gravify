//! Sign-in, transport (`LiveTransport` and `ReplayTransport`), session rotation, and typed
//! Spotify requests for gravify.

pub mod client;
pub mod concerts;
mod described;
pub mod error;
pub mod files;
pub mod genres;
pub mod list_shuffle;
pub mod loading;
pub mod mixing;
pub mod news;
pub mod notifications;
pub mod operations;
pub mod panels;
pub mod parsers;
pub mod permissions;
pub mod personal;
pub mod playback;
pub mod plays;
pub mod product_state;
pub mod proxy;
pub mod recents;
pub mod session;
#[cfg(test)]
mod smart_shuffle;
pub mod social;
pub mod spoken;
pub mod traits;
pub mod transport;
pub mod wire;

pub use client::{
    EndpointConfig, SpotifyClient, DEFAULT_API_PARTNER_BASE, DEFAULT_IMAGE_UPLOAD_BASE, DEFAULT_SPCLIENT_BASE,
};
pub use error::{ApiError, DeviceAuthFailure, SecretString};
pub use files::{AudioFile, AudioFormat, FileAddresses, Loudness, Offer, Restriction};
pub use loading::{AccessTokens, Servers, SongRequests};
pub use operations::{OperationKind, PersistedOperation};
pub use playback::ContextSongs;
pub use session::{
    complete_device_login, default_data_dir, poll_device_authorization, start_device_login, DeviceAuthorization,
    DevicePollOutcome, PersistHook, PersistStage, SessionConfig, SessionManager, StoredSession, DEFAULT_ACCOUNTS_BASE,
    DEFAULT_DEVICE_SCOPES, DEFAULT_USER_AGENT, LAB_MUTEX_NAME, PRODUCT_MUTEX_NAME, SLOW_DOWN_INCREMENT,
    SPOTIFY_CLIENT_ID,
};
pub use transport::{
    AuthMode, HttpMethod, LiveConfig, LiveTransport, ManifestEntry, ReplayTransport, SnapshotSource, Transport,
    TransportRequest, TransportResponse,
};
