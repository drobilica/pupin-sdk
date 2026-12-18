"""Validate the exact GitHub merge tested by CI using trusted main tools only."""
import json
import os
from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parent))
import update


def require(ok, message):
    if not ok:
        raise ValueError(message)


def validate(files):
    manifest = 'crates/pupinui/Cargo.toml'
    require(set(files) in ({'Cargo.lock'}, {manifest, 'Cargo.lock'}), 'unexpected changes')
    before, after = files['Cargo.lock']
    update.check_removed(before, after, manifest in files)
    changes = update.changed(before, after)
    require(changes, 'no upgrades')
    if manifest in files:
        tag, sha = update.latest()
        old, new = files[manifest]
        require(update.align(old, tag) == new, 'partial SDK upgrade or unrelated edits')
        update.verify_sdk(after, tag, sha)
        require(all(p['source'].startswith('git+') for p in changes), 'mixed SDK and crate updates')
    else:
        require(all(update.eligible(p) for p in changes), 'dependency needs review')


def api(path, *args):
    repo = os.environ['GITHUB_REPOSITORY']
    return json.loads(update.run('gh', 'api', f'repos/{repo}/{path}', *args))


def main():
    repo = os.environ['GITHUB_REPOSITORY']
    run = json.loads(Path(os.environ['GITHUB_EVENT_PATH']).read_text())['workflow_run']
    bot = 'dependabot[bot]'
    require(run['path'] == '.github/workflows/ci.yml' and run['event'] == 'pull_request'
            and run['conclusion'] == 'success' and run['actor']['login'] == bot
            and run['head_repository']['full_name'] == repo
            and run['head_branch'].startswith('dependabot/cargo/'), 'unexpected run')
    head = run['head_sha']
    [link] = api(f'commits/{head}/pulls')
    path = f"pulls/{link['number']}"
    base = update.run('git', 'rev-parse', 'HEAD')
    update.run('git', 'fetch', '--no-tags', 'origin', f"refs/pull/{link['number']}/merge")
    merge = update.run('git', 'rev-parse', 'FETCH_HEAD')
    require(update.run('git', 'show', '-s', '--format=%P', merge) == f'{base} {head}', 'stale PR')
    jobs = api(f"actions/runs/{run['id']}/attempts/{run['run_attempt']}/jobs")['jobs']
    require(any(j['name'] == 'test' and j['conclusion'] == 'success' and
                any(s['name'] == 'Tested ' + merge and s['conclusion'] == 'success'
                    for s in j['steps']) for j in jobs), 'untested merge')
    paths = update.run('git', 'diff', '--no-renames', '--name-only', base, merge).splitlines()
    files = {}
    for name in paths:
        require(name in ('Cargo.lock', 'crates/pupinui/Cargo.toml'), 'unexpected file')
        require(update.run('git', 'ls-tree', merge, '--', name).startswith('100644 blob '), 'unexpected mode')
        files[name] = tuple(update.run('git', 'show', f'{ref}:{name}') for ref in (base, merge))
    validate(files)
    pr = api(path)
    require(pr['user']['login'] == bot and pr['head']['repo']['full_name'] == repo
            and pr['head']['ref'] == run['head_branch'] and pr['head']['sha'] == head
            and pr['base']['ref'] == 'main' and pr['base']['sha'] == base
            and pr['merge_commit_sha'] == merge and pr['mergeable_state'] == 'clean'
            and pr['state'] == 'open' and pr['commits'] == 1 and not pr['draft']
            and not pr['requested_reviewers'] and not pr['requested_teams']
            and not any(l['name'].lower() in ('hold', 'do-not-merge') for l in pr['labels'])
            and not api(path + '/reviews'), 'PR changed or held for review')
    api('git/refs/heads/main', '-X', 'PATCH', '-f', 'sha=' + merge, '-F', 'force=false')
    print('Advanced main to', merge)


if __name__ == '__main__':
    main()
