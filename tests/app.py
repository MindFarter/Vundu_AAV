#!/usr/bin/env python3
"""Uses the whole app the way a person would, in a real browser.
Needs: cargo build --release, ffmpeg, pip install playwright && playwright install chromium
Give a folder to keep pictures of each page there."""
import json, os, pathlib, re, struct, subprocess, sys, tempfile, time, urllib.error, urllib.request, zipfile
from playwright.sync_api import sync_playwright

ROOT = pathlib.Path(__file__).resolve().parent.parent
APP = ROOT / "target/release/vundu-aav"
SHOTS = pathlib.Path(sys.argv[1]) if len(sys.argv) > 1 else None
T = pathlib.Path(tempfile.mkdtemp(prefix="vav-app-"))
PORT, URL = 8591, "http://localhost:8591"
ff = lambda *a: subprocess.run(["ffmpeg", "-v", "error", "-y", *map(str, a)], check=True)


def ok(what, good=True):
    print(("ok    " if good else "FAILED ") + what)
    if not good:
        sys.exit(1)


(T / "videos").mkdir()
(T / "s.srt").write_text("1\n00:00:01,000 --> 00:00:09,000\nHello from the subtitles\n")
ff("-f", "lavfi", "-i", "testsrc2=s=1280x720:r=24:d=12", "-f", "lavfi", "-i", "sine=440:d=12", "-f", "lavfi", "-i", "sine=880:d=12", "-i", T / "s.srt", "-map", "0", "-map", "1", "-map", "2", "-map", "3", "-metadata", "title=Test Film", "-metadata:s:a:0", "language=eng", "-metadata:s:a:1", "title=Commentary", "-c:v", "libx264", "-preset", "ultrafast", "-c:s", "srt", T / "film.mkv")
ff("-f", "lavfi", "-i", "sine=330:d=8", "-metadata", "title=Test Song", "-metadata", "artist=Nobody", "-c:a", "pcm_s24le", "-ar", "96000", T / "videos/song.wav")
for i, c in enumerate(["orange", "teal"]):
    ff("-f", "lavfi", "-i", f"color={c}:s=900x900", "-frames:v", "1", T / f"{c}.png")
ff("-f", "lavfi", "-i", "testsrc2=s=640x360:r=25:d=6", "-c:v", "libvpx", "-b:v", "1M", T / "clip.webm")
ff("-i", T / "videos/song.wav", "-af", "volume=0.5", T / "quiet.flac")
# HDR10, with the sound first in the file and a colour far brighter than white.
ff("-f", "lavfi", "-i", "testsrc2=s=640x360:r=24:d=3", "-vf", "format=yuv420p10le,setparams=color_primaries=bt2020:color_trc=smpte2084:colorspace=bt2020nc", "-c:v", "libx265", "-x265-params", "log-level=none:colorprim=bt2020:transfer=smpte2084:colormatrix=bt2020nc", T / "hdr.mkv")


ff("-i", T / "film.mkv", "-an", "-sn", "-c:v", "libx264", "-b:v", "150k", T / "packed.mp4")
subprocess.run([APP, "encode", T / "packed.mp4", T / "packed.vav", "--quality", "best", "--effort", "0"], check=True, stderr=subprocess.DEVNULL)
ok("a film never comes out bigger than the original", (T / "packed.vav").stat().st_size < (T / "packed.mp4").stat().st_size)

for name, more, colour in [("hdr", [], 1), ("plain", ["--no-hdr"], 0)]:
    subprocess.run([APP, "encode", T / "hdr.mkv", T / f"{name}.vav", "--effort", "0", *more], check=True, stderr=subprocess.DEVNULL)
    ok(f"an HDR film {'stays HDR' if colour else 'can be made ordinary'}", (T / f"{name}.vav").read_bytes()[5] == colour)


def start():
    global server
    log = open(T / "log", "w")
    server = subprocess.Popen([APP, "--public", "--port", str(PORT), "--data", T / "data", "--videos", T / "videos"], stdout=log, stderr=log)
    for _ in range(100):
        try:
            return urllib.request.urlopen(URL + "/health").read()
        except OSError:
            time.sleep(.1)
    sys.exit("The server did not start:\n" + (T / "log").read_text())


def status(path, method="GET", **headers):
    r = urllib.request.Request(URL + path, method=method, headers=headers, data=b"{}" if method == "POST" else None)
    try:
        return urllib.request.urlopen(r).status
    except urllib.error.HTTPError as e:
        return e.code


def until(page, js, timeout=30000):
    """The page forbids eval, as it should, so Playwright's own wait_for_function cannot be used."""
    end = time.time() + timeout / 1000
    while not page.evaluate(js):
        if time.time() > end:
            sys.exit("Waited too long for: " + js)
        page.wait_for_timeout(100)


def shot(p, name):
    if SHOTS:
        SHOTS.mkdir(exist_ok=True)
        p.wait_for_timeout(400)
        p.screenshot(path=SHOTS / (name + ".png"))


start()
try:
    code = re.search(r"Setup code: (\w+)", (T / "log").read_text())[1]
    for path in ["/api/state", "/api/videos", "/api/film/x/film.vav", "/api/film/x", "/api/draft", "/api/media?videos=song.wav", "/api/still?videos=song.wav"]:
        ok(f"{path} is shut without signing in", status(path) == 401)
    ok("sending a file is shut without signing in", status("/api/upload/" + "a" * 32 + "?name=x&at=0", "PUT") == 401)
    ok("another website cannot sign in", status("/api/login", "POST", Origin="https://bad.example", **{"Content-Type": "application/json"}) == 403)
    with sync_playwright() as w:
        b = w.chromium.launch(args=["--autoplay-policy=no-user-gesture-required"])
        c = b.new_context(viewport={"width": 1280, "height": 820}, accept_downloads=True)
        p = c.new_page()
        errors = []
        p.on("pageerror", lambda e: errors.append(str(e)))
        p.on("console", lambda m: errors.append(m.text) if m.type == "error" and "status of 4" not in m.text and "404" not in m.text else None)
        p.on("dialog", lambda d: d.accept())
        cdp = c.new_cdp_session(p)
        cdp.send("WebAuthn.enable")
        cdp.send("WebAuthn.addVirtualAuthenticator", {"options": {"protocol": "ctap2", "transport": "internal", "hasResidentKey": True, "hasUserVerification": True, "isUserVerified": True, "automaticPresenceSimulation": True}})

        p.goto(URL)
        shot(p, "0-setup")
        p.fill("#g-code input", "WRONG"), p.fill("#gate [name=password]", "a long password"), p.click("#gate button")
        p.wait_for_selector("#gate .bad:not([hidden])")
        ok("a wrong setup code is refused")
        p.fill("#g-code input", code), p.click("#gate button")
        p.wait_for_selector("#empty:not([hidden])")
        ok("the setup code and a password open the library")
        shot(p, "1-empty")

        p.click("nav [data-to=settings]"), p.fill("#newkey [name=name]", "My phone"), p.click("#newkey button")
        p.wait_for_selector("#account .item:has-text('My phone')")
        ok("a passkey is added")
        shot(p, "2-settings")
        p.click("#out"), p.fill("#gate [name=password]", "a long password"), p.click("#gate button")
        p.wait_for_selector("header:not([hidden])")
        ok("password and passkey sign in")

        # A password alone must not be enough now.
        r = urllib.request.urlopen(urllib.request.Request(URL + "/api/login", json.dumps({"password": "a long password"}).encode(), {"Content-Type": "application/json"}))
        ok("the password alone gives no way in", "set-cookie" not in r.headers and "ticket" in json.load(r))

        p.click("nav [data-to=film]"), p.set_input_files("#film .drop input[type=file]", T / "film.mkv")
        p.wait_for_selector("#film form:not([hidden])")
        ok("the title is found in the file", p.input_value("#film [name=title]") == "Test Film")
        until(p, "document.querySelector('#film .time').textContent.includes('processor')")
        ok("it says how long it will take: " + p.inner_text("#film .time"))
        until(p, "document.querySelector('#film .time').textContent.includes('should be about')", 90000)
        ok("and how big it will be: " + p.inner_text("#film .time"))
        shot(p, "3-film")
        ok("its two sound tracks are offered", "English" in p.inner_text("#film .tracks") and "Commentary" in p.inner_text("#film .tracks"))
        p.click("#film .tracks label:has-text('Commentary')")
        p.select_option("#film [name=effort]", "0"), p.click("#film button.hot")

        p.click("nav [data-to=music]")
        p.click("#music .drop[data-kinds=music] button:has-text('videos folder')")
        p.click("#folder .item"), p.click("#folder .hot")
        p.set_input_files("#music .drop[data-kinds=scene] input[type=file]", [T / "orange.png", T / "clip.webm", T / "teal.png"])
        p.wait_for_selector("#music form button.hot:enabled")
        shots = lambda: p.evaluate("[...document.querySelectorAll('.shot')].map(b => b.ariaLabel.split(', '))")
        ok(f"pictures and a clip share the song {shots()}", len(shots()) == 3 and p.inner_text("#left") == "They fill the whole song.")
        p.click(".shot:nth-child(1)"), p.fill("#chosen [name=seconds]", "3"), p.press("#chosen [name=seconds]", "Enter"), p.select_option("#chosen [name=zoom]", "in")
        ok("a picture can be shown for longer", shots()[0][2] == "3.0 seconds" and shots()[1][1] == "0:03")
        p.click(".shot:nth-child(2)", position={"x": 200, "y": 30}), p.click("#split")
        ok("a clip can be cut in two", len(shots()) == 4 and p.input_value("#chosen [name=start]") != "0")
        p.click("#remove"), p.click("#undo"), p.click("#undo")
        ok("and the cut can be undone", len(shots()) == 3)
        a = p.locator(".shot:nth-child(2) .right").bounding_box()
        p.mouse.move(a["x"] + 5, a["y"] + 40), p.mouse.down(), p.mouse.move(a["x"] - 300, a["y"] + 40, steps=5), p.mouse.up()
        ok(f"its edge can be dragged {shots()}", float(shots()[1][2].split()[0]) < 5)
        a = p.locator(".shot:nth-child(1)").bounding_box()
        p.mouse.move(a["x"] + 40, a["y"] + 40), p.mouse.down(), p.mouse.move(a["x"] + a["width"] + 250, a["y"] + 40, steps=8), p.mouse.up()
        ok("and it can be moved", [s[0] for s in shots()][:2] == ["clip", "orange"])
        marks = lambda: p.evaluate("[...document.querySelectorAll('.join')].map(b => b.title.slice(12))")
        ok("they fade into each other to begin with", marks() == ["Fade", "Fade"])
        p.select_option("#turns", "flip"), p.wait_for_timeout(2500)
        ok("one transition can be used for all of them, and is shown at once", marks() == ["Flip", "Flip"] and p.inner_text("#play") == "Play" and p.inner_text("#clock")[:4] > "0:01")
        p.click(".join >> nth=1"), p.select_option("#chosen [name=turn]", "zoomin"), p.fill("#chosen [name=turnLong]", "0.6"), p.press("#chosen [name=turnLong]", "Enter"), p.wait_for_timeout(2500)
        ok("or a different one for each", marks() == ["Flip", "Zoom in and out"] and p.input_value("#turns") == "mixed")
        lit = "(() => { const c = document.querySelector('#stage'), d = c.getContext('2d').getImageData(c.width / 2, c.height / 2, 1, 1).data; return [...d.slice(0, 3)] })()"
        p.click("#wave", position={"x": 5, "y": 30}), p.click("#play"), p.wait_for_timeout(2500)
        ok("it plays before it is made", p.evaluate("document.querySelector('#clock').textContent") > "0:01" and sum(p.evaluate(lit)) > 30)
        p.click("#play"), p.click("#make"), p.wait_for_timeout(300)
        ok(f"it can make a whole video by itself: {len(shots())} pieces", len(shots()) > 3)
        p.click("#undo")
        p.set_input_files("#addversion", T / "quiet.flac")
        p.wait_for_selector("#music form button.hot:enabled"), p.wait_for_timeout(1500)
        before, turned = shots(), marks()
        p.reload(), p.wait_for_selector("#music form button.hot:enabled")
        ok("closing the page loses nothing", shots() == before and marks() == turned and p.locator(".versions .item").count() == 1)
        ask = lambda q, how="fetch": p.evaluate(f"fetch('/api/media?{q}').then(r => r.status)")
        ok("the editor only reaches songs, pictures and clips in the library's folders", ask("videos=song.wav") == 200 and ask("videos=../film.mkv") == 400 and ask("path=/etc/passwd") == 400 and ask("path=" + str(T / "film.mkv")) == 400)
        ok("the song's artist is found", p.input_value("#music [name=artist]") == "Nobody")
        shot(p, "4-music")
        p.select_option("#music [name=height]", "720"), p.select_option("#music [name=sound]", "lossless")
        ok("it says what Lossless means for this song", "24-bit, 96 kHz" in p.inner_text(".heard"))
        p.click("#music form button.hot")
        p.wait_for_selector("#library:not([hidden])")
        p.wait_for_selector("#queue .item")
        shot(p, "5-queue")
        until(p, "document.querySelectorAll('.film').length == 2", timeout=240000)
        ok("a film and a music video are made", {f["kind"] for f in json.loads((T / "data/library.json").read_text())["films"].values()} == {"film", "music"})
        until(p, "[...document.querySelectorAll('.film img')].length == 2")
        shot(p, "6-library")
        ok("files for the editor stay, and others are cleared away", len(list((T / "data/incoming").iterdir())) == 4)
        p.click("nav [data-to=music]"), p.click("#fresh"), p.wait_for_timeout(1500)
        ok("starting a new one clears them too", not list((T / "data/incoming").iterdir()))
        p.click("nav [data-to=library]")

        p.click(".film:has-text('Test Film') .art")
        until(p, "document.querySelector('#watch aav-player').currentTime > 1.5", timeout=30000)
        ok("the film plays")
        p.evaluate("document.querySelector('#watch aav-player').subtitles(0)")
        p.wait_for_timeout(600)
        words = p.evaluate("document.querySelector('#watch aav-player').shadowRoot.textContent.includes('Hello from the subtitles')")
        ok("its subtitles are shown", words)
        two = p.evaluate("(async () => { const a = document.querySelector('#watch aav-player'); a.currentTime = 4; await a.soundTrack(1); await new Promise(r => setTimeout(r, 1500)); return [a.soundTracks.join(), a.currentTime, a.paused] })()")
        ok(f"its other sound track plays from the same place {two}", two[0] == "English,Commentary" and 4 < two[1] < 8 and not two[2])
        shot(p, "7-watch")
        p.click("#watch .close")

        p.click(".film:has-text('Test Film') button:has-text('Details')")
        p.fill("#about [name=title]", "New <b>Name</b>"), p.fill("#about [name=chapters]", "0:00 Start\n0:05 Later")
        shot(p, "8-details")
        p.set_input_files("#about .addsubs", T / "s.srt")
        until(p, "document.querySelectorAll('#about .subs .item').length == 2")
        p.fill("#about [name=title]", "New <b>Name</b>"), p.fill("#about [name=chapters]", "0:00 Start\n0:05 Later"), p.click("#about button.hot")
        p.wait_for_selector(".film:has-text('New <b>Name</b>')")
        ok("details, chapters and subtitles can be changed")
        with p.expect_download() as d:
            p.click(".film:has-text('New <b>') button:has-text('Download')")
        d.value.save_as(T / "saved.vav")
        info = subprocess.run([APP, "info", T / "saved.vav"], capture_output=True, text=True).stdout
        ok("a film downloads whole", "chapters: 2" in info and "subtitles: 2" in info)

        p.click(".film:has-text('Test Song') .art")
        until(p, "document.querySelector('#watch aav-player').currentTime > 1")
        p.evaluate("document.querySelector('#watch aav-player').currentTime = 6")
        until(p, "document.querySelector('#watch aav-player').currentTime > 6.8")
        p.click("#watch .close")
        ok("a music video with lossless sound plays and skips")
        song = next((T / "data/films").glob("Test Song*")).read_bytes()
        at, size = struct.unpack("<QQ", song[32:48])
        (T / "sound").write_bytes(song[at:at + size])
        same = lambda f: subprocess.run(["ffmpeg", "-v", "error", "-i", f, "-map", "0:a", "-c:a", "pcm_s32le", "-f", "md5", "-"], capture_output=True, text=True).stdout
        ok("every sample of the song is still there", same(T / "sound") == same(T / "videos/song.wav") != "")

        p.click("nav [data-to=player]")
        p.fill("#player [name=name]", "Bob's </script> & \"Films\""), p.select_option("#player [name=lang]", "fr")
        p.evaluate("e => { e.value = '#33aaff'; e.dispatchEvent(new Event('input', { bubbles: true })) }", p.query_selector("#player [name=accent]"))
        p.set_input_files("#player [name=logo]", T / "teal.png")
        p.wait_for_selector("#look .top img:not([hidden])")
        p.wait_for_timeout(1500)
        shot(p, "9-player")
        out = T / "players"
        out.mkdir()
        made = {}
        for kind in ["web", "python", "javascript", "android"]:
            with p.expect_download() as d:
                p.click(f"[data-kind={kind}]")
            made[kind] = out / d.value.suggested_filename
            d.value.save_as(made[kind])
        ok("four players are built: " + ", ".join(f.name for f in made.values()))

        def plays(page, what):
            until(page, "document.querySelector('aav-player').currentTime > 1", timeout=30000)
            ok(what)

        q = c.new_page()
        q.on("pageerror", lambda e: errors.append(str(e)))
        q.goto(made["web"].as_uri())
        ok("the web player has the name and language", q.title().startswith("Bob's") and "Ouvrir" in q.inner_text(".go"))
        q.set_input_files("input[type=file]", T / "saved.vav")
        until(q, "document.querySelector('aav-player').duration > 1")
        q.evaluate("document.querySelector('aav-player').play()")
        plays(q, "the web player plays, straight from a file")
        # HDR on an ordinary screen: brought down softly, and an ordinary film after it still works.
        for name in ["hdr", "saved"]:
            q.set_input_files("input[type=file]", T / f"{name}.vav")
            until(q, "document.querySelector('aav-player').duration > 1" + (" && document.querySelector('aav-player').duration < 4" if name == "hdr" else ""))
            q.evaluate("document.querySelector('aav-player').play()"), until(q, "document.querySelector('aav-player').currentTime > .8")
            seen = q.evaluate("(() => { const c = document.querySelector('aav-player').shadowRoot.querySelector('canvas'), o = document.createElement('canvas').getContext('2d'); o.drawImage(c, 0, 0, 300, 150); const d = o.getImageData(0, 0, 300, 150).data; let s = 0; for (const v of d) s += v; return s / d.length })()")
            ok(f"{name}.vav is seen in the player, brightness {seen:.0f}", 80 < seen < 230)
        q.set_viewport_size({"width": 1900, "height": 1000}), q.keyboard.press("f"), q.wait_for_timeout(800)
        box = q.evaluate("(() => { const c = document.querySelector('aav-player').shadowRoot.querySelector('canvas').getBoundingClientRect(); return [document.fullscreenElement !== null, c.width, c.height, innerWidth, innerHeight] })()")
        ok(f"full screen fills the screen {box}", box[0] and box[1:3] == box[3:5])
        q.keyboard.press("f"), q.wait_for_timeout(800)
        # A stuck key must not make full screen flash on and off.
        q.evaluate("() => { window.flips = 0; document.addEventListener('fullscreenchange', () => flips++) }")
        spot = q.evaluate("(() => { const r = document.querySelector('aav-player').ui.full.getBoundingClientRect(); return [r.x + r.width / 2, r.y + r.height / 2] })()")
        q.mouse.move(*spot), q.mouse.click(*spot), q.wait_for_timeout(800)
        for key in ["Enter", "f"]:
            for _ in range(20):
                q.keyboard.down(key), q.wait_for_timeout(33)
            q.keyboard.up(key), q.wait_for_timeout(800)
        ok("stuck keys do not make full screen flash", q.evaluate("flips") == 2)
        q.evaluate("document.querySelector('aav-player').play()"), q.keyboard.press(" "), q.wait_for_timeout(300)
        ok("Space pauses after the full screen button", q.evaluate("document.querySelector('aav-player').paused && flips == 2"))
        shot(q, "10-web")

        (out / "saved.vav").write_bytes((T / "saved.vav").read_bytes())
        py = subprocess.Popen([sys.executable, "-u", made["python"]], stdout=subprocess.PIPE, text=True, env={**os.environ, "BROWSER": "true"})
        url = re.search(r"http://\S+", py.stdout.readline())[0]
        q.goto(url)
        q.wait_for_selector("aav-player:not([hidden])")
        # Pressing play before the film is open must work too.
        q.evaluate("document.querySelector('aav-player').play()")
        plays(q, "the Python player plays the films beside it")
        try:
            urllib.request.urlopen(url.rsplit("/", 2)[0] + "/films")
            ok("the Python player only answers its own page", False)
        except urllib.error.HTTPError:
            ok("the Python player only answers its own page")
        q.reload(), q.wait_for_timeout(1500)
        ok("loading the page again does not close the Python player", py.poll() is None)
        q.goto("about:blank")
        try:
            py.wait(20)
        except subprocess.TimeoutExpired:
            ok("the Python player closes with its page", False)
        ok("the Python player closes with its page")
        if sys.platform.startswith("linux"):
            home = {**os.environ, "XDG_DATA_HOME": str(T / "share"), "XDG_CONFIG_HOME": str(T / "config"), "XDG_CURRENT_DESKTOP": "GNOME"}
            run = lambda *a: subprocess.run([str(x) for x in a], env=home, capture_output=True, text=True).stdout
            run(sys.executable, made["python"], "--install")
            entry = next((T / "share/applications").glob("*.desktop"))
            ok("a film is known as a film, not a binary file", "video/x-vav" in run("gio", "info", "-a", "standard::content-type", T / "saved.vav"))
            ok("a double click opens the player", entry.name in run("gio", "mime", "video/x-vav") and not run("desktop-file-validate", entry))
            run(sys.executable, made["python"], "--remove")
            ok("and it can be undone", not entry.exists())

        with zipfile.ZipFile(made["javascript"]) as z:
            ok("the JavaScript zip is whole", z.testzip() is None)
            z.extractall(T / "site")
        (T / "site/film.vav").write_bytes((T / "saved.vav").read_bytes())
        # Any website that can send part of a file will do. This one borrows the Python player's way of doing it.
        c.route("http://site.test/**", lambda r: serve(r))

        def serve(r):
            f = T / "site" / (r.request.url.split("/")[-1] or "index.html")
            if not f.is_file():
                return r.fulfill(status=404)
            d, m = f.read_bytes(), re.match(r"bytes=(\d+)-(\d*)", r.request.headers.get("range", ""))
            kind = {"html": "text/html", "js": "text/javascript"}.get(f.suffix[1:], "application/octet-stream")
            if not m:
                return r.fulfill(status=200, body=d, content_type=kind)
            a, z = int(m[1]), min(int(m[2] or len(d)), len(d) - 1)
            r.fulfill(status=206, body=d[a:z + 1], headers={"content-type": kind, "content-range": f"bytes {a}-{z}/{len(d)}"})

        q.goto("http://site.test/index.html")
        until(q, "document.querySelector('aav-player').duration > 1")
        q.evaluate("document.querySelector('aav-player').play()")
        plays(q, "the JavaScript player plays on a website")
        (T / "site/doc.html").write_text('<!doctype html><script src="aav-player.js"></script>\n<aav-player src="film.vav"></aav-player>')
        q.goto("http://site.test/doc.html")
        until(q, "document.querySelector('aav-player').duration > 1")
        ok("the player works written into a page, as the README shows it")
        with zipfile.ZipFile(made["android"]) as z:
            ok("the Android zip is whole", z.testzip() is None and any(n.endswith("Player.java") for n in z.namelist()))
        q.close()

        # A restart in the middle of a film starts that film again.
        p.click("nav [data-to=film]"), p.set_input_files("#film .drop input[type=file]", T / "film.mkv")
        p.wait_for_selector("#film form:not([hidden])"), p.select_option("#film [name=effort]", "2"), p.click("#film button.hot")
        p.wait_for_selector("#queue progress")
        server.terminate(), server.wait(10)
        start()
        ok("after a restart, everyone signs in again", status("/api/state") == 401)
        p.goto(URL), p.fill("#gate [name=password]", "a long password"), p.click("#gate button")
        p.wait_for_selector("header:not([hidden])")
        p.wait_for_selector("#queue progress")
        ok("a film that was being made carries on in the queue")
        until(p, "document.querySelector('#queue').textContent.includes('Making the film')")
        p.wait_for_timeout(1000)
        p.click("#queue button:has-text('Stop')")
        p.wait_for_selector("#queue", state="hidden", timeout=5000)
        ok("and it can be stopped", not list((T / "data/films").glob("*.part")))
        p.click(".film:has-text('New <b>') button:has-text('Details')"), p.click("#about .delete")
        until(p, "document.querySelectorAll('.film').length == 1")
        ok("a film can be deleted", len(list((T / "data/films").iterdir())) == 1)
        p.set_viewport_size({"width": 390, "height": 800})
        for s in ["library", "film", "music", "player", "settings"]:
            p.click(f"nav [data-to={s}]")
            ok(f"{s} fits a phone", p.evaluate("document.documentElement.scrollWidth <= innerWidth"))
        shot(p, "11-phone")
        ok("no errors on the page " + str(errors or ""), not errors)
        b.close()
finally:
    server.kill()
print("All good.")
