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
fixed argument list, a clean environment, and no hooks, filters,
fsmonitor or credentials; nothing commits.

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
from pathlib import Path, PurePosixPath
import secrets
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
# A worktree sandbox: the checkout (git makes it, in the directory this
# helper made) and the recovery store. The world is a directory inside the
# checkout.
GIT_CHILDREN = ('checkout', 'recovery')
MAX_GIT_OUTPUT = 64 << 20
MAX_GIT_ERROR = 1024
MAX_WORLD_PATH = 4096
MAX_BRANCH_NAME = 64
# Git LFS pointer files are smaller than this and begin with one of these.
LFS_POINTER_SIZE = 1024
LFS_PREFIXES = (b'version https://git-lfs.github.com/spec/', b'version https://hawser.github.com/spec/')
# Settings that win over every configuration file the repository brings:
# no hook, no fsmonitor, no sparse checkout, no transport (so no lazy
# fetch and no credential helper), no automatic maintenance, no
# submodule recursion. Filter drivers are switched off one by one by
# name (git_filters).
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
    global configuration), umask 077, no input but what is given, and its
    output captured: nothing reaches this helper's standard streams. Every
    run carries GIT_HARDENING and, once known, the repository's filter
    drivers switched off."""

    def __init__(self, executable):
        self.executable = executable
        self.overrides = list(GIT_HARDENING)

    def environment(self):
        name, email = GIT_IDENTITY
        environment = {
            'PATH': '/usr/bin:/bin', 'HOME': os.devnull, 'LC_ALL': 'C', 'LANG': 'C',
            'GIT_CONFIG_NOSYSTEM': '1', 'GIT_CONFIG_GLOBAL': os.devnull, 'GIT_ATTR_NOSYSTEM': '1',
            'GIT_TERMINAL_PROMPT': '0', 'GIT_NO_LAZY_FETCH': '1', 'GIT_NO_REPLACE_OBJECTS': '1',
            'GIT_OPTIONAL_LOCKS': '0', 'GIT_AUTHOR_NAME': name, 'GIT_AUTHOR_EMAIL': email,
            'GIT_COMMITTER_NAME': name, 'GIT_COMMITTER_EMAIL': email,
            'GIT_CONFIG_COUNT': str(len(self.overrides)),
        }
        for index, (key, value) in enumerate(self.overrides):
            environment[f'GIT_CONFIG_KEY_{index}'] = key
            environment[f'GIT_CONFIG_VALUE_{index}'] = value
        return environment

    def run(self, directory, *arguments, stdin=b'', allowed=(0,)):
        """The exit status and standard output of `git -C directory
        arguments`; an exit status not in `allowed` refuses, with git's
        own words, bounded (they are escaped where they are printed)."""
        result = subprocess.run([self.executable, '-C', str(directory), *arguments], input=stdin,
                                capture_output=True, env=self.environment(), cwd='/', umask=0o077,
                                check=False)
        if result.returncode not in allowed:
            detail = result.stderr[-MAX_GIT_ERROR:].decode('utf-8', 'replace').strip()
            raise ValueError(f'git {arguments[0]} failed ({result.returncode}): {detail}')
        if len(result.stdout) > MAX_GIT_OUTPUT:
            raise ValueError(f'git {arguments[0]} answered more than this helper reads')
        return result.returncode, result.stdout

    def text(self, directory, *arguments):
        """One line of output, without its newline."""
        output = self.run(directory, *arguments)[1].decode('utf-8', 'surrogateescape')
        if output.count('\n') != 1 or not output.endswith('\n'):
            raise ValueError(f'git {arguments[0]} gave an unexpected answer')
        return output[:-1]

    def switch_off_filters(self, directory):
        """Every filter driver the repository's configuration defines
        (its own file, its includes, its worktree file) gets an empty
        smudge, clean and process command and is not required, so git
        writes each blob as it is stored and runs nothing."""
        code, output = self.run(directory, 'config', '-z', '--name-only', '--get-regexp', r'^filter\.',
                                allowed=(0, 1))
        names = set()
        for key in output.decode('utf-8', 'surrogateescape').split('\0') if code == 0 else ():
            if key:
                section, _, rest = key.partition('.')
                subsection, _, _variable = rest.rpartition('.')
                if section.lower() != 'filter' or not subsection:
                    raise ValueError('the repository configures a filter git cannot name')
                names.add(subsection)
        for name in sorted(names):
            for variable, value in (('smudge', ''), ('clean', ''), ('process', ''), ('required', 'false')):
                self.overrides.append((f'filter.{name}.{variable}', value))
        return sorted(names)


def find_git():
    """The git the operator's PATH names, resolved once."""
    found = shutil.which('git')
    if found is None:
        raise ValueError('a worktree sandbox needs git on PATH')
    return str(Path(found).resolve(strict=True))


def inspect_repository(git, directory, ref, parts):
    """Everything checked before anything is created: that `directory`
    is the top of a git work tree, that `ref` names a commit, and that the
    world path is a tree at that commit within the copy's limits (entries,
    files, bytes, depth), with no link, submodule or Git LFS pointer in
    it. Returns the repository's top, its git directories and the commit."""
    if git.text(directory, 'rev-parse', '--is-inside-work-tree') != 'true':
        raise ValueError('the repository must be a git work tree')
    top = Path(git.text(directory, 'rev-parse', '--show-toplevel')).resolve(strict=True)
    if top != directory:
        raise ValueError('the repository must be the top of its git work tree')
    git_dirs = {Path(git.text(directory, 'rev-parse', '--path-format=absolute', what)).resolve(strict=True)
                for what in ('--git-dir', '--git-common-dir')}
    git.switch_off_filters(directory)
    code, output = git.run(directory, 'rev-parse', '--verify', '--quiet', '--end-of-options', f'{ref}^{{commit}}',
                           allowed=(0, 1))
    commit = output.decode('ascii', 'replace').strip()
    if code != 0 or not commit or not all(character in '0123456789abcdef' for character in commit):
        raise ValueError('the base does not name a commit in the repository')
    kind = git.run(directory, 'cat-file', '-t', f'{commit}:{"/".join(parts)}', allowed=(0, 128))
    if kind != (0, b'tree\n'):
        raise ValueError('the world path is not a directory at the base commit')
    _, listing = git.run(directory, 'ls-tree', '-r', '-t', '-l', '-z', '--full-tree', f'{commit}:{"/".join(parts)}')
    entries = files = total = 0
    small = []
    for record in listing.split(b'\0'):
        if not record:
            continue
        meta, _, path = record.partition(b'\t')
        mode, kind, name, size = meta.split()
        entries += 1
        if entries > provision.MAX_FILES:
            raise ValueError('the world path exceeds the entry bound')
        if path.count(b'/') + 1 > 32 and kind == b'tree':
            raise ValueError('the world path exceeds the directory depth bound')
        if mode == b'120000':
            raise ValueError('the world path contains a link')
        if kind == b'commit' or mode == b'160000':
            raise ValueError('the world path contains a submodule')
        if kind == b'blob':
            if mode not in (b'100644', b'100755'):
                raise ValueError('the world path contains a special entry')
            files += 1
            total += int(size)
            if files > provision.MAX_FILES or total > provision.MAX_BYTES:
                raise ValueError('the world path exceeds provisioning bounds')
            if int(size) < LFS_POINTER_SIZE:
                small.append(name)
        elif kind != b'tree':
            raise ValueError('the world path contains a special entry')
    if small:
        _, batch = git.run(directory, 'cat-file', '--batch', stdin=b''.join(name + b'\n' for name in small))
        view = memoryview(batch)
        for _ in small:
            header_end = bytes(view[:200]).index(b'\n')
            size = int(bytes(view[:header_end]).split()[2])
            content = bytes(view[header_end + 1:header_end + 1 + size])
            if content.startswith(LFS_PREFIXES):
                raise ValueError('the world path contains a Git LFS pointer; its content is not in git')
            view = view[header_end + 1 + size + 1:]
    return {'top': top, 'git_dirs': git_dirs, 'commit': commit, 'files': files, 'bytes': total}


def new_branch(git, directory, branch):
    """That no branch is named `branch`, and none is named as a directory
    or a file of its path (git could not make it beside one)."""
    _, output = git.run(directory, 'for-each-ref', '--format=%(refname)', 'refs/heads/')
    wanted = f'refs/heads/{branch}'
    for line in output.decode('utf-8', 'surrogateescape').splitlines():
        if line == wanted or line.startswith(wanted + '/') or wanted.startswith(line + '/'):
            raise ValueError('the branch for this sandbox exists already')


def private_checkout(checkout_fd, parts):
    """Make every directory of the checkout 0700 and every file 0600 (0700
    when git made it executable, so git sees no mode change), through
    descriptors and never following a link; and check the world path as
    the copy checks a world: regular files and directories only, at most
    the copy's entries, files, bytes and depth. Links elsewhere in the
    checkout are left as git made them; special files are refused. The
    world's files and directories, and those that lead to it, are synced,
    as the copy syncs what it writes."""
    counts = {'entries': 0, 'files': 0, 'bytes': 0}

    def visit(fd, place):
        inside = place[:len(parts)] == parts
        if inside and len(place) - len(parts) > 32:
            raise ValueError('the world exceeds the directory depth bound')
        for name in sorted(os.listdir(fd)):
            if inside:
                counts['entries'] += 1
                if counts['entries'] > provision.MAX_FILES:
                    raise ValueError('the world exceeds the entry bound')
            value = os.stat(name, dir_fd=fd, follow_symlinks=False)
            if stat.S_ISDIR(value.st_mode):
                child = os.open(name, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW, dir_fd=fd)
                try:
                    os.fchmod(child, 0o700)
                    visit(child, place + (name,))
                    if inside or place + (name,) == parts[:len(place) + 1]:
                        os.fsync(child)
                finally:
                    os.close(child)
            elif stat.S_ISREG(value.st_mode):
                child = os.open(name, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK, dir_fd=fd)
                try:
                    opened = os.fstat(child)
                    if (opened.st_dev, opened.st_ino) != (value.st_dev, value.st_ino) or not stat.S_ISREG(opened.st_mode):
                        raise ValueError('the checkout changed while it was made private')
                    os.fchmod(child, 0o700 if opened.st_mode & stat.S_IXUSR else 0o600)
                    if inside:
                        os.fsync(child)
                finally:
                    os.close(child)
                if inside:
                    counts['files'] += 1
                    counts['bytes'] += value.st_size
                    if counts['files'] > provision.MAX_FILES or counts['bytes'] > provision.MAX_BYTES:
                        raise ValueError('the world exceeds provisioning bounds')
            elif stat.S_ISLNK(value.st_mode) and not inside:
                continue
            else:
                raise ValueError('the checkout contains a link or special file in the world')
    visit(checkout_fd, ())
    return counts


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


def make_worktree(git, repository, path, branch, commit):
    """A new worktree of `repository` at `commit` on the new `branch`, in
    the existing empty directory `path`: added without a checkout, then
    its index and files written from that commit by git's read-tree, all
    under the same hardened configuration, umask 077."""
    git.run(repository, 'worktree', 'add', '--no-checkout', '-b', branch, '--', str(path), commit)
    git.run(path, 'read-tree', '--reset', '-u', commit)
    if git.text(path, 'rev-parse', '--verify', 'HEAD') != commit:
        raise ValueError('the worktree is not at the base commit')
    if git.text(repository, 'rev-parse', '--verify', '--end-of-options', f'refs/heads/{branch}') != commit:
        raise ValueError('the new branch is not at the base commit')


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
        ids = {'session': provision.identity(task_fd)}
        for child in names:
            os.mkdir(child, mode=0o700, dir_fd=task_fd)
            fd = os.open(child, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW, dir_fd=task_fd)
            children[child] = fd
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
    git = Git(find_git())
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
    held = []
    try:
        provision.persistent_mount(parent_fd)
        name, task_fd, children, ids = make_children(parent_fd, GIT_CHILDREN)
        held += [task_fd, *children.values()]
        where = parent / name
        make_worktree(git, repository, where / 'checkout', branch, found['commit'])
        counted = private_checkout(children['checkout'], parts)
        os.fsync(children['checkout'])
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
                   'world': {'files': counted['files'], 'bytes': counted['bytes']},
                   'actor': actor, 'client_label': label,
                   'scope': ('fresh distinct retained roots for one agent run; nothing is reused, deleted or '
                             'committed; the worktree and its branch stay in the repository')}
        retained = {**children, 'world': world_fd}
        return launch(where, task_fd, retained, ids, receipt,
                      (world_fd, children['recovery']), executable, args, actor, label)
    finally:
        for fd in reversed(held):
            close_quietly(fd)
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
    if args.world is not None:
        return provision_copy(args, executable, actor, label)
    return provision_worktree(args, executable, actor, label)


if __name__ == '__main__':
    try:
        raise SystemExit(main())
    except (OSError, ValueError) as error:
        # Escaped: an error can quote a path, and stderr may be a terminal.
        detail = json.dumps(str(error), ensure_ascii=True)[:MAX_NOTICE]
        raise SystemExit(f'sandbox provisioning refused; preserve any created state for inspection: {detail}') from error
