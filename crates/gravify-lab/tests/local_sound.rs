//! Songs from files on this PC, about which only this PC knows a tempo, a key and how loud they are.

use gravify_lab::{fake, Lab, Setup, Step::*, Target};
use gravify_model::{PlaylistItemContent, Track, Uri};
use gravify_state::player::Playing;
use gravify_state::{Answer, BuiltIn, Command, Effect, Event, PlayingKind, Query};
use std::sync::Arc;

fn page(at: &str) -> Lab {
    let mut lab = Lab::new(&Setup { page: at.into(), ..Default::default() }).unwrap();
    lab.wait(600);
    lab
}

fn song() -> Uri {
    Uri::parse(fake::LOCAL_SONGS[0]).unwrap()
}

/// The song from the file begins to play.
fn play(lab: &mut Lab) {
    let mut report = fake::playing();
    let track = Track { playable: true, duration_ms: 222_070, ..gravify_model::local::described(song(), "") };
    let item = PlaylistItemContent::Track(Box::new(track));
    report.playing = Some(Arc::new(Playing { uid: "here".into(), kind: PlayingKind::Audio, item }));
    lab.event(Event::Player(Box::new(report)));
}

fn seen(lab: &Lab, name: &str) -> bool {
    lab.outcome().elements.iter().any(|e| e.name == name)
}

fn mark(name: &str) -> Target {
    Target::Name(name.into())
}

fn asked(lab: &Lab, question: &Query) -> usize {
    lab.requests().iter().filter(|q| *q == question).count()
}

#[test]
fn the_button_shows_that_it_listens_and_then_what_it_heard() {
    let mut lab = page("/");
    lab.built_in(BuiltIn::KeyTempo.key(), true).unwrap();
    lab.hold_answers(true);
    play(&mut lab);
    let question = Query::TrackAudio([song()].into());
    lab.wait(300);
    assert!(lab.app().store.audio.is_asked(&song()));
    assert!(seen(&lab, "key-tempo-button") && !seen(&lab, "key-tempo-listens"), "a moment is not worth a sign");
    lab.wait(500);
    assert!(seen(&lab, "key-tempo-listens"));
    // The window says it in words.
    lab.step(&Click(mark("key-tempo-button"))).unwrap();
    lab.wait(300);
    assert!(seen(&lab, "key-tempo-popup"));
    lab.event(Event::Answer(question.clone(), Ok(fake::answer(&question))));
    lab.wait(200);
    assert!(!seen(&lab, "key-tempo-listens"));
    let heard = lab.app().store.audio.get(&song()).unwrap().clone();
    assert!(heard.bpm.is_some() && seen(&lab, "key-tempo-camelot"));
    // The tempo is changed from what was heard.
    lab.step(&Click(mark("key-tempo-bpm-inc"))).unwrap();
    lab.wait(100);
    assert!(lab.app().effective_key_tempo(&song()).tempo > 1.0);
}

#[test]
fn a_song_without_a_beat_or_a_key_is_no_reason_to_go_on_listening() {
    let mut lab = page("/");
    lab.built_in(BuiltIn::KeyTempo.key(), true).unwrap();
    lab.hold_answers(true);
    play(&mut lab);
    lab.wait(800);
    let question = Query::TrackAudio([song()].into());
    let nothing = vec![(song(), Default::default())];
    lab.event(Event::Answer(question.clone(), Ok(Answer::TrackAudio(nothing))));
    lab.wait(100);
    assert!(seen(&lab, "key-tempo-button") && !seen(&lab, "key-tempo-listens"));
    lab.wait(5_000);
    let audio = &lab.app().store.audio;
    assert!(!audio.is_asked(&song()) && !audio.misses(&song()), "it is not asked again");
}

#[test]
fn the_details_of_a_local_song_come_from_its_file_and_its_address() {
    let mut lab = page("/playlist/local-songs");
    lab.built_in(BuiltIn::SongDetails.key(), true).unwrap();
    let row = lab.outcome().elements.into_iter().find(|e| e.name == "tracklist-row").unwrap().rect;
    lab.step(&RightClick(Target::At(row[0] + 200., row[1] + row[3] / 2.))).unwrap();
    lab.wait(200);
    lab.step(&Click(mark("menu-item: Song details"))).unwrap();
    lab.wait(600);
    let lines = |name: &str| seen(&lab, &format!("detail:{name}"));
    assert!(["Artist", "Album", "Duration", "Tempo", "Key"].into_iter().all(lines));
    assert!(!lines("ISRC") && !lines("Label"), "a file has none");
    let of = |name: &str| lab.outcome().elements.into_iter().find(|e| e.name == name).unwrap().rect;
    let (window, last) = (of("song-details"), of("detail:Key"));
    assert!((8. ..=24.).contains(&(window[1] + window[3] - last[1] - last[3])));
    assert_eq!(asked(&lab, &Query::TrackDetails(song())), 0, "the service knows nothing about it");
    let bpm = lab.app().store.audio.get(&song()).unwrap().display_bpm(None).unwrap();
    lab.step(&Click(mark("detail:Tempo"))).unwrap();
    assert!(lab.effects().contains(&Effect::Copy(format!("{bpm} BPM"))), "{:?}", lab.effects());
}

/// One question for the songs of the service, and one for each file.
#[test]
fn a_list_with_local_songs_is_put_in_order_by_tempo() {
    let mut lab = page("/playlist/local-songs");
    lab.built_in(BuiltIn::MoreOrders.key(), true).unwrap();
    lab.step(&Click(mark("combobox"))).unwrap();
    lab.wait(200);
    lab.step(&Click(mark("menu-item: Tempo"))).unwrap();
    for _ in 0..60 {
        std::thread::sleep(std::time::Duration::from_millis(3));
        lab.wait(50);
    }
    let of = |q: &Query| match q {
        Query::TrackAudio(songs) => Some(songs.iter().map(|s| s.as_str().starts_with("spotify:local:")).collect()),
        _ => None,
    };
    let mut questions: Vec<Vec<bool>> = lab.requests().iter().filter_map(of).collect();
    questions.sort();
    assert_eq!(questions, [vec![false, false], vec![true], vec![true]]);
    lab.step(&Click(mark("play-button"))).unwrap();
    let items = lab.effects().iter().rev().find_map(|e| match e {
        Effect::Player(Command::PlayItems { items, .. }) => Some(items.clone()),
        _ => None,
    });
    let played: Vec<Uri> = items.unwrap_or_else(|| panic!("{:?}", lab.effects())).to_vec();
    let bpm = |uri: &Uri| lab.app().store.audio.get(uri).and_then(|a| a.bpm).unwrap();
    assert!(played.iter().map(bpm).is_sorted(), "{played:?}");
    assert!(played.contains(&song()));
}

/// The line of the player shows how loud the song is, also when it comes from a file.
#[test]
fn a_local_song_has_its_line() {
    let mut lab = page("/");
    lab.theme("gravify/Night").unwrap();
    play(&mut lab);
    lab.wait(1_000);
    assert!(asked(&lab, &Query::Shape(song())) >= 1);
}

fn texts(lab: &Lab) -> Vec<String> {
    let text = |m: &rust_glass::paint::Mark| match &m.what {
        rust_glass::paint::Painted::Text(text) => Some(text.to_string()),
        _ => None,
    };
    lab.painted().iter().filter_map(text).collect()
}

/// Few keys are clear to somebody who only listens. The others are shown with a sign, and the tooltip says why.
#[test]
fn a_key_that_is_not_clear_is_shown_as_an_estimate() {
    let mut lab = page("/");
    lab.built_in(BuiltIn::KeyTempo.key(), true).unwrap();
    play(&mut lab);
    lab.wait(1_000);
    let known = lab.app().store.audio.get(&song()).unwrap().clone();
    let (key, estimated) = known.shown_key().unwrap();
    assert!(estimated && known.key.is_none());
    let key = gravify_model::key_tempo::PitchKey::from_musical(key).unwrap();
    let says = |lab: &Lab, text: &str| texts(lab).iter().any(|t| t.contains(text));
    assert!(says(&lab, &format!("~{}", key.short_name())), "{:?}", texts(&lab));
    lab.step(&Hover(mark("key-tempo-button"))).unwrap();
    lab.wait(600);
    assert!(says(&lab, "Estimated key: "), "{:?}", texts(&lab));
    lab.step(&Click(mark("key-tempo-button"))).unwrap();
    lab.wait(400);
    assert!(says(&lab, "An estimate, may be wrong") && says(&lab, "~"), "{:?}", texts(&lab));
    // A song of the service has the key that the service tells.
    let sure = gravify_model::TrackAudioInfo { key: known.key_guess.clone(), key_guess: None, ..(*known).clone() };
    let answer = gravify_state::Answer::TrackAudio(vec![(song(), sure)]);
    lab.event(Event::Answer(Query::TrackAudio([song()].into()), Ok(answer)));
    lab.wait(300);
    assert!(says(&lab, "As recorded") && !says(&lab, "~"), "{:?}", texts(&lab));
}
