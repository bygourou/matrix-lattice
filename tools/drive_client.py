#!/usr/bin/env python3
"""Sends one command to a drive socket and prints the reply (stdlib only).

Usage: drive_client.py <socket> <cmd> [args...]
Every argument is quoted for the server (double quotes, `\\` and `\\"` escaped, newlines as `\\n`).
"""
import os
import re
import socket
import sys
import time
import urllib.error
import urllib.parse
import urllib.request
from http.cookiejar import CookieJar


def quote(arg: str) -> str:
    escaped = arg.replace("\\", "\\\\").replace('"', '\\"').replace("\n", "\\n")
    return f'"{escaped}"'


class NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, *args, **kwargs):
        return None


def browser_login(path: str, args: list) -> int:
    """Plays the browser of an OIDC sign-in (MAS): the app wrote its authorize URL to
    <dir>/opened (the opener shim of tools/drive); this logs in and follows the callback."""
    directory = os.path.dirname(path)
    user = args[0] if args else open(os.path.join(directory, "user")).read().strip()
    password = args[1] if len(args) > 1 else f"{user}-password"
    opened = os.path.join(directory, "opened")
    url = None
    for _ in range(50):
        if os.path.exists(opened):
            lines = open(opened).read().split()
            if lines:
                url = lines[-1]
                # Consume it: a later sign-in must wait for the app's new URL, not replay this one
                # (its loopback port is closed once the flow ends).
                with open(opened + ".used", "a") as used:
                    used.write("\n".join(lines) + "\n")
                os.remove(opened)
                break
        time.sleep(0.2)
    if url is None:
        print("ERR no browser URL yet: click Continue on the sign-in screen first")
        return 1
    web = urllib.request.build_opener(
        NoRedirect, urllib.request.HTTPCookieProcessor(CookieJar())
    )

    def fetch(target, form=None):
        data = urllib.parse.urlencode(form).encode() if form else None
        try:
            with web.open(target, data=data, timeout=20) as response:
                return response.status, None, response.read().decode(errors="replace")
        except urllib.error.HTTPError as err:
            return err.code, err.headers.get("location"), err.read().decode(errors="replace")

    for _ in range(12):
        status, location, body = fetch(url)
        if location:
            url = urllib.parse.urljoin(url, location).split("#")[0]
            if urllib.parse.urlparse(url).hostname in ("127.0.0.1", "localhost") and "/callback" in url:
                status, _, body = fetch(url)
                print(f"OK browser step done for {user} ({status})")
                return 0
            continue
        csrf = re.search(r'name="csrf" value="([^"]*)"', body)
        if 'name="username"' in body and csrf:
            form = {"csrf": csrf.group(1), "username": user, "password": password}
        elif "/consent/" in url and csrf:
            form = {"csrf": csrf.group(1), "action": "consent"}
        else:
            print(f"ERR unexpected page at {url} ({status})")
            return 1
        status, location, body = fetch(url, form)
        if not location:
            if re.search(r"too many|rate.?limit", body, re.I):
                print(f"ERR the server rate-limited the sign-in of {user}: wait a few minutes or use a fresh user")
            else:
                print(f"ERR the server refused the sign-in of {user} (wrong password?)")
            return 1
        url = urllib.parse.urljoin(url, location).split("#")[0]
        if urllib.parse.urlparse(url).hostname == "127.0.0.1":
            status, _, body = fetch(url)
            print(f"OK browser step done for {user} ({status})")
            return 0
    print("ERR too many redirects")
    return 1


def main() -> int:
    if len(sys.argv) >= 3 and sys.argv[2] == "login":
        return browser_login(sys.argv[1], sys.argv[3:])
    if len(sys.argv) < 3:
        print("usage: drive_client.py <socket> <cmd> [args...]", file=sys.stderr)
        return 2
    path, args = sys.argv[1], sys.argv[2:]
    line = " ".join(quote(a) for a in args) + "\n"
    # `wait`/`gone` can take their own timeout, `sleep` its milliseconds: give the socket that
    # plus the settle time.
    patience = 30.0
    try:
        if args[0] in ("wait", "gone") and len(args) > 2:
            patience = float(args[2]) + 15.0
        elif args[0] == "sleep" and len(args) > 1:
            patience = float(args[1]) / 1000 + 15.0
    except ValueError:
        pass
    with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as sock:
        sock.settimeout(patience)
        try:
            sock.connect(path)
            sock.sendall(line.encode())
            chunks = []
            while True:
                data = sock.recv(65536)
                if not data:
                    break
                chunks.append(data)
        except (OSError, socket.timeout) as err:
            print(f"ERR cannot talk to {path}: {err}", file=sys.stderr)
            return 1
    reply = b"".join(chunks).decode(errors="replace")
    sys.stdout.write(reply)
    return 1 if reply.startswith("ERR") else 0


if __name__ == "__main__":
    sys.exit(main())
