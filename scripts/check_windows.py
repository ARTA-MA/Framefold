"""Verify the shipped UI via the Windows accessibility tree and real mouse input."""
import argparse
import ctypes
import os
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory
import time

from pywinauto import Desktop, mouse


def wait_for(description, check, timeout=35):
    end = time.monotonic() + timeout
    last = None
    while time.monotonic() < end:
        try:
            result = check()
            if result:
                return result
        except Exception as exc:
            last = exc
        time.sleep(0.25)
    raise AssertionError(f"Timed out waiting for {description}. Last error: {last}")


def smoke(exe):
    user32 = ctypes.windll.user32
    user32.SetProcessDpiAwarenessContext(ctypes.c_void_p(-4))
    desktop = Desktop(backend="uia")
    with TemporaryDirectory() as work:
        paths = [Path(work) / f"clip {n:02}.mp4" for n in range(60)]
        for path in paths:
            path.write_bytes(b"fixture")
        env = dict(os.environ, WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS="--force-renderer-accessibility")
        proc = subprocess.Popen([exe, *paths], env=env)
        window = None
        try:
            spec = desktop.window(title="Framefold  |  Video compressor")
            window = wait_for("the Framefold window", spec.wrapper_object)
            def button(label):
                return spec.child_window(title=label, control_type="Button").wrapper_object()
            def start_ready():
                b = button("Compress all")
                return b if b.is_enabled() else None
            wait_for("the imported queue", start_ready)
            wait_for("60 queued inputs", lambda: spec.child_window(title="60 queued", control_type="Text").exists(timeout=0.5))
            button("Queue").invoke()
            wait_for("the queue page", lambda: spec.child_window(title="Compression queue", control_type="Header").exists(timeout=0.5)
                     or spec.child_window(title="Browse files", control_type="Button").exists(timeout=0.5))
            window.set_focus()

            def footer_reachable():
                rect = start_ready().rectangle()
                mid = rect.mid_point()
                area = window.rectangle()
                if not (area.left <= rect.left < rect.right <= area.right and
                        area.top <= rect.top < rect.bottom <= area.bottom):
                    return False
                hit = desktop.from_point(mid.x, mid.y)
                for _ in range(6):
                    if hit.element_info.name == "Compress all":
                        return rect
                    hit = hit.parent()
                return False

            for width, height in [(900,650), (640,450), (420,390)]:
                assert user32.SetWindowPos(ctypes.c_void_p(window.handle), None, 10, 10, width, height, 0x14)
                wait_for("native resize", lambda: window.rectangle().width() == width)
                bar = wait_for("the clickable primary button", footer_reachable)
                bounds = window.rectangle()
                content = (bounds.right - 65, (bounds.top + bar.top) // 2)
                mouse.scroll(coords=content, wheel_dist=100)
                time.sleep(0.5)
                for _ in range(4):
                    mouse.scroll(coords=content, wheel_dist=-100)
                    time.sleep(0.15)
                wait_for("the visible last file", lambda: spec.child_window(title=paths[-1].name,
                         control_type="Text").wrapper_object().is_visible())
                after = wait_for("the button after scrolling", footer_reachable)
                assert abs(after.top - bar.top) <= 1, (width, height, bar, after)
                print(f"{width} x {height}: last file and Compress all are reachable", flush=True)
            print("Passed native batch import and responsive footer checks.", flush=True)
        except Exception:
            if window:
                try:
                    print("Accessible controls:", [(e.element_info.control_type, e.window_text())
                          for e in window.descendants()][:100], flush=True)
                except Exception as err:
                    print(f"Accessibility diagnostics: {err}", flush=True)
            raise
        finally:
            if window:
                user32.PostMessageW(ctypes.c_void_p(window.handle), 0x0010, 0, 0)
            try:
                proc.wait(timeout=10)
            except subprocess.TimeoutExpired:
                subprocess.run(["taskkill", "/PID", str(proc.pid), "/T", "/F"], check=False)
                proc.wait(timeout=10)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("executable", type=Path)
    smoke(parser.parse_args().executable.resolve())
