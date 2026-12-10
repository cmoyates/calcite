use calcite_data::packets::login::{clientbound, serverbound};

use crate::component::Component;
use crate::cookie;
use crate::inbound::{self, PacketError, Table};
use crate::profile::{Property, write_properties};
use crate::reader::{DecodeError, Reader};
use crate::session::INTEGRITY_DIGEST_BYTES;
use crate::writer::{EncodeError, PacketWriter, write_utf, write_varint};

const MAX_REASON_JSON: usize = 262144;
const MAX_NAME_LENGTH: usize = 16;
const MAX_QUERY_ANSWER: usize = 1048576;
const MAX_SERVER_ID: usize = 20;
/// ByteBufCodecs.X509_XDH_PUBLIC_KEY: byteArray(256 + 128).
const MAX_PUBLIC_KEY: usize = 384;
/// X509 SubjectPublicKeyInfo headers for the curves KeyFactory("XDH") accepts, with the raw key lengths.
const XDH_KEY_HEADERS: [(&[u8], usize); 2] = [
    (&[0x30, 0x2a, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x6e, 0x03, 0x21, 0x00], 32),
    (&[0x30, 0x42, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x6f, 0x03, 0x39, 0x00], 56),
];

/// ByteBufCodecs.x590PublicKeyCodec("XDH"): the bytes must decode as an X25519 or X448 X509 key.
fn is_x509_xdh_key(encoded: &[u8]) -> bool {
    XDH_KEY_HEADERS.iter().any(|(header, length)| encoded.len() == header.len() + length && encoded.starts_with(header))
}

/// ConnectionOptionsPacket flags.
pub const OPTION_ENCRYPTION: u8 = 1;
pub const OPTION_COMPRESSION: u8 = 2;

const TABLE: Table = Table {
    state: "login",
    packets: &serverbound::BY_ID,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Serverbound {
    Hello { name: String, profile_id: u128 },
    /// 26.4: the client's X25519 key and its integrity digest over the exchange.
    Key { public_key: Vec<u8>, signature: Vec<u8> },
    CustomQueryAnswer,
    LoginAcknowledged,
    CookieResponse,
    /// 26.4: the client has applied the options of an apply_options packet.
    OptionsApplied,
}

impl Serverbound {
    pub fn decode(body: &[u8]) -> Result<Serverbound, PacketError> {
        inbound::decode(body, &TABLE, |id, reader| match id {
            serverbound::HELLO => Ok(Serverbound::Hello {
                name: reader.utf(MAX_NAME_LENGTH)?,
                profile_id: reader.uuid()?,
            }),
            serverbound::KEY => {
                let public_key = reader.byte_array(MAX_PUBLIC_KEY)?.to_vec();
                if !is_x509_xdh_key(&public_key) {
                    return Err(DecodeError::BadPublicKey);
                }
                let signature = reader.bytes(INTEGRITY_DIGEST_BYTES)?.to_vec();
                Ok(Serverbound::Key { public_key, signature })
            }
            serverbound::OPTIONS_APPLIED => Ok(Serverbound::OptionsApplied),
            serverbound::CUSTOM_QUERY_ANSWER => {
                reader.varint()?;
                if reader.rest().len() > MAX_QUERY_ANSWER {
                    return Err(DecodeError::TooLarge);
                }
                Ok(Serverbound::CustomQueryAnswer)
            }
            serverbound::LOGIN_ACKNOWLEDGED => Ok(Serverbound::LoginAcknowledged),
            serverbound::COOKIE_RESPONSE => {
                cookie::read_response(reader)?;
                Ok(Serverbound::CookieResponse)
            }
            _ => Err(DecodeError::UnknownPacket(id)),
        })
    }
}

pub fn hello(name: &str, profile_id: u128) -> Result<Vec<u8>, EncodeError> {
    let mut out = Vec::with_capacity(name.len() + 18);
    write_varint(&mut out, serverbound::HELLO);
    write_utf(&mut out, name, MAX_NAME_LENGTH)?;
    out.extend_from_slice(&profile_id.to_be_bytes());
    Ok(out)
}

pub fn login_acknowledged() -> Vec<u8> {
    let mut out = Vec::with_capacity(1);
    write_varint(&mut out, serverbound::LOGIN_ACKNOWLEDGED);
    out
}

pub fn login_disconnect(reason: &Component) -> Result<Vec<u8>, EncodeError> {
    let json = reason.to_json();
    let mut out = Vec::with_capacity(json.len() + 4);
    write_varint(&mut out, clientbound::LOGIN_DISCONNECT);
    write_utf(&mut out, &json, MAX_REASON_JSON)?;
    Ok(out)
}

/// 26.4 setup_compression: announces the threshold; both sides compress once login is acknowledged.
pub fn setup_compression(threshold: i32) -> Vec<u8> {
    let mut out = Vec::with_capacity(6);
    write_varint(&mut out, clientbound::SETUP_COMPRESSION);
    write_varint(&mut out, threshold);
    out
}

pub fn login_finished(
    profile_id: u128,
    name: &str,
    properties: &[Property],
    session_id: u128,
    options: u8,
) -> Result<Vec<u8>, EncodeError> {
    let mut packet = PacketWriter::new(clientbound::LOGIN_FINISHED);
    packet.uuid(profile_id).utf(name, MAX_NAME_LENGTH)?;
    write_properties(&mut packet, properties)?;
    Ok(packet.uuid(session_id).u8(options).finish())
}

/// 26.4 apply_options: the client turns these options on and answers options_applied.
pub fn apply_options(options: u8) -> Vec<u8> {
    PacketWriter::new(clientbound::APPLY_OPTIONS).u8(options).finish()
}

pub fn options_applied() -> Vec<u8> {
    let mut out = Vec::with_capacity(1);
    write_varint(&mut out, serverbound::OPTIONS_APPLIED);
    out
}

/// 26.4 clientbound key: the server's half of the X25519 exchange.
pub fn key_request(salt: i64, server_id: &str, public_key: &[u8], authenticate: bool) -> Result<Vec<u8>, EncodeError> {
    Ok(PacketWriter::new(clientbound::KEY)
        .i64(salt)
        .utf(server_id, MAX_SERVER_ID)?
        .varint(public_key.len() as i32)
        .bytes(public_key)
        .bool(authenticate)
        .finish())
}

pub struct KeyRequest {
    pub salt: i64,
    pub server_id: String,
    pub public_key: Vec<u8>,
    pub authenticate: bool,
}

pub fn read_key_request(packet: &[u8]) -> Result<KeyRequest, DecodeError> {
    let mut reader = Reader::new(packet);
    if reader.varint()? != clientbound::KEY {
        return Err(DecodeError::UnknownPacket(clientbound::KEY));
    }
    let salt = reader.i64()?;
    let server_id = reader.utf(MAX_SERVER_ID)?;
    let public_key = reader.byte_array(MAX_PUBLIC_KEY)?.to_vec();
    let authenticate = reader.bool()?;
    reader.finish()?;
    Ok(KeyRequest { salt, server_id, public_key, authenticate })
}

/// 26.4 serverbound key: the client's public key and integrity digest.
pub fn key(public_key: &[u8], signature: &[u8]) -> Vec<u8> {
    PacketWriter::new(serverbound::KEY)
        .varint(public_key.len() as i32)
        .bytes(public_key)
        .bytes(signature)
        .finish()
}
