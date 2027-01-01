//! Two processes that find each other over the public network, to try and to measure:
//! `two host TOKEN SECONDS` and `two guest TOKEN SECONDS [MEGABYTES]`. Use a random token. With ONLY_RELAY in the
//! environment there is no direct way.
use gravify_together::net::{Internet, Mainline};
use gravify_together::*;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::time::{sleep, timeout_at};

#[tokio::main(worker_threads = 2)]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [what, token, secs, rest @ ..] = &args[..] else { panic!("host|guest TOKEN SECONDS [MEGABYTES]") };
    let megabytes: usize = rest.first().map_or(0, |m| m.parse().expect("a number"));
    let began = Instant::now();
    let until = tokio::time::Instant::now() + Duration::from_secs(secs.parse().expect("seconds"));
    let way =
        Arc::new(if std::env::var_os("ONLY_RELAY").is_some() { Internet::only_relay() } else { Internet::default() });
    let host = what == "host";
    let role = if host { Role::Host { identity: Identity::new(&[1; 32]) } } else { Role::Guest { host: "h".into() } };
    let (channel, mut events) =
        Channel::open(token, if host { "h" } else { "g" }, role, way.clone(), Arc::new(Mainline));
    let channel = Arc::new(channel);
    channel.members(["g".to_string()]);
    channel.state(16, b"hello");
    let (mut got, mut first) = (0, None);
    while let Ok(Some(event)) = timeout_at(until, events.recv()).await {
        let at = began.elapsed();
        match event {
            Event::Piece { body, .. } => {
                let from = *first.get_or_insert(at);
                got += body.len();
                if got == megabytes * 1_000_000 {
                    let mbit = got as f64 * 8e-6 / (at - from).as_secs_f64();
                    println!("{at:.2?} {megabytes} MB, {mbit:.0} Mbit/s, direct {:?}", way.direct());
                }
            }
            Event::Wish { peer, body, .. } => {
                let (channel, pieces) = (channel.clone(), u32::from_be_bytes(body.try_into().unwrap()));
                tokio::spawn(async move {
                    for _ in 0..pieces {
                        channel.piece(peer, 192, &[7; 10_000]).await;
                    }
                });
            }
            event => {
                println!("{at:.2?} {event:?}, direct {:?}", way.direct());
                if matches!(event, Event::State { .. }) {
                    sleep(Duration::from_secs(3)).await;
                    println!("{:.2?} clock {:?}, direct {:?}", began.elapsed(), channel.host_time(), way.direct());
                    if megabytes > 0 {
                        channel.wish(128, &(megabytes as u32 * 100).to_be_bytes());
                    }
                }
            }
        }
    }
    if let Some(channel) = Arc::into_inner(channel) {
        channel.close().await;
    }
}
