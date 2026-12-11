use calcite_protocol::Component;
use calcite_protocol::login::{self, OPTION_ENCRYPTION, Serverbound};
use calcite_protocol::session::{self, CommonInfo, Exchange, PeerInfo, SERVER_NAME, Side};

use super::authenticator::{self, Login};
use super::{Compression, Connection, Flow, Phase};
use crate::log;
use crate::messages::{Event, Profile, valid_player_name};
use calcite_protocol::{Compressor, Decompressor};

const PROTOCOL_ERROR: &str = "Protocol error";

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum LoginState {
    Hello,
    Key,
    Authenticating,
    /// 26.4: waiting for the client's options_applied after apply_options(encryption).
    ApplyingEncryption,
    Verifying,
    Switching,
}

impl Connection<'_> {
    pub(super) fn receive_login(&mut self, packet: &[u8], state: LoginState) -> Flow {
        let packet = match Serverbound::decode(packet) {
            Ok(packet) => packet,
            Err(error) => return self.fail(&error.java_message()),
        };
        match packet {
            Serverbound::Hello { name, .. } => self.hello(name, state),
            Serverbound::Key { public_key, signature } if state == LoginState::Key => {
                self.key(public_key, &signature)
            }
            Serverbound::Key { .. } => self.fail(&illegal_state("Unexpected key packet")),
            Serverbound::CustomQueryAnswer | Serverbound::CookieResponse => {
                let reason = unexpected_query();
                log::info_from(
                    &log::network_thread(self.id),
                    &format!("Disconnecting {}: {}", self.user_name(), reason.plain_text()),
                );
                self.disconnect(&reason)
            }
            Serverbound::OptionsApplied if state == LoginState::ApplyingEncryption => {
                self.encryption_applied()
            }
            Serverbound::OptionsApplied => {
                self.fail(&illegal_state("Unexpected acknowledgement packet"))
            }
            Serverbound::LoginAcknowledged if state == LoginState::Switching => {
                self.apply_pending_compression();
                self.start_configuration()
            }
            Serverbound::LoginAcknowledged => {
                // 26.4 handleLoginAcknowledgement applies the requested compression before checking the state.
                self.apply_requested_compression();
                self.fail(&illegal_state("Unexpected login acknowledgement packet"))
            }
        }
    }

    pub(super) fn user_name(&self) -> String {
        let address = log::loggable_address(self.address, self.state.log_ips);
        match &self.requested_name {
            Some(name) => format!("{name} ({address})"),
            None => address,
        }
    }

    fn hello(&mut self, name: String, state: LoginState) -> Flow {
        if state != LoginState::Hello {
            return self.fail(&illegal_state("Unexpected hello packet"));
        }
        if !valid_player_name(&name) {
            return self.fail(&illegal_state("Invalid characters in username"));
        }
        self.requested_name = Some(name.clone());
        if self.notify(Event::Hello {
            id: self.id,
            name: name.clone(),
        }) == Flow::Close
        {
            return Flow::Close;
        }
        if self.state.online_mode {
            let mut salt = [0u8; 8];
            getrandom::fill(&mut salt).expect("the system random source works");
            let common = CommonInfo {
                protocol_version: calcite_data::PROTOCOL_VERSION,
                salt: i64::from_be_bytes(salt),
                authentication_requested: true,
            };
            let exchange = Exchange::with_key(common, Side::A, SERVER_NAME, &self.state.session_keys.key_pair());
            let request = login::key_request(common.salt, SERVER_NAME, exchange.encoded_public_key(), true)
                .expect("the server id is short");
            self.exchange = Some(exchange);
            self.phase = Phase::Login(LoginState::Key);
            self.send(&request);
            return Flow::Continue;
        }
        self.phase = Phase::Login(LoginState::Verifying);
        self.notify(Event::Verified {
            id: self.id,
            profile: Profile::offline(name),
        })
    }

    /// ServerLoginPacketListenerImpl.handleKey (26.4): derive the session keys and check the client's digest.
    fn key(&mut self, public_key: Vec<u8>, signature: &[u8]) -> Flow {
        let (Some(exchange), Some(client_name)) = (self.exchange.take(), self.requested_name.clone()) else {
            return self.fail(&illegal_state(PROTOCOL_ERROR));
        };
        let Some(keys) = exchange.session_keys(PeerInfo { name: client_name, encoded_key: public_key }) else {
            return self.fail(&illegal_state(PROTOCOL_ERROR));
        };
        if !session::digests_match(&keys.integrity_digest(), signature) {
            log::warn_from(&log::network_thread(self.id), "Signature mismatch, potential tampering detected!");
            return self.fail(&illegal_state(PROTOCOL_ERROR));
        }
        let server_id = keys.authentication_digest();
        self.pending_cipher = Some(keys.cipher(Side::A));
        self.phase = Phase::Login(LoginState::Authenticating);
        let (Some(name), Some(commands)) = (self.requested_name.clone(), self.commands.clone())
        else {
            return Flow::Close;
        };
        let login = Login {
            name,
            user_name: self.user_name(),
            server_id,
            ip: self
                .state
                .prevent_proxy_connections
                .then(|| self.address.ip()),
        };
        match authenticator::spawn(login, self.state, commands) {
            Ok(()) => Flow::Continue,
            Err(error) => self.fail(&format!("java.lang.OutOfMemoryError: {error}")),
        }
    }

    /// applyConnectionEncryption: ask the client to turn encryption on.
    pub(super) fn apply_encryption(&mut self, profile: Profile) -> Flow {
        self.pending_profile = Some(profile);
        self.phase = Phase::Login(LoginState::ApplyingEncryption);
        self.send(&login::apply_options(OPTION_ENCRYPTION));
        Flow::Continue
    }

    /// handleOptionsEnabled: encrypt from here on, then verify the profile.
    fn encryption_applied(&mut self) -> Flow {
        let (Some(cipher), Some(profile)) = (self.pending_cipher.take(), self.pending_profile.take()) else {
            return self.fail(&illegal_state("Key not initialized"));
        };
        self.cipher = Some(cipher);
        self.phase = Phase::Login(LoginState::Verifying);
        self.notify(Event::Verified { id: self.id, profile })
    }

    /// applyConnectionOptions(compression) on login acknowledgement.
    fn apply_requested_compression(&mut self) {
        if self.state.compression_threshold >= 0 && self.compression.is_none() {
            self.pending_compression = Some(self.state.compression_threshold);
        }
        self.apply_pending_compression();
    }

    fn apply_pending_compression(&mut self) {
        if let Some(threshold) = self.pending_compression.take() {
            self.compression = Some(Compression {
                threshold: usize::try_from(threshold).expect("the game compresses at 0 or more"),
                compressor: Compressor::default(),
                decompressor: Decompressor::default(),
            });
        }
    }

    fn start_configuration(&mut self) -> Flow {
        self.phase = Phase::Configuration;
        let state = self.state;
        for packet in &state.sync.start {
            self.send(packet);
        }
        self.notify(Event::ConfigurationStarted {
            id: self.id,
            at: crate::clock::Moment::now(),
        })
    }
}

pub(super) fn illegal_state(message: &str) -> String {
    format!("java.lang.IllegalStateException: {message}")
}

pub(super) fn unexpected_query() -> Component {
    Component::translatable(
        "multiplayer.disconnect.unexpected_query_response",
        Vec::new(),
    )
}
