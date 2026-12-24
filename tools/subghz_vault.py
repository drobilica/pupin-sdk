#!/usr/bin/env python3
"""Private Sub-GHz snapshots. Device I/O is exclusively through megaLink."""
import argparse
import getpass
import hashlib
import html
import json
import os
from pathlib import Path
import sqlite3
import subprocess
import tempfile
import time
from datetime import datetime, timezone
from cryptography.hazmat.primitives.ciphers.aead import AESGCM
from cryptography.hazmat.primitives.kdf.scrypt import Scrypt
from cryptography.exceptions import InvalidTag

FOLDERS = ("subghz", "metadata", "subghz_remote")


def validate(files):
    for name in files:
        if name == "SUMMARY.txt":
            continue
        parts = name.split("/")
        if (len(parts) != 2 or parts[0] not in FOLDERS or
                not parts[1].endswith(".sub" if parts[0] == "subghz" else ".txt")
                or "\\" in name or "\0" in name):
            raise ValueError("Invalid backup path")
    signals = sum(k.startswith("subghz/") for k in files)
    maps = sum(k.startswith("subghz_remote/") for k in files)
    expected = f"Verified {signals} signals and {maps} remote maps. Missing button references: 0.\n"
    if files.get("SUMMARY.txt") != expected.encode():
        raise ValueError("Missing or incomplete backup")


def sums(files):
    return "".join(sorted(f"{hashlib.sha256(data).hexdigest()}  {name}\n"
                          for name, data in files.items() if name != "SUMMARY.txt")).encode()


def read_folder(root, legacy=False):
    paths = [root / "SUMMARY.txt"]
    for folder in FOLDERS:
        if (root / folder).is_symlink():
            raise ValueError("Linked directory")
        paths.extend((root / folder).iterdir())
    if any(p.is_symlink() or not p.is_file() for p in paths):
        raise ValueError("Unexpected backup entry")
    files = {p.relative_to(root).as_posix(): p.read_bytes() for p in paths}
    validate(files)
    manifest = root / "SHA256SUMS"
    if legacy and not manifest.exists():
        print("Legacy import. Original files have no stored checksums.")
    elif manifest.is_symlink() or manifest.read_bytes() != sums(files):
        raise ValueError("Snapshot checksum mismatch")
    return files


def unpack(files, root):
    validate(files)
    root.mkdir(mode=0o700)
    (root / "SHA256SUMS").write_bytes(sums(files))
    for folder in FOLDERS:
        (root / folder).mkdir(mode=0o700)
    for name, data in files.items():
        with (root / name).open("xb") as f:
            f.write(data)


class Vault:
    def __init__(self, path, password):
        if not password:
            raise ValueError("Empty password")
        new = not path.exists()
        if new:
            path.touch(mode=0o600, exist_ok=False)
        if path.is_symlink() or not path.is_file():
            raise ValueError("Invalid vault path")
        self.db = sqlite3.connect(path)
        self.db.execute("PRAGMA trusted_schema=OFF")
        with self.db:
            if new:
                self.db.executescript("""
                CREATE TABLE config(salt BLOB, check_value BLOB);
                CREATE TABLE objects(id TEXT PRIMARY KEY, data BLOB);
                CREATE TABLE snapshots(id TEXT PRIMARY KEY, data BLOB);
                """)
                salt = os.urandom(16)
            else:
                salt, check = self.db.execute("SELECT * FROM config").fetchone()
            self.cipher = AESGCM(Scrypt(salt=salt, length=32, n=2**16, r=8, p=1).derive(password))
            if new:
                self.db.execute("INSERT INTO config VALUES (?,?)", (salt, self.seal(b"v1", "check")))
            elif self.open(check, "check") != b"v1":
                raise ValueError("Unsupported archive")

    def seal(self, data, context):
        nonce = os.urandom(12)
        return nonce + self.cipher.encrypt(nonce, data, context.encode())

    def open(self, data, context):
        return self.cipher.decrypt(data[:12], data[12:], context.encode())

    def ids(self):
        return [r[0] for r in self.db.execute("SELECT id FROM snapshots ORDER BY id DESC")]

    def manifest(self, stamp):
        row = self.db.execute("SELECT data FROM snapshots WHERE id=?", (stamp,)).fetchone()
        if not row:
            raise ValueError("Snapshot unavailable")
        return json.loads(self.open(row[0], "snapshot/" + stamp))

    def load(self, stamp):
        files = {}
        for name, ref in self.manifest(stamp).items():
            row = self.db.execute("SELECT data FROM objects WHERE id=?", (ref,)).fetchone()
            if not row:
                raise ValueError("Missing encrypted object")
            files[name] = self.open(row[0], "object/" + ref)
        validate(files)
        return files

    def save(self, files):
        validate(files)
        ids = self.ids()
        refs = self.manifest(ids[0]) if ids else {}
        previous = self.load(ids[0]) if ids else {}
        if files == previous:
            return ids[0], 0
        known = {data: refs[name] for name, data in previous.items()}
        manifest = {}
        stamp = datetime.now(timezone.utc).strftime("%Y%m%dT%H%M%S.%fZ")
        added = 0
        with self.db:
            for name, data in files.items():
                if data not in known:
                    ref = os.urandom(16).hex()
                    sealed = self.seal(data, "object/" + ref)
                    self.db.execute("INSERT INTO objects VALUES (?,?)", (ref, sealed))
                    known[data] = ref
                    added += 1
                manifest[name] = known[data]
            sealed = self.seal(json.dumps(manifest).encode(), "snapshot/" + stamp)
            self.db.execute("INSERT INTO snapshots VALUES (?,?)", (stamp, sealed))
            if self.load(stamp) != files:
                raise ValueError("Archive verification failed")
        return stamp, added


def merge(files):
    """Collapse exact duplicate files in a new snapshot, preserving every original."""
    validate(files)
    result = files.copy()
    canonical = {}
    aliases = {}
    for name in sorted(k for k in files if k.startswith("subghz/")):
        stem = Path(name).stem
        note = "metadata/" + stem + ".txt"
        identity = files[name], files.get(note)
        if identity in canonical:
            aliases[stem] = canonical[identity]
            del result[name]
            result.pop(note, None)
        else:
            canonical[identity] = stem
    for name in files:
        if not name.startswith("subghz_remote/"):
            continue
        lines = []
        for line in files[name].decode().splitlines(keepends=True):
            key, sep, value = line.partition(":")
            if sep and (key.strip() in ("UP","DOWN","LEFT","RIGHT","OK","file")
                        or key.strip().startswith("PUPIN_")):
                raw = value.strip()
                filename = raw.rsplit("/", 1)[-1]
                suffix = ".sub" if key.strip() != "file" and filename.endswith(".sub") else ""
                stem = filename.removesuffix(suffix)
                if stem in aliases:
                    start = len(value) - len(value.lstrip()) + len(raw) - len(filename)
                    line = key + sep + value[:start] + aliases[stem] + value[start+len(stem):]
            lines.append(line)
        result[name] = "".join(lines).encode()
    maps = sum(k.startswith("subghz_remote/") for k in result)
    result["SUMMARY.txt"] = (f"Verified {len(canonical)} signals and {maps} remote maps. "
                             "Missing button references: 0.\n").encode()
    validate(result)
    return result


def report(files, path):
    esc = html.escape
    out = ["""<!doctype html><meta charset=utf-8><meta name=viewport content="width=device-width">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'">
<title>Sub-GHz library</title><style>
body{background:#101b24;color:#ecf6f6;font:16px system-ui;margin:auto;max-width:980px;padding:4%}
article,details{background:#1a2b38;border-radius:12px;padding:16px;margin:10px 0;overflow-wrap:anywhere}
h1,h2,summary,b{color:#67edd2}summary{cursor:pointer}a{color:#bae5ff}svg{width:100%;height:64px}
</style><h1>Sub-GHz library</h1><p>Private offline copy · Expand signals to compare</p><h2>Remotes</h2>"""]
    signals = sorted(k for k in files if k.startswith("subghz/"))
    anchors = {k: i for i, k in enumerate(signals)}
    for name in sorted(k for k in files if k.startswith("subghz_remote/")):
        pairs = [tuple(v.strip() for v in line.split(":", 1)) for line in files[name].decode().splitlines() if ":" in line]
        fields = dict(pairs)
        out.append("<article><b>" + esc(Path(name).stem) + "</b>")
        labels = dict(zip(["UP","DOWN","LEFT","RIGHT","OK"],["ULABEL","DLABEL","LLABEL","RLABEL","OKLABEL"]))
        button = "Button"
        count = 0
        for key, val in pairs:
            if key == "button":
                button = val
            if key in labels or key.startswith("PUPIN_") or key == "file":
                if not val or (key == "file" and button == "-"):
                    continue
                label = fields.get(labels.get(key, key.replace("PUPIN_", "LABEL_")), key)
                if key == "file":
                    label = button
                signal = Path(val).name.removesuffix(".sub")
                target = anchors.get("subghz/" + signal + ".sub", "missing")
                out.append(f'<p>{esc(label)} · <a href="#s{target}">{esc(signal)}</a></p>')
                count += 1
        total = fields.get("PupinCount", "0")
        out.append(f"{count} buttons" + (f" / {esc(total)} planned" if total != "0" else "") + "</article>")
    out.append("<h2>Signals</h2>")
    seen = {}
    for name in signals:
        text = files[name].decode()
        fields = dict(l.split(": ",1) for l in text.splitlines() if ": " in l)
        stem = Path(name).stem
        note = files.get("metadata/" + stem + ".txt", b"").decode()
        family = fields.get("# Possible family")
        protocol = fields.get("Protocol", "")
        if protocol == "RAW" and family:
            protocol = f"RAW · possible {family} · receive only"
        out.append(f'<details id="s{anchors[name]}"><summary>{esc(stem)} · {esc(protocol)}</summary>')
        if files[name] in seen:
            out.append("Exact duplicate of " + esc(seen[files[name]]))
        seen[files[name]] = stem
        out.append("<p>" + esc(note) + "</p>")
        pulses = [int(p) for l in text.splitlines() if l.startswith("RAW_Data:") for p in l[9:].split()]
        if pulses:
            x, points = 0, []
            for p in pulses[:512]:
                y = 8 if p > 0 else 52
                points.extend([f"{x},{y}",f"{x+abs(p)},{y}"])
                x += abs(p)
                if x >= 25000:
                    break
            out.append('<svg viewBox="0 0 25000 60" preserveAspectRatio="none"><polyline vector-effect="non-scaling-stroke" fill="none" stroke="#67edd2" points="'+" ".join(points)+'"/></svg>First 25 ms · measured')
        for line in text.splitlines():
            if not line.startswith("RAW_Data:"):
                out.append("<div>" + esc(line) + "</div>")
        out.append("</details>")
    with path.open("x") as f:
        f.write("\n".join(out))


def main():
    os.umask(0o077)
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=["merge","backup","watch","import","list","verify","view","preview","restore"])
    parser.add_argument("vault", type=Path)
    parser.add_argument("--snapshot")
    parser.add_argument("--file", type=Path, help="import directory or new private HTML file")
    parser.add_argument("--ble")
    parser.add_argument("--megalink", default="megalink")
    parser.add_argument("--interval", type=int, default=300)
    args = parser.parse_args()
    if args.action in ("import","view") and not args.file:
        parser.error("--file required")
    if args.interval < 60:
        parser.error("Minimum interval is 60 seconds")
    link = [args.megalink] + (["--ble", args.ble] if args.ble else ["--auto"])
    password = getpass.getpass("Vault passphrase: ")
    if not args.vault.exists():
        if args.action not in ("backup","watch","import"):
            parser.error("Vault not found")
        if len(password) < 12 or password != getpass.getpass("Confirm passphrase: "):
            parser.error("Use matching passphrases with at least 12 characters")
    vault = Vault(args.vault, password.encode())
    del password
    if args.action == "list":
        print("\n".join(vault.ids()))
    elif args.action == "import":
        print(vault.save(read_folder(args.file, legacy=True)))
    elif args.action in ("backup","watch"):
        while True:
            try:
                with tempfile.TemporaryDirectory() as tmp:
                    root = Path(tmp) / "library"
                    subprocess.run(link + [f"subghz-backup:{root}"], check=True, timeout=600)
                    stamp, added = vault.save(read_folder(root))
                    print(stamp, added, "new encrypted objects", flush=True)
            except (subprocess.CalledProcessError, subprocess.TimeoutExpired):
                if args.action != "watch":
                    raise
                print("Backup missed. Retrying next interval.", flush=True)
            if args.action != "watch":
                break
            time.sleep(args.interval)
    else:
        ids = vault.ids()
        if not ids:
            parser.error("Empty vault")
        files = vault.load(args.snapshot or ids[0])
        if args.action == "merge":
            print(vault.save(merge(files)))
        elif args.action == "verify":
            print("Verified", len(files), "files")
        elif args.action == "view":
            report(files, args.file)
        else:
            with tempfile.TemporaryDirectory() as tmp:
                root = Path(tmp) / "library"
                unpack(files, root)
                subprocess.run(link + [f"subghz-{args.action}:{root}"], check=True, timeout=600)


if __name__ == "__main__":
    try:
        main()
    except InvalidTag:
        raise SystemExit("Incorrect passphrase or damaged vault")
