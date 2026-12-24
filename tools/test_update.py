from datetime import datetime, timedelta, timezone
from pathlib import Path
import unittest
import tempfile
import json
import os
from unittest.mock import patch

import merge
import update


def lock(name='memchr', version='1.0.0', source=update.REGISTRY):
    return f'[[package]]\nname="{name}"\nversion="{version}"\nsource="{source}"\nchecksum="abc"'


class Updates(unittest.TestCase):
    def test_age_and_hash(self):
        entry = dict(yanked=False, cksum='abc')
        now = datetime.now(timezone.utc)
        with patch.object(update, 'releases', return_value={'1.0.1': entry}):
            files = {'Cargo.lock': (lock(), lock(version='1.0.1'))}
            entry['pubtime'] = (now - timedelta(days=7)).isoformat()
            merge.validate(files)
            for change in [dict(pubtime=now.isoformat()), dict(yanked=True), dict(cksum='bad')]:
                with patch.dict(entry, change), self.assertRaises(ValueError):
                    merge.validate(files)

    def test_review(self):
        for files in [{'Cargo.lock': (lock(), lock('crypto-bigint'))},
                      {'Cargo.lock': (lock(), lock(source='git+other'))},
                      {'tools/update.py': ('a', 'b')}]:
            with self.assertRaises(ValueError):
                merge.validate(files)

    def test_removals(self):
        for mode in (False, True):
            for protected in (lock('cipher'), lock(source='git+other')):
                with self.assertRaises(ValueError):
                    update.check_removed(protected, lock(), mode)

    def test_aligned(self):
        old = f'a = {{ git = "{update.SDK}", tag = "v1.0.0" }}\n'
        new = old.replace('v1.0.0', 'v2.0.0')
        source = f'git+{update.SDK}?tag=v2.0.0#abc'
        with patch.object(update, 'latest', return_value=('v2.0.0', 'abc')):
            files = {'Cargo.lock': (lock(source=f'git+{update.SDK}?tag=v1.0.0#old'), lock(source=source)),
                     'crates/pupinui/Cargo.toml': (old, new)}
            merge.validate(files)
            files['crates/pupinui/Cargo.toml'] = (old * 2, old + new)
            with self.assertRaises(ValueError):
                merge.validate(files)
            with self.assertRaises(ValueError):
                update.verify_sdk(lock(source=source), 'v2.0.0', 'wrong')
            with self.assertRaises(ValueError):
                update.align(new, 'v1.0.0')

    def test_sdk_ci(self):
        tag = dict(name='v1.2.3', commit=dict(sha='abc'))
        build = dict(id=1, head_branch=tag['name'], head_sha='abc', conclusion='success')
        with patch.object(update, 'github', side_effect=[[tag], dict(workflow_runs=[build]), dict(jobs=[])]):
            with self.assertRaises(ValueError):
                update.latest()

    def test_owner_payload(self):
        old = f'a = {{ git = "{update.SDK}", tag = "v1.0.0" }}'
        old_lock = lock(source=f'git+{update.SDK}?tag=v1.0.0#old')
        new_lock = old_lock.replace('1.0.0', '1.1.0').replace('#old', '#new')
        files = {'Cargo.lock': (old_lock, new_lock),
                 'crates/pupinui/Cargo.toml': (old, old.replace('1.0.0', '1.1.0'))}
        with patch.object(update, 'latest', return_value=('v1.1.0', 'new')):
            merge.validate(files, 'sdk-sync/v1.1.0')
            with self.assertRaises(ValueError):
                merge.validate(files, 'sdk-sync/v1.1.1')
            with self.assertRaises(ValueError):
                merge.validate({'Cargo.lock': files['Cargo.lock']}, 'sdk-sync/v1.1.0')
            files['Cargo.lock'] = (old_lock, new_lock + '\ndependencies = ["changed"]')
            with self.assertRaises(ValueError):
                merge.validate(files, 'sdk-sync/v1.1.0')

    def test_owner_scope(self):
        with patch.dict(os.environ, GITHUB_REPOSITORY='drobilica/pupinUI'):
            self.assertTrue(merge.permitted('drobilica', 'sdk-sync/v1.2.3'))
            self.assertFalse(merge.permitted('other', 'sdk-sync/v1.2.3'))
            self.assertFalse(merge.permitted('drobilica', 'sdk-sync/v1.2.3-extra'))
            self.assertFalse(merge.permitted('drobilica', 'dependabot/cargo/utilities'))
        with patch.dict(os.environ, GITHUB_REPOSITORY='drobilica/pupin-sdk'):
            self.assertFalse(merge.permitted('drobilica', 'sdk-sync/v1.2.3'))

    def test_daily_retry(self):
        pr = dict(user=dict(login='dependabot[bot]'), draft=False,
                  head=dict(ref='dependabot/cargo/utilities', sha='abc'))
        with tempfile.NamedTemporaryFile() as event, patch.dict(os.environ,
                GITHUB_EVENT_NAME='schedule', GITHUB_EVENT_PATH=event.name), \
                patch.object(merge, 'api', side_effect=[[pr, dict(pr, draft=True)],
                             dict(workflow_runs=['newest', 'older'])]):
            Path(event.name).write_text('{}')
            self.assertEqual(list(merge.candidates()), ['newest'])

    def test_exact_merge(self):
        bot = {'login': 'dependabot[bot]'}
        repo = {'full_name': 'owner/repo'}
        branch = 'dependabot/cargo/updates'
        run = dict(path='.github/workflows/ci.yml', event='pull_request', conclusion='success',
                   actor=bot, head_repository=repo, head_branch=branch, head_sha='head', id=1, run_attempt=1)
        pr = dict(mergeable=True, user=bot, head=dict(repo=repo, ref=branch, sha='head'), base=dict(ref='main', sha='base'),
                  merge_commit_sha='tested', mergeable_state='clean', state='open', commits=1, draft=False,
                  requested_reviewers=[], requested_teams=[], labels=[])
        step = dict(name='Tested tested', conclusion='success')
        jobs = dict(jobs=[dict(name='test', conclusion='success', steps=[step])])
        def commands(*args):
            if args[0] == 'gh':
                data = {'commits/head/pulls': [dict(number=1)], 'pulls/1': pr, 'pulls/1/reviews': [],
                        'actions/runs/1/attempts/1/jobs': jobs, 'git/refs/heads/main': {}}
                return json.dumps(data[args[2].removeprefix('repos/owner/repo/')])
            if args[1] == 'rev-parse':
                return 'tested' if args[2] == 'FETCH_HEAD' else 'base'
            if args[1] == 'show':
                return 'base head' if args[2] == '-s' else lock(version=args[2])
            return {'fetch': '', 'diff': 'Cargo.lock', 'ls-tree': '100644 blob abc'}[args[1]]
        with tempfile.NamedTemporaryFile() as event, patch.dict(os.environ,
                GITHUB_REPOSITORY='owner/repo', GITHUB_EVENT_PATH=event.name), \
                patch.object(update, 'run', side_effect=commands) as cli, patch.object(update, 'eligible', return_value=True):
            Path(event.name).write_text(json.dumps(dict(workflow_run=run)))
            merge.main()
            self.assertEqual(cli.call_args.args[-3:], ('sha=tested', '-F', 'force=false'))
            for obj, change in [(step, dict(name='Tested stale')), (pr, dict(labels=[dict(name='hold')]))]:
                with patch.dict(obj, change), self.assertRaises(ValueError):
                    merge.merge_tested(run)

    def test_independent_updates(self):
        old = lock() + '\n' + lock('rand')
        new = old.replace('1.0.0', '1.0.1')
        expected = old.replace('1.0.0', '1.0.1', 1)
        with tempfile.TemporaryDirectory() as work:
            path = Path(work) / 'Cargo.lock'
            path.write_text(old)
            def cargo(*args):
                path.write_text(expected if '--precise' in args else new)
            with patch.object(update, 'run', cargo), patch.object(update, 'eligible', lambda p: p['name'] != 'rand'):
                update.update_registry(path)
            self.assertEqual(path.read_text(), expected)


if __name__ == '__main__':
    unittest.main()
