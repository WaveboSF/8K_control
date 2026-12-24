# /// script
# requires-python = ">=3.10"
# dependencies = ["pyopenssl>=25.3,<27", "cryptography>=46"]
# ///
"""A made-up television for tests, on 127.0.0.1. It speaks "Android TV Remote service v2":
TLS with client certificates, remote control on PORT, pairing on PORT+1 (real: 6466 and 6467).

    uv run --script tools/mock_tv.py PORT [--off] [--boot SECONDS] [--shutdown SECONDS]
                                          [--code A1B2C3] [--known FILE]

uv fetches pyOpenSSL and cryptography by itself; where both are installed, python3 does as well.
The output is the line "ready", then one JSON line for everything that happens. The code that a
real TV shows on its screen is in {"do": "code", "code": "..."}.

--code fixes only the last four digits. The first two are a check value of both certificates and
of these four digits, so they cannot be chosen: always type the code that was printed.
--known FILE keeps the TV's own certificate and the paired clients for the next start.
"""
import argparse, hashlib, json, os, re, secrets, select, signal, socket, sys, threading, time
from datetime import datetime, timedelta, timezone

from cryptography import x509
from cryptography.hazmat.primitives import hashes, serialization
from cryptography.hazmat.primitives.asymmetric import rsa
from OpenSSL import SSL, crypto

MODEL, VENDOR = "MOCK-TV", "Mock"
PING, KEY, IME, POWER, VOLUME = 1, 2, 4, 32, 64  # bits of the features; IME also brings the current app
FEATURES = 639  # all that a real TV offers: also voice (8), an unknown one (16) and app links (512)
KEYS = {24: "VOLUME_UP", 25: "VOLUME_DOWN", 26: "POWER", 164: "VOLUME_MUTE", 223: "SLEEP", 224: "WAKEUP"}
START_LONG, END_LONG, SHORT = 1, 2, 3
OK, ERROR, BAD_CONFIGURATION, BAD_SECRET = 200, 400, 401, 402
PING_EVERY, SILENCE = 5, 16  # seconds
START, printing = time.monotonic(), threading.Lock()


class Gone(Exception):
    """The connection is over; the text says why."""


class Failed(Exception):
    """The pairing failed: (status for the client, why)."""


def say(who, do, **more):
    with printing:
        print(json.dumps({"t": round(time.monotonic() - START, 2), "who": who, "do": do, **more}), flush=True)


# ---- protobuf, as little as needed ----

def varint(n):
    out = bytearray()
    while n > 127:
        out.append(n & 127 | 128)
        n >>= 7
    return bytes(out) + bytes([n])


def message(*fields):
    """(number, value) pairs to bytes. Like proto3, 0, False and "" are left out; b"" is an empty message."""
    out = b""
    for number, value in fields:
        if isinstance(value, int):
            out += varint(number << 3) + varint(value) if value else b""
        elif value != "":
            data = value.encode() if isinstance(value, str) else value
            out += varint(number << 3 | 2) + varint(len(data)) + data
    return out


def read_varint(data, at):
    """(value, next position), or None when the data ends too early."""
    value = 0
    for i in range(10):
        if at + i >= len(data):
            return None
        value |= (data[at + i] & 127) << 7 * i
        if data[at + i] < 128:
            return value, at + i + 1
    raise ValueError("varint too long")


def parse(data):
    """Bytes to {number: int or bytes}; the last one wins. ValueError when it is not protobuf."""
    fields, at = {}, 0
    while at < len(data):
        tag, at = read_varint(data, at) or (0, 0)
        kind = tag & 7
        if tag < 8 or kind not in (0, 1, 2, 5):
            raise ValueError("not a protobuf message")
        size = {1: 8, 5: 4}.get(kind, 0)
        if kind in (0, 2):
            value, at = read_varint(data, at) or (None, 0)
            if value is None:
                raise ValueError("message cut off")
            size = value if kind == 2 else 0
        if at + size > len(data):
            raise ValueError("message cut off")
        fields[tag >> 3] = value if kind == 0 else data[at:at + size]
        at += size
    return fields


def number(fields, n):
    return fields[n] if isinstance(fields.get(n), int) else 0


def raw(fields, n):
    return fields[n] if isinstance(fields.get(n), bytes) else b""


def text(fields, n):
    return raw(fields, n).decode(errors="replace")


# ---- one TLS connection, used by one thread only ----

def tls_context(tv, accept):
    """accept(certificate as DER) decides about the client. No certificate at all is always refused."""
    context = SSL.Context(SSL.TLS_SERVER_METHOD)
    context.set_min_proto_version(SSL.TLS1_2_VERSION)
    context.use_certificate(tv.cert)
    context.use_privatekey(tv.key)
    # Every connection has to show its certificate anew, so no session may be resumed.
    context.set_session_cache_mode(SSL.SESS_CACHE_OFF)
    context.set_options(SSL.OP_NO_TICKET)
    mode = SSL.VERIFY_PEER | SSL.VERIFY_FAIL_IF_NO_PEER_CERT
    context.set_verify(mode, lambda conn, cert, error, depth, ok:
                       depth > 0 or accept(crypto.dump_certificate(crypto.FILETYPE_ASN1, cert)))
    # A real TV refuses with the alert "certificate unknown" (46), OpenSSL would say "unknown ca" (48).
    # The alert follows from the error number; OpenSSL has no other alert for number 29.
    check = context._verify_callback

    @SSL._ffi.callback("int (*)(int, X509_STORE_CTX *)")
    def check_with_alert(ok, store):
        good = check(ok, store)
        if not good:
            SSL._lib.X509_STORE_CTX_set_error(store, 29)
        return good
    context.check_with_alert = check_with_alert  # keeps it alive
    SSL._lib.SSL_CTX_set_verify(context._context, mode, check_with_alert)
    return context


class Link:
    def __init__(self, sock, context):
        sock.setblocking(False)
        self.sock, self.tls, self.data = sock, SSL.Connection(context, sock), b""
        self.tls.set_accept_state()

    def run(self, call, *args, wait=10):
        """Call a TLS function until it is through. TimeoutError when that takes too long."""
        end = time.monotonic() + wait
        while True:
            try:
                return call(*args)
            except SSL.WantReadError:
                ready = select.select([self.sock], [], [], max(0, end - time.monotonic()))[0]
            except SSL.WantWriteError:
                ready = select.select([], [self.sock], [], max(0, end - time.monotonic()))[1]
            except SSL.ZeroReturnError:
                raise Gone("closed by the client") from None
            except SSL.SysCallError as e:
                raise Gone(f"connection lost: {e.args[-1]}") from None
            except SSL.Error as e:
                raise Gone("; ".join(x[-1] for x in e.args[0]) if e.args else "TLS error") from None
            if not ready:
                raise TimeoutError

    def send(self, data):
        data = varint(len(data)) + data
        while data:
            data = data[self.run(self.tls.send, data):]

    def read(self, wait):
        """The next whole message, or None when it is not there in time."""
        end = time.monotonic() + wait
        while True:
            try:
                size = read_varint(self.data, 0)
            except ValueError:
                raise Gone("the client sent no valid message length") from None
            if size and size[0] > 1 << 20:
                raise Gone("the client sent no valid message length")
            if size and len(self.data) >= sum(size):
                data, self.data = self.data[size[1]:sum(size)], self.data[sum(size):]
                return data
            try:
                self.data += self.run(self.tls.recv, 65536, wait=end - time.monotonic())
            except TimeoutError:
                return None

    def close(self):
        """Say goodbye and read what is still on its way; otherwise the last message could get lost."""
        try:
            self.tls.shutdown()
        except SSL.Error:
            pass
        try:
            self.sock.shutdown(socket.SHUT_WR)
            end = time.monotonic() + 1
            while select.select([self.sock], [], [], max(0, end - time.monotonic()))[0] and self.sock.recv(65536):
                pass
        except OSError:
            pass
        self.sock.close()


# ---- the television ----

class Tv:
    def __init__(self, options):
        self.boot, self.shutdown, self.file = options.boot, options.shutdown, options.known
        self.nonce = options.code and bytes.fromhex(options.code[2:])
        self.on, self.moving, self.level, self.muted = not options.off, False, 12, False
        self.lock, self.news = threading.RLock(), []  # news: (feature, message) for all connected clients
        self.paired = []  # certificates as DER
        if self.file and os.path.exists(self.file):
            with open(self.file, "rb") as f:
                pem = f.read()
            self.key = serialization.load_pem_private_key(pem, None)
            self.cert, *clients = x509.load_pem_x509_certificates(pem)
            self.paired = [c.public_bytes(serialization.Encoding.DER) for c in clients]
        else:
            self.make_certificate()
            self.save()

    def make_certificate(self):
        self.key = rsa.generate_private_key(public_exponent=65537, key_size=2048)
        # The last two parts of a real TV's name are the model and the MAC address.
        name = x509.Name([x509.NameAttribute(x509.NameOID.COMMON_NAME,
                                             f"atvremote/mock/mock/{MODEL}/02:00:00:00:00:01")])
        now = datetime.now(timezone.utc)
        self.cert = (x509.CertificateBuilder().subject_name(name).issuer_name(name)
                     .public_key(self.key.public_key()).serial_number(x509.random_serial_number())
                     .not_valid_before(now - timedelta(days=1)).not_valid_after(now + timedelta(days=3650))
                     .sign(self.key, hashes.SHA256()))

    def save(self):
        if self.file:
            pem = serialization.Encoding.PEM
            data = self.key.private_bytes(pem, serialization.PrivateFormat.PKCS8, serialization.NoEncryption())
            for der in [self.cert.public_bytes(serialization.Encoding.DER), *self.paired]:
                data += x509.load_der_x509_certificate(der).public_bytes(pem)
            with open(os.open(self.file + ".new", os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600), "wb") as f:
                f.write(data)
            os.replace(self.file + ".new", self.file)

    def pair(self, der):
        with self.lock:
            if der not in self.paired:
                self.paired.append(der)
                self.save()

    # -- what a remote client gets to know --

    def power_message(self):
        return message((40, message((1, self.on))))  # off is an empty remote_start, not "0"

    def volume_message(self):
        return message((50, message((1, 17), (2, 9), (3, MODEL), (4, 2), (6, 15), (7, self.level), (8, self.muted))))

    def app_message(self):
        return message((20, message((1, message((12, "mock.tv.launcher"))))))

    # -- keys --

    def press(self, code):
        """Do what the key does and say it in one word."""
        with self.lock:
            if code in (26, 223, 224):
                target = {26: not self.on, 223: False, 224: True}[code]
                if self.moving:
                    return "swallowed"
                if target == self.on:
                    return "nothing"
                self.moving = True
                timer = threading.Timer(self.boot if target else self.shutdown, self.arrive, [target])
                timer.daemon = True
                timer.start()
                return "boot" if target else "shutdown"
            if not self.on:
                return "nothing"
            if code in (24, 25, 164):
                if code == 164:
                    self.muted = not self.muted
                else:
                    self.level = min(15, max(0, self.level + (1 if code == 24 else -1)))
                self.news.append((VOLUME, self.volume_message()))
                return "volume"
            return "accepted"

    def arrive(self, on):
        with self.lock:
            self.on, self.moving = on, False
            say("tv", "state", state="on" if on else "off")
            self.news.append((POWER, self.power_message()))


def remote(link, who, tv):
    """The remote control port. The certificate was checked during the TLS handshake."""
    link.send(message((1, message((1, FEATURES), (2, message(
        (1, MODEL), (2, VENDOR), (3, 1), (4, "11"), (5, "mock.tv.remote.service"), (6, "1.0.0")))))))
    active, held, seen = 0, None, 0
    count, waiting, ping_at = 0, [], time.monotonic() + PING_EVERY  # waiting: (val1, time) of unanswered pings
    while True:
        data, now = link.read(0.03), time.monotonic()
        try:
            fields = parse(data or b"")
            inner = {n: parse(v) for n, v in fields.items() if n in (1, 2, 9, 10, 90) and isinstance(v, bytes)}
        except ValueError as e:
            say(who, "bad-message", why=str(e), hex=data[:40].hex())
            continue
        if 1 in inner:
            info = parse(raw(inner[1], 2)) if raw(inner[1], 2) else {}
            say(who, "configure", features=number(inner[1], 1), app=text(info, 5), version=text(info, 6))
            link.send(message((2, b"")))
        if 2 in inner:
            active = number(inner[2], 1) & FEATURES
            say(who, "active", features=number(inner[2], 1))
            with tv.lock:
                seen = len(tv.news)
                state = [(VOLUME, tv.volume_message()), (IME, tv.app_message()), (POWER, tv.power_message())]
            for feature, news in state:
                if active & feature:
                    link.send(news)
        if 9 in inner:
            sent = [val for val, _ in waiting]
            if number(inner[9], 1) in sent:
                del waiting[:sent.index(number(inner[9], 1)) + 1]
            else:
                say(who, "wrong-ping-answer", val1=number(inner[9], 1), expected=sent)
        if 10 in inner:
            code, direction = number(inner[10], 1), number(inner[10], 2)
            with tv.lock:  # so that the key is printed before the state that it leads to
                if not active & KEY:
                    does = "nothing, keys are not active"
                elif direction == START_LONG:
                    held, does = code, "held"
                elif direction == SHORT or direction == END_LONG and held == code:
                    held, does = None, tv.press(code)
                else:
                    does = "nothing, wrong direction"
                say(who, "key", code=code, name=KEYS.get(code, ""), direction=direction, does=does)
                if does in ("boot", "shutdown"):
                    say("tv", "state", state="booting" if does == "boot" else "shutting-down")
        if 90 in inner:
            say(who, "app", link=text(inner[90], 1))
        if other := [n for n in fields if n not in inner]:
            say(who, "other-message", fields=other)
        if 10 in inner or 90 in inner:
            ping_at = now + PING_EVERY  # a command counts as a sign of life

        with tv.lock:
            news, seen = tv.news[seen:], len(tv.news)
        for feature, data in news:
            if active & feature:
                link.send(data)

        if len(waiting) >= 3 and now - waiting[0][1] >= SILENCE - PING_EVERY:
            raise Gone("three pings without an answer")
        if len(waiting) < 3 and now >= ping_at:
            count, ping_at = count + 1, now + PING_EVERY
            waiting.append((count, now))
            link.send(message((8, message((1, count), (2, 100000 + count)))))


def pairing(link, who, tv):
    """The pairing port: any certificate may come, the code from the screen decides."""
    def expect(n, name):
        data = link.read(300)
        if data is None:
            raise Gone(f"no {name} for five minutes")
        try:
            fields = parse(data)
            if number(fields, 2) not in (0, OK):
                raise Gone(f"the client reports status {number(fields, 2)}")
            if number(fields, 1) != 2 or number(fields, 2) != OK or not isinstance(fields.get(n), bytes):
                raise Failed(ERROR, f"expected {name} with version 2 and status 200, got {data[:60].hex()}")
            return parse(fields[n])
        except ValueError as e:
            raise Failed(ERROR, f"{name}: {e}") from None

    def answer(n, inner):
        link.send(message((1, 2), (2, OK), (n, inner)))

    try:
        request = expect(10, "pairing_request")
        say(who, "pairing-request", service=text(request, 1), client=text(request, 2))
        if not raw(request, 1):
            raise Failed(ERROR, "the service name is missing")
        answer(11, b"")
        options = expect(20, "options")
        say(who, "pairing-options", role=number(options, 3))
        hexadecimal = message((1, 3), (2, 6))
        answer(20, message((2, hexadecimal), (3, 1)))
        configuration = expect(30, "configuration")
        encoding = parse(raw(configuration, 1))
        wish = {"type": number(encoding, 1), "length": number(encoding, 2), "role": number(configuration, 2)}
        say(who, "pairing-configuration", **wish)
        if wish != {"type": 3, "length": 6, "role": 1}:
            raise Failed(BAD_CONFIGURATION, "only hexadecimal (3), 6 digits, client role input (1)")
        answer(31, b"")

        der = crypto.dump_certificate(crypto.FILETYPE_ASN1, link.tls.get_peer_certificate())
        client = x509.load_der_x509_certificate(der).public_key()
        if not isinstance(client, rsa.RSAPublicKey):
            raise Failed(ERROR, "the client certificate has no RSA key")
        nonce, digest = tv.nonce or secrets.token_bytes(2), hashlib.sha256()
        for key in (client, tv.key.public_key()):
            for value in (key.public_numbers().n, key.public_numbers().e):
                # Big-endian without leading zero bytes: 256 bytes for 2048 bits, 01 00 01 for 65537.
                digest.update(value.to_bytes((value.bit_length() + 7) // 8, "big"))
        digest.update(nonce)
        secret = digest.digest()
        say(who, "code", code=(secret[:1] + nonce).hex().upper())

        if raw(expect(40, "secret"), 1) != secret:
            raise Failed(BAD_SECRET, "wrong secret")
        tv.pair(der)
        say(who, "paired", certificate=hashlib.sha256(der).hexdigest()[:16])
        answer(41, message((1, secret)))
        raise Gone("pairing complete")
    except ValueError as e:
        failed = Failed(ERROR, str(e))
    except Failed as e:
        failed = e
    status, why = failed.args
    say(who, "pairing-failed", status=status, why=why)
    link.send(message((1, 2), (2, status)))
    raise Gone("pairing failed")


def serve(sock, port, context, talk, tv):
    """One client, from the handshake to the end. Nothing that it does may stop the mock."""
    who, link = "?", None
    try:
        who = "%s:%d" % sock.getpeername()[:2]
        link = Link(sock, context)
        try:
            link.run(link.tls.do_handshake)
        except (Gone, TimeoutError) as e:
            why = {"certificate verify failed": "the certificate is not paired",
                   "peer did not return a certificate": "no client certificate"}.get(str(e))
            say(who, "refused" if why else "no-handshake", port=port, why=why or str(e) or "too slow")
            return
        say(who, "connect", port=port, tls=link.tls.get_protocol_version_name())
        talk(link, who, tv)
    except Gone as e:
        say(who, "closed", port=port, why=str(e))
    except Exception as e:
        say(who, "closed", port=port, why=f"{type(e).__name__}: {e}")
    finally:
        link.close() if link else sock.close()


def listen(server, *more):
    while True:
        try:
            sock, _ = server.accept()
        except OSError:
            time.sleep(0.1)
            continue
        threading.Thread(target=serve, args=(sock, *more), daemon=True).start()


def main():
    signal.pthread_sigmask(signal.SIG_BLOCK, {signal.SIGTERM, signal.SIGINT})
    p = argparse.ArgumentParser(description="A made-up television for tests, on 127.0.0.1.")
    p.add_argument("port", type=int, help="remote control; the pairing is on the next port")
    p.add_argument("--off", action="store_true", help="start in standby")
    p.add_argument("--boot", type=float, default=2, help="seconds until it is on (2)")
    p.add_argument("--shutdown", type=float, default=1, help="seconds until it is off (1)")
    p.add_argument("--code", help="six hexadecimal digits, of which the last four are used")
    p.add_argument("--known", metavar="FILE", help="keep the paired clients here")
    options = p.parse_args()
    if options.code and not re.fullmatch("[0-9A-Fa-f]{6}", options.code):
        p.error("--code needs six hexadecimal digits")
    tv = Tv(options)
    servers = [socket.create_server(("127.0.0.1", options.port + i)) for i in (0, 1)]
    print("ready", flush=True)
    for server, *more in (
            (servers[0], "remote", tls_context(tv, lambda der: der in tv.paired), remote),
            (servers[1], "pairing", tls_context(tv, lambda der: True), pairing)):
        threading.Thread(target=listen, args=(server, *more, tv), daemon=True).start()
    signal.sigwait({signal.SIGTERM, signal.SIGINT})
    sys.stdout.flush()
    os._exit(0)  # like a pulled plug: the system closes all connections


if __name__ == "__main__":
    main()
