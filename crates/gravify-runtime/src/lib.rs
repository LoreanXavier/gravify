//! Background runtime for gravify: network fetches, mutations, picture caching/decoding,
//! settings persistence, and session lifecycle away from the drawing thread.

mod by_ear;
pub mod change;
pub mod concerts;
pub mod destinations;
mod feeds;
pub mod fetch;
pub(crate) mod gate;
pub mod key_tempo;
pub mod liked;
mod local;
mod local_watch;
mod lrclib;
mod mp4;
mod numbers;
pub mod own_picture;
pub mod pictures;
pub mod runtime;
mod saved_local;
pub mod session;
pub mod settings;
pub mod spoken;
pub mod startup_cache;
mod translation;

pub use fetch::{failure_from_api, local_time_zone};
pub use key_tempo::{key_tempo_path_beside, load_key_tempo, write_key_tempo_atomic, KeyTempoFileStore};
pub use local::LocalFiles;
pub use pictures::{
    decode_and_scale, decode_part, default_picture_cache_dir, DiskCache, PictureConfig, PicturePriority, PictureService,
};
pub use runtime::{
    default_heard_dir, default_translation_dir, CoverSource, LocalSongs, RemoteChange, RemoteChangeSink, Runtime,
    RuntimeBackend, RuntimeConfig, RuntimeError,
};
pub use session::{SessionController, SignInUpdate};
pub use settings::{
    choose_proxy, default_settings_path, AudioQuality, Autostart, Beginning, LoadedSettings, ProxyMode, ProxySettings,
    Settings, SettingsFile, SettingsStore, VolumeLevel, WindowPlacement, DEFAULT_SAVE_DEBOUNCE, SETTINGS_VERSION,
};
