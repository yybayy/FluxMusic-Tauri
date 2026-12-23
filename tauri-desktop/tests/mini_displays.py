"""Windows release smoke test. Run python tests/mini_displays.py with psutil
and playwright installed. Exit 2 means mixed-DPI coverage is still missing.
Use --require-mixed-dpi to skip launching Flux Music on unsuitable desktops.
"""
import argparse
import ctypes as c
from ctypes.wintypes import HWND, RECT
import json
import os
from pathlib import Path
import socket
import subprocess
import tempfile
import time
import wave

import psutil
from playwright.sync_api import sync_playwright

user = c.windll.user32
release = Path(__file__).resolve().parents[1] / "target" / "release"
callback = c.WINFUNCTYPE(c.c_int, c.c_void_p, c.c_void_p, c.c_void_p, c.c_void_p)


class MonitorInfo(c.Structure):
    _fields_ = [("size", c.c_uint), ("bounds", RECT), ("work", RECT), ("flags", c.c_uint)]


def work_areas():
    areas = []

    @callback
    def collect(monitor, *_):
        info = MonitorInfo()
        info.size = c.sizeof(info)
        if not user.GetMonitorInfoW(c.c_void_p(monitor), c.byref(info)):
            return False
        r = info.work
        areas.append((r.left, r.top, r.right, r.bottom))
        return True

    assert user.EnumDisplayMonitors(None, None, collect, 0)
    assert areas and len(areas) == user.GetSystemMetrics(80)
    return areas


def probe_dpi(area):
    # A hidden per-monitor-aware window uses the same DPI query as the player.
    left, top, right, bottom = area
    user.CreateWindowExW.restype = HWND
    h = HWND(user.CreateWindowExW(0, "STATIC", "", 0x80000000,
                                  (left + right) // 2, (top + bottom) // 2,
                                  1, 1, None, None, None, None))
    if not h:
        raise c.WinError()
    try:
        dpi = user.GetDpiForWindow(h)
        assert dpi
        return dpi
    finally:
        assert user.DestroyWindow(h)


def require_mixed(readings):
    if len(set(readings)) < 2:
        print("Incomplete: two extended displays with different DPI required")
        raise SystemExit(2)


def window_for(pid):
    handles = []

    @c.WINFUNCTYPE(c.c_int, HWND, c.c_ssize_t)
    def collect(handle, _):
        owner = c.c_ulong()
        h = HWND(handle)
        user.GetWindowThreadProcessId(h, c.byref(owner))
        if owner.value == pid and user.IsWindowVisible(h):
            title = c.create_unicode_buffer(128)
            user.GetWindowTextW(h, title, len(title))
            if title.value == "Flux Music":
                handles.append(h)
        return True

    user.EnumWindows(collect, 0)
    return handles


def check_display(page, h, area, check_session):
    def frame():
        r = RECT()
        assert user.GetWindowRect(h, c.byref(r))
        return r.left, r.top, r.right, r.bottom

    def topmost():
        return bool(user.GetWindowLongW(h, -20) & 8)

    left, top, right, bottom = area
    x, y = left + 32, top + 32
    # The first move may trigger WM_DPICHANGED and resize the window.
    for _ in range(2):
        assert user.SetWindowPos(h, 0, x, y, min(1100, right - x - 32), min(700, bottom - y - 32), 4)
        page.wait_for_timeout(500)
    before = frame()
    dpi = user.GetDpiForWindow(h)
    assert dpi and not topmost()
    assert left <= before[0] < before[2] <= right and top <= before[1] < before[3] <= bottom
    page.click("#player-mini")
    page.wait_for_selector("#floating-player[open]")
    page.wait_for_timeout(1100)
    x1, y1, x2, y2 = frame()
    print("work", area, "dpi", dpi, "mini", frame(), "topmost", topmost(), flush=True)
    assert topmost() and user.GetDpiForWindow(h) == dpi
    assert left <= x1 < x2 <= right and top <= y1 < y2 <= bottom
    pad = round(16 * dpi / 96)
    assert abs(right - x2 - pad) <= 1 and abs(bottom - y2 - pad) <= 1
    assert page.evaluate("""Math.abs(innerWidth - 368) <= 1 && Math.abs(innerHeight - 104) <= 1 &&
        [...document.querySelectorAll('#floating-player button')].every(el => {
            const r = el.getBoundingClientRect();
            return r.width > 0 && r.height > 0 && r.left >= 0 && r.top >= 0 &&
                r.bottom <= innerHeight && r.right <= innerWidth;
        })""")
    check_session()
    page.keyboard.press("Escape")
    page.wait_for_selector("#floating-player[open]", state="detached")
    page.wait_for_selector("#player")
    page.wait_for_timeout(1100)
    assert not topmost() and frame() == before and user.GetDpiForWindow(h) == dpi
    check_session()
    print("restored", before, flush=True)
    return dpi


def exercise(proc, songs, playwright):
    root = psutil.Process(proc.pid)
    deadline = time.monotonic() + 20
    while not window_for(proc.pid) or not listening():
        assert proc.poll() is None and time.monotonic() < deadline
        time.sleep(0.1)
    h, = window_for(proc.pid)
    listeners = [conn for conn in psutil.net_connections(kind="tcp")
                 if conn.status == psutil.CONN_LISTEN and conn.laddr.port == 9222]
    listener, = listeners
    assert listener.laddr.ip == "127.0.0.1"
    assert listener.pid in {p.pid for p in root.children(recursive=True)}
    browser = playwright.chromium.connect_over_cdp("http://127.0.0.1:9222")
    page, = browser.contexts[0].pages
    page.set_default_timeout(10000)
    page.wait_for_function('!!window.FM && !!document.querySelector("#mini")')
    assert page.evaluate("!JSON.parse(FM.account()).loggedIn && !JSON.parse(FM.scAccount()).loggedIn")
    page.evaluate('songs => FM.enqueue(JSON.stringify(songs), "replace", 0)', songs)
    page.click("#pb-open")
    page.wait_for_selector("#player-mini")

    def players():
        return [p.pid for p in root.children() if p.name() == "mpv.exe"]

    player, = players()

    def check_session():
        assert players() == [player]
        assert page.evaluate("JSON.parse(FM.queue()).map(s => s.id)") == [s["id"] for s in songs]

    check_session()
    return [check_display(page, h, area, check_session) for area in work_areas()]


def listening():
    with socket.socket() as sock:
        sock.settimeout(0.25)
        return sock.connect_ex(("127.0.0.1", 9222)) == 0


def run(folder):
    assert not (release / "web/index.html").exists(), "External web override"
    for name in ("data", "a", "l"):
        (folder / name).mkdir()
    songs = []
    for index in range(2):
        path = folder / f"{index}.wav"
        with wave.open(str(path), "wb") as audio:
            audio.setparams((1, 2, 16000, 0, "NONE", "NONE"))
            audio.writeframes(bytes(16000 * 2 * 90))
        songs.append(dict(id=f"local:{index}", title=path.stem, artist="E12", file=str(path), dur=90))
    data = folder / "data"
    (data / "library.json").write_text(json.dumps(dict(songs=songs)), encoding="utf8")
    env = dict(os.environ, APPDATA=str(folder / "a"), LOCALAPPDATA=str(folder / "l"),
               FLUX_WEB="", FLUX_MPV=str(release / "mpv/mpv.exe"),
               WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS="--remote-debugging-port=9222 --remote-debugging-address=127.0.0.1")
    with sync_playwright() as playwright:
        assert not listening(), "CDP port in use"
        proc = subprocess.Popen([release / "fluxmusic-desktop.exe", "--data", data],
                                cwd=folder, env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        try:
            readings = exercise(proc, songs, playwright)
        finally:
            if proc.poll() is None:
                for handle in window_for(proc.pid):
                    user.PostMessageW(handle, 16, 0, 0)
                try:
                    proc.wait(5)
                except subprocess.TimeoutExpired:
                    proc.kill()
                    proc.wait()
            time.sleep(2)
            assert not listening(), "CDP still open"
        assert proc.returncode == 0
        return readings


if __name__ == "__main__":
    if not __debug__:
        raise SystemExit("Run without -O to enable checks")
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--require-mixed-dpi", action="store_true")
    args = parser.parse_args()
    user.SetThreadDpiAwarenessContext.restype = c.c_void_p
    assert user.SetThreadDpiAwarenessContext(c.c_void_p(-4))
    if args.require_mixed_dpi:
        probes = [probe_dpi(area) for area in work_areas()]
        print("preflight displays", len(probes), "DPI", probes)
        require_mixed(probes)
    with tempfile.TemporaryDirectory(prefix="E12-") as tmp:
        readings = run(Path(tmp))
    print("checked displays", len(readings), "DPI", readings)
    require_mixed(readings)
