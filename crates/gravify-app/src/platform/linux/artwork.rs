//! State for the single pending Linux track notification. No UI thread sleeps.
use std::path::Path;
use std::time::{Duration, Instant};

// A notification daemon may not open the file until after the next skip.
// Retain the most recent eight distinct images and reuse them on back/forward.
#[derive(Default)]
pub(super) struct Recent(std::collections::VecDeque<(String, std::path::PathBuf)>);

impl Recent {
    pub fn get(&self, url: &str) -> Option<std::path::PathBuf> {
        self.0.iter().find(|(key, _)| key == url).and_then(|(_, path)| path.is_file().then(|| path.clone()))
    }

    pub fn remember(&mut self, url: &str, path: &Path) {
        self.0.retain(|(_, old)| old.as_path() != path);
        self.0.push_front((url.to_owned(), path.to_owned()));
        if self.0.len() > 8 {
            if let Some((_, old)) = self.0.pop_back() {
                let _ = std::fs::remove_file(old);
            }
        }
    }
}

impl Drop for Recent {
    fn drop(&mut self) {
        for (_, path) in &self.0 {
            let _ = std::fs::remove_file(path);
        }
    }
}

pub(super) enum Status {
    Suppressed,
    Paused,
    Waiting,
    Ready,
}

#[derive(Default)]
pub(super) struct Toast {
    pub deadline: Option<Instant>,
    last: Option<Instant>,
    earliest: Option<Instant>,
    limit: Option<Instant>,
}

impl Toast {
    pub fn update(&mut self, fresh: bool, status: Status, at: Instant) -> bool {
        match status {
            Status::Suppressed => {
                *self = Self::default();
                return false;
            }
            Status::Paused => {
                // The notifier already recorded this track. Keep its original deadline for resume,
                // but disarm the timer so it cannot fire or spin while paused.
                self.deadline = None;
                return false;
            }
            Status::Waiting | Status::Ready => {}
        }
        if fresh {
            let burst = self.last.is_some_and(|prev| at.saturating_duration_since(prev) < Duration::from_millis(350));
            self.last = Some(at);
            self.earliest = Some(if burst { at + Duration::from_millis(90) } else { at });
            self.limit = Some(at + Duration::from_secs(3));
        }
        self.deadline = if matches!(status, Status::Waiting) { self.limit } else { self.earliest };
        if self.deadline.is_some_and(|end| at >= end) {
            self.earliest = None;
            self.limit = None;
            self.deadline = None;
            return true;
        }
        false
    }
}

pub(super) fn file_uri(path: &Path) -> String {
    use std::fmt::Write;
    use std::os::unix::ffi::OsStrExt;
    let mut s = String::from("file://");
    for &b in path.as_os_str().as_bytes() {
        if b.is_ascii_alphanumeric() || b"/-._~".contains(&b) {
            s.push(char::from(b));
        } else {
            let _ = write!(s, "%{b:02X}");
        }
    }
    s
}

// Only expose public Spotify artwork while the local image is loading.
pub(super) fn media_uri(file: Option<&Path>, url: Option<&str>) -> Option<String> {
    file.map(file_uri).or_else(|| {
        let url = url?;
        let id = url.strip_prefix("https://i.scdn.co/image/")?;
        (!id.is_empty() && id.bytes().all(|b| b.is_ascii_hexdigit())).then(|| url.to_owned())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use Status::*;

    #[test]
    fn cached_and_late_art_each_send_once() {
        let mut t = Toast::default();
        let now = Instant::now();
        assert!(t.update(true, Ready, now));
        assert!(!t.update(false, Ready, now));
        let later = now + Duration::from_secs(1);
        assert!(!t.update(true, Waiting, later));
        assert!(t.update(false, Ready, later));
        assert!(!t.update(false, Waiting, now + Duration::from_secs(2)));
    }

    #[test]
    fn skip_resets_wait_and_timeout_sends_once() {
        let mut t = Toast::default();
        let now = Instant::now();
        assert!(!t.update(true, Waiting, now));
        assert!(!t.update(true, Waiting, now + Duration::from_secs(1)));
        assert!(!t.update(false, Waiting, now + Duration::from_secs(3)));
        assert!(t.update(false, Waiting, now + Duration::from_secs(4)));
        assert!(!t.update(false, Ready, now + Duration::from_secs(5)));
    }

    #[test]
    fn pause_disarms_timer_and_resume_sends_once() {
        let mut t = Toast::default();
        let now = Instant::now();
        assert!(!t.update(true, Waiting, now));
        assert!(!t.update(false, Paused, now + Duration::from_millis(50)));
        assert!(t.deadline.is_none());
        // A cover answer during the pause must not send a notification.
        assert!(!t.update(false, Paused, now + Duration::from_millis(100)));
        assert!(t.update(false, Ready, now + Duration::from_millis(200)));
        assert!(!t.update(false, Paused, now + Duration::from_secs(1)));
        assert!(!t.update(false, Ready, now + Duration::from_secs(2)));
    }

    #[test]
    fn resume_keeps_original_timeout() {
        let mut t = Toast::default();
        let now = Instant::now();
        assert!(!t.update(true, Waiting, now));
        assert!(!t.update(false, Paused, now));
        assert!(!t.update(false, Waiting, now + Duration::from_secs(1)));
        assert_eq!(t.deadline, Some(now + Duration::from_secs(3)));
        assert!(!t.update(false, Paused, now + Duration::from_secs(2)));
        assert!(t.update(false, Waiting, now + Duration::from_secs(4)));
    }

    #[test]
    fn suppression_discards_even_a_paused_notification() {
        let mut t = Toast::default();
        let now = Instant::now();
        assert!(!t.update(true, Waiting, now));
        assert!(!t.update(false, Paused, now));
        assert!(!t.update(false, Suppressed, now));
        assert!(!t.update(false, Ready, now));
        assert!(t.deadline.is_none());
    }

    #[test]
    fn burst_only_shows_the_last_pending_cover() {
        let mut t = Toast::default();
        let now = Instant::now();
        assert!(!t.update(true, Waiting, now));
        for i in 1..=100 {
            assert!(!t.update(true, Ready, now + Duration::from_millis(i * 40)));
        }
        assert!(!t.update(false, Ready, now + Duration::from_millis(4089)));
        assert!(t.update(false, Ready, now + Duration::from_millis(4090)));
        assert!(!t.update(false, Ready, now + Duration::from_secs(5)));
    }

    #[test]
    fn recent_covers_are_reused_bounded_and_cleaned() {
        let dir = std::env::temp_dir().join(format!("gravify-art2-test-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let mut recent = Recent::default();
        for i in 0..8 {
            let path = dir.join(i.to_string());
            std::fs::write(&path, b"test").unwrap();
            recent.remember(&i.to_string(), &path);
        }
        let first = recent.get("0").unwrap();
        recent.remember("0", &first);
        recent.remember("8", &dir.join("8"));
        assert!(first.is_file());
        assert!(!dir.join("1").exists());
        drop(recent);
        std::fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn prefer_local_and_avoid_private_urls() {
        let cdn = "https://i.scdn.co/image/abc123";
        assert_eq!(media_uri(None, Some(cdn)).as_deref(), Some(cdn));
        assert_eq!(media_uri(None, Some("https://private/art")), None);
        assert_eq!(media_uri(None, Some("https://i.scdn.co/image/abc?token=x")), None);
        assert_eq!(media_uri(Some(Path::new("/a b/#.png")), Some(cdn)).unwrap(), "file:///a%20b/%23.png");
    }
}
