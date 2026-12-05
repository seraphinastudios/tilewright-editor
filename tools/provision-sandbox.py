#!/usr/bin/env python3
"""Provision a fresh Linux-only agent sandbox and start the headless runner in it.

Every start makes a new uniquely named child of --destination-parent with
private world/ and recovery/ directories, copies the world into
it with the prototype provisioner's rules and limits, writes provision.json,
and replaces itself with `tilewright-editor sandbox` (or, with --mcp, the
MCP editing server `tilewright-editor sandbox-mcp`), passing the two
directories as open descriptors. Nothing is adopted, reused or deleted.

With --repository, --base and --world-path instead of --world, the
sandbox's world is a new git worktree of that repository at that commit,
on a new branch, in checkout/ (made private as the copy is), and the
runner edits checkout/<world path>. Only this helper runs git, with a
fixed argument list and a clean environment, and only plumbing that
applies no filter and writes no work-tree file: the helper writes every
file of the commit itself, as stored. Nothing commits.

Standard output belongs to the runner's protocol: this helper prints
nothing there. It writes one escaped line to standard error naming the
sandbox and its receipt. See docs/SANDBOX.md and docs/MCP-EDITING.md.
"""
# Copyright 2026 Seraphina Studios. SPDX-License-Identifier: MIT
import argparse
import hashlib
import importlib.util
import json
import os
import re
from pathlib import Path, PurePosixPath
import secrets
import selectors
import shutil
import stat
import subprocess
import sys
import time

# The prototype provisioner's directory, mount, identity and copy checks,
# loaded from beside this file, never from the working directory or path.
_spec = importlib.util.spec_from_file_location(
    'tilewright_provision_prototype', Path(__file__).resolve().with_name('provision-prototype.py'))
provision = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(provision)

ACTOR_PREFIX = 'agent:'
MAX_ACTOR = 256
MAX_CLIENT_LABEL = 256
MAX_NOTICE = 8192
CHILDREN = ('world', 'recovery')
ATTEMPTS = 8
# A worktree sandbox: the checkout (this helper writes it; git adds only
# its .git file and the index) and the recovery store. The world is a
# directory inside the checkout.
GIT_CHILDREN = ('checkout', 'recovery')
# The most git output read for one command (the whole tree's listing
# among them), and the deepest path a commit's tree may hold.
MAX_GIT_OUTPUT = 64 << 20
MAX_TREE_DEPTH = 128
# shutil.rmtree(dir_fd=) for a rollback, and check-attr --source.
MIN_PYTHON = (3, 11)
MIN_GIT = (2, 40)
# The longest link target Linux takes.
LINK_SIZE = 4095
MAX_GIT_ERROR = 1024
MAX_WORLD_PATH = 4096
MAX_BRANCH_NAME = 64
# Git LFS pointer files are smaller than this and begin with one of these.
LFS_POINTER_SIZE = 1024
LFS_PREFIXES = (b'version https://git-lfs.github.com/spec/', b'version https://hawser.github.com/spec/')
# Defence in depth: settings that win over every configuration file the
# repository brings, conditional includes among them: no hook, no
# fsmonitor, no sparse checkout, no transport, no credential helper, no
# automatic maintenance, no submodule recursion. The real guard is that
# git runs no command that writes work-tree files or applies a filter.
GIT_HARDENING = (
    ('core.hooksPath', os.devnull),
    ('core.fsmonitor', 'false'),
    ('core.sparseCheckout', 'false'),
    ('core.untrackedCache', 'false'),
    ('credential.helper', ''),
    ('protocol.allow', 'never'),
    ('gc.auto', '0'),
    ('maintenance.auto', 'false'),
    ('submodule.recurse', 'false'),
    ('core.pager', 'cat'),
)
# Who the branch's reflog entry is from: this helper, never the caller.
GIT_IDENTITY = ('tilewright sandbox helper', 'sandbox-helper@tilewright.invalid')


def sandbox_actor(text):
    """The engine's actor rule (1 to 256 printable ASCII characters, no
    space at either end) with the agent: prefix and a name after it."""
    if not text.startswith(ACTOR_PREFIX) or len(text) == len(ACTOR_PREFIX):
        raise ValueError('a sandbox actor is agent:<name>')
    if len(text) > MAX_ACTOR or not all(' ' <= character <= '~' for character in text):
        raise ValueError('an actor is at most 256 printable ASCII characters')
    if text.endswith(' '):
        raise ValueError('an actor does not end with a space')
    return text


def client_label(text):
    """An untrusted label: 1 to 256 bytes of UTF-8, recorded as given."""
    if text is None:
        return None
    try:
        size = len(text.encode('utf-8'))
    except UnicodeEncodeError as error:
        raise ValueError('a client label is UTF-8 text') from error
    if not 0 < size <= MAX_CLIENT_LABEL:
        raise ValueError('a client label is 1 to 256 bytes; omit it for none')
    return text


def notice(sandbox, receipt, digest):
    """One bounded line for standard error. JSON with ASCII escapes, so no
    path byte can reach the terminal unescaped; paths too long to fit are
    left out and the name of the sandbox is kept."""
    fields = {'sandbox': str(sandbox), 'receipt': str(receipt), 'receipt_sha256': digest}
    line = 'tilewright sandbox: ' + json.dumps(fields, ensure_ascii=True)
    if len(line) > MAX_NOTICE:
        fields = {'sandbox': None, 'name': sandbox.name, 'receipt_sha256': digest,
                  'paths': 'omitted: longer than this notice allows'}
        line = 'tilewright sandbox: ' + json.dumps(fields, ensure_ascii=True)
    return line


def fresh_child(parent_fd):
    """Create a new uniquely named private child; never adopt one."""
    stamp = time.strftime('%Y%m%dT%H%M%SZ', time.gmtime())
    for _ in range(ATTEMPTS):
        name = f'sandbox-{stamp}-{secrets.token_hex(8)}'
        try:
            os.mkdir(name, mode=0o700, dir_fd=parent_fd)
        except FileExistsError:
            continue
        return name
    raise ValueError('could not make a fresh sandbox name')


def close_others(kept):
    """Close every open descriptor above 2 but `kept`, as /proc/self/fd
    lists them: whatever their number, above a lowered open-file limit
    too, and without a loop over the whole limit. The runner needs /proc
    anyway (it reaches its directories as /proc/self/fd/N); if the list
    cannot be read, nothing is started."""
    kept = set(kept)
    try:
        names = os.listdir('/proc/self/fd')
    except OSError as error:
        raise ValueError('cannot list /proc/self/fd to close inherited descriptors') from error
    for name in names:
        fd = int(name)
        # The listing's own descriptor is listed too, and already closed.
        if fd > 2 and fd not in kept:
            close_quietly(fd)


def open_world(path):
    """The world's directory, opened as the copy reads it: a directory,
    not a link. The copy reads from this descriptor, not the path again."""
    try:
        return provision.directory(path)
    except OSError as error:
        raise ValueError('the world must be an existing readable directory, not a link') from error


def copy_from(world_fd, destination):
    """The prototype helper's copy, from the descriptor checked before the
    sandbox was made. Its copy_tree opens its source with
    provision.directory; for this one call that opens a duplicate of
    `world_fd` instead, so a path changed after the check is never read."""
    opener = provision.directory
    provision.directory = lambda _source: os.dup(world_fd)
    try:
        return provision.copy_tree(None, destination)
    finally:
        provision.directory = opener


def close_quietly(fd):
    """Close `fd`; after close_others it may already be closed."""
    try:
        os.close(fd)
    except OSError:
        pass


def world_path(text):
    """A world path inside the repository: relative, normalised (no empty,
    `.` or `..` component, no trailing slash), never `.git`, at least one
    component, printable ASCII or other UTF-8 without control characters."""
    if not text or len(text.encode('utf-8', 'surrogatepass')) > MAX_WORLD_PATH:
        raise ValueError('a world path is 1 to 4096 bytes')
    if any(character < ' ' or character == '\x7f' or '\ud800' <= character <= '\udfff' for character in text):
        raise ValueError('a world path has no control characters and is UTF-8')
    if text.startswith('/'):
        raise ValueError('a world path is relative to the repository')
    parts = text.split('/')
    if any(part in ('', '.', '..') for part in parts) or '\\' in text:
        raise ValueError('a world path is normalised: no empty, ".", ".." or backslash parts')
    if any(part.lower() == '.git' for part in parts):
        raise ValueError('a world path does not name .git')
    return tuple(parts)


def branch_name(actor, stamp, token):
    """agent/<name>/<UTC time>-<hex>: the actor's name with every
    character but letters, digits, `_` and `-` made `-`, runs of `-` made
    one, none at either end, at most 64 characters; `agent` when nothing
    is left. Always a valid branch name."""
    name = ''.join(character if character.isascii() and (character.isalnum() or character in '_-') else '-'
                   for character in actor[len(ACTOR_PREFIX):])
    while '--' in name:
        name = name.replace('--', '-')
    name = name.strip('-')[:MAX_BRANCH_NAME].strip('-') or 'agent'
    return f'agent/{name}/{stamp}-{token}'


class Git:
    """git, run with a fixed argument list (never a shell), a clean
    environment (none of the caller's GIT_* variables, no system or
    global configuration, no transport, no lazy fetch), umask 077, and its
    output read as it comes and bounded: nothing reaches this helper's
    standard streams. Only plumbing that applies no filter and writes no
    work-tree file is run (rev-parse, for-each-ref, ls-tree, cat-file
    --batch, check-attr, worktree add --no-checkout, read-tree without
    -u, worktree remove --force and branch -D for a rollback);
    GIT_HARDENING is defence in depth."""

    def __init__(self, executable):
        self.executable = executable

    def environment(self):
        name, email = GIT_IDENTITY
        environment = {
            'PATH': '/usr/bin:/bin', 'HOME': os.devnull, 'LC_ALL': 'C', 'LANG': 'C',
            'GIT_CONFIG_NOSYSTEM': '1', 'GIT_CONFIG_GLOBAL': os.devnull, 'GIT_ATTR_NOSYSTEM': '1',
            'GIT_TERMINAL_PROMPT': '0', 'GIT_NO_LAZY_FETCH': '1', 'GIT_ALLOW_PROTOCOL': '',
            'GIT_NO_REPLACE_OBJECTS': '1', 'GIT_OPTIONAL_LOCKS': '0',
            'GIT_AUTHOR_NAME': name, 'GIT_AUTHOR_EMAIL': email,
            'GIT_COMMITTER_NAME': name, 'GIT_COMMITTER_EMAIL': email,
            'GIT_CONFIG_COUNT': str(len(GIT_HARDENING)),
        }
        for index, (key, value) in enumerate(GIT_HARDENING):
            environment[f'GIT_CONFIG_KEY_{index}'] = key
            environment[f'GIT_CONFIG_VALUE_{index}'] = value
        return environment

    def start(self, directory, *arguments, stdin=subprocess.DEVNULL, stderr=subprocess.PIPE):
        return subprocess.Popen([self.executable, '-C', str(directory), *arguments], stdin=stdin,
                                stdout=subprocess.PIPE, stderr=stderr, env=self.environment(), cwd='/',
                                umask=0o077)

    def run(self, directory, *arguments, stdin=b'', allowed=(0,), limit=MAX_GIT_OUTPUT):
        """The exit status and standard output of `git -C directory
        arguments`. Output is read as it comes; past `limit` bytes git is
        stopped and the call refuses, before anything else is read. An
        exit status not in `allowed` refuses, with git's own last words,
        bounded (they are escaped where they are printed)."""
        process = self.start(directory, *arguments, stdin=subprocess.PIPE)
        output, error = bytearray(), bytearray()
        pending = memoryview(stdin)
        with selectors.DefaultSelector() as selector:
            if pending:
                os.set_blocking(process.stdin.fileno(), False)
                selector.register(process.stdin, selectors.EVENT_WRITE)
            else:
                process.stdin.close()
            selector.register(process.stdout, selectors.EVENT_READ)
            selector.register(process.stderr, selectors.EVENT_READ)
            try:
                while selector.get_map():
                    for key, _ in selector.select():
                        if key.fileobj is process.stdin:
                            try:
                                pending = pending[os.write(process.stdin.fileno(), pending[:1 << 16]):]
                            except BrokenPipeError:
                                pending = pending[:0]
                            if not pending:
                                selector.unregister(process.stdin)
                                process.stdin.close()
                            continue
                        chunk = os.read(key.fileobj.fileno(), 1 << 16)
                        if not chunk:
                            selector.unregister(key.fileobj)
                        elif key.fileobj is process.stdout:
                            output += chunk
                            if len(output) > limit:
                                raise ValueError(f'git {arguments[0]} answered more than this helper reads')
                        else:
                            error = (error + chunk)[-MAX_GIT_ERROR:]
            finally:
                if process.poll() is None and selector.get_map():
                    process.kill()
                code = process.wait()
                for stream in (process.stdin, process.stdout, process.stderr):
                    if not stream.closed:
                        stream.close()
        if code not in allowed:
            detail = bytes(error).decode('utf-8', 'replace').strip()
            raise ValueError(f'git {arguments[0]} failed ({code}): {detail}')
        return code, bytes(output)

    def check_version(self):
        """git 2.40 or later, for check-attr --source."""
        words = self.text('/', 'version').split()
        numbers = re.match(r'([0-9]+)\.([0-9]+)', words[2]) if len(words) > 2 else None
        if words[:2] != ['git', 'version'] or numbers is None:
            raise ValueError('git gave an unexpected version')
        if tuple(map(int, numbers.groups())) < MIN_GIT:
            raise ValueError('a worktree sandbox needs git 2.40 or later')

    def text(self, directory, *arguments):
        """One line of output, without its newline."""
        output = self.run(directory, *arguments, limit=1 << 16)[1].decode('utf-8', 'surrogateescape')
        if output.count('\n') != 1 or not output.endswith('\n'):
            raise ValueError(f'git {arguments[0]} gave an unexpected answer')
        return output[:-1]


class Blobs:
    """`git cat-file --batch` (no --filters, so the bytes as stored), one
    object at a time: each request is answered and flushed before the
    next is sent, so neither side waits on the other."""

    def __init__(self, git, directory):
        self.process = git.start(directory, 'cat-file', '--batch', stdin=subprocess.PIPE,
                                 stderr=subprocess.DEVNULL)

    def read(self, name, size, sink):
        """Pass blob `name`, which the listing says is `size` bytes, to
        `sink` in chunks."""
        try:
            self.process.stdin.write(name + b'\n')
            self.process.stdin.flush()
        except BrokenPipeError as error:
            raise ValueError('git cat-file ended early') from error
        header = self.process.stdout.readline(256)
        fields = header.split()
        if len(fields) == 2 and fields[1] == b'missing':
            raise MissingObject()
        if len(fields) != 3 or fields[0] != name or fields[1] != b'blob' or fields[2] != str(size).encode():
            raise ValueError('git cat-file gave an unexpected answer')
        remaining = size
        while remaining:
            chunk = self.process.stdout.read(min(remaining, 1 << 20))
            if not chunk:
                raise ValueError('git cat-file ended early')
            remaining -= len(chunk)
            sink(chunk)
        if self.process.stdout.read(1) != b'\n':
            raise ValueError('git cat-file gave an unexpected answer')

    def close(self):
        for stream in (self.process.stdin, self.process.stdout):
            try:
                stream.close()
            except OSError:
                pass
        if self.process.poll() is None:
            self.process.kill()
        self.process.wait()

    def __enter__(self):
        return self

    def __exit__(self, *_):
        self.close()


class MissingObject(ValueError):
    def __init__(self):
        super().__init__('an object is missing; the repository is incomplete')


def find_git():
    """The git the operator's PATH names, resolved once."""
    found = shutil.which('git')
    if found is None:
        raise ValueError('a worktree sandbox needs git on PATH')
    return str(Path(found).resolve(strict=True))


def valid_component(name, link=False):
    """A name git itself would put in an index (as observed of git's own
    path checks, NTFS protection on, its default): not empty, `.` or
    `..`, no slash or NUL; not `.git` or its short name `git~1`, in any
    case, followed by spaces, dots or an NTFS stream (`:...`), as a whole
    or as any backslash-separated part; and for a link, its last such
    part not `.gitmodules` or its short names (`gitmod~1` to `~4`,
    `gi7eba~1` to `~9`) in the same way. Checked against git 2.53's
    read-tree over some 3,000 names: the same answer for each."""
    if name in (b'', b'.', b'..') or b'/' in name or b'\0' in name:
        return False
    # NTFS also separates components with a backslash: each part counts.
    parts = [part.split(b':', 1)[0].rstrip(b' .').lower() for part in name.split(b'\\')]
    if any(base in (b'.git', b'git~1') for base in parts):
        return False
    # A link's name: its last part, as git checks it.
    return not (link and (parts[-1] == b'.gitmodules' or re.fullmatch(rb'gitmod~[1-4]|gi7eba~[1-9]', parts[-1])))


def list_tree(git, directory, commit, world):
    """The commit's whole tree, from one bounded `ls-tree -r -t -l -z`,
    checked before anything is created: every path valid, no path twice,
    at most MAX_TREE_DEPTH levels; the world a directory in it, holding
    only regular files and directories within the copy's limits (entries,
    files, bytes, depth), and no link or submodule; links elsewhere at most
    LINK_SIZE bytes. Returns the entries as (mode, kind, object, size,
    path), path as bytes."""
    _, listing = git.run(directory, 'ls-tree', '-r', '-t', '-l', '-z', '--full-tree', commit)
    entries, seen = [], set()
    prefix = world + b'/'
    counts = {'entries': 0, 'files': 0, 'bytes': 0}
    world_found = False
    for record in listing.split(b'\0'):
        if not record:
            continue
        meta, tab, path = record.partition(b'\t')
        fields = meta.split()
        if not tab or len(fields) != 4:
            raise ValueError('git ls-tree gave an unexpected answer')
        mode, kind, name, size = fields
        if kind == b'blob' and not size.isdigit():
            raise MissingObject()
        parts = path.split(b'/')
        if not (all(valid_component(part) for part in parts[:-1])
                and valid_component(parts[-1], link=mode == b'120000')):
            raise ValueError('the base commit holds a path git would not check out '
                             '(empty, ".", "..", ".git", "git~1", a link named ".gitmodules")')
        if path in seen:
            raise ValueError('the base commit holds a path twice')
        seen.add(path)
        if len(parts) > MAX_TREE_DEPTH:
            raise ValueError('the base commit exceeds the directory depth bound')
        if path == world:
            world_found = kind == b'tree'
        elif path.startswith(prefix):
            counts['entries'] += 1
            if counts['entries'] > provision.MAX_FILES:
                raise ValueError('the world path exceeds the entry bound')
            if kind == b'tree' and len(parts) - len(world.split(b'/')) > 32:
                raise ValueError('the world path exceeds the directory depth bound')
            if mode == b'120000':
                raise ValueError('the world path contains a link')
            if kind == b'commit':
                raise ValueError('the world path contains a submodule')
            if kind == b'blob':
                counts['files'] += 1
                counts['bytes'] += int(size)
                if counts['files'] > provision.MAX_FILES or counts['bytes'] > provision.MAX_BYTES:
                    raise ValueError('the world path exceeds provisioning bounds')
        if (kind, mode) not in ((b'tree', b'040000'), (b'blob', b'100644'), (b'blob', b'100755'),
                                (b'blob', b'120000'), (b'commit', b'160000')):
            raise ValueError('the base commit holds an entry of an unknown kind')
        if mode == b'120000' and int(size) > LINK_SIZE:
            raise ValueError('the base commit holds a link longer than a link can be')
        entries.append((mode, kind, name, int(size) if size.isdigit() else 0, path))
    if not world_found:
        raise ValueError('the world path is not a directory at the base commit')
    return entries, counts


def check_attributes(git, directory, commit, world, entries):
    """No file anywhere in the commit's tree has a `filter` attribute
    (but `filter=lfs` outside the world: cleaning a stored pointer gives
    it back) or a `working-tree-encoding`, as `git check-attr` reports
    them from `directory` at the commit; it runs nothing. Files are
    written as stored, and a person's git that cleaned or re-encoded them
    would see changes the agent never made."""
    prefix = world + b'/'
    files = [entry[4] for entry in entries if entry[1] == b'blob']
    if not files:
        return
    _, output = git.run(directory, 'check-attr', '-z', '--stdin', f'--source={commit}', 'filter',
                        'working-tree-encoding', stdin=b''.join(path + b'\0' for path in files))
    fields = output.split(b'\0')
    if fields[-1] != b'' or (len(fields) - 1) % 3:
        raise ValueError('git check-attr gave an unexpected answer')
    for index in range(0, len(fields) - 1, 3):
        path, attribute, value = fields[index:index + 3]
        if attribute not in (b'filter', b'working-tree-encoding'):
            raise ValueError('git check-attr gave an unexpected answer')
        if value in (b'unspecified', b'unset'):
            continue
        if attribute == b'working-tree-encoding':
            raise ValueError('a file in the repository has a working-tree-encoding; its stored bytes are not its content')
        if value != b'lfs' or path.startswith(prefix):
            raise ValueError('a file in the repository has a filter attribute; its stored bytes are not its content')


def check_world(git, directory, entries, world):
    """No world file is a Git LFS pointer, whose content is not in git."""
    prefix = world + b'/'
    files = [entry for entry in entries if entry[1] == b'blob' and entry[4].startswith(prefix)]
    with Blobs(git, directory) as blobs:
        for _mode, _kind, name, size, _path in files:
            if size < LFS_POINTER_SIZE:
                content = bytearray()
                blobs.read(name, size, content.extend)
                if content.startswith(LFS_PREFIXES):
                    raise ValueError('the world path contains a Git LFS pointer; its content is not in git')


def inspect_repository(git, directory, ref, parts):
    """Everything checked before anything is created: that `directory`
    is the top of a git work tree, that `ref` names a commit, and that its
    tree and the world in it pass list_tree and check_world. Returns the
    repository's top, its git directories, the commit, its entries and
    the world's counts."""
    if git.text(directory, 'rev-parse', '--is-inside-work-tree') != 'true':
        raise ValueError('the repository must be a git work tree')
    top = Path(git.text(directory, 'rev-parse', '--show-toplevel')).resolve(strict=True)
    if top != directory:
        raise ValueError('the repository must be the top of its git work tree')
    git_dirs = {Path(git.text(directory, 'rev-parse', '--path-format=absolute', what)).resolve(strict=True)
                for what in ('--git-dir', '--git-common-dir')}
    code, output = git.run(directory, 'rev-parse', '--verify', '--quiet', '--end-of-options', f'{ref}^{{commit}}',
                           allowed=(0, 1), limit=1 << 16)
    commit = output.decode('ascii', 'replace').strip()
    if code != 0 or not commit or not all(character in '0123456789abcdef' for character in commit):
        raise ValueError('the base does not name a commit in the repository')
    world = '/'.join(parts).encode('utf-8')
    entries, counts = list_tree(git, directory, commit, world)
    check_attributes(git, directory, commit, world, entries)
    check_world(git, directory, entries, world)
    return {'top': top, 'git_dirs': git_dirs, 'commit': commit, 'entries': entries, 'world': world,
            'files': counts['files'], 'bytes': counts['bytes']}


def new_branch(git, directory, branch):
    """That no branch is named `branch`, and none is named as a directory
    or a file of its path (git could not make it beside one)."""
    _, output = git.run(directory, 'for-each-ref', '--format=%(refname)', 'refs/heads/')
    wanted = f'refs/heads/{branch}'
    for line in output.decode('utf-8', 'surrogateescape').splitlines():
        if line == wanted or line.startswith(wanted + '/') or wanted.startswith(line + '/'):
            raise ValueError('the branch for this sandbox exists already')


def open_inside(fd, parts):
    """The directory at `parts` below `fd`, each step a directory and not
    a link."""
    current = os.dup(fd)
    try:
        for part in parts:
            following = os.open(part, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW, dir_fd=current)
            os.close(current)
            current = following
    except BaseException:
        os.close(current)
        raise
    return current


def write_all(fd, data):
    view = memoryview(data)
    while view:
        view = view[os.write(fd, view):]


def write_checkout(git, repository, checkout_fd, entries):
    """Every entry of the commit's tree, written by this helper through
    descriptors from `cat-file --batch` as stored: directories 0700 (a
    submodule an empty one, as git leaves it), files new (O_EXCL, never
    following a link) 0600, or 0700 when executable, links as links, in
    an order that makes each parent first; then every file and directory
    synced. Git writes no file of the checkout, so no filter runs."""
    directories = sorted((entry[4].split(b'/') for entry in entries if entry[1] in (b'tree', b'commit')),
                         key=lambda parts: (len(parts), parts))
    for parts in directories:
        parent = open_inside(checkout_fd, parts[:-1])
        try:
            os.mkdir(parts[-1], 0o700, dir_fd=parent)
            made = os.open(parts[-1], os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW, dir_fd=parent)
            try:
                os.fchmod(made, 0o700)
            finally:
                os.close(made)
        finally:
            os.close(parent)
    current, current_fd = None, None
    try:
        with Blobs(git, repository) as blobs:
            for mode, _kind, name, size, path in sorted((entry for entry in entries if entry[1] == b'blob'),
                                                         key=lambda entry: entry[4]):
                folder, _, leaf = path.rpartition(b'/')
                if folder != current:
                    if current_fd is not None:
                        os.close(current_fd)
                        current_fd = None
                    current_fd = open_inside(checkout_fd, folder.split(b'/') if folder else [])
                    current = folder
                if mode == b'120000':
                    target = bytearray()
                    blobs.read(name, size, target.extend)
                    if not target or b'\0' in target:
                        raise ValueError('the base commit holds a link git could not check out')
                    os.symlink(bytes(target), leaf, dir_fd=current_fd)
                    continue
                fd = os.open(leaf, os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW | os.O_CLOEXEC,
                             0o700 if mode == b'100755' else 0o600, dir_fd=current_fd)
                try:
                    os.fchmod(fd, 0o700 if mode == b'100755' else 0o600)
                    blobs.read(name, size, lambda chunk: write_all(fd, chunk))
                    os.fsync(fd)
                finally:
                    os.close(fd)
    finally:
        if current_fd is not None:
            os.close(current_fd)
    for parts in reversed(directories):
        fd = open_inside(checkout_fd, parts)
        try:
            os.fsync(fd)
        finally:
            os.close(fd)
    os.fsync(checkout_fd)


def add_worktree(git, repository, path, checkout_fd, branch, commit):
    """git worktree add --no-checkout on the new branch, into the empty
    directory this helper made and holds: git writes only its `.git` file
    there, which is checked through the held descriptor, so a path that
    no longer leads to it is refused."""
    git.run(repository, 'worktree', 'add', '--no-checkout', '-b', branch, '--', str(path), commit)
    if os.listdir(checkout_fd) != ['.git']:
        raise ValueError('the worktree was not made in the directory this helper made')
    fd = os.open('.git', os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK | os.O_CLOEXEC, dir_fd=checkout_fd)
    try:
        if not stat.S_ISREG(os.fstat(fd).st_mode):
            raise ValueError('the worktree was not made in the directory this helper made')
        os.fchmod(fd, 0o600)
    finally:
        os.close(fd)


def finish_worktree(git, repository, path, branch, commit):
    """The index from the commit (read-tree without -u: no work-tree file
    is read or written), then HEAD and the branch checked at it."""
    git.run(path, 'read-tree', '--end-of-options', commit)
    if git.text(path, 'rev-parse', '--verify', 'HEAD') != commit:
        raise ValueError('the worktree is not at the base commit')
    if git.text(repository, 'rev-parse', '--verify', '--end-of-options', f'refs/heads/{branch}') != commit:
        raise ValueError('the new branch is not at the base commit')


class RolledBack(ValueError):
    """A refusal after state existed, rolled back: says what was removed
    and what was left."""

    def __init__(self, error, removed, left):
        text = f'{error}; rolled back: removed {", ".join(removed) or "nothing"}'
        text += f'; left {", ".join(left)}' if left else '; nothing left'
        super().__init__(text)


def open_same(name, dir_fd, identity):
    """The directory `name` below `dir_fd`, not following a link, if it is
    the directory whose (device, inode) is `identity`; else None."""
    try:
        fd = os.open(name, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW, dir_fd=dir_fd)
    except OSError:
        return None
    value = os.fstat(fd)
    if (value.st_dev, value.st_ino) != identity:
        os.close(fd)
        return None
    return fd


def roll_back(git, repository, parent, parent_identity, name, ids, branch, commit):
    """Undo what this run made after a late failure: its worktree entry
    and checkout (worktree remove --force, which runs no status), its
    branch if it is still at the base commit, and its sandbox child (the
    empty recovery store, the receipt). First the parent is opened again
    by path (the run's descriptors may all be closed by then), and it,
    the sandbox child and its checkout must each be the directory the run
    made (`parent_identity`, and `ids` for the session and the checkout);
    if one is not, nothing is removed. Returns what was removed and what
    was left."""
    removed, left = [], []
    where = parent / name
    path = where / 'checkout'
    def same(entry):
        return (ids[entry]['device'], ids[entry]['inode'])
    parent_fd = task_fd = checkout_fd = None
    try:
        parent_fd = open_same(parent, None, parent_identity)
        task_fd = parent_fd is not None and open_same(name, parent_fd, same('session')) or None
        checkout_fd = task_fd is not None and open_same('checkout', task_fd, same('checkout')) or None
        if checkout_fd is None:
            left.append(f'everything: {where} or its checkout is not the directory this run made, '
                        f'so the sandbox, the worktree entry for {path} and the branch {branch} are left')
            return removed, left
        try:
            _, listed = git.run(repository, 'worktree', 'list', '--porcelain', '-z')
            if b'\0worktree ' + os.fsencode(path) + b'\0' in b'\0' + listed:
                git.run(repository, 'worktree', 'remove', '--force', '--', str(path))
                removed.append('the worktree entry and its checkout')
        except (OSError, ValueError):
            left.append(f'the worktree entry for {path}')
        try:
            code, output = git.run(repository, 'rev-parse', '--verify', '--quiet', '--end-of-options',
                                   f'refs/heads/{branch}', allowed=(0, 1), limit=1 << 16)
            if code == 0:
                if output.strip().decode('ascii', 'replace') != commit:
                    left.append(f'the branch {branch}, which moved')
                else:
                    git.run(repository, 'branch', '-D', '--', branch)
                    removed.append(f'the branch {branch}')
        except (OSError, ValueError):
            left.append(f'the branch {branch}')
        try:
            if 'checkout' in os.listdir(task_fd):
                shutil.rmtree('checkout', dir_fd=task_fd)
            if 'provision.json' in os.listdir(task_fd):
                os.unlink('provision.json', dir_fd=task_fd)
            if 'recovery' in os.listdir(task_fd):
                os.rmdir('recovery', dir_fd=task_fd)
            os.rmdir(name, dir_fd=parent_fd)
            removed.append(f'the sandbox {where}')
        except OSError:
            left.append(f'the sandbox {where}')
    finally:
        for fd in (checkout_fd, task_fd, parent_fd):
            if fd is not None:
                os.close(fd)
    return removed, left


def write_receipt(task_fd, receipt):
    """provision.json, new, 0600 and synced; returns its bytes."""
    data = (json.dumps(receipt, indent=2, ensure_ascii=True) + '\n').encode('ascii')
    receipt_fd = os.open('provision.json', os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW,
                         0o600, dir_fd=task_fd)
    try:
        view = memoryview(data)
        while view:
            view = view[os.write(receipt_fd, view):]
        os.fsync(receipt_fd)
    finally:
        os.close(receipt_fd)
    os.fsync(task_fd)
    return data


def launch(where, task_fd, retained, ids, receipt, runner_fds, executable, args, actor, label):
    """Write the receipt and the notice, revalidate the retained
    directories, and replace this process with the runner, passing it
    `runner_fds` (world, recovery) and nothing else."""
    data = write_receipt(task_fd, receipt)
    digest = hashlib.sha256(data).hexdigest()
    print(notice(where, where / 'provision.json', digest), file=sys.stderr, flush=True)
    # Revalidate the same retained FDs at use, after copying and syncing.
    for child, fd in retained.items():
        if provision.identity(fd) != ids[child]:
            raise ValueError('provisioned directory identity or mount changed before launch')
    if provision.identity(task_fd) != ids['session']:
        raise ValueError('session identity or mount changed before launch')
    if executable is None:
        return 0
    world, recovery = runner_fds
    command = [str(executable), 'sandbox-mcp' if args.mcp else 'sandbox',
               '--world-fd', str(world),
               '--recovery-fd', str(recovery),
               '--actor', actor, '--receipt-sha256', digest]
    if label is not None:
        command += ['--client-label', label]
    # Only the standard streams and the two directories cross into the
    # runner. The helper's own descriptors are close-on-exec; any other
    # descriptor it inherited from whoever started it is closed here.
    for fd in runner_fds:
        os.set_inheritable(fd, True)
    close_others(runner_fds)
    sys.stdout.flush()
    os.execv(executable, command)
    return 0


def make_children(parent_fd, names):
    """A fresh private sandbox under `parent_fd` with private children
    `names`: the sandbox's name, its descriptor, the children's
    descriptors and every identity, checked distinct."""
    name = fresh_child(parent_fd)
    task_fd = os.open(name, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW, dir_fd=parent_fd)
    children = {}
    try:
        # The caller's umask may have taken bits from the mode asked for.
        os.fchmod(task_fd, 0o700)
        ids = {'session': provision.identity(task_fd)}
        for child in names:
            os.mkdir(child, mode=0o700, dir_fd=task_fd)
            fd = os.open(child, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW, dir_fd=task_fd)
            children[child] = fd
            os.fchmod(fd, 0o700)
            ids[child] = provision.identity(fd)
        if len({(v['device'], v['inode']) for v in ids.values()}) != 1 + len(names):
            raise ValueError('provisioned directory identity collision')
    except BaseException:
        for fd in children.values():
            close_quietly(fd)
        close_quietly(task_fd)
        raise
    return name, task_fd, children, ids


def provision_copy(args, executable, actor, label):
    """The private copy of --world."""
    # The world must open as the copy reads it, a directory and not a
    # link, before anything is created; the copy reads this descriptor.
    world_fd = open_world(args.world)
    held = [world_fd]
    try:
        parent = args.destination_parent.resolve(strict=True)
        # A sandbox inside the world it copies would copy itself.
        if parent.is_relative_to(args.world.resolve(strict=True)):
            raise ValueError('the destination parent may not be the world or inside it')
        parent_fd = provision.directory(parent)
    except BaseException:
        os.close(world_fd)
        raise
    try:
        provision.persistent_mount(parent_fd)
        name, task_fd, children, ids = make_children(parent_fd, CHILDREN)
        held += [task_fd, *children.values()]
        copied = copy_from(world_fd, children['world'])
        os.fsync(task_fd)
        os.fsync(parent_fd)
        receipt = {'format': 'tilewright.sandbox-provision/1', 'platform': sys.platform,
                   'roots': ids, 'copy': copied, 'actor': actor, 'client_label': label,
                   'scope': 'fresh distinct retained roots for one agent run; nothing is reused or deleted'}
        return launch(parent / name, task_fd, children, ids, receipt,
                      (children['world'], children['recovery']), executable, args, actor, label)
    finally:
        for fd in reversed(held):
            close_quietly(fd)
        close_quietly(parent_fd)


def provision_worktree(args, executable, actor, label):
    """A new git worktree of --repository at --base, on a new branch,
    whose --world-path the runner edits."""
    parts = world_path(args.world_path)
    if sys.version_info < MIN_PYTHON:
        raise ValueError('a worktree sandbox needs Python 3.11 or later')
    git = Git(find_git())
    git.check_version()
    try:
        repository = args.repository.resolve(strict=True)
    except OSError as error:
        raise ValueError('the repository must be an existing directory') from error
    if not repository.is_dir():
        raise ValueError('the repository must be an existing directory')
    found = inspect_repository(git, repository, args.base, parts)
    stamp = time.strftime('%Y%m%dT%H%M%SZ', time.gmtime())
    branch = branch_name(actor, stamp, secrets.token_hex(4))
    new_branch(git, repository, branch)
    parent = args.destination_parent.resolve(strict=True)
    # A sandbox inside the repository's work tree would show in its git
    # status, and one inside its git directory could be taken for git's own.
    for inside in (found['top'], *found['git_dirs']):
        if parent.is_relative_to(inside):
            raise ValueError('the destination parent may not be inside the repository or its git directory')
    parent_fd = provision.directory(parent)
    value = os.fstat(parent_fd)
    parent_identity = (value.st_dev, value.st_ino)
    held = []
    made = None
    try:
        provision.persistent_mount(parent_fd)
        name, task_fd, children, ids = make_children(parent_fd, GIT_CHILDREN)
        held += [task_fd, *children.values()]
        where = parent / name
        made = name
        checkout = where / 'checkout'
        add_worktree(git, repository, checkout, children['checkout'], branch, found['commit'])
        # The attributes again, as the person's git will see them in the
        # checkout (its own conditional includes among them).
        check_attributes(git, checkout, found['commit'], found['world'], found['entries'])
        write_checkout(git, repository, children['checkout'], found['entries'])
        finish_worktree(git, repository, checkout, branch, found['commit'])
        world_fd = open_inside(children['checkout'], parts)
        held.append(world_fd)
        ids['world'] = provision.identity(world_fd)
        if len({(v['device'], v['inode']) for v in ids.values()}) != len(ids):
            raise ValueError('provisioned directory identity collision')
        os.fsync(task_fd)
        os.fsync(parent_fd)
        receipt = {'format': 'tilewright.sandbox-provision/2', 'platform': sys.platform,
                   'roots': ids,
                   'git': {'repository': str(repository), 'base': found['commit'], 'branch': branch,
                           'world_path': '/'.join(parts), 'checkout': 'checkout'},
                   'world': {'files': found['files'], 'bytes': found['bytes']},
                   'actor': actor, 'client_label': label,
                   'scope': ('fresh distinct retained roots for one agent run; nothing is reused, deleted or '
                             'committed; the worktree and its branch stay in the repository')}
        retained = {**children, 'world': world_fd}
        return launch(where, task_fd, retained, ids, receipt,
                      (world_fd, children['recovery']), executable, args, actor, label)
    except BaseException as error:
        if made is None:
            raise
        # Every descriptor of the run is closed before the rollback opens
        # any (after a failed exec, close_others already closed them).
        for fd in (*reversed(held), parent_fd):
            close_quietly(fd)
        held, parent_fd = [], None
        removed, left = roll_back(git, repository, parent, parent_identity, made, ids, branch, found['commit'])
        raise RolledBack(error, removed, left) from error
    finally:
        for fd in reversed(held):
            close_quietly(fd)
        if parent_fd is not None:
            close_quietly(parent_fd)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--destination-parent', type=Path, required=True,
                        help='existing directory on persistent local storage; each start makes a new child')
    parser.add_argument('--world', type=Path, help='existing world to copy as data')
    parser.add_argument('--repository', type=Path,
                        help='instead of --world: the top of a git work tree to make a new worktree of')
    parser.add_argument('--base', help='with --repository: the commit the new worktree starts at')
    parser.add_argument('--world-path', help='with --repository: the world directory inside the repository')
    parser.add_argument('--actor', required=True, help='agent:<name>, the actor of every sandbox step')
    parser.add_argument('--client-label', help='untrusted label the runner reports in its status, at most 256 bytes')
    parser.add_argument('--editor', type=Path, help='trusted built editor executable; omit to provision only')
    parser.add_argument('--mcp', action='store_true',
                        help='start the MCP editing server (sandbox-mcp) instead of the line runner; needs --editor')
    args = parser.parse_args()
    git_options = (args.repository, args.base, args.world_path)
    if args.world is not None and any(option is not None for option in git_options):
        raise ValueError('--world copies a world; --repository, --base and --world-path make a worktree: not both')
    if args.world is None and any(option is None for option in git_options):
        raise ValueError('give --world, or all of --repository, --base and --world-path')
    if args.mcp and args.editor is None:
        raise ValueError('--mcp starts the MCP editing server and needs --editor')
    actor = sandbox_actor(args.actor)
    label = client_label(args.client_label)
    if sys.platform != 'linux':
        raise ValueError('sandbox editing is supported only on Linux')
    executable = args.editor.resolve(strict=True) if args.editor else None
    # The runner must start, or the sandbox would be made for nothing.
    if executable is not None and not (executable.is_file() and os.access(executable, os.X_OK)):
        raise ValueError('the editor must be an executable file')
    if args.world is not None:
        return provision_copy(args, executable, actor, label)
    return provision_worktree(args, executable, actor, label)


if __name__ == '__main__':
    try:
        raise SystemExit(main())
    except (OSError, ValueError) as error:
        # Escaped: an error can quote a path, and stderr may be a terminal.
        detail = json.dumps(str(error), ensure_ascii=True)[:MAX_NOTICE]
        if isinstance(error, RolledBack):
            raise SystemExit(f'sandbox provisioning refused and rolled back: {detail}') from error
        raise SystemExit(f'sandbox provisioning refused; preserve any created state for inspection: {detail}') from error
