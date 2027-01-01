//! Which key of a host a guest believes. Spotify does not say which one is the right one.
use std::time::Duration;
use tokio::time::Instant;

type Key = [u8; 32];

/// So long the first host has to be gone before another key counts.
const GONE: Duration = Duration::from_secs(60);
/// After so many changes nobody is believed any more.
const CHANGES: u8 = 3;

#[derive(Debug, PartialEq)]
pub(crate) enum Verdict {
    Believe,
    Wait,
    /// Two are there at once, or the key changes again and again.
    Nobody,
}

#[derive(Default)]
pub(crate) struct Trust {
    first: Option<Key>,
    gone: Option<Instant>,
    other: Option<Instant>,
    changes: u8,
    nobody: bool,
}

impl Trust {
    /// A host answered and its signature was right.
    pub fn answered(&mut self, key: Key) -> Verdict {
        let now = Instant::now();
        let past = |t: Option<Instant>| t.is_some_and(|t| now - t >= GONE);
        if self.first.is_none() {
            self.first = Some(key);
        } else if self.first != Some(key) {
            if !past(self.gone) {
                self.other = Some(now);
                return if self.nobody { Verdict::Nobody } else { Verdict::Wait };
            }
            self.first = Some(key);
            self.changes += 1;
            self.nobody |= self.changes >= CHANGES;
        } else if self.other.is_some_and(|t| now - t < GONE) {
            self.nobody = true;
        }
        if self.nobody {
            return Verdict::Nobody;
        }
        self.gone = None;
        self.other = None;
        Verdict::Believe
    }

    pub fn lost(&mut self) {
        self.gone.get_or_insert_with(Instant::now);
    }
}
