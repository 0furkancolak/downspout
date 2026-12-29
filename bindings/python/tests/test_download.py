"""python -m unittest discover tests, with the package installed."""

import asyncio
import hashlib
import http.server
import multiprocessing
import os
import shutil
import signal
import subprocess
import sys
import tempfile
import threading
import time
import unittest
from pathlib import Path

import downspout

CONTENT = bytes(place * 7 % 251 for place in range(4_000_000))


class Site(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    pause = 0.0
    sent = 0

    def do_GET(self):
        if self.path != "/data.bin":
            return self.send_error(404)
        first, last = 0, len(CONTENT) - 1
        asked = self.headers.get("Range")
        if asked:
            begin, _, end = asked[len("bytes="):].partition("-")
            first, last = int(begin), int(end or last)
        self.send_response(206 if asked else 200)
        if asked:
            self.send_header("Content-Range", f"bytes {first}-{last}/{len(CONTENT)}")
        self.send_header("Content-Length", str(last + 1 - first))
        self.send_header("ETag", '"one"')
        self.end_headers()
        for place in range(first, last + 1, 65536):
            block = CONTENT[place:min(place + 65536, last + 1)]
            try:
                self.wfile.write(block)
            except OSError:
                self.close_connection = True
                return
            Site.sent += len(block)
            time.sleep(Site.pause)

    def log_message(self, *_):
        pass


def load_in_child(url, file, queue):
    try:
        queue.put(downspout.download(url, file).read_bytes() == CONTENT)
    except downspout.DownloadError as error:
        queue.put(str(error))


class Downloads(unittest.TestCase):
    def setUp(self):
        Site.pause, Site.sent = 0.0, 0
        self.server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Site)
        self.server.daemon_threads = True
        threading.Thread(target=self.server.serve_forever, daemon=True).start()
        self.url = f"http://127.0.0.1:{self.server.server_port}/data.bin"
        self.folder = Path(tempfile.mkdtemp())

    def tearDown(self):
        self.server.shutdown()
        self.server.server_close()
        # A download that was just stopped may still write down how far it is.
        for _ in range(100):
            shutil.rmtree(self.folder, ignore_errors=True)
            if not self.folder.exists():
                return
            time.sleep(0.05)
        self.fail("The folder is still in use")

    def test_a_file_and_its_progress(self):
        told = []
        sum_ = hashlib.sha256(CONTENT).hexdigest()
        file = downspout.download(self.url, self.folder / "a.bin", sha256=sum_, progress=told.append)
        self.assertEqual(file, self.folder / "a.bin")
        self.assertEqual(file.read_bytes(), CONTENT)
        self.assertEqual((told[-1].received, told[-1].size), (len(CONTENT), len(CONTENT)))

    def test_a_folder(self):
        files = [downspout.download(self.url, folder=self.folder) for _ in range(2)]
        self.assertEqual([file.name for file in files], ["data.bin", "data (1).bin"])

    def test_errors(self):
        with self.assertRaises(ValueError):
            downspout.download("no address")
        with self.assertRaises(ValueError):
            downspout.download(self.url, "a", folder="b")
        with self.assertRaises(downspout.ChecksumError):
            downspout.download(self.url, self.folder / "a.bin", sha256="0" * 64)
        with self.assertRaisesRegex(OSError, "404"):
            downspout.download(self.url + "x", self.folder / "a.bin")
        self.assertEqual(os.listdir(self.folder), [])

    def test_stop_and_go_on(self):
        Site.pause = 0.05
        running = downspout.start(self.url, self.folder / "a.bin", connections=4)
        with self.assertRaises(TimeoutError):
            running.wait(timeout=0.3)
        while running.progress().received < len(CONTENT) // 4:
            time.sleep(0.01)
        running.stop()
        with self.assertRaises(downspout.Stopped):
            running.wait()
        Site.pause, Site.sent = 0.0, 0
        self.assertEqual(downspout.download(self.url, self.folder / "a.bin").read_bytes(), CONTENT)
        self.assertLess(Site.sent, len(CONTENT))

    def test_an_error_in_progress_stops_it(self):
        Site.pause = 0.05

        def complain(_):
            raise RuntimeError("enough")

        with self.assertRaisesRegex(RuntimeError, "enough"):
            downspout.download(self.url, self.folder / "a.bin", progress=complain)

    def test_asyncio(self):
        async def many():
            files = [self.folder / f"{number}.bin" for number in range(5)]
            return await asyncio.gather(*(downspout.download_async(self.url, file) for file in files))

        self.assertTrue(all(file.read_bytes() == CONTENT for file in asyncio.run(many())))

        async def cancelled():
            Site.pause = 0.05
            await asyncio.wait_for(downspout.download_async(self.url, self.folder / "late.bin"), 0.3)

        with self.assertRaises(asyncio.TimeoutError):
            asyncio.run(cancelled())
        self.assertFalse((self.folder / "late.bin").exists())

    @unittest.skipUnless(hasattr(os, "fork"), "only where a process can be forked")
    def test_after_a_fork(self):
        downspout.download(self.url, self.folder / "a.bin")
        context = multiprocessing.get_context("fork")
        queue = context.Queue()
        child = context.Process(target=load_in_child, args=(self.url, self.folder / "b.bin", queue))
        child.start()
        if sys.platform == "darwin":
            # The system would end the process.
            self.assertIn("spawn", queue.get(timeout=20))
        else:
            self.assertIs(queue.get(timeout=20), True)
        child.join()
        # And this process still works too.
        downspout.download(self.url, self.folder / "c.bin")

    @unittest.skipIf(os.name == "nt", "Windows has another way to do this")
    def test_control_c(self):
        Site.pause = 0.5
        code = "import downspout, sys; print('go', flush=True); downspout.download(sys.argv[1], sys.argv[2])"
        command = [sys.executable, "-c", code, self.url, str(self.folder / "a.bin")]
        child = subprocess.Popen(command, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
        child.stdout.readline()
        time.sleep(0.5)
        child.send_signal(signal.SIGINT)
        _, text = child.communicate(timeout=5)
        self.assertIn(b"KeyboardInterrupt", text)


if __name__ == "__main__":
    unittest.main()
