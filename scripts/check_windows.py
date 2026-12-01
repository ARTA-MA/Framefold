"""Exercise a real WebView2 window and the native multi-file import path on Windows."""
import argparse
import ctypes
import json
import os
from pathlib import Path
import socket
import subprocess
from tempfile import TemporaryDirectory
import time
from urllib.request import ProxyHandler, build_opener

from playwright.sync_api import expect, sync_playwright


def smoke(exe):
    user32 = ctypes.windll.user32
    # Match the app's per-monitor DPI handling when resizing its top-level window.
    user32.SetProcessDpiAwarenessContext(ctypes.c_void_p(-4))
    with TemporaryDirectory() as work, sync_playwright() as pw:
        files = [Path(work) / f"clip {n}.mp4" for n in range(60)]
        for path in files:
            path.write_bytes(b"fixture")
        with socket.socket() as sock:
            sock.bind(("127.0.0.1", 0))
            port = sock.getsockname()[1]
        url = f"http://127.0.0.1:{port}"
        env = dict(os.environ, WEBVIEW2_USER_DATA_FOLDER=str(Path(work) / "webview"),
                   WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=f"--remote-debugging-port={port}")
        local = build_opener(ProxyHandler({}))
        proc = subprocess.Popen([exe, *files], env=env)
        try:
            for _ in range(120):
                if proc.poll() is not None:
                    raise RuntimeError(f"Desktop process exited with {proc.returncode}")
                try:
                    with local.open(url + "/json/version", timeout=1) as response:
                        debugger = json.load(response)["webSocketDebuggerUrl"]
                    with local.open(url + "/json/list", timeout=1) as response:
                        if any("framefold.localhost" in item.get("url", "") for item in json.load(response)):
                            break
                    time.sleep(0.5)
                except OSError:
                    time.sleep(0.5)
            else:
                print(subprocess.run(["tasklist", "/v", "/fi", f"PID eq {proc.pid}"],
                                     capture_output=True, text=True, errors="replace").stdout)
                raise RuntimeError("The Framefold WebView2 page never appeared on the test port")
            browser = pw.chromium.connect_over_cdp(debugger, timeout=15000)
            pages = browser.contexts[0].pages
            page = next(p for p in pages if "framefold.localhost" in p.url)
            expect(page.locator("#count")).to_have_text("60")
            page.locator("nav [data-view=queue]").click()
            expect(page.locator("#secondary .row")).to_have_count(60)
            page.wait_for_function("document.querySelector('#rate').textContent !== '—'")
            print("Windows GPU counter:", page.locator("#rate").inner_text())
            user32.FindWindowW.restype = ctypes.c_void_p
            hwnd = user32.FindWindowW(None, "Framefold  |  Video compressor")
            assert hwnd, "Framefold window missing"
            for width, height in [(900,650), (640,450), (420,390)]:
                old_width = page.evaluate("innerWidth")
                assert user32.SetWindowPos(ctypes.c_void_p(hwnd), None, 10, 10, width, height, 0x14)
                page.wait_for_function("(old) => innerWidth !== old", arg=old_width)
                assert page.evaluate("""() => {
                    const c=document.querySelector('#content'), b=document.querySelector('#start');
                    c.scrollTop=c.scrollHeight;
                    const rect=b.getBoundingClientRect();
                    const hit=document.elementFromPoint(rect.x+rect.width/2, rect.y+rect.height/2);
                    return c.scrollTop>0 && !b.disabled && b.contains(hit) && rect.bottom<=innerHeight;
                }"""), (width, height)
            print("Native multi-file import, resize, scrolling and footer hit-test passed.")
        finally:
            proc.terminate()
            proc.wait(timeout=20)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("executable", type=Path)
    smoke(parser.parse_args().executable.resolve())
