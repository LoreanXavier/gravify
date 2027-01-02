use rustify_audio::{set_silent_output, EqShared, Player, StreamDecoder};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

#[test]
fn silent_output_keeps_real_time_over_five_seconds() {
    set_silent_output(true);

    let rate = 44_100u32;
    let channels = 2u16;
    let pcm_bytes = rate as usize * 10 * usize::from(channels) * 2;
    let mut wav = b"RIFF".to_vec();
    wav.extend((pcm_bytes as u32 + 36).to_le_bytes());
    wav.extend(b"WAVEfmt \x10\0\0\0\x01\0");
    wav.extend(channels.to_le_bytes());
    wav.extend([rate, rate * 2 * u32::from(channels)].map(u32::to_le_bytes).concat());
    wav.extend((channels * 2).to_le_bytes());
    wav.extend(b"\x10\0data");
    wav.extend((pcm_bytes as u32).to_le_bytes());
    wav.resize(wav.len() + pcm_bytes, 0);

    let decoder = StreamDecoder::bytes(Arc::new(wav), "wav").expect("silent wav");
    let player = Player::play_decoder(
        decoder,
        rustify_audio::Way::PLAIN,
        10_000,
        None,
        Arc::new(EqShared::new()),
        1.0,
        "silent-clock-5s",
    )
    .expect("silent player");
    assert_eq!(player.backend(), "silent lab output");

    let wait_start = Instant::now();
    while player.position_ms() == 0 {
        assert!(
            wait_start.elapsed() < Duration::from_secs(2),
            "silent output never started"
        );
        thread::sleep(Duration::from_millis(2));
    }

    // Read right after a change: the position goes on in steps, which count twice otherwise.
    let edge = || {
        let before = player.position_ms();
        loop {
            let now = player.position_ms();
            if now != before {
                return (now, Instant::now());
            }
            thread::sleep(Duration::from_micros(200));
        }
    };
    // A busy PC can hold up one look by more than the limit, at the beginning as well as at the end. A clock that runs
    // wrong is wrong between all of them.
    let looks = || {
        [0; 3].map(|_| {
            thread::sleep(Duration::from_millis(100));
            edge()
        })
    };
    let first = looks();
    thread::sleep(Duration::from_secs(5));
    let last = looks();
    let measured = first.iter().flat_map(|(from_ms, started)| {
        last.iter().map(move |(to_ms, ended)| {
            let advanced_ms = to_ms.saturating_sub(*from_ms);
            let elapsed_ms = (*ended - *started).as_secs_f64() * 1000.0;
            ((advanced_ms as f64 - elapsed_ms).abs() / elapsed_ms, advanced_ms, elapsed_ms)
        })
    });
    let (error_ratio, advanced_ms, elapsed_ms) = measured.min_by(|a, b| a.0.total_cmp(&b.0)).unwrap();
    assert!(
        error_ratio < 0.005,
        "silent clock drifted: advanced {advanced_ms} ms in {elapsed_ms:.1} ms ({:.2}% error, limit 0.50%, underruns={})",
        error_ratio * 100.0,
        player.underruns()
    );
    assert_eq!(
        player.underruns(),
        0,
        "steady 5 s silent run should not underrun"
    );
}
