use std::net::SocketAddr;
use std::thread;

use calcite_bot::{Ending, Exchange, exchange};
use calcite_data::PROTOCOL_VERSION;
use calcite_protocol::handshake::{Intent, Intention};
use calcite_protocol::status::Serverbound;

use super::clock;
use super::tape::on_vanilla;
use super::waits::STEP;
use super::{intention, send_frames, status_request};

fn scenarios() -> Vec<(&'static str, Vec<u8>)> {
    let status = intention(PROTOCOL_VERSION, Intent::Status);
    let ping = |time: i64| Serverbound::PingRequest(time).encode();
    let long_host = Intention {
        protocol_version: PROTOCOL_VERSION,
        host: "a".repeat(1025),
        port: 25565,
        intent: Intent::Status,
    }
    .encode()
    .expect("hosts this long still encode");
    let mut ping_host = vec![0xfe, 0x01, 0xfa, 0x00, 0x0b];
    for unit in "MC|PingHost".encode_utf16() {
        ping_host.extend_from_slice(&unit.to_be_bytes());
    }
    let host: Vec<u16> = "localhost".encode_utf16().collect();
    let payload_size = 1 + 2 + host.len() * 2 + 4;
    ping_host.extend_from_slice(&(payload_size as u16).to_be_bytes());
    ping_host.push(127);
    ping_host.extend_from_slice(&(host.len() as u16).to_be_bytes());
    for unit in host {
        ping_host.extend_from_slice(&unit.to_be_bytes());
    }
    ping_host.extend_from_slice(&25565i32.to_be_bytes());
    vec![
        ("status", send_frames(&[status.clone(), status_request()])),
        (
            "status and ping",
            send_frames(&[
                status.clone(),
                status_request(),
                ping(0x0123_4567_89ab_cdef),
            ]),
        ),
        ("ping first", send_frames(&[status.clone(), ping(-1)])),
        (
            "two status requests",
            send_frames(&[status.clone(), status_request(), status_request()]),
        ),
        ("handshake only", send_frames(std::slice::from_ref(&status))),
        (
            "unknown status packet",
            send_frames(&[status.clone(), vec![5]]),
        ),
        (
            "status request too long",
            send_frames(&[status.clone(), vec![0, 1]]),
        ),
        (
            "ping too short",
            send_frames(&[status.clone(), vec![1, 2, 3]]),
        ),
        (
            "old client login",
            send_frames(&[intention(500, Intent::Login)]),
        ),
        (
            "newer client login",
            send_frames(&[intention(PROTOCOL_VERSION + 1, Intent::Login)]),
        ),
        (
            "transfer",
            send_frames(&[intention(PROTOCOL_VERSION, Intent::Transfer)]),
        ),
        (
            "login handshake",
            send_frames(&[intention(PROTOCOL_VERSION, Intent::Login)]),
        ),
        ("unknown intent", {
            let mut body = intention(PROTOCOL_VERSION, Intent::Status);
            *body.last_mut().expect("intent byte") = 4;
            send_frames(&[body])
        }),
        ("host too long", send_frames(&[long_host])),
        ("empty frame", vec![0x00]),
        ("frame length too wide", vec![0xff, 0xff, 0xff, 0x01]),
        ("unknown handshake packet", send_frames(&[vec![1]])),
        ("partial frame", vec![0x05, 0x00]),
        ("legacy before 1.3", vec![0xfe]),
        ("legacy 1.4", vec![0xfe, 0x01]),
        ("legacy 1.6", ping_host.clone()),
        ("legacy 1.6 wrong size", {
            let mut wrong = ping_host.clone();
            wrong.push(0);
            wrong
        }),
        ("legacy unknown version", vec![0xfe, 0x02]),
    ]
}

fn describe(exchange: &Exchange) -> String {
    let ending = match exchange.ending {
        Ending::Closed => "closed",
        Ending::Reset => "reset",
        Ending::StillOpen => "open",
    };
    format!(
        "{ending} after {} bytes: {}",
        exchange.received.len(),
        String::from_utf8_lossy(&exchange.received).escape_debug()
    )
}

pub fn compare(vanilla_address: SocketAddr, our_address: SocketAddr) -> Vec<String> {
    let mut failures = Vec::new();
    for (name, sent) in scenarios() {
        let vanilla_sent = sent.clone();
        let label = format!("status {name}");
        let vanilla = thread::spawn(move || {
            on_vanilla(vanilla_address, &label, || exchange(vanilla_address, &vanilla_sent, STEP).expect("vanilla answers"))
        });
        let our = exchange(our_address, &sent, clock::scaled(our_address, STEP)).expect("our server answers");
        let vanilla = vanilla.join().expect("vanilla exchange thread");
        if vanilla != our {
            failures.push(format!(
                "{name}:\n  vanilla {}\n  ours    {}",
                describe(&vanilla),
                describe(&our)
            ));
        }
    }
    failures
}
