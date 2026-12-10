#!/usr/bin/env python3
"""R47 row 4's network watch (the lead's ruling after attempt 5): every 30 s, a TCP connect from this orb to the edge's
workers.dev host on each address family, direct, and an HTTPS request through the orb's proxy, one JSON line each to
RAW_DIR/net.log. Attempt 5's install failed with ureq's last error, `os error 101` (ENETUNREACH), which this orb gives
every IPv6 connect because it has no IPv6 route; that error hid what the IPv4 connects did. Writes no address, host
name or subdomain. Runs until killed.

  netwatch.py HOST RAW_DIR
"""
import json, os, socket, sys, time, urllib.request
from datetime import datetime, timezone

host, raw = sys.argv[1], sys.argv[2]


def tcp(fam):
    t = time.monotonic()
    try:
        addr = socket.getaddrinfo(host, 443, fam, socket.SOCK_STREAM)[0][4]
    except OSError as e:
        return f"dns {e.errno}"
    s = socket.socket(fam, socket.SOCK_STREAM)
    s.settimeout(10)
    try:
        s.connect(addr)
        return f"ok {round((time.monotonic() - t) * 1000)}ms"
    except OSError as e:
        return f"errno {e.errno} {os.strerror(e.errno) if e.errno else type(e).__name__}"
    finally:
        s.close()


def proxied():
    try:
        with urllib.request.urlopen(f"https://{host}/api/v3/meta", timeout=15) as r:
            return r.status
    except urllib.error.HTTPError as e:
        return e.code
    except Exception as e:  # noqa: BLE001
        return type(e).__name__


while True:
    line = {"at": datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"), "v4": tcp(socket.AF_INET),
            "v6": tcp(socket.AF_INET6), "proxy": proxied()}
    with open(os.path.join(raw, "net.log"), "a") as f:
        f.write(json.dumps(line) + "\n")
    time.sleep(30)
