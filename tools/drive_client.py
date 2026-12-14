#!/usr/bin/env python3
"""Sends one command to a drive socket and prints the reply (stdlib only).

Usage: drive_client.py <socket> <cmd> [args...]
       drive_client.py <socket> login [user [password]]          (OIDC browser flow)
       drive_client.py <socket> login-password [user [password]] (password form)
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


def send_command(path: str, args: list) -> str:
    """Sends one command to the app and returns its reply (raises OSError)."""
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
        sock.connect(path)
        sock.sendall(line.encode())
        chunks = []
        while True:
            data = sock.recv(65536)
            if not data:
                break
            chunks.append(data)
    return b"".join(chunks).decode(errors="replace")


def password_login(path: str, args: list) -> int:
    """Types the user and password into the app's password sign-in form (a server without
    OIDC, e.g. the legacy homeserver on :8018) and clicks Sign in. Assumes the form is (or,
    after the server picker, becomes) the current screen."""
    directory = os.path.dirname(path)
    user = args[0] if args else open(os.path.join(directory, "user")).read().strip()
    if len(args) > 1:
        password = args[1]
    elif user.startswith("legacy-"):  # legacy-alice / alice-password (testing/setup-legacy.sh)
        password = f"{user[len('legacy-'):]}-password"
    else:
        password = f"{user}-password"
    # Wait for the password form itself, polling the tree for its two inputs (30 s) instead
    # of assuming the step before (Continue in the server picker) landed there: after
    # Continue the app still checks the server ("Checking the server…", the picker's one
    # input still on screen) and the password form appears only when that check answers.
    # On timeout the steps below (wait "Username") produce the error reply.
    deadline = time.time() + 30
    while time.time() < deadline:
        try:
            tree = send_command(path, ["tree", "400"])
        except (OSError, socket.timeout):
            break
        if sum(1 for line in tree.splitlines() if line.startswith("input ")) >= 2:
            break
        time.sleep(0.2)
    # The heading is also "Sign in": the button is the second one, the inputs are #input 1 and 2.
    steps = [
        ["wait", "Username", "30"],
        ["click", "#input", "1"],
        ["type", user],
        ["click", "#input", "2"],
        ["type", password],
        ["click", "Sign in", "2"],
        ["wait", "Welcome", "60"],
    ]
    for step in steps:
        try:
            reply = send_command(path, step)
        except (OSError, socket.timeout) as err:
            print(f"ERR cannot talk to {path}: {err}", file=sys.stderr)
            return 1
        if reply.startswith("ERR"):
            sys.stdout.write(reply)
            print(f"ERR password sign-in of {user} failed at: {' '.join(step)}")
            return 1
    print(f"OK password sign-in done for {user}")
    return 0


def main() -> int:
    if len(sys.argv) >= 3 and sys.argv[2] == "login":
        return browser_login(sys.argv[1], sys.argv[3:])
    if len(sys.argv) >= 3 and sys.argv[2] == "login-password":
        return password_login(sys.argv[1], sys.argv[3:])
    if len(sys.argv) < 3:
        print("usage: drive_client.py <socket> <cmd> [args...]", file=sys.stderr)
        return 2
    path, args = sys.argv[1], sys.argv[2:]
    try:
        reply = send_command(path, args)
    except (OSError, socket.timeout) as err:
        print(f"ERR cannot talk to {path}: {err}", file=sys.stderr)
        return 1
    sys.stdout.write(reply)
    return 1 if reply.startswith("ERR") else 0


if __name__ == "__main__":
    sys.exit(main())
