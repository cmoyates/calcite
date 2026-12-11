use calcite_data::packets::handshake::serverbound::INTENTION;

use crate::reader::{DecodeError, Reader};
use crate::writer::{EncodeError, write_utf, write_varint};

/// ClientIntentionPacket.MAX_HOST_LENGTH (26.4: 1024).
const MAX_HOST_LENGTH: usize = 1024;
const MAX_WRITTEN_STRING: usize = 32767;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Intent {
    Status,
    Login,
    Transfer,
}

impl Intent {
    fn from_id(id: i32) -> Result<Intent, DecodeError> {
        match id {
            1 => Ok(Intent::Status),
            2 => Ok(Intent::Login),
            3 => Ok(Intent::Transfer),
            _ => Err(DecodeError::UnknownIntent(id)),
        }
    }

    fn id(self) -> i32 {
        match self {
            Intent::Status => 1,
            Intent::Login => 2,
            Intent::Transfer => 3,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Intention {
    pub protocol_version: i32,
    pub host: String,
    pub port: u16,
    pub intent: Intent,
}

impl Intention {
    pub fn decode(body: &[u8]) -> Result<Intention, DecodeError> {
        let mut reader = Reader::new(body);
        let id = reader.varint()?;
        if id != INTENTION {
            return Err(DecodeError::UnknownPacket(id));
        }
        let intention = Intention {
            protocol_version: reader.varint()?,
            host: reader.utf(MAX_HOST_LENGTH)?,
            port: reader.u16()?,
            intent: Intent::from_id(reader.varint()?)?,
        };
        reader.finish()?;
        Ok(intention)
    }

    pub fn encode(&self) -> Result<Vec<u8>, EncodeError> {
        let mut out = Vec::new();
        write_varint(&mut out, INTENTION);
        write_varint(&mut out, self.protocol_version);
        write_utf(&mut out, &self.host, MAX_WRITTEN_STRING)?;
        out.extend_from_slice(&self.port.to_be_bytes());
        write_varint(&mut out, self.intent.id());
        Ok(out)
    }
}

/// QueryProperties (26.4): the `key=value&...` part after the first `?` of a handshake host.
const QUERY_START: char = '?';
const QUERY_SEPARATOR: char = '&';
const QUERY_KEY_VALUE_SEPARATOR: char = '=';

/// A malformed `%` escape: Java's URLDecoder throws IllegalArgumentException.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MalformedEscape;

/// ServerConnectionDetails.fromIntentPacket then QueryProperties.get(key): the last value given for `key` in the
/// host's query, URL-decoded. A host without `?` has no properties.
pub fn query_property(host: &str, key: &str) -> Result<Option<String>, MalformedEscape> {
    let Some((_, query)) = host.split_once(QUERY_START) else {
        return Ok(None);
    };
    if query.is_empty() {
        return Ok(None);
    }
    let mut found = None;
    for property in query.split(QUERY_SEPARATOR) {
        let (raw_key, raw_value) = property.split_once(QUERY_KEY_VALUE_SEPARATOR).unwrap_or((property, ""));
        let decoded_key = url_decode(raw_key)?;
        let decoded_value = url_decode(raw_value)?;
        if decoded_key == key {
            found = Some(decoded_value);
        }
    }
    Ok(found)
}

/// java.net.URLDecoder.decode(s, UTF_8): `+` is a space, each run of `%XY` escapes is decoded as UTF-8 bytes (malformed
/// sequences become U+FFFD), and a short or non-hex escape is an error.
fn url_decode(text: &str) -> Result<String, MalformedEscape> {
    let mut decoded = String::with_capacity(text.len());
    let bytes = text.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'+' => {
                decoded.push(' ');
                index += 1;
            }
            b'%' => {
                let mut run = Vec::new();
                while index < bytes.len() && bytes[index] == b'%' {
                    let digits = bytes.get(index + 1..index + 3).ok_or(MalformedEscape)?;
                    run.push(escaped_byte(digits[0], digits[1]).ok_or(MalformedEscape)?);
                    index += 3;
                }
                decoded.push_str(&String::from_utf8_lossy(&run));
            }
            _ => {
                let start = index;
                while index < bytes.len() && bytes[index] != b'+' && bytes[index] != b'%' {
                    index += 1;
                }
                decoded.push_str(&text[start..index]);
            }
        }
    }
    Ok(decoded)
}

/// Integer.parseInt(two chars, 16) as URLDecoder uses it: a leading `+` is a sign, and `-0` parses to 0 (any other
/// negative value is rejected).
fn escaped_byte(first: u8, second: u8) -> Option<u8> {
    match first {
        b'+' => hex_digit(second),
        b'-' => (hex_digit(second)? == 0).then_some(0),
        _ => Some(hex_digit(first)? << 4 | hex_digit(second)?),
    }
}

fn hex_digit(digit: u8) -> Option<u8> {
    char::from(digit).to_digit(16).map(|value| value as u8)
}

#[cfg(test)]
mod query_tests {
    use super::{MalformedEscape, query_property};

    #[test]
    fn reads_the_last_decoded_value() {
        assert_eq!(query_property("example.com?_id=a%20b&x&_id=c+d", "_id"), Ok(Some("c d".to_owned())));
        assert_eq!(query_property("example.com?x", "x"), Ok(Some(String::new())));
        assert_eq!(query_property("example.com", "_id"), Ok(None));
        assert_eq!(query_property("example.com?_id=%e2%82%ac", "_id"), Ok(Some("\u{20ac}".to_owned())));
        assert_eq!(query_property("example.com?_id=%2", "_id"), Err(MalformedEscape));
        assert_eq!(query_property("example.com?_id=%zz", "_id"), Err(MalformedEscape));
        assert_eq!(query_property("example.com?_id=%+41", "_id"), Ok(Some("\u{4}1".to_owned())));
        assert_eq!(query_property("example.com?_id=%-1", "_id"), Err(MalformedEscape));
    }
}
