"""Prepare Cargo updates or check a dependency-only diff without compiling it."""
from datetime import datetime, timedelta, timezone
from functools import cache
import json
from pathlib import Path
import re
import subprocess
import sys
import tomllib
import urllib.request

SDK = 'https://github.com/drobilica/pupin-sdk'
REGISTRY = 'registry+https://github.com/rust-lang/crates.io-index'
TAG = re.compile(r'v[0-9]+\.[0-9]+\.[0-9]+')
PIN = re.compile(r'(git = "' + re.escape(SDK) + r'", tag = ")(v\d+\.\d+\.\d+)"')
CRYPTO = set("""
aead argon2 base16ct base64ct blake2 blake3 block-buffer chacha20 chacha20poly1305
cipher cmov const-oid constant_time_eq crypto-bigint crypto-common ctutils
curve25519-dalek curve25519-dalek-derive der digest ecdsa elliptic-curve ff
fiat-crypto getrandom group hkdf hmac hybrid-array inout opaque-ke p256
password-hash pkcs8 poly1305 primefield primeorder rand rand_chacha rand_core
ring sec1 serdect sha2 signature snow spki subtle universal-hash untrusted voprf
wnaf zeroize zeroize_derive
""".split())


def run(*args):
    return subprocess.check_output(args, text=True, timeout=300).strip()


def get(url):
    request = urllib.request.Request(url, headers={'User-Agent': 'pupin-sdk-updater'})
    with urllib.request.urlopen(request, timeout=30) as response:
        return response.read().decode()


def github(path):
    return json.loads(get('https://api.github.com/repos/drobilica/pupin-sdk/' + path))


def version(tag):
    if not TAG.fullmatch(tag):
        raise ValueError('expected stable SDK tag')
    return tuple(map(int, tag[1:].split('.')))


@cache
def latest():
    tags = github('tags?per_page=100')
    release = max((t for t in tags if TAG.fullmatch(t['name'])), key=lambda t: version(t['name']))
    tag, sha = release['name'], release['commit']['sha']
    runs = github(f'actions/workflows/ci.yml/runs?event=push&branch={tag}&head_sha={sha}')
    for build in runs['workflow_runs']:
        if (build['head_branch'] == tag and build['head_sha'] == sha
                and build['conclusion'] == 'success'):
            jobs = github(f"actions/runs/{build['id']}/jobs")
            if any(j['name'] == 'test' and j['conclusion'] == 'success'
                   and any(label.endswith('-arm') for label in j['labels'])
                   and any(s['name'] == 'Run cargo test --workspace --locked'
                           and s['conclusion'] == 'success' for s in j['steps'])
                   for j in jobs['jobs']):
                return tag, sha
    raise ValueError(f'{tag} lacks successful ARM64 tag CI')


@cache
def releases(name):
    if not re.fullmatch('[a-zA-Z0-9_-]+', name):
        raise ValueError('invalid crate')
    key = name.lower()
    prefix = str(len(key)) if len(key) <= 2 else '3/' + key[0] if len(key) == 3 else key[:2] + '/' + key[2:4]
    records = get(f'https://index.crates.io/{prefix}/{key}')
    return {r['vers']: r for r in map(json.loads, records.splitlines())}


def eligible(package):
    name = package['name']
    if package.get('source') != REGISTRY or name in CRYPTO:
        return False
    release = releases(name)[package['version']]
    if release['yanked'] or release['cksum'] != package['checksum']:
        raise ValueError(f'invalid registry checksum or yanked version for {name}')
    return datetime.fromisoformat(release['pubtime']) + timedelta(days=7) <= datetime.now(timezone.utc)


def packages(lock):
    return tomllib.loads(lock)['package']


def changed(before, after):
    seen = {(p['name'], p['version'], p.get('source'), p.get('checksum')) for p in packages(before)}
    return [p for p in packages(after) if 'source' in p
            and (p['name'], p['version'], p['source'], p.get('checksum')) not in seen]


def check_removed(before, after, sdk):
    for p in changed(after, before):
        if sdk and p['source'].startswith(f'git+{SDK}?tag='):
            continue
        if p['source'] != REGISTRY or p['name'] in CRYPTO:
            raise ValueError('removed protected dependency ' + p['name'])


def align(text, tag):
    pins = PIN.findall(text)
    if not pins or any(version(t) > version(tag) for _, t in pins):
        raise ValueError('missing or newer SDK pin')
    return PIN.sub(lambda m: m[1] + tag + '"', text)


def verify_sdk(lock, tag, sha):
    pins = {p['source'] for p in packages(lock) if p.get('source', '').startswith('git+')}
    if pins != {f'git+{SDK}?tag={tag}#{sha}'}:
        raise ValueError('unexpected SDK revision')


def update_sdk(manifest, lock):
    tag, sha = latest()
    text = manifest.read_text()
    manifest.write_text(align(text, tag))
    run('cargo', 'update', '--workspace')
    verify_sdk(lock.read_text(), tag, sha)


def update_registry(lock):
    original = lock.read_text()
    run('cargo', 'update')
    updates = changed(original, lock.read_text())
    allowed = [p for p in updates if eligible(p)]
    if len(allowed) == len(updates):
        return
    lock.write_text(original)
    for p in allowed:
        previous = [old for old in packages(lock.read_text())
                    if old['name'] == p['name'] and old.get('source') == REGISTRY]
        if len(previous) != 1 or previous[0]['version'] == p['version']:
            continue
        saved = lock.read_text()
        try:
            run('cargo', 'update', '--offline', '-p', p['name'], '--precise', p['version'])
            if all(eligible(q) for q in changed(saved, lock.read_text())):
                continue
        except subprocess.CalledProcessError:
            pass
        lock.write_text(saved)
        print('Held', p['name'], p['version'])


def prepare(mode, path):
    manifest, lock = Path(path), Path('Cargo.lock')
    saved = {p: p.read_bytes() for p in (manifest, lock)}
    try:
        if mode == 'sdk':
            update_sdk(manifest, lock)
        elif mode == 'registry':
            update_registry(lock)
        else:
            raise ValueError('expected sdk or registry')
        check_removed(saved[lock].decode(), lock.read_text(), mode == 'sdk')
        for package in changed(saved[lock].decode(), lock.read_text()):
            if mode == 'sdk' and package['source'].startswith('git+'):
                continue
            if not eligible(package):
                raise ValueError('held dependency ' + package['name'])
    except BaseException:
        for file, content in saved.items():
            file.write_bytes(content)
        raise


if __name__ == '__main__':
    prepare(*sys.argv[1:])
