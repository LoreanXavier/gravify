//! Shared Social Connect types. Invite tokens never go into settings, history or debug output.
use std::{fmt, sync::Arc};
pub type Text = Arc<str>;

#[derive(Clone, PartialEq, Eq)]
pub struct Token(Text);
impl fmt::Debug for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Token(..)")
    }
}
impl Token {
    pub fn new(value: &str) -> Option<Self> {
        safe_segment(value).then(|| Self(value.into()))
    }
    pub fn value(&self) -> &str {
        &self.0
    }
    pub fn link(&self) -> String {
        format!("https://open.spotify.com/socialsession/{}", self.value())
    }
}

pub fn safe_segment(s: &str) -> bool {
    !s.is_empty() && s.len() <= 1024 && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Invite {
    Direct(Token),
    Short(Token),
}
impl Invite {
    /// Do not disclose complete or partially typed invite tokens to search suggestions.
    pub fn candidate(input: &str) -> bool {
        input.starts_with("spotify:socialsession:")
            || input.starts_with("https://spotify.link/")
            || (input.contains("/socialsession/") && (input.starts_with('/') || input.contains("://")))
    }
    pub fn parse(input: &str) -> Option<Self> {
        if input.len() > 2048
            || input.contains(['\\', '#'])
            || input.chars().any(|c| c.is_control() || c.is_whitespace())
        {
            return None;
        }
        if let Some(id) = input.strip_prefix("spotify:socialsession:") {
            return Token::new(id).map(Self::Direct);
        }
        let path = input.split('?').next()?;
        let path = path.strip_suffix('/').unwrap_or(path);
        if let Some(code) = path.strip_prefix("https://spotify.link/") {
            return Token::new(code).map(Self::Short);
        }
        let path = path.strip_prefix("https://open.spotify.com").or_else(|| path.starts_with('/').then_some(path))?;
        let path = if let Some(locale) = path.strip_prefix("/intl-") {
            let (lang, rest) = locale.split_once('/')?;
            if lang.len() != 2 || !lang.bytes().all(|c| c.is_ascii_alphabetic()) {
                return None;
            }
            rest
        } else {
            path.strip_prefix('/')?
        };
        Token::new(path.strip_prefix("socialsession/")?).map(Self::Direct)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tier {
    #[default]
    None,
    Free,
    Premium,
}
impl Tier {
    pub fn product_state(premium: &str, free: &str) -> Self {
        if premium == "1" {
            Self::Premium
        } else if free == "1" {
            Self::Free
        } else {
            Self::None
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Member {
    pub id: Text,
    pub username: Text,
    pub name: Text,
    pub image: Option<Text>,
    pub current: bool,
    pub listener: bool,
    pub anonymous: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    None,
    Host,
    Guest,
    Listener,
    Unknown,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Capabilities {
    pub invite: bool,
    pub remove: bool,
    pub manage: bool,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Session {
    pub id: Text,
    pub timestamp: u64,
    pub owner: Text,
    pub host: bool,
    pub active: bool,
    pub remote: bool,
    pub token: Option<Token>,
    pub members: Arc<[Member]>,
    pub capabilities: Capabilities,
    pub queue_only: bool,
    pub paused: bool,
    pub jam_paused: bool,
    pub device: Text,
    /// Whether commands for the player go to the Jam instead. `None` when the service did not say.
    pub redirect: Option<bool>,
}
impl Session {
    /// What a person here asks of the player is for the Jam, which tells everybody, this device too. Without a word of
    /// the service that is so for a guest who listens at home.
    pub fn redirects(&self) -> bool {
        self.active && self.redirect.unwrap_or(self.remote && !self.host)
    }
    /// The host lets the others only add songs.
    pub fn is_locked(&self) -> bool {
        self.active && self.queue_only && !self.host
    }
    pub fn owner(&self) -> Option<&Member> {
        self.members.iter().find(|m| m.id == self.owner)
    }
    pub fn role(&self) -> Role {
        if !self.active {
            return Role::None;
        }
        if self.host {
            return Role::Host;
        }
        match self.members.iter().find(|m| m.current) {
            None => Role::Unknown,
            Some(m) if m.listener => Role::Listener,
            Some(_) => Role::Guest,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Nearby {
    pub device: Text,
    pub name: Text,
    pub token: Token,
    pub speaker: bool,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Broadcast {
    pub timestamp: u64,
    pub device: Text,
    pub enabled: Option<bool>,
    pub nearby: Arc<[Nearby]>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    Status(Text),
    Start(Text),
    Inspect(Invite),
    Join { device: Text, token: Token, remote: bool, discovered: bool },
    End(Text),
    Leave(Text),
    Remove { session: Text, member: Option<Text> },
    QueueOnly(bool),
    Broadcast { device: Text, on: bool },
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reply {
    Status(Option<Arc<Session>>, Broadcast),
    Preview(Arc<Session>, Token),
    Session(Arc<Session>),
    Done,
    Ended,
    Full,
    Refresh,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Push {
    Connected(Text),
    Session(Arc<Session>),
    Ended { session: Text, timestamp: u64, reason: Text },
    Restricted,
    Broadcast(Broadcast),
    Refresh,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn invitations_are_not_general_urls() {
        let target = Invite::Direct(Token::new("a_A-12").unwrap());
        for s in [
            "spotify:socialsession:a_A-12",
            "https://open.spotify.com/intl-pl/socialsession/a_A-12/?si=0",
            "/socialsession/a_A-12",
        ] {
            assert_eq!(Invite::parse(s), Some(target.clone()));
        }
        assert!(matches!(Invite::parse("https://spotify.link/demo"), Some(Invite::Short(_))));
        for s in [
            "https://open.spotify.com.example.org/socialsession/demo",
            "https://open.spotify.com@example.org/socialsession/demo",
            "spotify:socialsession:..",
            "/socialsession/",
            "/socialsession/ab%2fcd",
            "/socialsession/foo\n",
            "https://spotify.link/a/b",
            "/intl-../socialsession/x",
            "https://spotify.link/../demo",
        ] {
            assert_eq!(Invite::parse(s), None);
        }
        assert!(!format!("{target:?}").contains("a_A-12"));
    }
}
