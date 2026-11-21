#!/usr/bin/env python3
"""Inside the reader's network namespace: a TCP listener on 127.0.0.1:8765
(where every vector of 20-remote-vectors.html points) and a DNS catcher on
127.0.0.53:53 and 127.0.0.1:53 (the resolvers /etc/resolv.conf names).
Writes one JSON line per connection or query to the log, until killed.
"""
import json, socket, sys, threading, time

log = open(sys.argv[1], 'a', buffering=1)


def note(kind, **kw):
    log.write(json.dumps({'t': round(time.monotonic(), 3), 'kind': kind, **kw}) + '\n')


def tcp():
    s = socket.socket()
    s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    s.bind(('127.0.0.1', 8765))
    s.listen(64)
    while True:
        c, _ = s.accept()
        c.settimeout(1.0)
        try:
            first = c.recv(4096).split(b'\r\n', 1)[0].decode('latin-1')
        except Exception:
            first = ''
        note('tcp', request=first)
        try:
            c.sendall(b'HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n')
        except Exception:
            pass
        c.close()


def dns(addr):
    u = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    u.bind((addr, 53))
    while True:
        data, _ = u.recvfrom(2048)
        # The question's name, labels after the 12-byte header.
        name, i = [], 12
        while i < len(data) and data[i]:
            n = data[i]
            name.append(data[i + 1:i + 1 + n].decode('latin-1'))
            i += 1 + n
        note('dns', server=addr, name='.'.join(name))


for target, args in ((tcp, ()), (dns, ('127.0.0.53',)), (dns, ('127.0.0.1',))):
    threading.Thread(target=target, args=args, daemon=True).start()
note('ready')
while True:
    time.sleep(3600)
