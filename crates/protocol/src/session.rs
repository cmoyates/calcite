//! The 26.4 login key exchange (net.minecraft.util.crypto): X25519 agreement, HKDF-SHA256 key derivation,
//! HMAC-SHA256 integrity and authentication digests, and the IVs for the AES/CFB8 streams.

use hkdf::Hkdf;
use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;
use x25519_dalek::{PublicKey, StaticSecret};

use crate::crypto::Cipher;

/// SessionKeyExchange's own name for the server side.
pub const SERVER_NAME: &str = "server";
/// X.509 SubjectPublicKeyInfo header for an X25519 key (OID 1.3.101.110); the 32 raw key bytes follow.
const X25519_SPKI_HEADER: [u8; 12] = [0x30, 0x2a, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x6e, 0x03, 0x21, 0x00];
const RAW_KEY_BYTES: usize = 32;
/// SessionKeyExchange.SALT: three longs, big-endian.
const HKDF_SALT: [i64; 3] = [3195254534265565831, 8302438179253405948, 6794457759077931664];
/// SessionKeys.DIGEST_SEPARATOR ('+').
const SEPARATOR: u8 = 43;
const STREAM_KEY_BYTES: usize = 16;
const SIGNATURE_KEY_BYTES: usize = 32;
pub const INTEGRITY_DIGEST_BYTES: usize = 32;
/// computeKeysAuthenticationDigest keeps 25 of the 32 HMAC bytes: 40 base32 characters, no padding.
const AUTHENTICATION_DIGEST_BYTES: usize = 25;
const BASE32_HEX: &[u8; 32] = b"0123456789ABCDEFGHIJKLMNOPQRSTUV";
const IV_BYTES: usize = 16;

type HmacSha256 = Hmac<Sha256>;

/// SessionKeyExchange.Side: the server is A, the client B.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    A,
    B,
}

/// SessionCommonInfo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CommonInfo {
    pub protocol_version: i32,
    pub salt: i64,
    pub authentication_requested: bool,
}

impl CommonInfo {
    fn add_to_digest(&self, mac: &mut HmacSha256) {
        mac.update(&self.protocol_version.to_be_bytes());
        mac.update(&[SEPARATOR]);
        mac.update(&self.salt.to_be_bytes());
        mac.update(&[SEPARATOR]);
        mac.update(&[if self.authentication_requested { 1 } else { 2 }]);
    }
}

/// PublicPeerInfo: a peer's name and its X.509-encoded public key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PeerInfo {
    pub name: String,
    pub encoded_key: Vec<u8>,
}

impl PeerInfo {
    fn add_to_digest(&self, mac: &mut HmacSha256) {
        mac.update(self.name.as_bytes());
        mac.update(&[SEPARATOR]);
        mac.update(&self.encoded_key);
    }
}

/// X.509 SubjectPublicKeyInfo bytes for a raw X25519 public key, as Java's XDH PublicKey.getEncoded gives them.
pub fn encode_public_key(raw: &[u8]) -> Vec<u8> {
    let mut encoded = Vec::with_capacity(X25519_SPKI_HEADER.len() + raw.len());
    encoded.extend_from_slice(&X25519_SPKI_HEADER);
    encoded.extend_from_slice(raw);
    encoded
}

/// The raw X25519 key in an X.509 SubjectPublicKeyInfo, or None for any other key.
pub fn decode_public_key(encoded: &[u8]) -> Option<&[u8]> {
    let raw = encoded.strip_prefix(&X25519_SPKI_HEADER)?;
    (raw.len() == RAW_KEY_BYTES).then_some(raw)
}

/// SessionKeyExchange.createKeyPair: an X25519 key pair. The server reuses one across connections until
/// ServerSideFactory rekeys it (key-rotation-period-seconds).
#[derive(Clone)]
pub struct KeyPair {
    secret: StaticSecret,
    encoded_public: Vec<u8>,
}

impl KeyPair {
    pub fn generate() -> KeyPair {
        let mut bytes = [0u8; RAW_KEY_BYTES];
        getrandom::fill(&mut bytes).expect("the system random source works");
        let secret = StaticSecret::from(bytes);
        let encoded_public = encode_public_key(PublicKey::from(&secret).as_bytes());
        KeyPair { secret, encoded_public }
    }
}

/// SessionKeyExchange: one side of one connection's agreement.
pub struct Exchange {
    common: CommonInfo,
    side: Side,
    own: PeerInfo,
    secret: StaticSecret,
}

impl Exchange {
    /// A fresh key pair for this exchange alone (the client side, or a server that rekeys every connection).
    pub fn new(common: CommonInfo, side: Side, own_name: &str) -> Exchange {
        Exchange::with_key(common, side, own_name, &KeyPair::generate())
    }

    pub fn with_key(common: CommonInfo, side: Side, own_name: &str, key: &KeyPair) -> Exchange {
        let own = PeerInfo { name: own_name.to_owned(), encoded_key: key.encoded_public.clone() };
        Exchange { common, side, own, secret: key.secret.clone() }
    }

    pub fn common(&self) -> CommonInfo {
        self.common
    }

    /// This side's public key, X.509-encoded for the wire.
    pub fn encoded_public_key(&self) -> &[u8] {
        &self.own.encoded_key
    }

    /// SessionKeyExchange.createSessionKeys; None for a key that is not X25519 or agrees to nothing.
    pub fn session_keys(self, peer: PeerInfo) -> Option<SessionKeys> {
        let raw_peer_key: [u8; RAW_KEY_BYTES] = decode_public_key(&peer.encoded_key)?.try_into().ok()?;
        let (peer_a, peer_b) = match self.side {
            Side::A => (self.own, peer),
            Side::B => (peer, self.own),
        };
        let connection_params = format!("a={};b={};protocol={}", peer_a.name, peer_b.name, self.common.protocol_version);
        let auth_params = format!("a={};b={}", peer_a.name, peer_b.name);
        // XDH KeyAgreement.generateSecret rejects an all-zero result (a low-order peer key).
        let shared = self.secret.diffie_hellman(&PublicKey::from(raw_peer_key));
        if !shared.was_contributory() {
            return None;
        }
        let shared_secret = shared.as_bytes().to_vec();
        let mut salt = self.common.salt.to_be_bytes().to_vec();
        for part in HKDF_SALT {
            salt.extend_from_slice(&part.to_be_bytes());
        }
        let hkdf = Hkdf::<Sha256>::new(Some(&salt), &shared_secret);
        let expand = |label: &str, params: &str, out: &mut [u8]| {
            hkdf.expand(format!("{label};{params}").as_bytes(), out).expect("HKDF-SHA256 expands up to 8160 bytes");
        };
        let mut keys = SessionKeys {
            common: self.common,
            peer_a,
            peer_b,
            a_to_b: [0; STREAM_KEY_BYTES],
            b_to_a: [0; STREAM_KEY_BYTES],
            authentication: [0; SIGNATURE_KEY_BYTES],
            integrity: [0; SIGNATURE_KEY_BYTES],
        };
        expand("a_to_b", &connection_params, &mut keys.a_to_b);
        expand("b_to_a", &connection_params, &mut keys.b_to_a);
        expand("authenticate", &auth_params, &mut keys.authentication);
        expand("verify", &auth_params, &mut keys.integrity);
        Some(keys)
    }
}

/// SessionKeys: the derived stream and signature keys.
pub struct SessionKeys {
    common: CommonInfo,
    peer_a: PeerInfo,
    peer_b: PeerInfo,
    a_to_b: [u8; STREAM_KEY_BYTES],
    b_to_a: [u8; STREAM_KEY_BYTES],
    authentication: [u8; SIGNATURE_KEY_BYTES],
    integrity: [u8; SIGNATURE_KEY_BYTES],
}

impl SessionKeys {
    fn mac(key: &[u8]) -> HmacSha256 {
        <HmacSha256 as KeyInit>::new_from_slice(key).expect("HMAC takes keys of any length")
    }

    /// computeIntegrityDigest: the client's proof that both sides agree on every exchanged value.
    pub fn integrity_digest(&self) -> [u8; INTEGRITY_DIGEST_BYTES] {
        let mut mac = SessionKeys::mac(&self.integrity);
        self.common.add_to_digest(&mut mac);
        mac.update(&[SEPARATOR]);
        self.peer_a.add_to_digest(&mut mac);
        mac.update(&[SEPARATOR]);
        self.peer_b.add_to_digest(&mut mac);
        mac.finalize().into_bytes().into()
    }

    /// computeKeysAuthenticationDigest: the server id sent to the session service.
    pub fn authentication_digest(&self) -> String {
        let mut mac = SessionKeys::mac(&self.authentication);
        mac.update(&self.peer_a.encoded_key);
        mac.update(&[SEPARATOR]);
        mac.update(&self.peer_b.encoded_key);
        let digest = mac.finalize().into_bytes();
        base32_hex(&digest[..AUTHENTICATION_DIGEST_BYTES])
    }

    /// The stream cipher for `side`, its IVs seeded from the integrity digest (StreamCryptoUtils.IVGenerator).
    pub fn cipher(&self, side: Side) -> Cipher {
        let (server_to_client, client_to_server) = iv_pair(&self.integrity_digest());
        let (outbound_key, outbound_iv, inbound_key, inbound_iv) = match side {
            Side::A => (&self.a_to_b, server_to_client, &self.b_to_a, client_to_server),
            Side::B => (&self.b_to_a, client_to_server, &self.a_to_b, server_to_client),
        };
        Cipher::with_ivs(outbound_key, &outbound_iv, inbound_key, &inbound_iv).expect("stream keys and IVs are 16 bytes")
    }
}

/// Compares digests in constant time.
pub fn digests_match(expected: &[u8], actual: &[u8]) -> bool {
    expected.len() == actual.len() && expected.iter().zip(actual).fold(0, |difference, (left, right)| difference | (left ^ right)) == 0
}

/// Apache Commons Base32 with the hex table, unpadded for whole 5-byte groups.
fn base32_hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(5) * 8);
    for group in bytes.chunks(5) {
        let mut padded = [0u8; 5];
        padded[..group.len()].copy_from_slice(group);
        let bits = padded.iter().fold(0u64, |bits, byte| bits << 8 | u64::from(*byte));
        let characters = (group.len() * 8).div_ceil(5);
        for index in 0..8 {
            if index < characters {
                out.push(char::from(BASE32_HEX[(bits >> (35 - index * 5) & 31) as usize]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// IVGenerator.generatePair: java.util.Random seeded with Arrays.hashCode(seed); server-to-client first.
fn iv_pair(seed: &[u8]) -> ([u8; IV_BYTES], [u8; IV_BYTES]) {
    let hash = seed.iter().fold(1i32, |hash, byte| hash.wrapping_mul(31).wrapping_add(i32::from(*byte as i8)));
    let mut random = JavaRandom::new(i64::from(hash));
    let server_to_client = random.next_bytes();
    let client_to_server = random.next_bytes();
    (server_to_client, client_to_server)
}

struct JavaRandom {
    seed: i64,
}

impl JavaRandom {
    const MULTIPLIER: i64 = 0x5_DEEC_E66D;
    const ADDEND: i64 = 0xB;
    const MASK: i64 = (1 << 48) - 1;

    fn new(seed: i64) -> JavaRandom {
        JavaRandom { seed: (seed ^ JavaRandom::MULTIPLIER) & JavaRandom::MASK }
    }

    fn next_int(&mut self) -> i32 {
        self.seed = self.seed.wrapping_mul(JavaRandom::MULTIPLIER).wrapping_add(JavaRandom::ADDEND) & JavaRandom::MASK;
        (self.seed >> 16) as i32
    }

    /// Random.nextBytes: each int fills four bytes, low byte first.
    fn next_bytes(&mut self) -> [u8; IV_BYTES] {
        let mut bytes = [0u8; IV_BYTES];
        for chunk in bytes.chunks_mut(4) {
            let value = self.next_int();
            chunk.copy_from_slice(&value.to_le_bytes()[..chunk.len()]);
        }
        bytes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn java_random_matches_known_sequence() {
        // new java.util.Random(0).nextInt() == -1155484576
        assert_eq!(JavaRandom::new(0).next_int(), -1155484576);
    }

    #[test]
    fn base32_hex_has_no_padding_for_25_bytes() {
        let encoded = base32_hex(&[0xff; 25]);
        assert_eq!(encoded.len(), 40);
        assert!(encoded.chars().all(|character| character == 'V'));
        assert_eq!(base32_hex(b"f"), "CO======");
    }

    #[test]
    fn both_sides_derive_the_same_keys() {
        let common = CommonInfo { protocol_version: 7, salt: -42, authentication_requested: true };
        let server = Exchange::new(common, Side::A, SERVER_NAME);
        let client = Exchange::new(common, Side::B, "Steve");
        let server_info = PeerInfo { name: SERVER_NAME.to_owned(), encoded_key: server.encoded_public_key().to_vec() };
        let client_info = PeerInfo { name: "Steve".to_owned(), encoded_key: client.encoded_public_key().to_vec() };
        let server_keys = server.session_keys(client_info).expect("valid keys");
        let client_keys = client.session_keys(server_info).expect("valid keys");
        assert_eq!(server_keys.integrity_digest(), client_keys.integrity_digest());
        assert_eq!(server_keys.authentication_digest(), client_keys.authentication_digest());
        let mut server_cipher = server_keys.cipher(Side::A);
        let mut client_cipher = client_keys.cipher(Side::B);
        let mut message = b"hello from the server".to_vec();
        server_cipher.encrypt(&mut message);
        client_cipher.decrypt(&mut message);
        assert_eq!(message, b"hello from the server");
        let mut reply = b"and back".to_vec();
        client_cipher.encrypt(&mut reply);
        server_cipher.decrypt(&mut reply);
        assert_eq!(reply, b"and back");
    }
}
