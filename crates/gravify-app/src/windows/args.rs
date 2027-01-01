//! What the command line says. Behavior: `docs/spec/window-and-native.md` section 4.3.

use gravify_model::Uri;

/// Longer addresses are not links to music.
const LONGEST: usize = 4096;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Start {
    /// The page to open once the user is signed in.
    pub uri: Option<Uri>,
    pub minimized: bool,
    pub maximized: bool,
    /// Windows started the program at sign-in.
    pub autostart: bool,
    /// The version before this one has started it and is about to end.
    pub updated: bool,
    /// `--mu`: a second client next to the first, with files of its own.
    pub apart: Option<String>,
}

impl Start {
    pub fn parse(args: impl IntoIterator<Item = String>) -> Self {
        let mut start = Self::default();
        for arg in args {
            let (name, value) = arg.split_once('=').unwrap_or((&arg, ""));
            match name {
                "--uri" => start.uri = page(value).or(start.uri),
                "--protocol-uri" => start.uri = link(value).or(start.uri),
                "--minimized" => start.minimized = true,
                "--maximized" => start.maximized = true,
                "--autostart" => start.autostart = true,
                "--updated" => start.updated = true,
                "--mu" => start.apart = tag(value).or(start.apart),
                _ => {}
            }
        }
        start
    }
}

/// The value becomes part of file names and names of the system.
fn tag(value: &str) -> Option<String> {
    let clean = value.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    (clean && !value.is_empty() && value.len() <= 64).then(|| value.to_string())
}

/// An address from our own jump list or a shortcut.
pub fn page(text: &str) -> Option<Uri> {
    let text = text.trim();
    if text.len() > LONGEST || text.chars().any(char::is_control) {
        return None;
    }
    // `?si=` and the like say where a link was shared.
    Uri::parse(text.split(['?', '#']).next()?).ok()
}

/// An address any web page may have handed over: only `spotify:`, and only characters that such an address needs.
/// Which checks the official client makes here is `unconfirmed`.
pub fn link(text: &str) -> Option<Uri> {
    let rest = text.strip_prefix("spotify:")?;
    // Only `spotify://kind/name` has slashes: an id with one would lead to another address of the service.
    let slashes = rest.starts_with('/');
    let allowed = |c: char| c.is_ascii_alphanumeric() || ":%-_.~?=&#+@".contains(c) || slashes && c == '/';
    page(rest.chars().all(allowed).then_some(text)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Start {
        Start::parse(args.iter().map(|a| a.to_string()))
    }

    #[test]
    fn switches_are_read_and_unknown_ones_ignored() {
        let start =
            parse(&["--autostart", "--minimized", "--mu=lab_1", "--remote-debugging-port=9", "spotify:track:x"]);
        let expected = Start { minimized: true, autostart: true, apart: Some("lab_1".into()), ..Start::default() };
        assert_eq!(start, expected);
        assert!(parse(&["--maximized"]).maximized && parse(&["--updated"]).updated);
        assert_eq!(parse(&["--mu=..\\up", "--mu="]).apart, None);
    }

    /// The plugins that open links of Discord in the app write them so.
    #[test]
    fn a_link_with_slashes_leads_to_the_same_page() {
        for (text, uri) in [
            ("spotify://user/somebody", Uri::user("somebody")),
            ("spotify:user:somebody", Uri::user("somebody")),
            ("spotify://user/somebody/", Uri::user("somebody")),
            ("spotify://track/t?si=1", Uri::track("t")),
            ("spotify:/album/a", Uri::album("a")),
            ("spotify://open.spotify.com/intl-de/playlist/p", Uri::playlist("p")),
        ] {
            assert_eq!(parse(&[&format!("--protocol-uri={text}")]).uri, Some(uri), "{text}");
        }
        for bad in ["spotify://", "spotify://user", "spotify:///", "spotify://a/b/c/d"] {
            assert_eq!(link(bad), None, "{bad}");
        }
        // What stands after the name of the kind becomes a part of addresses.
        for bad in ["spotify:playlist:a/../../b", "spotify:user:a/b", "spotify:track:/t"] {
            assert_eq!(link(bad), None, "{bad}");
        }
    }

    #[test]
    fn links_lose_their_tracking_and_bad_ones_are_dropped() {
        assert_eq!(parse(&["--uri=spotify:album:a?si=1"]).uri, Some(Uri::album("a")));
        assert_eq!(parse(&["--uri=https://open.spotify.com/album/a?si=1"]).uri, Some(Uri::album("a")));
        assert_eq!(parse(&["--protocol-uri=spotify:track:t"]).uri, Some(Uri::track("t")));
        for bad in
            ["https://open.spotify.com/album/a", "spotify:track:a b", "spotify:track:\"x", "file:///c", "", "spotify:"]
        {
            assert_eq!(link(bad), None, "{bad}");
        }
        assert_eq!(page(&format!("spotify:track:{}", "a".repeat(LONGEST))), None);
    }
}
