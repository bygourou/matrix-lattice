"""Key ids of minisign keys and signatures, as cargo-packager writes them.

cargo-packager stores both as base64 of the minisign text file:
    public key : "untrusted comment: ...\\n" + base64(b"Ed" + key id (8) + ed25519 key (32))
    signature  : "untrusted comment: ...\\n" + base64(b"ED" + key id (8) + signature (64)) + trusted comment + global signature
A signature made by some key carries that key's id, so comparing the two ids tells, without
minisign, that a `.sig` belongs to a public key. It does not verify the signature itself.
"""
import base64
import binascii


class KeyError_(ValueError):
    """The text is not a cargo-packager minisign key or signature."""


def _text(blob, what):
    try:
        return base64.b64decode(blob.strip(), validate=True).decode("utf-8")
    except (binascii.Error, UnicodeDecodeError):
        raise KeyError_(f"{what} is not base64 of a minisign text file") from None


def _id(blob, what, algorithms, size):
    lines = _text(blob, what).splitlines()
    if len(lines) < 2 or not lines[0].startswith("untrusted comment:"):
        raise KeyError_(f"{what} has no 'untrusted comment' line")
    try:
        raw = base64.b64decode(lines[1], validate=True)
    except binascii.Error:
        raise KeyError_(f"{what} has a bad payload line") from None
    if len(raw) != size or raw[:2] not in algorithms:
        raise KeyError_(f"{what} is not a minisign {'key' if size == 42 else 'signature'}")
    return raw[2:10].hex()


def pubkey_id(pubkey):
    """Hex key id of a base64 minisign public key."""
    return _id(pubkey, "the public key", (b"Ed",), 42)


def signature_id(signature):
    """Hex key id of a base64 minisign signature (the content of a `.sig` file)."""
    return _id(signature, "the signature", (b"Ed", b"ED"), 74)


if __name__ == "__main__":
    # CI guard: `LATTICE_UPDATE_PUBKEY=... python3 -I minisign_ids.py` fails unless the variable is a
    # minisign public key. Prints the key id (public).
    import os
    import sys

    try:
        print(f"update public key ok, key id {pubkey_id(os.environ.get('LATTICE_UPDATE_PUBKEY', ''))}")
    except KeyError_ as err:
        sys.exit(f"LATTICE_UPDATE_PUBKEY (repository variable): {err}")
