use std::net::SocketAddr;

use calcite_bot::Client;
use calcite_bot::encryption;
use calcite_protocol::login;

use super::login::{Scenario, compare_scenarios, hello};
use super::services::{CROWDED, GARBLED, GHOST, MISFILED, MockServices, NAMELESS, OUTAGE, PREMIUM, TWICE};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum KeyAnswer {
    Valid,
    /// 26.4: the integrity digest does not match the exchange.
    WrongSignature,
    /// 26.4: a public key that is not an X.509 X25519 key.
    ForeignKey,
    Twice,
}

#[derive(Clone, Copy)]
pub struct Key<'a> {
    account: &'a str,
    answer: KeyAnswer,
}

impl Key<'_> {
    pub fn valid(account: &str) -> Key<'_> {
        Key {
            account,
            answer: KeyAnswer::Valid,
        }
    }
}

fn answered(name: &'static str, account: &'static str, answer: KeyAnswer) -> Scenario {
    Scenario {
        key: Some(Key { account, answer }),
        ..Scenario::new(name, vec![hello(account)])
    }
}

fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            reaches_registries: true,
            ..answered("premium player", PREMIUM, KeyAnswer::Valid)
        },
        answered("unknown session", GHOST, KeyAnswer::Valid),
        answered("services down", OUTAGE, KeyAnswer::Valid),
        answered("garbled session", GARBLED, KeyAnswer::Valid),
        answered("profile without id", NAMELESS, KeyAnswer::Valid),
        answered("profile id with a bad digit", MISFILED, KeyAnswer::Valid),
        answered("profile id one digit too long", CROWDED, KeyAnswer::Valid),
        answered("wrong signature", "Fumbler", KeyAnswer::WrongSignature),
        answered("foreign key", "Shorty", KeyAnswer::ForeignKey),
        answered("key twice", TWICE, KeyAnswer::Twice),
        Scenario::new("hello twice before the key", vec![hello("Echo"), hello("Echo")]),
        Scenario::new(
            "acknowledged before the key",
            vec![hello("Eager"), login::login_acknowledged()],
        ),
    ]
}

pub fn answer(client: &mut Client, packet: &[u8], key: Option<Key>, services: Option<&MockServices>) -> String {
    let request = login::read_key_request(packet).expect("vanilla's key request");
    let shown = format!(
        "key request id {:?} key {} bytes authenticate {}",
        request.server_id,
        request.public_key.len(),
        request.authenticate
    );
    let (Some(key), Some(services)) = (key, services) else {
        return shown;
    };
    let answer = encryption::answer(&request, key.account).expect("the server key is X25519");
    let packet = match key.answer {
        KeyAnswer::Valid | KeyAnswer::Twice => {
            services.expect_join(key.account, &answer.server_id);
            answer.packet
        }
        KeyAnswer::WrongSignature => {
            let flipped: Vec<u8> = answer.signature.iter().map(|byte| !byte).collect();
            login::key(&answer.public_key, &flipped)
        }
        KeyAnswer::ForeignKey => login::key(&answer.public_key[1..], &answer.signature),
    };
    let mut sent = vec![packet];
    if key.answer == KeyAnswer::Twice {
        sent.push(login::key(&[], &[0; calcite_protocol::session::INTEGRITY_DIGEST_BYTES]));
    }
    client.send_together(&sent).expect("key sent");
    if matches!(key.answer, KeyAnswer::Valid | KeyAnswer::Twice) {
        client.expect_encryption(answer.cipher);
    }
    shown
}

pub fn compare(
    vanilla: SocketAddr,
    vanilla_services: &MockServices,
    ours: SocketAddr,
    our_services: &MockServices,
) -> Vec<String> {
    compare_scenarios(
        &scenarios(),
        (vanilla, Some(vanilla_services)),
        (ours, Some(our_services)),
    )
}
