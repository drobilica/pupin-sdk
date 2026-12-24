"""Validate the exact GitHub merge tested by CI using trusted main tools only."""
import json
import os
from pathlib import Path
import sys
import tomllib

sys.path.insert(0, str(Path(__file__).resolve().parent))
import update


class Hold(ValueError):
    pass


def require(ok, message):
    if not ok:
        raise Hold(message)


def validate(files, branch=None):
    manifest = 'crates/pupinui/Cargo.toml'
    require(set(files) in ({'Cargo.lock'}, {manifest, 'Cargo.lock'}), 'unexpected changes')
    if branch:
        require(manifest in files, 'owner sync must upgrade the SDK only')
    before, after = files['Cargo.lock']
    try:
        update.check_removed(before, after, manifest in files)
    except ValueError as error:
        raise Hold(str(error)) from error
    changes = update.changed(before, after)
    require(changes, 'no upgrades')
    if manifest in files:
        tag, sha = update.latest()
        if branch:
            require(branch == 'sdk-sync/' + tag, 'unexpected SDK sync branch')
            lock = tomllib.loads(before)
            for package in lock['package']:
                if package.get('source', '').startswith('git+' + update.SDK + '?tag='):
                    package.update(source=f'git+{update.SDK}?tag={tag}#{sha}', version=tag[1:])
            require(lock == tomllib.loads(after), 'SDK graph or third-party lock changed')
        old, new = files[manifest]
        require(update.align(old, tag) == new, 'partial SDK upgrade or unrelated edits')
        update.verify_sdk(after, tag, sha)
        require(all(p['source'].startswith('git+') for p in changes), 'mixed SDK and crate updates')
    else:
        for p in changes:
            require(update.eligible(p), f"{p['name']} {p['version']} needs review or more time")


def api(path, *args):
    repo = os.environ['GITHUB_REPOSITORY']
    return json.loads(update.run('gh', 'api', f'repos/{repo}/{path}', *args))


def permitted(actor, branch):
    if actor == 'dependabot[bot]':
        return branch.startswith('dependabot/cargo/')
    return (os.environ.get('GITHUB_REPOSITORY') == 'drobilica/pupinUI'
            and actor == 'drobilica' and branch.startswith('sdk-sync/')
            and bool(update.TAG.fullmatch(branch.removeprefix('sdk-sync/'))))


def candidates():
    event = json.loads(Path(os.environ['GITHUB_EVENT_PATH']).read_text())
    if 'workflow_run' in event:
        yield event['workflow_run']
    elif os.environ['GITHUB_EVENT_NAME'] == 'schedule':
        for pr in api('pulls?state=open&base=main&per_page=100'):
            if pr['draft'] or not permitted(pr['user']['login'], pr['head']['ref']):
                continue
            head = pr['head']['sha']
            runs = api(f'actions/workflows/ci.yml/runs?event=pull_request&head_sha={head}')
            if runs['workflow_runs']:
                yield runs['workflow_runs'][0]


def merge_tested(run):
    repo = os.environ['GITHUB_REPOSITORY']
    actor = run['actor']['login']
    require(run['path'] == '.github/workflows/ci.yml' and run['event'] == 'pull_request'
            and run['conclusion'] == 'success'
            and run['head_repository']['full_name'] == repo
            and permitted(actor, run['head_branch']), 'unexpected run')
    head = run['head_sha']
    links = api(f'commits/{head}/pulls')
    require(len(links) == 1, 'ambiguous PR')
    link = links[0]
    path = f"pulls/{link['number']}"
    base = update.run('git', 'rev-parse', 'HEAD')
    if not api(path).get('mergeable'):
        raise Hold('PR needs a fresh merge')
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
    validate(files, run['head_branch'] if actor != 'dependabot[bot]' else None)
    pr = api(path)
    require(pr['user']['login'] == actor and pr['head']['repo']['full_name'] == repo
            and pr['head']['ref'] == run['head_branch'] and pr['head']['sha'] == head
            and pr['base']['ref'] == 'main' and pr['base']['sha'] == base
            and pr['merge_commit_sha'] == merge and pr['mergeable_state'] == 'clean'
            and pr['state'] == 'open' and pr['commits'] == 1 and not pr['draft']
            and not pr['requested_reviewers'] and not pr['requested_teams']
            and not any(l['name'].lower() in ('hold', 'do-not-merge') for l in pr['labels'])
            and not api(path + '/reviews'), 'PR changed or held for review')
    api('git/refs/heads/main', '-X', 'PATCH', '-f', 'sha=' + merge, '-F', 'force=false')
    print('Advanced main to', merge)


def main():
    for run in candidates():
        try:
            merge_tested(run)
            break
        except Hold as error:
            message = f"Held {run['head_branch']} at {run['head_sha'][:7]} — {error}"
            print(message)
            if 'GITHUB_STEP_SUMMARY' in os.environ:
                with open(os.environ['GITHUB_STEP_SUMMARY'], 'a') as summary:
                    print(message, file=summary)


if __name__ == '__main__':
    main()
