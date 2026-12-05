"""Check the agent sandbox mode: a fresh unique child per start, refusals
before any state, nothing on stdout, the receipt, and descriptor passing;
and the same for a sandbox that is a git worktree of a fixture repository
made at test time."""
# Copyright 2026 Seraphina Studios. SPDX-License-Identifier: MIT
import contextlib
import hashlib
import importlib.util
import json
import os
import resource
from pathlib import Path
import shutil
import stat
import subprocess
import sys
import tempfile
import unittest

SCRIPT = Path(__file__).with_name('provision-sandbox.py')
spec = importlib.util.spec_from_file_location('sandbox_provision', SCRIPT)
sandbox = importlib.util.module_from_spec(spec)
spec.loader.exec_module(sandbox)
PREFIX = 'tilewright sandbox: '

# A stand-in for the editor: it reports its arguments and the directories
# its descriptors hold, then copies its input to its output unchanged, so
# the test sees exactly what the helper passes and that it adds nothing to
# the runner's output.
FAKE_EDITOR = '''import json, os, sys
arguments = sys.argv[1:]
opened = {}
for name in os.listdir('/proc/self/fd'):
    try:
        opened[name] = os.readlink('/proc/self/fd/' + name)
    except OSError:
        pass
fds = {}
for flag in ('--world-fd', '--recovery-fd'):
    fd = int(arguments[arguments.index(flag) + 1])
    value = os.fstat(fd)
    fds[flag] = {'fd': fd, 'inode': value.st_ino, 'device': value.st_dev}
with open(os.environ['FAKE_EDITOR_REPORT'], 'w') as report:
    json.dump({'arguments': arguments, 'fds': fds, 'opened': opened}, report)
if 'FAKE_EDITOR_WRITE' in os.environ:
    # A published edit, through the world descriptor only.
    world = fds['--world-fd']['fd']
    with open(f'/proc/self/fd/{world}/world.jsonc', 'r+b') as edited:
        edited.truncate(0)
        edited.write(os.environ['FAKE_EDITOR_WRITE'].encode())
sys.stdout.buffer.write(sys.stdin.buffer.read())
'''


def persistent_root(test):
    """A temporary directory on persistent local storage, or a skip."""
    temporary = tempfile.TemporaryDirectory(dir=os.environ.get('TILEWRIGHT_PERSISTENT_TEST_ROOT'))
    fd = sandbox.provision.directory(Path(temporary.name))
    try:
        sandbox.provision.persistent_mount(fd)
    except ValueError as error:
        temporary.cleanup()
        test.skipTest(f'persistent test root unavailable: {error}')
    finally:
        os.close(fd)
    return temporary


def world(root):
    source = root / 'source'
    source.mkdir()
    (source / 'world.jsonc').write_bytes(b'{"original": true}\n')
    (source / 'nested').mkdir()
    (source / 'nested' / 'data').write_bytes(b'data')
    return source


def tree(root):
    return sorted((str(path.relative_to(root)), path.read_bytes() if path.is_file() else None)
                  for path in root.rglob('*'))


def run(*arguments, stdin=b''):
    return subprocess.run([sys.executable, str(SCRIPT), *map(str, arguments)], input=stdin,
                          capture_output=True, check=False)


def notice(result):
    lines = result.stderr.decode('ascii').splitlines()
    assert len(lines) == 1 and lines[0].startswith(PREFIX), lines
    return json.loads(lines[0][len(PREFIX):])


@unittest.skipUnless(sys.platform == 'linux', 'Linux descriptor provisioning')
class SandboxProvisionTests(unittest.TestCase):
    def test_each_start_makes_a_fresh_private_child_and_prints_nothing_on_stdout(self):
        with persistent_root(self) as temporary:
            root = Path(temporary)
            source = world(root)
            parent = root / 'sandboxes'
            parent.mkdir()
            original = tree(source)
            label = 'client \x1b[31m‮ "label"'
            arguments = ('--world', source, '--destination-parent', parent, '--actor', 'agent:tester',
                         '--client-label', label)
            first, second = run(*arguments), run(*arguments)
            for result in (first, second):
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertEqual(result.stdout, b'')
            self.assertEqual(tree(source), original)
            sandboxes = sorted(parent.iterdir())
            self.assertEqual(len(sandboxes), 2)
            self.assertEqual({notice(first)['sandbox'], notice(second)['sandbox']},
                             {str(path) for path in sandboxes})
            for result in (first, second):
                reported = notice(result)
                path = Path(reported['sandbox'])
                self.assertRegex(path.name, r'^sandbox-[0-9]{8}T[0-9]{6}Z-[0-9a-f]{16}$')
                self.assertEqual(sorted(child.name for child in path.iterdir()),
                                 ['provision.json', 'recovery', 'world'])
                for directory in (path, path / 'world', path / 'recovery', path / 'world/nested'):
                    self.assertEqual(stat.S_IMODE(directory.stat().st_mode), 0o700, directory)
                self.assertEqual(list((path / 'recovery').iterdir()), [])
                self.assertEqual((path / 'world/world.jsonc').read_bytes(), b'{"original": true}\n')
                receipt_path = path / 'provision.json'
                self.assertEqual(stat.S_IMODE(receipt_path.stat().st_mode), 0o600)
                self.assertEqual(reported['receipt'], str(receipt_path))
                data = receipt_path.read_bytes()
                self.assertEqual(reported['receipt_sha256'], hashlib.sha256(data).hexdigest())
                receipt = json.loads(data)
                self.assertEqual(receipt['format'], 'tilewright.sandbox-provision/1')
                self.assertEqual(receipt['actor'], 'agent:tester')
                self.assertEqual(receipt['client_label'], label)
                self.assertEqual(receipt['copy'], {'files': 2, 'bytes': 23})
                self.assertEqual(set(receipt['roots']), {'session', 'world', 'recovery'})
                for name, root_identity in receipt['roots'].items():
                    directory = path if name == 'session' else path / name
                    self.assertEqual(root_identity['inode'], directory.stat().st_ino, name)
                # The receipt and the notice are ASCII: the label's escape
                # and bidi characters are written as JSON escapes.
                self.assertTrue(data.isascii())
                self.assertNotIn(b'\x1b', result.stderr)
            self.assertNotEqual(notice(first)['receipt_sha256'], notice(second)['receipt_sha256'])

    def test_refusals_create_nothing_and_print_nothing_on_stdout(self):
        with persistent_root(self) as temporary:
            root = Path(temporary)
            source = world(root)
            parent = root / 'sandboxes'
            parent.mkdir()
            base = ('--world', source, '--destination-parent', parent)
            cases = {
                'no prefix': ('--actor', 'tester'),
                'prefix only': ('--actor', 'agent:'),
                'human actor': ('--actor', 'human:tester'),
                'trailing space': ('--actor', 'agent:tester '),
                'not ASCII': ('--actor', 'agent:téster'),
                'control': ('--actor', 'agent:te\x1bster'),
                'too long': ('--actor', 'agent:' + 'x' * 251),
                'long label': ('--actor', 'agent:tester', '--client-label', 'é' * 129),
                'empty label': ('--actor', 'agent:tester', '--client-label', ''),
                'no editor': ('--actor', 'agent:tester', '--editor', root / 'missing-editor'),
                'old destination': ('--actor', 'agent:tester', '--destination', root / 'session'),
                'font pack': ('--actor', 'agent:tester', '--font-pack', root),
                'mcp without editor': ('--actor', 'agent:tester', '--mcp'),
                'mcp with a value': ('--actor', 'agent:tester', '--mcp=yes'),
            }
            for case, extra in cases.items():
                result = run(*base, *extra)
                self.assertNotEqual(result.returncode, 0, case)
                self.assertEqual(result.stdout, b'', case)
                self.assertEqual(list(parent.iterdir()), [], case)
                self.assertFalse((root / 'session').exists(), case)
            self.assertIsNotNone(sandbox.sandbox_actor('agent:' + 'x' * 250))
            # A world that is a link or a file is refused before the
            # sandbox is made.
            link = root / 'world-link'
            link.symlink_to(source, target_is_directory=True)
            plain = source / 'world.jsonc'
            for world_path in (link, plain, root / 'absent'):
                result = run('--world', world_path, '--destination-parent', parent, '--actor', 'agent:tester')
                self.assertNotEqual(result.returncode, 0, world_path)
                self.assertIn(b'not a link', result.stderr)
                self.assertEqual(result.stdout, b'')
                self.assertEqual(list(parent.iterdir()), [], world_path)
            self.assertEqual(sandbox.client_label('x' * 256), 'x' * 256)
            self.assertEqual(sandbox.client_label('\u00e9' * 128), '\u00e9' * 128)
            for label in ('x' * 257, '\u00e9' * 128 + 'x', '\udcff'):
                with self.assertRaises(ValueError):
                    sandbox.client_label(label)
            inside = source / 'nested'
            result = run('--world', source, '--destination-parent', inside, '--actor', 'agent:tester')
            self.assertNotEqual(result.returncode, 0)
            self.assertIn(b'inside it', result.stderr)
            self.assertEqual(sorted(path.name for path in inside.iterdir()), ['data'])
            result = run('--world', source, '--destination-parent', source, '--actor', 'agent:tester')
            self.assertNotEqual(result.returncode, 0)
            self.assertEqual(sorted(path.name for path in source.iterdir()), ['nested', 'world.jsonc'])
            missing = run('--world', root / 'absent', '--destination-parent', parent, '--actor', 'agent:tester')
            self.assertNotEqual(missing.returncode, 0)
            self.assertEqual(missing.stdout, b'')
            self.assertEqual(list(parent.iterdir()), [])
            # A copy refused part-way, here for a link, is found only after
            # the sandbox was made: it is kept for inspection, never deleted.
            linked = root / 'linked'
            linked.mkdir()
            (linked / 'a-link').symlink_to(source / 'world.jsonc')
            refused = run('--world', linked, '--destination-parent', parent, '--actor', 'agent:tester')
            self.assertNotEqual(refused.returncode, 0)
            self.assertEqual(refused.stdout, b'')
            self.assertIn(b'preserve any created state', refused.stderr)
            self.assertIn(b'link or special file', refused.stderr)
            self.assertEqual(len(list(parent.iterdir())), 1)
            self.assertEqual((source / 'world.jsonc').read_bytes(), b'{"original": true}\n')

    def test_the_notice_escapes_a_parent_path_that_is_not_ascii(self):
        with persistent_root(self) as temporary:
            root = Path(temporary)
            source = world(root)
            parent = root / 'sandboxes-\u202e\u2028\u00e9\x1b'
            parent.mkdir()
            result = run('--world', source, '--destination-parent', parent, '--actor', 'agent:tester')
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertTrue(result.stderr.isascii(), result.stderr)
            self.assertNotIn(b'\x1b', result.stderr)
            reported = notice(result)
            self.assertEqual(Path(reported['sandbox']).parent, parent)
            self.assertTrue(Path(reported['sandbox']).is_dir())

    def test_a_name_that_is_taken_is_never_adopted(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            names = iter(['0' * 16, '0' * 16, '1' * 16])
            original = (sandbox.secrets.token_hex, sandbox.time.strftime)
            sandbox.secrets.token_hex = lambda size: next(names)
            sandbox.time.strftime = lambda *arguments: '20261115T000000Z'
            try:
                taken = root / f'sandbox-20261115T000000Z-{"0" * 16}'
                taken.mkdir()
                (taken / 'kept').write_bytes(b'kept')
                fd = sandbox.provision.directory(root)
                try:
                    name = sandbox.fresh_child(fd)
                finally:
                    os.close(fd)
            finally:
                sandbox.secrets.token_hex, sandbox.time.strftime = original
            self.assertEqual(name, f'sandbox-20261115T000000Z-{"1" * 16}')
            self.assertEqual(sorted(path.name for path in taken.iterdir()), ['kept'])
            self.assertEqual(stat.S_IMODE((root / name).stat().st_mode), 0o700)
            self.assertEqual(list((root / name).iterdir()), [])

    def test_volatile_tmpfs_is_refused_before_creating_a_sandbox(self):
        volatile = '/dev/shm' if Path('/dev/shm').is_dir() and os.access('/dev/shm', os.W_OK) else '/tmp'
        with tempfile.TemporaryDirectory(dir=volatile) as temporary:
            root = Path(temporary)
            fd = sandbox.provision.directory(root)
            try:
                try:
                    sandbox.provision.persistent_mount(fd)
                except ValueError:
                    pass
                else:
                    self.skipTest('no writable volatile test mount available')
            finally:
                os.close(fd)
            source = world(root)
            parent = root / 'sandboxes'
            parent.mkdir()
            result = run('--world', source, '--destination-parent', parent, '--actor', 'agent:tester')
            self.assertNotEqual(result.returncode, 0)
            self.assertEqual(result.stdout, b'')
            self.assertEqual(list(parent.iterdir()), [])

    def test_the_runner_gets_exactly_the_two_directories_and_the_protocol_streams(self):
        with persistent_root(self) as temporary:
            root = Path(temporary)
            source = world(root)
            parent = root / 'sandboxes'
            parent.mkdir()
            editor = root / 'fake-editor'
            editor.write_text(f'#!{sys.executable} -I\n{FAKE_EDITOR}')
            editor.chmod(0o700)
            report = root / 'report.json'
            requests = b'{"request":"status"}\n{"request":"quit"}\n'
            # Descriptors the launcher leaks into the helper, each on the
            # source world's own file: every other free low number, so the
            # helper's own descriptors, the two it passes among them, land
            # in the holes between them and after the last; and one far
            # above the open-file limit the helper is started with.
            source_file = os.open(source / 'world.jsonc', os.O_RDONLY)
            free = []
            for number in range(3, 40):
                try:
                    os.fstat(number)
                except OSError:
                    free.append(number)
            leaked = free[1:12:2]
            # Room for a descriptor above the child's lowered limit.
            limit = resource.getrlimit(resource.RLIMIT_NOFILE)
            ceiling = limit[1] if limit[1] != resource.RLIM_INFINITY else 1 << 20
            resource.setrlimit(resource.RLIMIT_NOFILE, (min(ceiling, 4096), limit[1]))
            high = min(2000, min(ceiling, 4096) - 1)
            lowered = min(1024, high // 2)
            for number in (*leaked, high):
                os.dup2(source_file, number)
            try:
                result = subprocess.run(
                    [sys.executable, str(SCRIPT), '--world', str(source), '--destination-parent', str(parent),
                     '--actor', 'agent:tester', '--client-label', 'a label', '--editor', str(editor)],
                    input=requests, capture_output=True, check=False, pass_fds=(*leaked, high),
                    preexec_fn=lambda: resource.setrlimit(resource.RLIMIT_NOFILE, (lowered, limit[1])),
                    env={**os.environ, 'FAKE_EDITOR_REPORT': str(report)})
            finally:
                for number in (source_file, *leaked, high):
                    os.close(number)
                resource.setrlimit(resource.RLIMIT_NOFILE, limit)
            self.assertEqual(result.returncode, 0, result.stderr)
            # Standard input reaches the runner, and its output is all
            # there is on standard output.
            self.assertEqual(result.stdout, requests)
            reported = notice(result)
            path = Path(reported['sandbox'])
            seen = json.loads(report.read_text())
            arguments = seen['arguments']
            self.assertEqual(arguments[0], 'sandbox')
            self.assertEqual(arguments[arguments.index('--actor') + 1], 'agent:tester')
            self.assertEqual(arguments[arguments.index('--client-label') + 1], 'a label')
            self.assertEqual(arguments[arguments.index('--receipt-sha256') + 1], reported['receipt_sha256'])
            self.assertEqual(len(arguments), 11)
            receipt = json.loads((path / 'provision.json').read_text())
            fds = set()
            for flag, child in (('--world-fd', 'world'), ('--recovery-fd', 'recovery')):
                self.assertEqual(seen['fds'][flag]['inode'], receipt['roots'][child]['inode'], child)
                self.assertEqual(seen['fds'][flag]['device'], receipt['roots'][child]['device'], child)
                fds.add(seen['fds'][flag]['fd'])
            self.assertEqual(len(fds), 2)
            self.assertTrue(all(fd >= 3 for fd in fds))
            # The sandbox itself and its parent are not held open in the
            # runner: only its two children are.
            targets = set(seen['opened'].values())
            self.assertNotIn(str(path), targets)
            self.assertNotIn(str(parent), targets)
            for child in ('world', 'recovery'):
                self.assertIn(str(path / child), targets)
            # Nor anything the helper inherited: only the standard streams
            # and the two directories are open (and the descriptor the
            # report's own listing used, which no longer resolves).
            self.assertNotIn(str(source / 'world.jsonc'), targets)
            self.assertNotIn(str(high), seen['opened'])
            others = {fd for fd in map(int, seen['opened']) if fd > 2} - fds
            self.assertEqual(others, set(), seen['opened'])
            # The leaks were on both sides of the descriptors kept, so the
            # holes between them and after the last were closed too.
            self.assertTrue(any(fd < max(fds) for fd in leaked), (leaked, fds))
            self.assertTrue(any(min(fds) < fd < max(fds) for fd in leaked) or
                            any(fd > max(fds) for fd in leaked), (leaked, fds))

    def test_mcp_starts_the_editing_server_with_the_same_options_each_time(self):
        with persistent_root(self) as temporary:
            root = Path(temporary)
            source = world(root)
            parent = root / 'sandboxes'
            parent.mkdir()
            editor = root / 'fake-editor'
            editor.write_text(f'#!{sys.executable} -I\n{FAKE_EDITOR}')
            editor.chmod(0o700)
            report = root / 'report.json'
            message = b'{"jsonrpc":"2.0","id":1,"method":"server/discover"}\n'
            command = [sys.executable, str(SCRIPT), '--world', str(source), '--destination-parent', str(parent),
                       '--actor', 'agent:tester', '--editor', str(editor), '--mcp']
            seen = []
            # A client configuration names one fixed command; each start
            # makes a new sandbox and starts the server in it.
            for _ in range(2):
                result = subprocess.run(command, input=message, capture_output=True, check=False,
                                        env={**os.environ, 'FAKE_EDITOR_REPORT': str(report)})
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertEqual(result.stdout, message)
                reported = notice(result)
                arguments = json.loads(report.read_text())['arguments']
                self.assertEqual(arguments[0], 'sandbox-mcp')
                self.assertEqual(arguments[arguments.index('--receipt-sha256') + 1], reported['receipt_sha256'])
                self.assertEqual(sorted(arguments[1::2]), ['--actor', '--receipt-sha256', '--recovery-fd',
                                                          '--world-fd'])
                seen.append(reported['sandbox'])
            self.assertNotEqual(seen[0], seen[1])
            self.assertEqual(sorted(str(path) for path in parent.iterdir()), sorted(seen))

    def test_a_world_path_swapped_after_the_check_is_not_what_is_copied(self):
        with persistent_root(self) as temporary:
            root = Path(temporary)
            source = world(root)
            parent = root / 'sandboxes'
            parent.mkdir()
            # The seam: the mount check runs after the world was opened and
            # before the copy; here it also swaps the world's path.
            check = sandbox.provision.persistent_mount
            def swap_then_check(fd):
                if not (root / 'moved').exists():
                    source.rename(root / 'moved')
                    source.mkdir()
                    (source / 'other.jsonc').write_bytes(b'{"other": true}\n')
                return check(fd)
            argv = sys.argv
            sandbox.provision.persistent_mount = swap_then_check
            sys.argv = [str(SCRIPT), '--world', str(source), '--destination-parent', str(parent),
                        '--actor', 'agent:tester']
            try:
                with open(os.devnull, 'w') as quiet, contextlib.redirect_stderr(quiet):
                    self.assertEqual(sandbox.main(), 0)
            finally:
                sandbox.provision.persistent_mount = check
                sys.argv = argv
            [made] = parent.iterdir()
            self.assertEqual(sorted(path.name for path in (made / 'world').iterdir()), ['nested', 'world.jsonc'])
            self.assertEqual(json.loads((made / 'provision.json').read_text())['copy'], {'files': 2, 'bytes': 23})

    def test_close_others_fails_closed_without_a_descriptor_list(self):
        listdir = sandbox.os.listdir
        def refuse(path):
            raise PermissionError(path)
        sandbox.os.listdir = refuse
        try:
            with self.assertRaisesRegex(ValueError, 'cannot list /proc/self/fd'):
                sandbox.close_others([])
        finally:
            sandbox.os.listdir = listdir

    def test_the_copy_reads_the_checked_descriptor_not_the_path_again(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            source = world(root)
            world_fd = sandbox.open_world(source)
            try:
                # The path now names another tree.
                source.rename(root / 'moved')
                other = root / 'source'
                other.mkdir()
                (other / 'other.jsonc').write_bytes(b'{"other": true}\n')
                destination = root / 'destination'
                destination.mkdir(mode=0o700)
                fd = sandbox.provision.directory(destination)
                try:
                    copied = sandbox.copy_from(world_fd, fd)
                finally:
                    os.close(fd)
            finally:
                os.close(world_fd)
            self.assertEqual(copied, {'files': 2, 'bytes': 23})
            self.assertEqual((destination / 'world.jsonc').read_bytes(), b'{"original": true}\n')
            self.assertFalse((destination / 'other.jsonc').exists())
            # The prototype helper's own opener is back.
            self.assertIsNot(sandbox.provision.directory, None)
            fd = sandbox.provision.directory(other)
            try:
                self.assertEqual(os.fstat(fd).st_ino, other.stat().st_ino)
            finally:
                os.close(fd)


# git for the tests' own fixture repositories: none of the person's
# configuration, a fixed identity.
GIT_ENVIRONMENT = {
    'PATH': os.environ.get('PATH', '/usr/bin:/bin'), 'HOME': os.devnull, 'LC_ALL': 'C',
    'GIT_CONFIG_NOSYSTEM': '1', 'GIT_CONFIG_GLOBAL': os.devnull,
    'GIT_AUTHOR_NAME': 'fixture', 'GIT_AUTHOR_EMAIL': 'fixture@example.invalid',
    'GIT_COMMITTER_NAME': 'fixture', 'GIT_COMMITTER_EMAIL': 'fixture@example.invalid',
}


def git(directory, *arguments, stdin=None):
    result = subprocess.run(['git', '-C', str(directory), *arguments], input=stdin, capture_output=True,
                            env=GIT_ENVIRONMENT, check=False)
    assert result.returncode == 0, (arguments, result.stderr)
    return result.stdout.decode()


def repository(root):
    """A content repository: a world at content/world, a file and an
    executable script beside it, two commits (the first is tagged base)."""
    repo = root / 'content-repo'
    repo.mkdir()
    git(repo, 'init', '-q', '-b', 'main')
    world_dir = repo / 'content' / 'world'
    (world_dir / 'nested').mkdir(parents=True)
    (world_dir / 'world.jsonc').write_bytes(b'{"original": true}\n')
    (world_dir / 'nested' / 'data').write_bytes(b'data')
    (repo / 'README').write_bytes(b'readme\n')
    (repo / 'tools').mkdir()
    (repo / 'tools' / 'run.sh').write_bytes(b'#!/bin/sh\n')
    (repo / 'tools' / 'run.sh').chmod(0o755)
    git(repo, 'add', '-A')
    git(repo, 'commit', '-q', '-m', 'first')
    git(repo, 'tag', 'base')
    (world_dir / 'world.jsonc').write_bytes(b'{"original": "later"}\n')
    git(repo, 'commit', '-q', '-a', '-m', 'second')
    return repo


def repository_state(repo):
    """What a sandbox must leave alone in the source repository: its HEAD,
    its work tree's status and files, and every ref."""
    return {'head': git(repo, 'rev-parse', 'HEAD'), 'symbolic': git(repo, 'symbolic-ref', 'HEAD'),
            'status': git(repo, 'status', '--porcelain', '--untracked-files=all', '--ignored'),
            'refs': git(repo, 'for-each-ref', '--format=%(refname) %(objectname)'),
            'files': tree(repo / 'content') + tree(repo / 'tools')}


def worktree_arguments(repo, parent, base='base', world_path='content/world'):
    return ('--repository', repo, '--base', base, '--world-path', world_path, '--destination-parent', parent,
            '--actor', 'agent:tester')


@unittest.skipUnless(sys.platform == 'linux', 'Linux descriptor provisioning')
@unittest.skipUnless(shutil.which('git'), 'git is needed for a worktree sandbox')
class WorktreeSandboxTests(unittest.TestCase):
    def test_a_worktree_sandbox_is_made_at_the_base_on_a_new_branch_with_private_modes(self):
        with persistent_root(self) as temporary:
            root = Path(temporary)
            repo = repository(root)
            parent = root / 'sandboxes'
            parent.mkdir()
            before = repository_state(repo)
            base = git(repo, 'rev-parse', 'base^{commit}').strip()
            result = run(*worktree_arguments(repo, parent), '--client-label', 'a label')
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual(result.stdout, b'')
            reported = notice(result)
            path = Path(reported['sandbox'])
            self.assertRegex(path.name, r'^sandbox-[0-9]{8}T[0-9]{6}Z-[0-9a-f]{16}$')
            self.assertEqual(sorted(child.name for child in path.iterdir()), ['checkout', 'provision.json', 'recovery'])
            checkout = path / 'checkout'
            # Private throughout: directories 0700, files 0600, and the
            # executable script 0700, so git sees no mode change.
            for entry in [path, *checkout.rglob('*'), checkout, path / 'recovery']:
                mode = stat.S_IMODE(entry.lstat().st_mode)
                if entry.is_dir():
                    self.assertEqual(mode, 0o700, entry)
                elif entry.name == 'run.sh':
                    self.assertEqual(mode, 0o700, entry)
                else:
                    self.assertEqual(mode, 0o600, entry)
            self.assertEqual(list((path / 'recovery').iterdir()), [])
            # At the base commit, not main's head, on a new branch.
            self.assertEqual((checkout / 'content/world/world.jsonc').read_bytes(), b'{"original": true}\n')
            self.assertEqual(git(checkout, 'rev-parse', 'HEAD').strip(), base)
            self.assertEqual(git(checkout, 'status', '--porcelain', '--untracked-files=all'), '')
            data = (path / 'provision.json').read_bytes()
            self.assertEqual(reported['receipt_sha256'], hashlib.sha256(data).hexdigest())
            self.assertTrue(data.isascii())
            receipt = json.loads(data)
            self.assertEqual(receipt['format'], 'tilewright.sandbox-provision/2')
            branch = receipt['git']['branch']
            self.assertRegex(branch, r'^agent/tester/[0-9]{8}T[0-9]{6}Z-[0-9a-f]{8}$')
            self.assertEqual(receipt['git'], {'repository': str(repo.resolve()), 'base': base, 'branch': branch,
                                              'world_path': 'content/world', 'checkout': 'checkout'})
            self.assertEqual(receipt['world'], {'files': 2, 'bytes': 23})
            self.assertEqual(receipt['actor'], 'agent:tester')
            self.assertEqual(receipt['client_label'], 'a label')
            self.assertEqual(set(receipt['roots']), {'session', 'checkout', 'world', 'recovery'})
            for name, directory in (('session', path), ('checkout', checkout), ('recovery', path / 'recovery'),
                                    ('world', checkout / 'content/world')):
                self.assertEqual(receipt['roots'][name]['inode'], directory.stat().st_ino, name)
            self.assertEqual(git(checkout, 'symbolic-ref', 'HEAD').strip(), f'refs/heads/{branch}')
            # The source repository gained the branch and a worktree entry,
            # and nothing else changed.
            after = repository_state(repo)
            self.assertEqual(sorted(after['refs'].splitlines()),
                             sorted(before['refs'].splitlines() + [f'refs/heads/{branch} {base}']))
            for key in ('head', 'symbolic', 'status', 'files'):
                self.assertEqual(after[key], before[key], key)
            listed = git(repo, 'worktree', 'list', '--porcelain')
            self.assertIn(f'worktree {checkout}\n', listed)

    def test_the_runner_edits_the_world_path_and_git_diff_shows_exactly_that(self):
        with persistent_root(self) as temporary:
            root = Path(temporary)
            repo = repository(root)
            parent = root / 'sandboxes'
            parent.mkdir()
            editor = root / 'fake-editor'
            editor.write_text(f'#!{sys.executable} -I\n{FAKE_EDITOR}')
            editor.chmod(0o700)
            report = root / 'report.json'
            before = repository_state(repo)
            requests = b'{"request":"status"}\n'
            for mcp in ((), ('--mcp',)):
                result = subprocess.run(
                    [sys.executable, str(SCRIPT), *map(str, worktree_arguments(repo, parent)),
                     '--editor', str(editor), *mcp],
                    input=requests, capture_output=True, check=False,
                    env={**os.environ, 'FAKE_EDITOR_REPORT': str(report),
                         'FAKE_EDITOR_WRITE': '{"edited": true}\n'})
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertEqual(result.stdout, requests)
                path = Path(notice(result)['sandbox'])
                checkout = path / 'checkout'
                receipt = json.loads((path / 'provision.json').read_text())
                seen = json.loads(report.read_text())
                arguments = seen['arguments']
                self.assertEqual(arguments[0], 'sandbox-mcp' if mcp else 'sandbox')
                self.assertEqual(len(arguments), 9)
                # The runner gets the world path inside the checkout, and
                # the recovery store; nothing of the checkout above it.
                for flag, child in (('--world-fd', 'world'), ('--recovery-fd', 'recovery')):
                    self.assertEqual(seen['fds'][flag]['inode'], receipt['roots'][child]['inode'], child)
                targets = set(seen['opened'].values())
                self.assertIn(str(checkout / 'content/world'), targets)
                self.assertNotIn(str(checkout), targets)
                self.assertNotIn(str(path), targets)
                others = {int(fd) for fd in seen['opened'] if int(fd) > 2} - {
                    seen['fds']['--world-fd']['fd'], seen['fds']['--recovery-fd']['fd']}
                self.assertEqual(others, set(), seen['opened'])
                # git shows exactly the published change.
                self.assertEqual(git(checkout, 'status', '--porcelain', '--untracked-files=all'),
                                 ' M content/world/world.jsonc\n')
                diff = git(checkout, 'diff', '--no-ext-diff', '--no-color')
                self.assertEqual(diff.splitlines()[-2:], ['-{"original": true}', '+{"edited": true}'])
                self.assertEqual(git(checkout, 'diff', '--name-only'), 'content/world/world.jsonc\n')
                self.assertEqual(git(checkout, 'rev-parse', 'HEAD').strip(), receipt['git']['base'])
            # The source repository's own work tree and branches are
            # untouched: only the two new branches were added.
            after = repository_state(repo)
            for key in ('head', 'symbolic', 'status', 'files'):
                self.assertEqual(after[key], before[key], key)
            added = sorted(set(after['refs'].splitlines()) - set(before['refs'].splitlines()))
            self.assertEqual(len(added), 2)
            self.assertTrue(all(line.startswith('refs/heads/agent/tester/') for line in added), added)
            self.assertEqual(set(before['refs'].splitlines()) - set(after['refs'].splitlines()), set())

    def test_refusals_create_nothing_in_the_parent_or_the_repository(self):
        with persistent_root(self) as temporary:
            root = Path(temporary)
            repo = repository(root)
            # Branches whose world holds what the helper refuses.
            git(repo, 'checkout', '-q', '-b', 'linked', 'base')
            (repo / 'content/world/a-link').symlink_to('world.jsonc')
            git(repo, 'add', '-A')
            git(repo, 'commit', '-q', '-m', 'link')
            git(repo, 'checkout', '-q', '-b', 'submodule', 'base')
            git(repo, 'update-index', '--add', '--cacheinfo', f'160000,{git(repo, "rev-parse", "base").strip()},'
                'content/world/module')
            git(repo, 'commit', '-q', '-m', 'submodule')
            git(repo, 'checkout', '-q', '-f', '-b', 'lfs', 'base')
            (repo / 'content/world/big.png').write_bytes(
                b'version https://git-lfs.github.com/spec/v1\noid sha256:' + b'0' * 64 + b'\nsize 12345\n')
            git(repo, 'add', '-A')
            git(repo, 'commit', '-q', '-m', 'lfs')
            git(repo, 'checkout', '-q', 'main')
            parent = root / 'sandboxes'
            parent.mkdir()
            plain = root / 'not-a-repository'
            plain.mkdir()
            before = repository_state(repo)
            cases = {
                'bad ref': worktree_arguments(repo, parent, base='no-such-ref'),
                'ref that is an option': ('--base=--all',) + worktree_arguments(repo, parent)[:2]
                + worktree_arguments(repo, parent)[4:],
                'ref to a tree': worktree_arguments(repo, parent, base='base^{tree}'),
                'missing world path': worktree_arguments(repo, parent, world_path='content/absent'),
                'world path that is a file': worktree_arguments(repo, parent, world_path='README'),
                'absolute world path': worktree_arguments(repo, parent, world_path='/content/world'),
                'dot dot': worktree_arguments(repo, parent, world_path='content/../content/world'),
                'dot': worktree_arguments(repo, parent, world_path='.'),
                'empty part': worktree_arguments(repo, parent, world_path='content//world'),
                'trailing slash': worktree_arguments(repo, parent, world_path='content/world/'),
                'git directory': worktree_arguments(repo, parent, world_path='.git'),
                'parent inside the repository': worktree_arguments(repo, repo / 'content'),
                'parent is the repository': worktree_arguments(repo, repo),
                'parent inside its git directory': worktree_arguments(repo, repo / '.git'),
                'link in the world': worktree_arguments(repo, parent, base='linked'),
                'submodule in the world': worktree_arguments(repo, parent, base='submodule'),
                'LFS pointer in the world': worktree_arguments(repo, parent, base='lfs'),
                'not a repository': worktree_arguments(plain, parent),
                'inside a repository': worktree_arguments(repo / 'content', parent, world_path='world'),
                'with --world': (*worktree_arguments(repo, parent), '--world', repo / 'content/world'),
                'no world path': worktree_arguments(repo, parent)[:4] + worktree_arguments(repo, parent)[6:],
                'no base': worktree_arguments(repo, parent)[:2] + worktree_arguments(repo, parent)[4:],
                'no repository': worktree_arguments(repo, parent)[2:],
            }
            for case, arguments in cases.items():
                result = run(*arguments)
                self.assertNotEqual(result.returncode, 0, case)
                self.assertEqual(result.stdout, b'', case)
                self.assertEqual(list(parent.iterdir()), [], case)
                self.assertEqual(repository_state(repo), before, case)
                self.assertFalse((repo / '.git' / 'worktrees').exists(), case)
                self.assertEqual(sorted(path.name for path in (repo / 'content').iterdir()), ['world'], case)

    def test_an_existing_branch_is_refused_before_anything_is_made(self):
        with persistent_root(self) as temporary:
            root = Path(temporary)
            repo = repository(root)
            parent = root / 'sandboxes'
            parent.mkdir()
            original = (sandbox.secrets.token_hex, sandbox.time.strftime, sys.argv)
            for existing in ('agent/tester/20261115T000000Z-00000000', 'agent/tester'):
                git(repo, 'branch', existing, 'base')
                before = repository_state(repo)
                sandbox.secrets.token_hex = lambda size: '0' * (2 * size)
                sandbox.time.strftime = lambda *arguments: '20261115T000000Z'
                sys.argv = [str(SCRIPT), *map(str, worktree_arguments(repo, parent))]
                try:
                    with self.assertRaisesRegex(ValueError, 'exists already'):
                        sandbox.main()
                finally:
                    sandbox.secrets.token_hex, sandbox.time.strftime, sys.argv = original
                self.assertEqual(list(parent.iterdir()), [], existing)
                self.assertEqual(repository_state(repo), before, existing)
                self.assertFalse((repo / '.git' / 'worktrees').exists(), existing)
                git(repo, 'branch', '-D', existing)

    def armed(self, root, repo, how):
        """Arm `repo` with commands that leave a mark in `ran` when they
        run: hooks, an fsmonitor and a required smudge, clean and process
        filter, defined directly or only through a conditional include
        that matches a sandbox's checkout. With an include, the filter is
        also given to README through an attributes file only that include
        names, so only the checkout's context sees it."""
        ran = root / 'ran'
        ran.mkdir()
        def script(name):
            # A filter passes its input through; nothing else reads any.
            path = root / f'{name}.sh'
            path.write_text(f'#!/bin/sh\ntouch "{ran}/{name}"\n' + ('cat\n' if name in ('smudge', 'clean') else ''))
            path.chmod(0o700)
            return path
        hooks = root / 'hooks'
        hooks.mkdir()
        for hook in ('post-checkout', 'reference-transaction', 'post-index-change'):
            for directory in (hooks, repo / '.git' / 'hooks'):
                target = directory / hook
                where = 'configured' if directory == hooks else 'default'
                target.write_text(f'#!/bin/sh\ntouch "{ran}/hook-{hook}-{where}"\n')
                target.chmod(0o700)
        settings = [('core.hooksPath', str(hooks)), ('core.fsmonitor', str(script('fsmonitor'))),
                    ('filter.evil.smudge', str(script('smudge'))), ('filter.evil.clean', str(script('clean'))),
                    ('filter.evil.process', str(script('process'))), ('filter.evil.required', 'true'),
                    ('core.sparseCheckout', 'true')]
        if how == 'direct':
            for key, value in settings:
                git(repo, 'config', key, value)
        else:
            attributes = root / 'attributes'
            attributes.write_bytes(b'README filter=evil\n')
            included = root / 'included.cfg'
            for key, value in settings + [('core.attributesFile', str(attributes))]:
                git(root, 'config', '--file', str(included), key, value)
            condition = {'onbranch': 'onbranch:agent/**', 'gitdir': 'gitdir:**/worktrees/**'}[how]
            git(repo, 'config', f'includeIf.{condition}.path', str(included))
        return ran

    def test_a_hostile_repository_configuration_runs_nothing(self):
        for how in ('direct', 'onbranch', 'gitdir'):
            with self.subTest(how=how), persistent_root(self) as temporary:
                root = Path(temporary)
                repo = repository(root)
                # Taken before arming: the test's own git would run them.
                before = repository_state(repo)
                ran = self.armed(root, repo, how)
                parent = root / 'sandboxes'
                parent.mkdir()
                result = run(*worktree_arguments(repo, parent, base='main'))
                self.assertEqual(list(ran.iterdir()), [])
                if how == 'direct':
                    self.assertEqual(result.returncode, 0, result.stderr)
                    checkout = Path(notice(result)['sandbox']) / 'checkout'
                    self.assertEqual((checkout / 'content/world/world.jsonc').read_bytes(),
                                     b'{"original": "later"}\n')
                    self.assertEqual((checkout / 'README').read_bytes(), b'readme\n')
                else:
                    # The filter only the checkout's context sees is found
                    # there, after the worktree was added, and the run is
                    # rolled back; nothing ran on the way.
                    self.assertNotEqual(result.returncode, 0)
                    self.assertIn(b'filter attribute', result.stderr)
                    self.assertIn(b'rolled back', result.stderr)
                    self.assertIn(b'nothing left', result.stderr)
                    self.assertEqual(list(parent.iterdir()), [])
                    # (The test's own git status here may run the default
                    # hooks; the helper's never did, as checked above.)
                    self.assertEqual(repository_state(repo), before)
                # The control: plain git in a checkout of such a branch
                # does run it.
                control = root / 'control'
                subprocess.run(['git', '-C', str(repo), 'worktree', 'add', '-b', 'agent/control', str(control)],
                               capture_output=True, stdin=subprocess.DEVNULL, env=GIT_ENVIRONMENT, check=False,
                               timeout=60)
                self.assertNotEqual(list(ran.iterdir()), [])

    def test_filter_and_encoding_attributes_are_refused_anywhere_but_lfs_outside_the_world(self):
        with persistent_root(self) as temporary:
            root = Path(temporary)
            repo = repository(root)
            parent = root / 'sandboxes'
            parent.mkdir()
            cases = (('*.jsonc filter=anything', False, b'filter attribute'),
                     ('README filter=rot', False, b'filter attribute'),
                     ('content/world/** filter=lfs', False, b'filter attribute'),
                     ('README working-tree-encoding=ISO-8859-1', False, b'working-tree-encoding'),
                     ('README filter=lfs', True, None),
                     ('*.jsonc -filter', True, None),
                     ('README -working-tree-encoding text eol=crlf', True, None))
            for line, fits, words in cases:
                (repo / '.gitattributes').write_bytes(line.encode() + b'\n')
                git(repo, 'add', '-A')
                git(repo, 'commit', '-q', '-m', line)
                before = repository_state(repo)
                count = len(list(parent.iterdir()))
                result = run(*worktree_arguments(repo, parent, base='main'))
                if fits:
                    self.assertEqual(result.returncode, 0, (line, result.stderr))
                    checkout = Path(notice(result)['sandbox']) / 'checkout'
                    self.assertEqual((checkout / 'README').read_bytes(), b'readme\n', line)
                    # The person's git sees no change the agent did not make.
                    self.assertEqual(git(checkout, 'status', '--porcelain', '--untracked-files=all'), '', line)
                    continue
                self.assertNotEqual(result.returncode, 0, line)
                self.assertIn(words, result.stderr, line)
                self.assertEqual(len(list(parent.iterdir())), count, line)
                self.assertEqual(repository_state(repo), before, line)

    def test_a_missing_object_is_refused_and_nothing_is_fetched(self):
        with persistent_root(self) as temporary:
            root = Path(temporary)
            repo = repository(root)
            ran = root / 'ran'
            ran.mkdir()
            # A world whose blob is not in the repository, in a partial
            # clone whose promisor remote would run a command, allowed by
            # the repository's own protocol.ext.allow.
            base_tree = git(repo, 'rev-parse', 'base^{tree}').strip()
            world = git(repo, 'rev-parse', 'base:content/world').strip()
            listing = git(repo, 'ls-tree', world) + f'100644 blob {"1" * 40}\tmissing.jsonc\n'
            world = git(repo, 'mktree', '--missing', stdin=listing.encode()).strip()
            content = git(repo, 'mktree', stdin=f'040000 tree {world}\tworld\n'.encode()).strip()
            root_listing = ''.join(line + '\n' for line in git(repo, 'ls-tree', base_tree).splitlines()
                                   if not line.endswith('\tcontent')) + f'040000 tree {content}\tcontent\n'
            tree_id = git(repo, 'mktree', stdin=root_listing.encode()).strip()
            commit = git(repo, 'commit-tree', tree_id, '-m', 'missing').strip()
            parent = root / 'sandboxes'
            parent.mkdir()
            result = run(*worktree_arguments(repo, parent, base=commit))
            self.assertNotEqual(result.returncode, 0)
            self.assertIn(b'object is missing; the repository is incomplete', result.stderr)
            self.assertEqual(list(parent.iterdir()), [])
            for key, value in (('core.repositoryformatversion', '1'), ('extensions.partialClone', 'origin'),
                               ('remote.origin.promisor', 'true'),
                               ('remote.origin.url', f'ext::sh -c touch% {ran}/fetched'),
                               ('remote.origin.partialclonefilter', 'blob:none'), ('protocol.ext.allow', 'always')):
                git(repo, 'config', key, value)
            result = run(*worktree_arguments(repo, parent, base=commit))
            self.assertNotEqual(result.returncode, 0)
            self.assertIn(b'object is missing', result.stderr)
            self.assertEqual(list(ran.iterdir()), [])
            self.assertEqual(list(parent.iterdir()), [])
            # The control: plain git fetches, running the command.
            subprocess.run(['git', '-C', str(repo), 'cat-file', '-p', '1' * 40], capture_output=True,
                           stdin=subprocess.DEVNULL, env=GIT_ENVIRONMENT, check=False, timeout=60)
            self.assertEqual([path.name for path in ran.iterdir()], ['fetched'])

    def provision_here(self, *arguments):
        """main() in this process, so a test can change its limits or
        make a late step fail."""
        argv = sys.argv
        sys.argv = [str(SCRIPT), *map(str, arguments)]
        try:
            with open(os.devnull, 'w') as quiet, contextlib.redirect_stderr(quiet):
                return sandbox.main()
        finally:
            sys.argv = argv

    def test_the_limits_hold_at_their_boundaries(self):
        with persistent_root(self) as temporary:
            root = Path(temporary)
            repo = repository(root)
            parent = root / 'sandboxes'
            parent.mkdir()
            # The base's world: 3 entries (world.jsonc, nested, nested/data),
            # 2 files, 23 bytes.
            limits = (sandbox.provision.MAX_FILES, sandbox.provision.MAX_BYTES)
            try:
                for files, size, fits in ((3, 23, True), (2, 23, False), (3, 22, False)):
                    sandbox.provision.MAX_FILES, sandbox.provision.MAX_BYTES = files, size
                    count = len(list(parent.iterdir()))
                    if fits:
                        self.assertEqual(self.provision_here(*worktree_arguments(repo, parent)), 0)
                        self.assertEqual(len(list(parent.iterdir())), count + 1)
                    else:
                        with self.assertRaisesRegex(ValueError, 'bound'):
                            self.provision_here(*worktree_arguments(repo, parent))
                        self.assertEqual(len(list(parent.iterdir())), count, (files, size))
            finally:
                sandbox.provision.MAX_FILES, sandbox.provision.MAX_BYTES = limits
            # 32 levels of directories in the world fit, 33 do not; and
            # in the whole tree a path of 128 parts fits and one of 129
            # does not, outside the world too.
            for name, base, levels, fits in (('world32', 'content/world', 32, True),
                                             ('world33', 'content/world', 33, False),
                                             ('tree128', 'other', 126, True),
                                             ('tree129', 'other', 127, False)):
                git(repo, 'checkout', '-q', '-b', name, 'base')
                deep = repo / base / '/'.join(['d'] * levels)
                deep.mkdir(parents=True)
                (deep / 'leaf').write_bytes(b'x')
                git(repo, 'add', '-A')
                git(repo, 'commit', '-q', '-m', name)
                git(repo, 'checkout', '-q', 'main')
                count = len(list(parent.iterdir()))
                result = run(*worktree_arguments(repo, parent, base=name))
                self.assertEqual(result.returncode == 0, fits, (name, result.stderr))
                self.assertEqual(len(list(parent.iterdir())), count + fits, name)
                if not fits:
                    self.assertIn(b'depth bound', result.stderr)

    def test_paths_git_would_not_check_out_are_refused_anywhere(self):
        with persistent_root(self) as temporary:
            root = Path(temporary)
            repo = repository(root)
            parent = root / 'sandboxes'
            parent.mkdir()
            blob = git(repo, 'hash-object', '-w', '--stdin', stdin=b'[core]\n').strip()
            base_tree = git(repo, 'rev-parse', 'base^{tree}').strip()
            before = repository_state(repo)
            inner = git(repo, 'mktree', stdin=f'100644 blob {blob}\tconfig\n'.encode()).strip()
            for bad in ('040000 tree {inner}\t.git', '040000 tree {inner}\t.GIT', '040000 tree {inner}\t.git ',
                        '040000 tree {inner}\t.Git.', '040000 tree {inner}\t..', '040000 tree {inner}\t.',
                        '040000 tree {inner}\tGIT~1', '100644 blob {blob}\tgit~1.', '100644 blob {blob}\t.git::$DATA',
                        '120000 blob {blob}\t.gitmodules', '120000 blob {blob}\t.GitModules ',
                        '120000 blob {blob}\tgitmod~1', '120000 blob {blob}\tGI7EBA~2',
                        '100644 blob {blob}\ta\\.git', '040000 tree {inner}\t.git\\x',
                        '100644 blob {blob}\tx\\git~1:x', '120000 blob {blob}\tx\\.gitmodules'):
                bad = bad.format(inner=inner, blob=blob)
                other = git(repo, 'mktree', stdin=f'{bad}\n'.encode()).strip()
                listing = git(repo, 'ls-tree', base_tree) + f'040000 tree {other}\tother\n'
                commit = git(repo, 'commit-tree', git(repo, 'mktree', stdin=listing.encode()).strip(),
                             '-m', 'bad').strip()
                result = run(*worktree_arguments(repo, parent, base=commit))
                self.assertNotEqual(result.returncode, 0, bad)
                self.assertIn(b'would not check out', result.stderr, bad)
                self.assertEqual(list(parent.iterdir()), [], bad)
                self.assertEqual(repository_state(repo), before, bad)
                self.assertFalse((repo / '.git' / 'worktrees').exists(), bad)

    def test_links_and_submodules_outside_the_world_are_written_as_git_writes_them(self):
        with persistent_root(self) as temporary:
            root = Path(temporary)
            repo = repository(root)
            git(repo, 'checkout', '-q', '-b', 'extras', 'base')
            (repo / 'tools' / 'link').symlink_to('run.sh')
            git(repo, 'add', '-A')
            git(repo, 'update-index', '--add', '--cacheinfo',
                f'160000,{git(repo, "rev-parse", "base").strip()},vendor/module')
            git(repo, 'commit', '-q', '-m', 'extras')
            git(repo, 'checkout', '-q', '-f', 'main')
            parent = root / 'sandboxes'
            parent.mkdir()
            result = run(*worktree_arguments(repo, parent, base='extras'))
            self.assertEqual(result.returncode, 0, result.stderr)
            checkout = Path(notice(result)['sandbox']) / 'checkout'
            self.assertEqual(os.readlink(checkout / 'tools/link'), 'run.sh')
            self.assertTrue((checkout / 'vendor/module').is_dir())
            self.assertEqual(list((checkout / 'vendor/module').iterdir()), [])
            self.assertEqual(git(checkout, 'status', '--porcelain', '--untracked-files=all'), '')

    def test_a_late_failure_rolls_back_only_what_the_run_made(self):
        with persistent_root(self) as temporary:
            root = Path(temporary)
            repo = repository(root)
            parent = root / 'sandboxes'
            parent.mkdir()
            (parent / 'kept').mkdir()
            before = repository_state(repo)
            # The last base also puts a submodule in the index, which
            # worktree remove --force still removes.
            git(repo, 'checkout', '-q', '-b', 'with-module', 'base')
            git(repo, 'update-index', '--add', '--cacheinfo',
                f'160000,{git(repo, "rev-parse", "base").strip()},vendor/module')
            git(repo, 'commit', '-q', '-m', 'module')
            git(repo, 'checkout', '-q', '-f', 'main')
            before = repository_state(repo)
            for step, base in (('write_checkout', 'base'), ('finish_worktree', 'base'),
                               ('finish_worktree', 'with-module')):
                real = getattr(sandbox, step)
                def failing(*arguments, real=real):
                    real(*arguments)
                    raise ValueError('injected')
                setattr(sandbox, step, failing)
                try:
                    with self.assertRaisesRegex(
                            ValueError, '^injected; rolled back: removed the worktree entry and its checkout, '
                            'the branch agent/tester/[^ ]+, the sandbox [^;]+; nothing left$'):
                        self.provision_here(*worktree_arguments(repo, parent, base=base))
                finally:
                    setattr(sandbox, step, real)
                self.assertEqual([path.name for path in parent.iterdir()], ['kept'], step)
                self.assertEqual(repository_state(repo), before, step)
                self.assertEqual(git(repo, 'worktree', 'list', '--porcelain').count('worktree '), 1, step)

    def fail_after_writing(self, then):
        """write_checkout, then `then()` (a swap, a moved branch), then a
        failure: the rollback runs on what `then` left."""
        real = sandbox.write_checkout
        def failing(*arguments):
            real(*arguments)
            then()
            raise ValueError('injected')
        sandbox.write_checkout = failing
        return real

    def test_a_rollback_removes_nothing_that_is_not_the_runs(self):
        for swapped in ('child', 'parent'):
            with self.subTest(swapped=swapped), persistent_root(self) as temporary:
                root = Path(temporary)
                repo = repository(root)
                parent = root / 'sandboxes'
                parent.mkdir()
                def swap():
                    [name] = [path.name for path in parent.iterdir()]
                    if swapped == 'child':
                        (parent / name).rename(parent / 'moved-away')
                    else:
                        parent.rename(root / 'sandboxes-moved')
                    decoy = parent / name / 'checkout'
                    decoy.mkdir(parents=True)
                    (decoy / 'precious').write_bytes(b'decoy')
                    swap.name = name
                real = self.fail_after_writing(swap)
                try:
                    with self.assertRaisesRegex(ValueError, '^injected; rolled back: removed nothing; left everything: '
                                                '.* is not the directory this run made'):
                        self.provision_here(*worktree_arguments(repo, parent))
                finally:
                    sandbox.write_checkout = real
                self.assertEqual((parent / swap.name / 'checkout' / 'precious').read_bytes(), b'decoy')
                # The run's branch and worktree entry are left, as said.
                self.assertIn('refs/heads/agent/tester/', git(repo, 'for-each-ref', 'refs/heads/agent'))
                self.assertEqual(git(repo, 'worktree', 'list', '--porcelain').count('worktree '), 2)

    def test_a_branch_that_moved_is_left_and_named(self):
        with persistent_root(self) as temporary:
            root = Path(temporary)
            repo = repository(root)
            parent = root / 'sandboxes'
            parent.mkdir()
            main = git(repo, 'rev-parse', 'main').strip()
            def move():
                [branch] = git(repo, 'for-each-ref', '--format=%(refname)', 'refs/heads/agent').split()
                git(repo, 'update-ref', branch, main)
                move.branch = branch
            real = self.fail_after_writing(move)
            try:
                with self.assertRaisesRegex(ValueError, 'rolled back: removed the worktree entry and its checkout, '
                                            'the sandbox [^;]+; left the branch agent/tester/[^ ]+, which moved$'):
                    self.provision_here(*worktree_arguments(repo, parent))
            finally:
                sandbox.write_checkout = real
            self.assertEqual(git(repo, 'rev-parse', move.branch).strip(), main)
            self.assertEqual(list(parent.iterdir()), [])

    def test_old_python_or_git_is_refused_before_any_state(self):
        with persistent_root(self) as temporary:
            root = Path(temporary)
            repo = repository(root)
            parent = root / 'sandboxes'
            parent.mkdir()
            before = repository_state(repo)
            for name, words in (('MIN_PYTHON', 'Python 3.11 or later'), ('MIN_GIT', 'git 2.40 or later')):
                original = getattr(sandbox, name)
                setattr(sandbox, name, (99, 0))
                try:
                    with self.assertRaisesRegex(ValueError, words):
                        self.provision_here(*worktree_arguments(repo, parent))
                finally:
                    setattr(sandbox, name, original)
                self.assertEqual(list(parent.iterdir()), [], name)
                self.assertEqual(repository_state(repo), before, name)

    def test_an_editor_that_cannot_run_is_refused_before_any_state(self):
        with persistent_root(self) as temporary:
            root = Path(temporary)
            repo = repository(root)
            parent = root / 'sandboxes'
            parent.mkdir()
            editor = root / 'not-executable'
            editor.write_text('#!/bin/sh\n')
            editor.chmod(0o600)
            before = repository_state(repo)
            for arguments in (worktree_arguments(repo, parent),
                              ('--world', repo / 'content/world', '--destination-parent', parent,
                               '--actor', 'agent:tester')):
                for path in (editor, root):
                    result = run(*arguments, '--editor', path)
                    self.assertNotEqual(result.returncode, 0)
                    self.assertIn(b'the editor must be an executable file', result.stderr)
                    self.assertEqual(list(parent.iterdir()), [])
            self.assertEqual(repository_state(repo), before)

    def test_a_restrictive_umask_does_not_change_the_modes(self):
        with persistent_root(self) as temporary:
            root = Path(temporary)
            repo = repository(root)
            parent = root / 'sandboxes'
            parent.mkdir()
            result = subprocess.run([sys.executable, str(SCRIPT), *map(str, worktree_arguments(repo, parent))],
                                    capture_output=True, check=False, umask=0o377)
            self.assertEqual(result.returncode, 0, result.stderr)
            path = Path(notice(result)['sandbox'])
            for entry in (path, path / 'recovery', path / 'checkout', path / 'checkout/content/world/nested'):
                self.assertEqual(stat.S_IMODE(entry.stat().st_mode), 0o700, entry)
            self.assertEqual(stat.S_IMODE((path / 'checkout/README').stat().st_mode), 0o600)

    def test_branch_names_and_world_paths(self):
        stamp = '20261205T000000Z'
        for actor, name in (('agent:tester', 'tester'), ('agent:My Bot!', 'My-Bot'), ('agent:...', 'agent'),
                            ('agent:a..b.lock', 'a-b-lock'), ('agent:-x-', 'x'), ('agent:' + 'y' * 250, 'y' * 64),
                            ('agent:a/b@{c}', 'a-b-c')):
            self.assertEqual(sandbox.branch_name(actor, stamp, 'abcd1234'), f'agent/{name}/{stamp}-abcd1234')
        self.assertEqual(sandbox.world_path('content/world'), ('content', 'world'))
        self.assertEqual(sandbox.world_path('w'), ('w',))
        for name, link, valid in ((b'git~2', False, True), (b'GIT~1', False, False), (b'git~1 .', False, False),
                                  (b'.gitmodules', False, True), (b'.gitmodules', True, False),
                                  (b'gitmod~4', True, False), (b'gitmod~5', True, True), (b'gi7eba~9', True, False),
                                  (b'gi7eba~10', True, True), (b'.gitattributes', True, True),
                                  (b'a\\.git', False, False), (b'x\\git~1:x', False, False),
                                  (b'.gitmodules\\x', True, True), (b'a\\b', False, True)):
            self.assertEqual(sandbox.valid_component(name, link=link), valid, name)
        for bad in ('', '.', '..', '/w', 'w/', 'a//b', 'a/./b', 'a/../b', 'a\\b', '.git/x', 'a/.GIT', 'a\nb',
                    'x' * 4097):
            with self.assertRaises(ValueError, msg=bad):
                sandbox.world_path(bad)


if __name__ == '__main__':
    unittest.main()
