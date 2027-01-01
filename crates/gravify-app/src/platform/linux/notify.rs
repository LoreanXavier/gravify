//! Desktop notifications over `org.freedesktop.Notifications`.

use super::{Ask, Asker};
use crate::platform::common::{self, Now};
use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use zbus::zvariant::Value;
use zbus::{Connection, Proxy};

const SERVICE: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";
const IFACE: &str = "org.freedesktop.Notifications";

pub struct Notifier {
    conn: Connection,
    last_id: Arc<AtomicU32>,
    last_key: Option<String>,
}

impl Notifier {
    pub async fn start(ask: Asker) -> zbus::Result<Self> {
        let conn = Connection::session().await?;
        let last_id = Arc::new(AtomicU32::new(0));
        // Listen for clicks on our notification ("default" action) to show the window.
        let listen_conn = conn.clone();
        let tracked = last_id.clone();
        tokio::spawn(async move {
            use futures_util::StreamExt;
            let Ok(proxy) = Proxy::new(&listen_conn, SERVICE, PATH, IFACE).await else { return };
            let Ok(mut stream) = proxy.receive_signal("ActionInvoked").await else { return };
            while let Some(msg) = stream.next().await {
                if let Ok((id, action)) = msg.body().deserialize::<(u32, String)>() {
                    if id != 0 && id == tracked.load(Ordering::Relaxed) && action == "default" {
                        ask.ask(Ask::Show);
                    }
                }
            }
        });
        Ok(Self { conn, last_id, last_key: None })
    }

    pub fn wants(&mut self, now: &Now, enabled: bool, focused: bool) -> bool {
        if !enabled || !now.is_playing || now.is_ad() || now.title().is_empty() {
            return false;
        }
        let key = format!("{}:{}:{}", now.uri().map_or("", |u| u.as_str()), now.title(), now.artist());
        if self.last_key.as_deref() == Some(&key) {
            return false;
        }
        self.last_key = Some(key);
        !focused
    }

    pub async fn show(&self, now: &Now, cover_path: Option<&Path>) {
        let Ok(proxy) = Proxy::new(&self.conn, SERVICE, PATH, IFACE).await else { return };
        let summary = now.title();
        let artist = now.artist();
        let album = now.album();
        let body = if album.is_empty() { artist } else { format!("{artist} — {album}") };
        let icon = cover_path.map(|p| p.display().to_string()).unwrap_or_else(|| "gravify".into());
        let replaces = self.last_id.load(Ordering::Relaxed);
        let actions = vec!["default", "Open"];
        let mut hints: HashMap<&str, Value<'_>> = HashMap::new();
        let art = cover_path.map(super::artwork::file_uri);
        if let Some(uri) = art.as_deref() {
            hints.insert("image-path", Value::from(uri));
        }
        hints.insert("category", Value::from("x-gnome.music"));
        hints.insert("desktop-entry", Value::from("gravify"));
        hints.insert("transient", Value::from(true));

        if let Ok(id) = proxy
            .call::<_, _, u32>(
                "Notify",
                &(common::PRODUCT, replaces, icon.as_str(), summary, body.as_str(), actions, hints, 5000i32),
            )
            .await
        {
            self.last_id.store(id, Ordering::Relaxed);
        }
    }

    pub async fn clear(&self) {
        let id = self.last_id.swap(0, Ordering::Relaxed);
        if id != 0 {
            if let Ok(proxy) = Proxy::new(&self.conn, SERVICE, PATH, IFACE).await {
                let _: Result<(), _> = proxy.call("CloseNotification", &(id,)).await;
            }
        }
    }
}
