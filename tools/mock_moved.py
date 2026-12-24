"""Made-up devices at a new address, for tests in a network of their own: python3 -I tools/mock_moved.py [--home] [--slow] KIND=ADDRESS=PORT ...

KIND is a service such as _hue._tcp. ADDRESS answers for it when an app looks around, and leads on its port 443 to 127.0.0.1:PORT.
With --home the devices are in a home network 10.9.1.0/24 at the other end of a cable whose end here is called "wifi" (02:00:00:00:00:02
is the other one). They answer whoever is in that network or in 10.9.2.0/24, a second one of the same house; to everybody else they are
silent, as a home is to the Wi-Fi for guests. With --slow each new connection takes 2.5 s, as with the real Sync Box, one after the other.
"""
import os, socket, struct, subprocess, sys, threading, time

home, slow = "--home" in sys.argv, "--slow" in sys.argv
places = [(kind, address, int(port)) for kind, address, port in (a.split("=") for a in sys.argv[1:] if not a.startswith("--"))]
here = os.open("/proc/self/ns/net", os.O_RDONLY)


def ip(*what):
    subprocess.run(["ip", *what], check=True, pass_fds=[here])


def other_end():
    """This thread goes over to the other end of the cable. What it opens stays there."""
    if home:
        os.setns(there, os.CLONE_NEWNET)


if home:
    ip("link", "add", "wifi", "type", "veth", "peer", "name", "home", "address", "02:00:00:00:00:02")
    os.unshare(os.CLONE_NEWNET)
    there = os.open("/proc/self/ns/net", os.O_RDONLY)
    os.setns(here, os.CLONE_NEWNET)
    subprocess.run(["ip", "link", "set", "home", "netns", f"/proc/self/fd/{there}"], check=True, pass_fds=[there])
    os.setns(there, os.CLONE_NEWNET)
    for address in {a for _, a, _ in places}:
        ip("address", "add", address + "/24", "dev", "home")
    ip("link", "set", "home", "up")
    ip("route", "add", "10.9.2.0/24", "dev", "home")


def name(text):
    return b"".join(bytes([len(p)]) + p.encode() for p in text.split(".")) + b"\0"


def copy(a, b):
    try:
        while data := a.recv(65536):
            b.sendall(data)
        b.shutdown(socket.SHUT_WR)
    except OSError:
        pass


handshake = threading.Lock()


def join(a, port):
    if slow:
        with handshake:
            time.sleep(2.5)
    try:
        b = socket.create_connection(("127.0.0.1", port))
    except OSError:
        return a.close()
    for pair in ((a, b), (b, a)):
        threading.Thread(target=copy, args=pair, daemon=True).start()


def lead(address, port):
    other_end()
    server = socket.create_server((address, 443))
    os.setns(here, os.CLONE_NEWNET)
    while True:
        threading.Thread(target=join, args=(server.accept()[0], port), daemon=True).start()


ask = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
ask.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
ask.bind(("224.0.0.251", 5353))
ask.setsockopt(socket.IPPROTO_IP, socket.IP_ADD_MEMBERSHIP, socket.inet_aton("224.0.0.251") + socket.inet_aton(places[0][1] if home else "127.0.0.1"))
answers = []
for kind, address, port in places:
    s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    s.bind((address, 0))
    of, to = name(kind + ".local"), name("Mock." + kind + ".local")
    answers.append((of, s, struct.pack(">6H", 0, 0x8400, 0, 1, 0, 0) + of + struct.pack(">HHIH", 12, 1, 60, len(to)) + to))
    threading.Thread(target=lead, args=(address, port), daemon=True).start()
print("ready", flush=True)
while True:
    question, who = ask.recvfrom(9000)
    for of, s, answer in answers:
        if of in question:
            s.sendto(answer, who)
