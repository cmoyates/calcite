use std::io::{self, ErrorKind, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::{Duration, Instant};

use calcite_protocol::crypto::Cipher;
use calcite_protocol::{Compressor, Decompressor, frame, split_frame};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    Packet(Vec<u8>),
    Closed,
    Reset,
    Quiet,
    Malformed(Vec<u8>),
}

pub struct Client {
    stream: TcpStream,
    buffer: Vec<u8>,
    threshold: Option<usize>,
    compressor: Compressor,
    decompressor: Decompressor,
    cipher: Option<Cipher>,
    pending_cipher: Option<Cipher>,
    pending_threshold: Option<usize>,
}

impl Client {
    pub fn connect(address: SocketAddr) -> io::Result<Client> {
        let stream = TcpStream::connect(address)?;
        stream.set_nodelay(true)?;
        Ok(Client {
            stream,
            buffer: Vec::new(),
            threshold: None,
            compressor: Compressor::default(),
            decompressor: Decompressor::default(),
            cipher: None,
            pending_cipher: None,
            pending_threshold: None,
        })
    }

    pub fn enable_compression(&mut self, threshold: usize) {
        self.threshold = Some(threshold);
    }

    /// Holds the session cipher until the server's apply_options.
    pub fn expect_encryption(&mut self, cipher: Cipher) {
        self.pending_cipher = Some(cipher);
    }

    /// Answers apply_options: options_applied goes out in the clear, then the streams encrypt.
    pub fn apply_options(&mut self) -> io::Result<()> {
        self.send(&calcite_protocol::login::options_applied())?;
        if let Some(cipher) = self.pending_cipher.take() {
            self.cipher = Some(cipher);
        }
        Ok(())
    }

    /// Notes setup_compression's threshold; it applies once login is acknowledged.
    pub fn expect_compression(&mut self, threshold: usize) {
        self.pending_threshold = Some(threshold);
    }

    /// Sends login_acknowledged, then compresses if the server announced it.
    pub fn acknowledge_login(&mut self) -> io::Result<()> {
        self.send(&calcite_protocol::login::login_acknowledged())?;
        if let Some(threshold) = self.pending_threshold.take() {
            self.threshold = Some(threshold);
        }
        Ok(())
    }

    pub fn send(&mut self, packet: &[u8]) -> io::Result<()> {
        let framed = self.framed(packet)?;
        self.write(framed)
    }

    pub fn send_together(&mut self, packets: &[Vec<u8>]) -> io::Result<()> {
        let mut out = Vec::new();
        for packet in packets {
            out.extend(self.framed(packet)?);
        }
        self.write(out)
    }

    fn write(&mut self, mut bytes: Vec<u8>) -> io::Result<()> {
        if let Some(cipher) = &mut self.cipher {
            cipher.encrypt(&mut bytes);
        }
        self.stream.write_all(&bytes)
    }

    fn framed(&mut self, packet: &[u8]) -> io::Result<Vec<u8>> {
        let body = match self.threshold {
            None => packet.to_vec(),
            Some(threshold) => {
                let mut body = Vec::new();
                self.compressor
                    .encode(packet, threshold, &mut body)
                    .map_err(|error| {
                        io::Error::new(ErrorKind::InvalidInput, format!("{error:?}"))
                    })?;
                body
            }
        };
        frame(&body).map_err(|error| io::Error::new(ErrorKind::InvalidInput, format!("{error:?}")))
    }

    pub fn send_raw(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.write(bytes.to_vec())
    }

    pub fn next(&mut self, quiet: Duration) -> io::Result<Event> {
        let deadline = Instant::now() + quiet;
        loop {
            if let Some(event) = self.take_packet() {
                return Ok(event);
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(Event::Quiet);
            }
            self.stream.set_read_timeout(Some(left))?;
            let mut chunk = [0u8; 16384];
            match self.stream.read(&mut chunk) {
                Ok(0) if self.buffer.is_empty() => return Ok(Event::Closed),
                Ok(0) => return Ok(Event::Malformed(std::mem::take(&mut self.buffer))),
                Ok(read) => {
                    let received = &mut chunk[..read];
                    if let Some(cipher) = &mut self.cipher {
                        cipher.decrypt(received);
                    }
                    self.buffer.extend_from_slice(received);
                }
                Err(error)
                    if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) =>
                {
                    return Ok(Event::Quiet);
                }
                Err(error) if error.kind() == ErrorKind::ConnectionReset => {
                    return Ok(Event::Reset);
                }
                Err(error) => return Err(error),
            }
        }
    }

    fn take_packet(&mut self) -> Option<Event> {
        let (header, length) = match split_frame(&self.buffer) {
            Ok(Some(found)) => found,
            Ok(None) => return None,
            Err(_) => return Some(Event::Malformed(std::mem::take(&mut self.buffer))),
        };
        let body: Vec<u8> = self.buffer.drain(..header + length).skip(header).collect();
        let Some(threshold) = self.threshold else {
            return Some(Event::Packet(body));
        };
        let mut packet = Vec::new();
        match self.decompressor.decode(&body, threshold, &mut packet) {
            Ok(()) => Some(Event::Packet(packet)),
            Err(_) => Some(Event::Malformed(body)),
        }
    }
}
