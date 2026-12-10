//! The client half of the 26.4 login key exchange.

use std::io::{self, ErrorKind};

use calcite_protocol::crypto::Cipher;
use calcite_protocol::login::{self, KeyRequest};
use calcite_protocol::session::{CommonInfo, Exchange, PeerInfo, Side};

pub struct KeyAnswer {
    /// The key packet: the client's X25519 key and its integrity digest.
    pub packet: Vec<u8>,
    /// The id the client hands the session service when joining (the keys' authentication digest).
    pub server_id: String,
    /// The streams to switch to once the server asks for encryption.
    pub cipher: Cipher,
    pub public_key: Vec<u8>,
    pub signature: Vec<u8>,
}

/// Answers a key request as `client_name`, under the protocol version this build speaks.
pub fn answer(request: &KeyRequest, client_name: &str) -> io::Result<KeyAnswer> {
    let common = CommonInfo {
        protocol_version: calcite_data::PROTOCOL_VERSION,
        salt: request.salt,
        authentication_requested: request.authenticate,
    };
    let exchange = Exchange::new(common, Side::B, client_name);
    let public_key = exchange.encoded_public_key().to_vec();
    let server = PeerInfo { name: request.server_id.clone(), encoded_key: request.public_key.clone() };
    let keys = exchange
        .session_keys(server)
        .ok_or_else(|| io::Error::new(ErrorKind::InvalidData, "the server key is not an X25519 key"))?;
    let signature = keys.integrity_digest().to_vec();
    Ok(KeyAnswer {
        packet: login::key(&public_key, &signature),
        server_id: keys.authentication_digest(),
        cipher: keys.cipher(Side::B),
        public_key,
        signature,
    })
}
