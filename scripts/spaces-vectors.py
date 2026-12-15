#!/usr/bin/env python3
"""Independent computation of the test vectors for spaces@1 (A6 "access spaces").

Uses only the Python library `cryptography` (AES-GCM, HKDF, HMAC, Argon2id), not the
Rust code. Output: JSON as in schemas/vectors/spaces-v1.json. Usage:
    python3 scripts/spaces-vectors.py > schemas/vectors/spaces-v1.json
"""
import base64, hashlib, hmac, json, sys, unicodedata
from cryptography.hazmat.primitives.ciphers.aead import AESGCM
from cryptography.hazmat.primitives.kdf.hkdf import HKDF
from cryptography.hazmat.primitives import hashes

def hkdf(salt, ikm, info, n=32):
    return HKDF(algorithm=hashes.SHA256(), length=n, salt=salt, info=info.encode()).derive(ikm)

SID_HEX = "ab" * 32
SID_RAW = bytes.fromhex(SID_HEX)
SPACE = "s-5b0e9c41d07a3b4e55a0c1d2e3f4a5b6"
out = {"server_id": "sha256:" + SID_HEX, "space": SPACE}

# Sealed chunk
key = bytes([0x11]) * 32
plain = b'{"hello":"space"}'
epoch = 2
kn = hkdf(None, key, "fsip space v1|nonce")
nonce = hmac.new(kn, plain, hashlib.sha256).digest()[:12]
aad = f"fsip space v1|{SID_HEX}|{SPACE}|{epoch}".encode()
ct = AESGCM(key).encrypt(nonce, plain, aad)
sealed = b"FSP1" + epoch.to_bytes(4, "big") + nonce + ct
out["sealed"] = {"key": key.hex(), "epoch": epoch, "plaintext": plain.decode(), "aad": aad.decode(),
                 "nonce": nonce.hex(), "sealed": sealed.hex(), "sealed_sha256": hashlib.sha256(sealed).hexdigest()}

# Link without passphrase
secret = bytes([0x22]) * 32
locator = hkdf(SID_RAW, secret, "fsip link v1|locator")[:16].hex()
lkey = hkdf(SID_RAW, secret, "fsip link v1|seal")
lnonce = bytes([7]) * 12
payload = json.dumps({"space": SPACE, "keys": [{"epoch": 1, "key": base64.b64encode(bytes([0x33]) * 32).decode()}]},
                     separators=(",", ":")).encode()
laad = f"fsip link v1|{SID_HEX}|{locator}".encode()
lct = AESGCM(lkey).encrypt(lnonce, payload, laad)
out["link"] = {"secret": secret.hex(), "secret_text": "s1." + base64.urlsafe_b64encode(secret).decode().rstrip("="),
               "locator": locator, "seal_key": lkey.hex(), "nonce": lnonce.hex(), "aad": laad.decode(),
               "payload": payload.decode(), "sealed_b64": base64.b64encode(lct).decode()}

# Link with passphrase (Argon2id, NFKC)
try:
    from cryptography.hazmat.primitives.kdf.argon2 import Argon2id
    salt = bytes([5]) * 16
    pw = unicodedata.normalize("NFKC", "ｃｏｒｒｅｃｔ horse battery").encode()
    P = Argon2id(salt=salt, length=32, iterations=2, lanes=1, memory_cost=19456).derive(pw)
    pkey = hkdf(SID_RAW, secret + P, "fsip link v1|seal+pass")
    pct = AESGCM(pkey).encrypt(lnonce, payload, laad)
    out["link_passphrase"] = {"passphrase_input": "ｃｏｒｒｅｃｔ horse battery", "passphrase_nfkc": pw.decode(),
                              "kdf": {"alg": "argon2id", "salt": base64.b64encode(salt).decode(), "m_kib": 19456, "t": 2, "p": 1},
                              "argon2id": P.hex(), "seal_key": pkey.hex(), "nonce": lnonce.hex(),
                              "sealed_b64": base64.b64encode(pct).decode()}
except ImportError:
    print("Argon2id is missing in cryptography; vector without passphrase", file=sys.stderr)
json.dump(out, sys.stdout, indent=2, ensure_ascii=False)
print()
