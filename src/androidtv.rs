//! Televisions and players with Google TV or Android TV, of any maker: their own remote control service in the home network
//! (Android TV Remote, version 2). Both sides show a certificate; the television shows a code once, and remembers ours.

use std::io::{ErrorKind, Read, Write};
use std::net::IpAddr;
use std::time::{Duration, Instant};

use ring::digest::{SHA256, digest};
use ring::rand::{SecureRandom, SystemRandom};
use ring::signature::{RSA_PKCS1_SHA256, RsaKeyPair};
use rsa::pkcs8::{EncodePrivateKey, EncodePublicKey};
use rustls::pki_types::ServerName;
use rustls::{ClientConnection, StreamOwned};
use serde::{Deserialize, Serialize};

use crate::net::{Certificate, Error, at, connect, hex, unhex};

const CONTROL: u16 = 6466;
/// The port for pairing is the next one.
const PAIRING: u16 = 1;
const LIMIT: Duration = Duration::from_secs(5);
const POWER: u64 = 26;
/// The functions this app uses, as bits: ping, keys, power state, volume and apps. The last two are not used, but usual.
const FEATURES: u64 = 1 | 2 | 32 | 64 | 512;

/// Certificate and key by which televisions know this app.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Identity {
    cert: String,
    key: String,
}

struct Random(SystemRandom);

impl rsa::rand_core::RngCore for Random {
    fn next_u32(&mut self) -> u32 {
        rsa::rand_core::impls::next_u32_via_fill(self)
    }
    fn next_u64(&mut self) -> u64 {
        rsa::rand_core::impls::next_u64_via_fill(self)
    }
    fn fill_bytes(&mut self, dest: &mut [u8]) {
        self.0.fill(dest).expect("the system has random numbers");
    }
    fn try_fill_bytes(&mut self, dest: &mut [u8]) -> Result<(), rsa::rand_core::Error> {
        self.fill_bytes(dest);
        Ok(())
    }
}

impl rsa::rand_core::CryptoRng for Random {}

impl Identity {
    /// Takes a moment. The service asks for RSA, which ring cannot make, only use.
    pub fn new() -> Result<Self, String> {
        let private = rsa::RsaPrivateKey::new(&mut Random(SystemRandom::new()), 2048).map_err(|e| e.to_string())?;
        let key = private.to_pkcs8_der().map_err(|e| e.to_string())?;
        let public = private.to_public_key().to_public_key_der().map_err(|e| e.to_string())?;
        let cert = certificate(public.as_bytes(), key.as_bytes()).map_err(|e| e.to_string())?;
        Ok(Self { cert: hex(&cert), key: hex(key.as_bytes()) })
    }

    fn read(&self) -> Option<(Vec<u8>, Vec<u8>)> {
        Some((unhex(&self.cert)?, unhex(&self.key)?))
    }
}

/// One element of a certificate: kind, length, content.
fn der(tag: u8, parts: &[&[u8]]) -> Vec<u8> {
    let n: usize = parts.iter().map(|p| p.len()).sum();
    let mut out = vec![tag];
    match n {
        0..=127 => out.push(n as u8),
        128..=255 => out.extend([0x81, n as u8]),
        _ => out.extend([0x82, (n >> 8) as u8, n as u8]),
    }
    parts.iter().for_each(|p| out.extend_from_slice(p));
    out
}

/// A certificate for this app, signed by itself.
fn certificate(public: &[u8], key: &[u8]) -> Result<Vec<u8>, ring::error::Unspecified> {
    const SHA256_WITH_RSA: &[u8] = &[0x30, 13, 6, 9, 0x2a, 0x86, 0x48, 0x86, 0xf7, 13, 1, 1, 11, 5, 0];
    const COMMON_NAME: &[u8] = &[6, 3, 0x55, 4, 3];
    let random = SystemRandom::new();
    let mut serial = [0; 8];
    random.fill(&mut serial)?;
    serial[0] = serial[0] & 0x3f | 0x40; // positive and without a zero in front
    let name = der(0x30, &[&der(0x31, &[&der(0x30, &[COMMON_NAME, &der(12, &[b"8K_control"])])])]);
    let validity = der(0x30, &[&der(0x17, &[b"200101000000Z"]), &der(0x17, &[b"491231235959Z"])]);
    let body = der(0x30, &[&der(0xa0, &[&der(2, &[&[2]])]), &der(2, &[&serial]), SHA256_WITH_RSA, &name, &validity, &name, public]);
    let pair = RsaKeyPair::from_pkcs8(key).map_err(|_| ring::error::Unspecified)?;
    let mut signature = vec![0; pair.public().modulus_len()];
    pair.sign(&RSA_PKCS1_SHA256, &random, &body, &mut signature)?;
    Ok(der(0x30, &[&body, SHA256_WITH_RSA, &der(3, &[&[0], &signature])]))
}

/// Splits the first element off: kind, content, rest.
fn element(data: &[u8]) -> Option<(u8, &[u8], &[u8])> {
    let (&tag, &first) = (data.first()?, data.get(1)?);
    let (n, start) = match first {
        0..=127 => (usize::from(first), 2),
        0x81 => (usize::from(*data.get(2)?), 3),
        0x82 => (usize::from(*data.get(2)?) << 8 | usize::from(*data.get(3)?), 4),
        _ => return None,
    };
    Some((tag, data.get(start..start + n)?, &data[start + n..]))
}

/// The two numbers of the RSA key in a certificate, without zeros in front.
fn key_numbers(cert: &[u8]) -> Option<(Vec<u8>, Vec<u8>)> {
    let mut body = element(element(cert)?.1)?.1;
    if body.first() == Some(&0xa0) {
        body = element(body)?.2; // the version, missing in old ones
    }
    for _ in 0..5 {
        body = element(body)?.2; // serial number, signature, issuer, validity, subject
    }
    let (_, bits, _) = element(element(element(body)?.1)?.2)?;
    let (_, modulus, rest) = element(element(bits.get(1..)?)?.1)?;
    let (_, exponent, _) = element(rest)?;
    let bare = |n: &[u8]| n.iter().skip_while(|b| **b == 0).copied().collect::<Vec<u8>>();
    Some((bare(modulus), bare(exponent)))
}

/// Messages are written as Protocol Buffers: a number for the field, then a number or bytes.
fn varint(mut n: u64) -> Vec<u8> {
    let mut out = vec![];
    while n > 127 {
        out.push(n as u8 | 128);
        n >>= 7;
    }
    out.push(n as u8);
    out
}

fn number(field: u64, value: u64) -> Vec<u8> {
    [varint(field << 3), varint(value)].concat()
}

fn bytes(field: u64, value: &[u8]) -> Vec<u8> {
    [&varint(field << 3 | 2), &varint(value.len() as u64), value].concat()
}

fn read_varint(data: &[u8]) -> Option<(u64, &[u8])> {
    let mut n = 0;
    for (i, b) in data.iter().enumerate().take(10) {
        n |= u64::from(b & 127).checked_shl(7 * i as u32)?;
        if b & 128 == 0 {
            return Some((n, &data[i + 1..]));
        }
    }
    None
}

/// The fields of a message: number, value, bytes.
fn fields(mut data: &[u8]) -> Vec<(u64, u64, &[u8])> {
    let mut out = vec![];
    while let Some((tag, rest)) = read_varint(data) {
        let (value, content, rest) = match tag & 7 {
            0 => match read_varint(rest) {
                Some((v, rest)) => (v, &rest[..0], rest),
                None => break,
            },
            2 => match read_varint(rest) {
                Some((n, rest)) if n <= rest.len() as u64 => (0, &rest[..n as usize], &rest[n as usize..]),
                _ => break,
            },
            1 if rest.len() >= 8 => (0, &rest[..8], &rest[8..]),
            5 if rest.len() >= 4 => (0, &rest[..4], &rest[4..]),
            _ => break,
        };
        out.push((tag >> 3, value, content));
        data = rest;
    }
    out
}

fn field(data: &[u8], wanted: u64) -> Option<(u64, &[u8])> {
    fields(data).into_iter().find(|f| f.0 == wanted).map(|f| (f.1, f.2))
}

/// An encrypted connection that carries messages with their length in front.
struct Channel {
    stream: StreamOwned<ClientConnection, std::net::TcpStream>,
    rest: Vec<u8>,
    certificate: Certificate,
}

impl Channel {
    fn open(host: &str, further: u16, own: &Identity, cert: Option<String>) -> Result<Self, Error> {
        let address = at(host, CONTROL, further);
        let own = own.read().ok_or(Error::NotPaired)?;
        let certificate = Certificate::new(cert);
        let tls = certificate.tls(Some(own)).map_err(|e| Error::Refused(e.to_string()))?;
        let ip: IpAddr = address.rsplit_once(':').and_then(|(h, _)| h.parse().ok()).ok_or_else(|| Error::Offline(address.clone()))?;
        let tcp = connect(&address, Duration::from_secs(2))?;
        tcp.set_read_timeout(Some(LIMIT))?;
        let mut stream = StreamOwned::new(ClientConnection::new(tls, ServerName::from(ip)).map_err(|e| Error::Refused(e.to_string()))?, tcp);
        while stream.conn.is_handshaking() {
            stream.conn.complete_io(&mut stream.sock).map_err(|e| failure(&e, &certificate))?;
        }
        Ok(Self { stream, rest: vec![], certificate })
    }

    fn send(&mut self, message: &[u8]) -> Result<(), Error> {
        self.stream.write_all(&[&varint(message.len() as u64), message].concat())?;
        Ok(self.stream.flush()?)
    }

    /// The next message, or `None` when none comes until `end`.
    fn next(&mut self, end: Instant) -> Result<Option<Vec<u8>>, Error> {
        loop {
            if let Some((n, rest)) = read_varint(&self.rest) {
                let n = usize::try_from(n).ok().filter(|n| *n < 1 << 16).ok_or_else(|| Error::Refused("message too long".into()))?;
                if rest.len() >= n {
                    let message = rest[..n].to_vec();
                    self.rest = rest[n..].to_vec();
                    return Ok(Some(message));
                }
            }
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(None);
            }
            self.stream.sock.set_read_timeout(Some(left))?;
            let mut buf = [0; 4096];
            match self.stream.read(&mut buf) {
                Ok(0) => return Err(Error::Offline("connection closed".into())),
                Ok(n) => self.rest.extend_from_slice(&buf[..n]),
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted) => {}
                Err(e) => return Err(failure(&e, &self.certificate)),
            }
        }
    }
}

/// A television that does not know our certificate breaks off with an alert.
fn failure(e: &std::io::Error, certificate: &Certificate) -> Error {
    let alert = e.get_ref().and_then(|e| e.downcast_ref::<rustls::Error>()).is_some_and(|e| matches!(e, rustls::Error::AlertReceived(_)));
    if alert { Error::NotPaired } else { certificate.error(e) }
}

/// The television shows a code and waits for it.
pub struct Pairing {
    channel: Channel,
    /// The numbers of both keys, which go into the proof.
    keys: Vec<u8>,
}

impl Pairing {
    /// Makes the television show the code.
    pub fn start(host: &str, own: &Identity) -> Result<Self, Error> {
        let mut channel = Channel::open(host, PAIRING, own, None)?;
        let theirs = channel.stream.conn.peer_certificates().and_then(|c| key_numbers(c.first()?)).ok_or_else(|| Error::Refused("no RSA certificate".into()))?;
        let ours = own.read().and_then(|(cert, _)| key_numbers(&cert)).ok_or(Error::NotPaired)?;
        let keys = [ours.0, ours.1, theirs.0, theirs.1].concat();
        let hexadecimal = [number(1, 3), number(2, 6)].concat(); // six characters
        let steps = [
            (10, [bytes(1, b"atvremote"), bytes(2, b"8K_control")].concat(), 11),
            (20, [bytes(1, &hexadecimal), number(3, 1)].concat(), 20),
            (30, [bytes(1, &hexadecimal), number(2, 1)].concat(), 31),
        ];
        for (field, body, answer) in steps {
            exchange(&mut channel, field, &body, answer)?;
        }
        Ok(Self { channel, keys })
    }

    /// The fingerprint of the television's certificate, or `None` when the code is wrong. Then another one may be tried.
    pub fn finish(&mut self, code: &str) -> Result<Option<String>, Error> {
        let Some(code) = unhex(code.trim()).filter(|c| c.len() == 3) else { return Ok(None) };
        let secret = digest(&SHA256, &[&self.keys, &code[1..]].concat());
        if secret.as_ref()[0] != code[0] {
            return Ok(None);
        }
        exchange(&mut self.channel, 40, &bytes(1, secret.as_ref()), 41)?;
        Ok(self.channel.certificate.seen())
    }
}

/// Sends one step of the pairing and waits for its answer.
fn exchange(channel: &mut Channel, field_number: u64, body: &[u8], answer: u64) -> Result<(), Error> {
    channel.send(&[number(1, 2), number(2, 200), bytes(field_number, body)].concat())?;
    let end = Instant::now() + Duration::from_secs(10);
    while let Some(message) = channel.next(end)? {
        match field(&message, 2) {
            Some((200, _)) if field(&message, answer).is_some() => return Ok(()),
            Some((200, _)) => {}
            status => return Err(Error::Refused(format!("pairing refused: {}", status.map_or(0, |s| s.0)))),
        }
    }
    Err(Error::Offline("no answer while pairing".into()))
}

/// The remote control. Every use is a connection of its own, so several apps do not get into each other's way.
struct Remote {
    channel: Channel,
    pub on: bool,
}

impl Remote {
    fn open(host: &str, own: &Identity, cert: Option<String>) -> Result<Self, Error> {
        let mut remote = Self { channel: Channel::open(host, 0, own, cert)?, on: false };
        match remote.listen(Instant::now() + LIMIT, |_| true)? {
            Some(on) => {
                remote.on = on;
                Ok(remote)
            }
            None => Err(Error::Offline("the television does not tell its state".into())),
        }
    }

    /// Answers what the television wants to know, until it reports a state that is `wanted`.
    fn listen(&mut self, end: Instant, wanted: impl Fn(bool) -> bool) -> Result<Option<bool>, Error> {
        while let Some(message) = self.channel.next(end)? {
            for (number_, _, content) in fields(&message) {
                match number_ {
                    1 => {
                        let features = field(content, 1).map_or(FEATURES, |f| f.0 & FEATURES);
                        let app = [number(3, 1), bytes(4, b"1"), bytes(5, b"control_8k"), bytes(6, env!("CARGO_PKG_VERSION").as_bytes())].concat();
                        self.channel.send(&bytes(1, &[number(1, features), bytes(2, &app)].concat()))?;
                    }
                    2 => self.channel.send(&bytes(2, &number(1, FEATURES)))?,
                    8 => self.channel.send(&bytes(9, &number(1, field(content, 1).map_or(0, |f| f.0))))?,
                    40 => {
                        let on = field(content, 1).is_some_and(|f| f.0 != 0);
                        if wanted(on) {
                            return Ok(Some(on));
                        }
                    }
                    _ => {}
                }
            }
        }
        Ok(None)
    }
}

/// Whether the screen is on.
pub fn power(host: &str, own: &Identity, cert: Option<String>) -> Result<bool, Error> {
    Remote::open(host, own, cert).map(|r| r.on)
}

/// Presses the power key, but only when that leads to the wanted state: the key switches back and forth.
pub fn switch(host: &str, own: &Identity, cert: Option<String>, on: bool) -> Result<(), Error> {
    let mut remote = Remote::open(host, own, cert)?;
    if remote.on != on {
        const SHORT: u64 = 3;
        remote.channel.send(&bytes(10, &[number(1, POWER), number(2, SHORT)].concat()))?;
        // Stays until the television has taken the key. Whether it is ready is asked for separately.
        let _ = remote.listen(Instant::now() + Duration::from_secs(2), |now| now == on);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_are_as_the_television_knows_them() {
        assert_eq!(bytes(10, &[number(1, 26), number(2, 3)].concat()), [0x52, 4, 8, 0x1a, 0x10, 3]);
        assert_eq!(bytes(40, &number(1, 1)), [0xc2, 2, 2, 8, 1]);
        assert_eq!(field(&[0xc2, 2, 2, 8, 1], 40).map(|f| field(f.1, 1).unwrap().0), Some(1));
        assert_eq!(read_varint(&varint(300)), Some((300, &[][..])));
        assert_eq!(read_varint(&[0x80; 12]), None);
        for broken in [&[0xc2, 2, 200, 8][..], &[0xff], &[7], &[0x0a, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 1]] {
            assert!(fields(broken).is_empty());
        }
    }

    #[test]
    fn the_certificate_is_one() {
        let own = Identity::new().unwrap();
        let (cert, _) = own.read().unwrap();
        let (modulus, exponent) = key_numbers(&cert).unwrap();
        assert_eq!((modulus.len(), exponent), (256, vec![1, 0, 1]));
        assert!(Certificate::new(None).tls(own.read()).is_ok());
        for n in 0..cert.len() {
            key_numbers(&cert[..n]);
        }
        if let Some(path) = std::env::var_os("CONTROL_8K_CERT") {
            std::fs::write(path, cert).unwrap(); // to look at with openssl
        }
    }
}
