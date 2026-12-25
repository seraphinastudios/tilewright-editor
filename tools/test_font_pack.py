"""Adversarial delivery tests using original synthetic font/notice bytes."""
# Copyright 2026 Seraphina Studios. SPDX-License-Identifier: MIT
import contextlib
import email.message
import email.utils
import hashlib
import http.server
import importlib.util
import io
import json
from pathlib import Path
import ssl
import tarfile
import tempfile
import threading
import unittest
import urllib.error
import urllib.request

spec = importlib.util.spec_from_file_location('font_pack', Path(__file__).with_name('font_pack.py'))
pack = importlib.util.module_from_spec(spec)
spec.loader.exec_module(pack)


def fixture(base):
    source = base / 'source'
    directory = source / 'fonts/test'
    directory.mkdir(parents=True)
    font, notice = b'original synthetic font', b'original synthetic notice'
    manifest = {'schema': 1, 'id': pack.PACK_ID, 'repository': 'https://github.com/google/fonts',
                'revision': pack.REVISION, 'license': 'OFL-1.1',
                'total_font_bytes': len(font), 'total_notice_bytes': len(notice),
                'fonts': [{'family': 'Synthetic', 'path': 'fonts/test/Test.ttf',
                           'upstream_path': 'ofl/test/Test.ttf', 'bytes': len(font), 'sha256': pack.digest(font),
                           'license': 'OFL-1.1', 'notice': {'path': 'fonts/test/OFL.txt',
                           'upstream_path': 'ofl/test/OFL.txt', 'bytes': len(notice), 'sha256': pack.digest(notice)}}]}
    blob = json.dumps(manifest).encode()
    (source / 'manifest.json').write_bytes(blob)
    (directory / 'Test.ttf').write_bytes(font)
    (directory / 'OFL.txt').write_bytes(notice)
    return source, blob, pack.digest(blob)


class DeliveryTests(unittest.TestCase):
    def test_copy_and_reproducible_archive_include_only_exact_data(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source, blob, expected = fixture(root)
            record = pack.copy_pack(source, root / 'copy', blob, expected)
            self.assertEqual(pack.verify(root / 'copy', blob, expected), record)
            first = pack.archive(source, root / 'first.tar.gz', blob, expected)
            second = pack.archive(source, root / 'second.tar.gz', blob, expected)
            self.assertEqual(first['archive_sha256'], second['archive_sha256'])
            with tarfile.open(root / 'first.tar.gz') as archive:
                self.assertEqual(archive.getnames(), [pack.PACK_ID + '/fonts/test/OFL.txt',
                    pack.PACK_ID + '/fonts/test/Test.ttf', pack.PACK_ID + '/manifest.json'])
                self.assertTrue(all(entry.isfile() and entry.uid == 0 and entry.mtime == 0 for entry in archive))
            with self.assertRaisesRegex(ValueError, 'must be absent'):
                pack.copy_pack(source, root / 'copy', blob, expected)

    def test_ui_crate_metadata_present_and_large_payload_excluded(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source, blob, expected = fixture(root)
            for mutation in ('valid', 'font-payload', 'missing', 'mismatch'):
                archive = root / 'tilewright-render-ui-0.6.0.crate'
                with tarfile.open(archive, 'w:gz') as tar:
                    files = {'src/lib.rs': b'// original synthetic fixture'}
                    if mutation != 'missing':
                        files['assets/unicode-font-pack.json'] = blob if mutation != 'mismatch' else blob + b' '
                    if mutation == 'font-payload':
                        files['assets/disguised.bin'] = (source / 'fonts/test/Test.ttf').read_bytes()
                    for name, data in files.items():
                        entry = tarfile.TarInfo('tilewright-render-ui-0.6.0/' + name)
                        entry.size = len(data)
                        tar.addfile(entry, io.BytesIO(data))
                if mutation == 'valid':
                    pack.verify_crate(archive, blob, expected)
                else:
                    with self.subTest(mutation=mutation), self.assertRaises(ValueError):
                        pack.verify_crate(archive, blob, expected)

    def test_manifest_checksum_duplicate_key_and_unsafe_paths_refused(self):
        with tempfile.TemporaryDirectory() as directory:
            _, blob, expected = fixture(Path(directory))
            with self.assertRaisesRegex(ValueError, 'manifest checksum'):
                pack.load_manifest(blob + b' ', expected)
            duplicate = blob[:-1] + b', "schema": 1}'
            with self.assertRaisesRegex(ValueError, 'duplicate manifest key'):
                pack.load_manifest(duplicate, pack.digest(duplicate))
            for path in ('../secret.ttf', '/fonts/test/Secret.ttf', 'fonts/test/../Secret.ttf',
                         'fonts/test\\secret.ttf', 'fonts/test//Test.ttf', 'fonts/test/C:Test.ttf'):
                value = json.loads(blob)
                value['fonts'][0]['path'] = path
                invalid = json.dumps(value).encode()
                with self.subTest(path=path), self.assertRaisesRegex(ValueError, 'unsafe font path'):
                    pack.load_manifest(invalid, pack.digest(invalid))
            value = json.loads(blob)
            value['fonts'].append({**value['fonts'][0], 'family': 'Duplicate path'})
            invalid = json.dumps(value).encode()
            with self.assertRaisesRegex(ValueError, 'duplicate font/notice path'):
                pack.load_manifest(invalid, pack.digest(invalid))

    def test_changed_font_notice_manifest_sizes_and_extra_files_refused(self):
        for mutation in ('font', 'notice', 'manifest', 'truncated', 'extra', 'empty-directory', 'missing-notice'):
            with self.subTest(mutation=mutation), tempfile.TemporaryDirectory() as directory:
                source, blob, expected = fixture(Path(directory))
                if mutation in ('font', 'truncated'):
                    (source / 'fonts/test/Test.ttf').write_bytes(b'bad' if mutation == 'font' else b'')
                elif mutation == 'notice':
                    (source / 'fonts/test/OFL.txt').write_bytes(b'bad')
                elif mutation == 'manifest':
                    (source / 'manifest.json').write_bytes(blob + b' ')
                elif mutation == 'extra':
                    (source / 'recovery.json').write_bytes(b'secret')
                elif mutation == 'empty-directory':
                    (source / 'world').mkdir()
                else:
                    (source / 'fonts/test/OFL.txt').unlink()
                with self.assertRaises(ValueError):
                    pack.verify(source, blob, expected)

    def test_file_and_directory_links_refused(self):
        for target in ('fonts/test/Test.ttf', 'fonts/test'):
            with self.subTest(target=target), tempfile.TemporaryDirectory() as directory:
                root = Path(directory)
                source, blob, expected = fixture(root)
                path = source / target
                outside = root / 'outside'
                path.rename(outside)
                path.symlink_to(outside, target_is_directory=outside.is_dir())
                with self.assertRaisesRegex(ValueError, 'link or special'):
                    pack.verify(source, blob, expected)

    def test_download_request_is_public_pinned_and_size_hash_bounded(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source, blob, expected = fixture(root)
            entries = pack.load_manifest(blob, expected)[1]
            calls = []
            class Response(io.BytesIO):
                status = 200
                def geturl(self):
                    return self.url
            class Opener:
                def open(self, request, timeout):
                    calls.append(request)
                    entry = next(entry for entry in entries.values() if request.full_url.endswith(entry['upstream_path']))
                    response = Response((source / entry['path']).read_bytes())
                    response.url = request.full_url
                    return response
            pack.acquire(root / 'acquired', blob, expected, Opener())
            self.assertEqual(len(calls), 2)
            self.assertTrue(all(request.full_url.startswith('https://raw.githubusercontent.com/google/fonts/' + pack.REVISION + '/')
                                and set(request.headers) == {'User-agent'} for request in calls))
            class TooLarge(Opener):
                def open(self, request, timeout):
                    response = super().open(request, timeout)
                    response.seek(0, io.SEEK_END)
                    response.write(b'overflow')
                    response.seek(0)
                    return response
            with self.assertRaisesRegex(ValueError, 'checksum/size'):
                pack.acquire(root / 'bad-download', blob, expected, TooLarge())
            with self.assertRaisesRegex(ValueError, 'redirects forbidden'):
                pack.NoRedirect().redirect_request(None, None, 302, '', {}, 'https://example.invalid')


class Clock:
    """Time that passes only when something sleeps or a script says so. Its
    two readings differ, as real ones do, so mixing them up shows."""
    def __init__(self):
        self.now, self.sleeps = 1_800_000_000.0, []

    def time(self):
        return self.now

    def monotonic(self):
        return self.now - 1_800_000_000

    def sleep(self, seconds):
        self.sleeps.append(seconds)
        self.now += seconds


def refusal(code, **headers):
    message = email.message.Message()
    for name, value in headers.items():
        message[name.replace('_', '-')] = value
    error = urllib.error.HTTPError('https://example.invalid', code, '::error::server text', message, io.BytesIO())
    error.close()
    return error


class Script:
    """An opener that answers each request with the next of `answers`: bytes
    to send, a fault to raise, or a function to call for either."""
    def __init__(self, *answers):
        self.answers, self.timeouts = list(answers), []

    def open(self, request, timeout):
        self.timeouts.append(timeout)
        answer = self.answers.pop(0)
        if callable(answer):
            answer = answer()
        if isinstance(answer, Exception):
            raise answer
        response = io.BytesIO(answer)
        response.status, response.geturl = 200, lambda: request.full_url
        return response


class RetryTests(unittest.TestCase):
    def download(self, opener, clock, size=4, url='https://example.invalid/ofl/test/Test.ttf'):
        self.log = io.StringIO()
        with contextlib.redirect_stderr(self.log):
            return pack.download(opener, urllib.request.Request(url), size, clock)

    def test_every_passing_fault_is_tried_again_with_growing_pauses(self):
        faults = [refusal(code) for code in (408, 429, 500, 502, 503, 504)]
        faults += [TimeoutError(), urllib.error.URLError(TimeoutError()), ConnectionResetError(),
                   urllib.error.URLError(ConnectionRefusedError()), ssl.SSLEOFError()]
        for fault in faults:
            with self.subTest(fault=repr(fault)):
                clock, opener = Clock(), Script(fault, fault, b'font')
                self.assertEqual(self.download(opener, clock), b'font')
                self.assertEqual(clock.sleeps, [2, 5])
                lines = self.log.getvalue().splitlines()
                self.assertEqual(len(lines), 2)
                self.assertRegex(lines[0], r'^Font download Test\.ttf: .+ on try 1, trying again in 2 s$')
                self.assertNotIn('server text', self.log.getvalue())

    def test_a_fault_that_stays_ends_with_itself_in_bounded_time(self):
        clock, opener = Clock(), Script(*[refusal(503) for _ in range(9)])
        start = clock.now
        with self.assertRaisesRegex(urllib.error.HTTPError, '503'):
            self.download(opener, clock)
        self.assertEqual(clock.sleeps, list(pack.PAUSES))
        self.assertEqual(len(opener.timeouts), len(pack.PAUSES) + 1)
        self.assertEqual(opener.timeouts[0], 30)
        self.assertLess(clock.now - start, pack.MAX_SECONDS)
        self.assertIn('on try 6, giving up', self.log.getvalue())
        # Tries that each time out use the time up before the tries.
        clock = Clock()
        start = clock.now

        def slow():
            clock.now += opener.timeouts[-1]
            return TimeoutError()
        opener = Script(*[slow] * 9)
        with self.assertRaises(TimeoutError):
            self.download(opener, clock)
        self.assertLess(len(opener.timeouts), len(pack.PAUSES) + 1)
        self.assertLessEqual(clock.now - start, pack.MAX_SECONDS)

    def test_a_pause_that_runs_long_leaves_a_usable_time_out(self):
        class Oversleeper(Clock):
            def sleep(self, seconds):
                super().sleep(seconds + pack.MAX_SECONDS)
        opener = Script(refusal(503), TimeoutError())
        with self.assertRaises(TimeoutError):
            self.download(opener, Oversleeper())
        self.assertEqual(opener.timeouts, [30, 1])

    def test_a_download_that_trickles_is_stopped(self):
        clock = Clock()

        class Trickle(Script):
            def open(self, request, timeout):
                response = super().open(request, timeout)

                def read1(size):
                    clock.now += 20
                    return b'x'
                response.read1 = read1
                return response
        with self.assertRaisesRegex(TimeoutError, 'too long'):
            self.download(Trickle(b''), clock, size=1000)
        self.assertEqual(clock.sleeps, [])

    def test_everything_else_fails_at_once(self):
        for fault in (refusal(400), refusal(403), refusal(404), refusal(501), refusal(304),
                      ValueError('font acquisition redirects forbidden'),
                      urllib.error.URLError(ssl.SSLCertVerificationError()), PermissionError()):
            with self.subTest(fault=repr(fault)):
                clock, opener = Clock(), Script(fault, b'font')
                with self.assertRaises(type(fault)):
                    self.download(opener, clock)
                self.assertEqual((len(opener.timeouts), clock.sleeps, self.log.getvalue()), (1, [], ''))

    def test_a_wrong_hash_or_size_is_not_tried_again(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source, blob, expected = fixture(root)
            good = (source / 'fonts/test/Test.ttf').read_bytes()
            for name, body in (('hash', good[::-1]), ('short', good[:-1]), ('long', good + b'x')):
                with self.subTest(body=name):
                    clock, opener = Clock(), Script(body, good)
                    with self.assertRaisesRegex(ValueError, 'checksum/size'):
                        pack.acquire(root / name, blob, expected, opener, clock)
                    self.assertEqual((len(opener.timeouts), clock.sleeps), (1, []))

    def test_retry_after_is_honoured_up_to_its_limit(self):
        def date(seconds):
            return email.utils.formatdate(Clock().now + seconds, usegmt=True)
        for value, pause in (('17', 17), ('1', 2), ('0', 2), ('60', 60), (date(40), 40), (date(-9), 2),
                             ('soon', 2), ('', 2), ('-5', 2), ('9' * 5000, 2)):
            with self.subTest(value=value[:40]):
                clock = Clock()
                self.assertEqual(self.download(Script(refusal(503, Retry_After=value), b'font'), clock), b'font')
                self.assertEqual(clock.sleeps, [pause])
        # Longer than the limit: give up now rather than ask again too early.
        for value in ('61', '86400', '9' * 400, date(3600)):
            with self.subTest(value=value):
                clock, opener = Clock(), Script(refusal(429, Retry_After=value), b'font')
                with self.assertRaisesRegex(urllib.error.HTTPError, '429'):
                    self.download(opener, clock)
                self.assertEqual((len(opener.timeouts), clock.sleeps), (1, []))
                self.assertRegex(self.log.getvalue(), r'\(Retry-After \d+ s\) on try 1, giving up')

    def test_a_real_connection_cut_short_is_tried_again(self):
        answers = [b'HTTP/1.0 503 Busy\r\nRetry-After: 9\r\n\r\n',
                   b'HTTP/1.0 200 OK\r\nContent-Length: 4\r\n\r\nfo',
                   b'HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n4\r\nfo',
                   b'',
                   b'HTTP/1.0 200 OK\r\nContent-Length: 4\r\n\r\nfont']

        class Handler(http.server.BaseHTTPRequestHandler):
            def do_GET(self):
                self.wfile.write(answers.pop(0))

            def log_message(self, *_):
                pass
        with http.server.HTTPServer(('127.0.0.1', 0), Handler) as server:
            thread = threading.Thread(target=server.serve_forever, daemon=True)
            thread.start()
            try:
                clock = Clock()
                opener = urllib.request.build_opener(urllib.request.ProxyHandler({}), pack.NoRedirect)
                url = f'http://127.0.0.1:{server.server_port}/Test.ttf'
                self.assertEqual(self.download(opener, clock, url=url), b'font')
            finally:
                server.shutdown()
                thread.join(10)
        self.assertEqual(clock.sleeps, [9, 5, 10, 20])


if __name__ == '__main__':
    unittest.main()
