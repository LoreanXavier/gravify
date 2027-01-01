//! Shuffle as the account keeps it, for each list by itself. Behavior: `docs/spec/list-shuffle.md`.

use crate::{Uri, UriKind};
use serde::{Deserialize, Serialize};

/// In the official client the page of an artist plays this list, followed by the id of the artist.
pub const ARTIST_SONGS: &str = "spotify:list:popular-release-segments-main-roles:artist_";

/// The server gives those that were changed last, and not more than this.
pub const MOST: usize = 1000;

const LOCAL_FILES: &str = "spotify:collection:local-files";

/// What is kept about one list. `None` stands for a part that was not said.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListShuffle {
    pub list: Uri,
    pub on: Option<bool>,
    pub smart: Option<bool>,
}

impl Uri {
    /// The list that has a choice for shuffle of its own, in the one form that we use for it. `None` for everything that
    /// has no such choice.
    pub fn shuffled_as(&self) -> Option<Self> {
        let id = self.as_str();
        match self.kind() {
            // `spotify:playlist:<id>:recommended` is another list.
            UriKind::Playlist if id.starts_with("spotify:playlist:") && id.split(':').count() != 3 => None,
            UriKind::Playlist => Some(self.canonical_playlist()),
            UriKind::Album | UriKind::Artist => Some(self.clone()),
            UriKind::List => id.strip_prefix(ARTIST_SONGS).map(Self::artist),
            _ if self.is_liked_songs() => Some(Self::liked_songs()),
            _ => (id == LOCAL_FILES).then(|| self.clone()),
        }
    }
}

#[test]
fn a_list_has_one_name_for_its_choice() {
    let of = |uri: &str| Uri::parse(uri).unwrap().shuffled_as().map(|u| u.to_string());
    for (uri, list) in [
        ("spotify:user:somebody:playlist:p", Some("spotify:playlist:p")),
        ("spotify:playlist:p:recommended", None),
        ("spotify:album:a", Some("spotify:album:a")),
        ("spotify:artist:a", Some("spotify:artist:a")),
        ("spotify:list:popular-release-segments-main-roles:artist_a", Some("spotify:artist:a")),
        ("spotify:list:something-else", None),
        ("spotify:user:@:collection", Some("spotify:collection:tracks")),
        ("spotify:collection:local-files", Some("spotify:collection:local-files")),
        ("spotify:collection:your-episodes", None),
        ("spotify:show:s", None),
        ("spotify:track:t", None),
    ] {
        assert_eq!(of(uri).as_deref(), list, "{uri}");
    }
}
