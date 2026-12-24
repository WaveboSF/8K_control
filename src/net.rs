//! What all devices have in common: HTTPS with a pinned certificate, lines of text over TCP, and looking around in the home network.

use std::io::{ErrorKind, Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream, ToSocketAddrs, UdpSocket};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{CryptoProvider, ring as provider, verify_tls12_signature, verify_tls13_signature};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, SignatureScheme};
use serde_json::Value;

use crate::platform;

#[derive(Debug, Clone, PartialEq)]
pub enum Error {
    /// The device did not answer.
    Offline(String),
    /// The device does not know this app.
    NotPaired,
    /// Another certificate than the one seen while pairing.
    WrongCertificate,
    /// The device refused the request.
    Refused(String),
    /// Too many requests, try again later.
    Busy,
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Offline(e.to_string())
    }
}

/// Pins a device's certificate: it is issued by the device itself or by a private root of its maker and does not carry the
/// address, so the usual check of the host name cannot work.
#[derive(Debug)]
struct Pin {
    expected: Option<String>,
    seen: Arc<Mutex<Option<String>>>,
    crypto: Arc<CryptoProvider>,
}

impl ServerCertVerifier for Pin {
    fn verify_server_cert(
        &self, cert: &CertificateDer<'_>, _: &[CertificateDer<'_>], _: &ServerName<'_>, _: &[u8], _: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        let hex = hex(ring::digest::digest(&ring::digest::SHA256, cert).as_ref());
        let ok = self.expected.as_ref().is_none_or(|e| *e == hex);
        *self.seen.lock().unwrap() = Some(hex);
        if ok {
            Ok(ServerCertVerified::assertion())
        } else {
            Err(rustls::Error::InvalidCertificate(rustls::CertificateError::ApplicationVerificationFailure))
        }
    }

    fn verify_tls12_signature(
        &self, m: &[u8], c: &CertificateDer<'_>, d: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls12_signature(m, c, d, &self.crypto.signature_verification_algorithms)
    }

    fn verify_tls13_signature(
        &self, m: &[u8], c: &CertificateDer<'_>, d: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls13_signature(m, c, d, &self.crypto.signature_verification_algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.crypto.signature_verification_algorithms.supported_schemes()
    }
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn unhex(text: &str) -> Option<Vec<u8>> {
    (text.len().is_multiple_of(2) && text.is_ascii()).then(|| (0..text.len()).step_by(2).map(|i| u8::from_str_radix(&text[i..i + 2], 16).ok()).collect())?
}

/// Which certificate is expected, and which one the device has shown.
#[derive(Clone, Default)]
pub struct Certificate {
    expected: Option<String>,
    seen: Arc<Mutex<Option<String>>>,
}

impl Certificate {
    /// `expected` is the pinned SHA-256 fingerprint; `None` accepts the first one seen.
    pub fn new(expected: Option<String>) -> Self {
        Self { expected, seen: Default::default() }
    }

    pub fn seen(&self) -> Option<String> {
        self.seen.lock().unwrap().clone()
    }

    /// The device has shown another certificate than the expected one.
    fn wrong(&self) -> bool {
        self.expected.is_some() && self.seen().is_some_and(|s| Some(s) != self.expected)
    }

    /// What a failed connection means.
    pub fn error(&self, reason: impl ToString) -> Error {
        if self.wrong() { Error::WrongCertificate } else { Error::Offline(reason.to_string()) }
    }

    /// `own` is the certificate and key of this app, for devices that ask for one.
    pub fn tls(&self, own: Option<(Vec<u8>, Vec<u8>)>) -> Result<Arc<rustls::ClientConfig>, rustls::Error> {
        // rustls deprecates ring for lacking post-quantum key exchange; the devices offer none anyway.
        #[allow(deprecated)]
        let crypto = Arc::new(provider::default_provider());
        let pin = Pin { expected: self.expected.clone(), seen: self.seen.clone(), crypto: crypto.clone() };
        let builder = rustls::ClientConfig::builder_with_provider(crypto)
            .with_safe_default_protocol_versions()?
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(pin));
        Ok(Arc::new(match own {
            Some((cert, key)) => {
                let key = PrivateKeyDer::try_from(key).map_err(|e| rustls::Error::General(e.into()))?;
                builder.with_client_auth_cert(vec![cert.into()], key)?
            }
            None => builder.with_no_client_auth(),
        }))
    }
}

/// Requests to one device over HTTPS.
pub struct Https {
    agent: ureq::Agent,
    host: String,
    certificate: Certificate,
}

impl Https {
    pub fn new(host: &str, cert: Option<String>) -> Self {
        let certificate = Certificate::new(cert);
        // The agent keeps the connection open: each new handshake costs the Sync Box about 2.5 s.
        let agent = ureq::AgentBuilder::new()
            .tls_config(certificate.tls(None).expect("ring supports the default TLS versions"))
            .timeout_connect(Duration::from_secs(5))
            .timeout(Duration::from_secs(10))
            .redirects(0)
            .build();
        Self { agent, host: host.to_owned(), certificate }
    }

    pub fn certificate(&self) -> Option<String> {
        self.certificate.seen()
    }

    /// `key` is the header that proves the pairing.
    pub fn call(&self, method: &str, path: &str, key: Option<(&str, &str)>, body: Option<&Value>) -> Result<String, Error> {
        let mut req = self.agent.request(method, &format!("https://{}{path}", self.host));
        if let Some((name, value)) = key {
            req = req.set(name, value);
        }
        let answer = match body {
            Some(b) => req.set("Content-Type", "application/json").send_string(&b.to_string()),
            None => req.call(),
        };
        match answer {
            Ok(r) => Ok(r.into_string()?),
            Err(ureq::Error::Status(401 | 403, _)) => Err(Error::NotPaired),
            Err(ureq::Error::Status(429 | 503, _)) => Err(Error::Busy),
            Err(ureq::Error::Status(_, r)) => Err(Error::Refused(r.into_string().unwrap_or_default())),
            Err(ureq::Error::Transport(t)) => Err(self.certificate.error(t)),
        }
    }
}

/// Repeats a request while the device is silent, as long as the system may still be asking the user whether the app may use the network.
pub fn patiently<T>(request: impl Fn() -> Result<T, Error>) -> Result<T, Error> {
    let end = Instant::now() + platform::PERMISSION;
    loop {
        match request() {
            Err(Error::Offline(_)) if Instant::now() < end => std::thread::sleep(Duration::from_secs(1)),
            other => return other,
        }
    }
}

/// The own address on the way to this device; `None` without any network. Only the own system is asked, nothing is sent.
pub fn own_address(to: Ipv4Addr) -> std::io::Result<Option<Ipv4Addr>> {
    let socket = UdpSocket::bind("0.0.0.0:0")?;
    match socket.connect((to, 9)) {
        Err(e) if matches!(e.kind(), ErrorKind::NetworkUnreachable | ErrorKind::HostUnreachable) => return Ok(None),
        other => other?,
    }
    let IpAddr::V4(own) = socket.local_addr()?.ip() else { return Ok(None) };
    // Such an address a system gives itself when no network has given it one.
    let alone = own.is_unspecified() || own.is_loopback() && !to.is_loopback() || own.is_link_local() && !to.is_link_local();
    Ok((!alone).then_some(own))
}

/// Whether both belong to the same home network, as nearly all routers are set.
pub fn same_net(a: Ipv4Addr, b: Ipv4Addr) -> bool {
    a.octets()[..3] == b.octets()[..3]
}

/// Asks in a thread of its own, and gives nothing as soon as the answer is of use no more. A request over a connection from before a change
/// of the network hangs for up to ten seconds, and nobody should wait for that.
pub fn unless<T: Send + 'static>(useless: impl Fn() -> bool, ask: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let (tx, rx) = channel();
    std::thread::spawn(move || tx.send(ask()));
    loop {
        let answer = rx.recv_timeout(Duration::from_millis(100));
        if useless() {
            return None;
        }
        match answer {
            Ok(answer) => return Some(answer),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return None,
        }
    }
}

/// Plain HTTP. Gives the text of the answer.
pub fn http(url: &str, limit: Duration) -> Result<String, Error> {
    let agent = ureq::AgentBuilder::new().timeout_connect(limit.min(Duration::from_secs(2))).timeout(limit).redirects(0).build();
    match agent.get(url).call() {
        Ok(r) => Ok(r.into_string()?),
        Err(ureq::Error::Status(code, _)) => Err(Error::Refused(code.to_string())),
        Err(e) => Err(Error::Offline(e.to_string())),
    }
}

/// Address with port. An address that already has one, as made-up devices in tests do, keeps it, moved by `further`.
pub fn at(host: &str, port: u16, further: u16) -> String {
    match host.rsplit_once(':').and_then(|(h, p)| Some((h, p.parse::<u16>().ok()?))) {
        Some((h, p)) => format!("{h}:{}", p + further),
        None => format!("{host}:{}", port + further),
    }
}

pub fn connect(address: &str, limit: Duration) -> Result<TcpStream, Error> {
    let to = address.to_socket_addrs()?.next().ok_or_else(|| Error::Offline(address.into()))?;
    let stream = TcpStream::connect_timeout(&to, limit)?;
    stream.set_nodelay(true)?;
    stream.set_write_timeout(Some(limit))?;
    Ok(stream)
}

/// A device that understands short commands and answers with lines that end with CR.
pub struct Lines {
    stream: TcpStream,
    rest: Vec<u8>,
}

impl Lines {
    pub fn open(address: &str) -> Result<Self, Error> {
        Ok(Self { stream: connect(address, Duration::from_secs(2))?, rest: vec![] })
    }

    pub fn send(&mut self, command: &str) -> Result<(), Error> {
        self.stream.write_all(format!("{command}\r").as_bytes())?;
        std::thread::sleep(Duration::from_millis(60)); // both makers ask for 50 ms between commands
        Ok(())
    }

    /// Sends a question and waits for the first line that `answer` understands.
    pub fn ask<T>(&mut self, question: &str, answer: impl Fn(&str) -> Option<T>) -> Result<T, Error> {
        self.send(question)?;
        let end = Instant::now() + Duration::from_secs(2);
        loop {
            while let Some(i) = self.rest.iter().position(|b| *b == b'\r') {
                let line: Vec<u8> = self.rest.drain(..=i).collect();
                if let Some(t) = answer(String::from_utf8_lossy(&line).trim()) {
                    return Ok(t);
                }
            }
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() || self.rest.len() > 4096 {
                return Err(Error::Offline(format!("no answer to {question}")));
            }
            self.stream.set_read_timeout(Some(left))?;
            let mut buf = [0; 512];
            match self.stream.read(&mut buf) {
                Ok(0) => return Err(Error::Offline("connection closed".into())),
                Ok(n) => self.rest.extend_from_slice(&buf[..n]),
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted) => {}
                Err(e) => return Err(e.into()),
            }
        }
    }
}

/// Somebody who offers a service in the home network.
#[derive(Debug, Clone, PartialEq)]
pub struct Service {
    pub ip: Ipv4Addr,
    /// For example `_hue._tcp`.
    pub kind: String,
    pub name: String,
}

fn mdns_query(service: &str) -> Vec<u8> {
    let mut q = vec![0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0];
    for part in service.split('.').chain(["local"]) {
        q.push(part.len() as u8);
        q.extend_from_slice(part.as_bytes());
    }
    q.extend_from_slice(&[0, 0, 12, 0, 1]); // PTR, IN
    q
}

/// The name the router has for a device in its network, without the domain. Asked is whoever has the first address there, as routers do.
pub fn router_name(ip: Ipv4Addr) -> Option<String> {
    let [a, b, c, d] = ip.octets();
    let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect((Ipv4Addr::new(a, b, c, 1), 53)).ok()?;
    let mut question = vec![0x8b, d, 1, 0, 0, 1, 0, 0, 0, 0, 0, 0];
    let of = [&d.to_string(), &c.to_string(), &b.to_string(), &a.to_string(), "in-addr", "arpa"].map(String::from);
    for part in &of {
        question.push(part.len() as u8);
        question.extend_from_slice(part.as_bytes());
    }
    question.extend_from_slice(&[0, 0, 12, 0, 1]);
    let mut buf = [0; 1500];
    for wait in [400, 800] {
        socket.send(&question).ok()?;
        socket.set_read_timeout(Some(Duration::from_millis(wait))).ok()?;
        if let Ok(n) = socket.recv(&mut buf)
            && buf[..2] == question[..2]
        {
            return pointer(&buf[..n], &of);
        }
    }
    None
}

/// The first part of the name that a DNS answer gives to `of`.
fn pointer(packet: &[u8], of: &[String]) -> Option<String> {
    let number = |at: usize| Some(usize::from(u16::from_be_bytes([*packet.get(at)?, *packet.get(at + 1)?])));
    let mut at = 12;
    for _ in 0..number(4)? {
        at = dns_name(packet, at)?.1 + 4;
    }
    for _ in 0..number(6)? {
        let (whose, next) = dns_name(packet, at)?;
        if number(next)? == 12 && whose == of {
            let name = dns_name(packet, next + 10)?.0.into_iter().next()?;
            return (!name.trim().is_empty()).then_some(name);
        }
        at = next + 10 + number(next + 8)?;
    }
    None
}

/// A name in a DNS packet as its parts, and where the packet goes on after it.
fn dns_name(packet: &[u8], mut at: usize) -> Option<(Vec<String>, usize)> {
    let (mut parts, mut end, mut jumps) = (vec![], None, 0);
    loop {
        let n = usize::from(*packet.get(at)?);
        match n {
            0 => return Some((parts, end.unwrap_or(at + 1))),
            1..=63 => {
                parts.push(String::from_utf8_lossy(packet.get(at + 1..at + 1 + n)?).into_owned());
                at += n + 1;
            }
            192.. => {
                end = end.or(Some(at + 2));
                at = (n & 63) << 8 | usize::from(*packet.get(at + 1)?);
                jumps += 1;
                if jumps > 16 {
                    return None;
                }
            }
            _ => return None,
        }
    }
}

/// The services an answer names: (`_hue._tcp`, `Hue Bridge - 123456`).
fn mdns_answer(packet: &[u8]) -> Vec<(String, String)> {
    let number = |at: usize| Some(usize::from(u16::from_be_bytes([*packet.get(at)?, *packet.get(at + 1)?])));
    let read = || -> Option<Vec<(String, String)>> {
        let mut at = 12;
        for _ in 0..number(4)? {
            at = dns_name(packet, at)?.1 + 4;
        }
        let mut found = vec![];
        for _ in 0..number(6)? + number(8)? + number(10)? {
            let Some((of, next)) = dns_name(packet, at) else { break };
            let (Some(kind), Some(length)) = (number(next), number(next + 8)) else { break };
            if kind == 12
                && of.len() == 3
                && let Some((name, _)) = dns_name(packet, next + 10)
                && name.len() == 4
            {
                found.push((format!("{}.{}", of[0], of[1]), name[0].clone()));
            }
            at = next + 10 + length;
        }
        Some(found)
    };
    read().unwrap_or_default()
}

/// Asks for services such as `_hue._tcp` for `limit`. While the system refuses to send, it waits for up to `refused` before that. `first` ends
/// at the first answer.
pub fn services(kinds: &[&str], limit: Duration, refused: Duration, first: bool) -> Vec<Service> {
    let mut found: Vec<Service> = vec![];
    let Ok(socket) = UdpSocket::bind("0.0.0.0:0") else { return found };
    let mut end = Instant::now() + limit.max(refused);
    let mut asked = false;
    let mut buf = [0; 9000];
    while Instant::now() < end {
        let sent = kinds.iter().filter(|k| socket.send_to(&mdns_query(k), "224.0.0.251:5353").is_ok()).count();
        if sent == 0 {
            std::thread::sleep(Duration::from_secs(1));
            continue;
        }
        if !std::mem::replace(&mut asked, true) {
            end = Instant::now() + limit;
        }
        let round = Instant::now() + Duration::from_secs(1);
        while let Some(left) = round.checked_duration_since(Instant::now()).filter(|l| !l.is_zero()) {
            let _ = socket.set_read_timeout(Some(left));
            let Ok((n, from)) = socket.recv_from(&mut buf) else { continue };
            let IpAddr::V4(ip) = from.ip() else { continue };
            for (kind, name) in mdns_answer(&buf[..n]) {
                let s = Service { ip, kind, name };
                if kinds.contains(&s.kind.as_str()) && !found.contains(&s) {
                    found.push(s);
                    if first {
                        return found;
                    }
                }
            }
        }
    }
    found
}

/// Asks for UPnP devices of these types. Gives the addresses of their descriptions.
pub fn descriptions(types: &[&str], limit: Duration) -> Vec<(Ipv4Addr, String)> {
    let mut found = vec![];
    let Ok(socket) = UdpSocket::bind("0.0.0.0:0") else { return found };
    let ask = |t: &&str| {
        let question = format!("M-SEARCH * HTTP/1.1\r\nHOST: 239.255.255.250:1900\r\nMAN: \"ssdp:discover\"\r\nMX: 1\r\nST: {t}\r\n\r\n");
        socket.send_to(question.as_bytes(), "239.255.255.250:1900").is_ok()
    };
    let start = Instant::now();
    // As above: the system may refuse to send until the user has allowed it.
    while types.iter().chain(types).filter(|t| ask(t)).count() == 0 && start.elapsed() < platform::PERMISSION {
        std::thread::sleep(Duration::from_secs(1));
    }
    let end = Instant::now() + limit;
    let mut buf = [0; 2048];
    while let Some(left) = end.checked_duration_since(Instant::now()).filter(|l| !l.is_zero()) {
        let _ = socket.set_read_timeout(Some(left));
        let Ok((n, SocketAddr::V4(from))) = socket.recv_from(&mut buf) else { continue };
        let text = String::from_utf8_lossy(&buf[..n]).into_owned();
        let location = text.lines().filter_map(|l| l.split_once(':')).find(|(k, _)| k.eq_ignore_ascii_case("location")).map(|(_, v)| v.trim().to_owned());
        // Only a description on the device itself, never an address elsewhere.
        let own = |l: &String| !l.contains('@') && l.strip_prefix("http://").and_then(|l| l.split([':', '/']).next()).is_some_and(|h| h == from.ip().to_string());
        if let Some(l) = location.filter(own)
            && !found.contains(&(*from.ip(), l.clone()))
        {
            found.push((*from.ip(), l));
        }
    }
    found
}

/// Asks every address of the own home network, many at the same time.
pub fn everybody<T: Send>(skip: &[Ipv4Addr], ask: impl Fn(Ipv4Addr) -> Option<T> + Sync) -> Vec<T> {
    let own = UdpSocket::bind("0.0.0.0:0").and_then(|s| s.connect("224.0.0.251:5353").and_then(|()| s.local_addr()));
    let Ok(SocketAddr::V4(own)) = own else { return vec![] };
    let own = *own.ip();
    if !own.is_private() {
        return vec![]; // not a home network
    }
    let [a, b, c, _] = own.octets();
    let all: Vec<Ipv4Addr> = (1..255).map(|d| Ipv4Addr::new(a, b, c, d)).filter(|ip| *ip != own && !skip.contains(ip)).collect();
    let (next, found) = (AtomicUsize::new(0), Mutex::new(vec![]));
    std::thread::scope(|s| {
        for _ in 0..48 {
            s.spawn(|| {
                while let Some(ip) = all.get(next.fetch_add(1, Ordering::Relaxed)) {
                    if let Some(t) = ask(*ip) {
                        found.lock().unwrap().push(t);
                    }
                }
            });
        }
    });
    found.into_inner().unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mdns_question_is_well_formed() {
        let q = mdns_query("_huesync._tcp");
        assert_eq!(q[12], 8);
        assert_eq!(&q[13..21], b"_huesync");
        assert_eq!(&q[q.len() - 5..], &[0, 0, 12, 0, 1]);
    }

    #[test]
    fn mdns_answer_is_read_with_short_and_broken_names() {
        let mut p = mdns_query("_hue._tcp");
        p[7] = 1; // one answer
        p.extend_from_slice(&[0xc0, 12, 0, 12, 0, 1, 0, 0, 0, 9, 0, 9]);
        p.extend_from_slice(b"\x06Bridge\xc0\x0c");
        assert_eq!(mdns_answer(&p), [("_hue._tcp".to_owned(), "Bridge".to_owned())]);
        for n in 0..p.len() {
            mdns_answer(&p[..n]);
        }
        let end = p.len();
        p[end - 1] = end as u8 - 2; // points at itself
        assert!(mdns_answer(&p).is_empty());
        assert!(mdns_answer(&[0xff; 64]).is_empty());
    }

    #[test]
    fn the_name_from_the_router_is_read() {
        let of = ["7", "0", "0", "10", "in-addr", "arpa"].map(String::from);
        let mut p = vec![0, 0, 0x81, 0x80, 0, 1, 0, 1, 0, 0, 0, 0];
        for part in &of {
            p.push(part.len() as u8);
            p.extend_from_slice(part.as_bytes());
        }
        p.extend_from_slice(&[0, 0, 12, 0, 1, 0xc0, 12, 0, 12, 0, 1, 0, 0, 0, 9, 0, 12]);
        p.extend_from_slice(b"\x05Shelf\x03box\x00\x00");
        assert_eq!(pointer(&p, &of).as_deref(), Some("Shelf"));
        assert_eq!(pointer(&p, &of[1..]), None, "a name of somebody else");
        for n in 0..p.len() - 8 {
            pointer(&p[..n], &of);
        }
        p[7] = 0;
        assert_eq!(pointer(&p, &of), None, "the router knows none");
    }

    #[test]
    fn hex_there_and_back() {
        assert_eq!(unhex(&hex(&[0, 171, 255])), Some(vec![0, 171, 255]));
        assert_eq!((unhex("abc"), unhex("zz"), unhex("ä")), (None, None, None));
    }

    #[test]
    fn a_port_in_the_address_is_kept() {
        assert_eq!((at("10.0.0.2", 6466, 1), at("127.0.0.1:900", 6466, 1)), ("10.0.0.2:6467".into(), "127.0.0.1:901".into()));
    }
}
