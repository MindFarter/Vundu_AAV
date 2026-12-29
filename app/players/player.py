#!/usr/bin/env python3
"""@NAME@: plays .vav films. Needs only Python 3 and a web browser.

    python3 @FILE@                     films beside this file, or drop some on the page
    python3 @FILE@ film.vav folder/    these films, and all films in these folders
    python3 @FILE@ --install           Linux: open .vav films with a double click
    python3 @FILE@ --remove            undo that

It closes itself when you close the page. Made with Vundu_AAV. Free and open source, MIT licence.
"""
import base64, http.server, json, os, pathlib, re, secrets, shutil, subprocess, sys, threading, time, urllib.parse, webbrowser


def films(places):
    for p in places:
        yield from sorted(p.rglob("*.vav"), key=lambda f: str(f).lower()) if p.is_dir() else [p]


class Handler(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def do_GET(self):
        path = urllib.parse.urlsplit(self.path).path
        # Only this computer's own page may ask, and only with the secret word in the address.
        if self.headers.get("Host") != f"127.0.0.1:{self.server.server_port}" or not path.startswith(f"/{WORD}/"):
            return self.reply(404)
        path = path[len(WORD) + 2:]
        if path == "":
            self.reply(200, PAGE, "text/html; charset=utf-8")
        elif path == "films":
            self.reply(200, json.dumps([{"src": f"film/{i}", "name": f.name} for i, f in enumerate(FILMS)]).encode(), "application/json")
        elif path == "alive":
            self.listen()
        elif re.fullmatch(r"film/\d{1,6}", path) and int(path[5:]) < len(FILMS):
            self.film(FILMS[int(path[5:])])
        else:
            self.reply(404)

    do_HEAD = do_GET

    def reply(self, code, body=b"", kind="text/plain", **more):
        self.send_response(code)
        self.send_header("Content-Type", kind)
        self.send_header("Content-Length", str(len(body)))
        for k, v in more.items():
            self.send_header(k.replace("_", "-"), v)
        self.end_headers()
        if self.command != "HEAD":
            self.wfile.write(body)

    def listen(self):
        """Lasts for as long as the page is open."""
        global pages, left
        self.close_connection = True
        self.send_response(200)
        self.end_headers()
        with lock:
            pages += 1
        try:
            while True:
                self.wfile.write(b".")
                time.sleep(2)
        except OSError:
            pass
        with lock:
            pages, left = pages - 1, time.monotonic()

    def film(self, f):
        """Sends the part of the film that the player asks for."""
        try:
            with open(f, "rb") as d:
                size = os.fstat(d.fileno()).st_size
                m = re.fullmatch(r"bytes=(\d+)-(\d*)", self.headers.get("Range", ""))
                a, b = (int(m[1]), min(int(m[2] or size), size - 1)) if m else (0, size - 1)
                if a > b:
                    return self.reply(416, Content_Range=f"bytes */{size}")
                self.send_response(206 if m else 200)
                self.send_header("Content-Type", "application/octet-stream")
                self.send_header("Accept-Ranges", "bytes")
                self.send_header("Content-Length", str(b - a + 1))
                if m:
                    self.send_header("Content-Range", f"bytes {a}-{b}/{size}")
                self.end_headers()
                d.seek(a)
                left = 0 if self.command == "HEAD" else b - a + 1
                while left and (piece := d.read(min(left, 1 << 18))):
                    self.wfile.write(piece)
                    left -= len(piece)
        except FileNotFoundError:
            self.reply(404)
        except (BrokenPipeError, ConnectionResetError):
            self.close_connection = True

    def log_message(self, *_):
        pass


PAGE = base64.b64decode("""
@PAGE@
""")

lock, pages, left = threading.Lock(), 0, None


def close_with_page():
    # A few seconds' grace, because loading the page again closes it for a moment.
    while not (left and not pages and time.monotonic() - left > 5):
        time.sleep(1)
    os._exit(0)


def install(remove=False):
    """Tells a Linux desktop what .vav films are, and that this player opens them."""
    if not sys.platform.startswith("linux"):
        sys.exit("This is only for Linux.")
    me = pathlib.Path(__file__).resolve()
    data = pathlib.Path(os.environ.get("XDG_DATA_HOME") or pathlib.Path.home() / ".local/share")
    app = me.stem + ".desktop"
    copy, kind, entry, icon = data / "vav-players" / me.name, data / "mime/packages/vav.xml", data / "applications" / app, data / "icons/hicolor/scalable/apps" / (me.stem + ".svg")
    if remove:
        for f in (copy, entry, icon):
            f.unlink(missing_ok=True)
        if not list((data / "vav-players").glob("*.py")):
            kind.unlink(missing_ok=True)
    else:
        for f in (copy, kind, entry, icon):
            f.parent.mkdir(parents=True, exist_ok=True)
        if copy != me:
            shutil.copyfile(me, copy)
        kind.write_text('''<?xml version="1.0" encoding="UTF-8"?>
<mime-info xmlns="http://www.freedesktop.org/standards/shared-mime-info">
  <mime-type type="video/x-vav">
    <comment>VAV film</comment>
    <generic-icon name="video-x-generic"/>
    <magic><match type="string" offset="0" value="VAV1"/></magic>
    <glob pattern="*.vav"/>
  </mime-type>
</mime-info>
''')
        icon.write_text('<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64"><rect width="64" height="64" rx="14" fill="@BACK@"/><path d="M24 16l24 16-24 16z" fill="@HOT@"/></svg>')
        where = str(copy).replace("%", "%%")
        entry.write_text(f'[Desktop Entry]\nType=Application\nName=@NAME@\nComment=Plays .vav films\nExec=python3 "{where}" %F\nIcon={me.stem}\nTerminal=false\nCategories=AudioVideo;Video;Player;\nMimeType=video/x-vav;\n')
    # Some desktops have only some of these. The files above are what matters.
    for c in (["update-mime-database", data / "mime"], ["update-desktop-database", data / "applications"], [] if remove else ["xdg-mime", "default", app, "video/x-vav"]):
        if c and shutil.which(c[0]):
            subprocess.run(c, check=False)
    print("Removed." if remove else "Done. Double click a .vav film to play it with @NAME@.")


if __name__ == "__main__":
    if sys.version_info < (3, 8):
        sys.exit("This needs Python 3.8 or newer.")
    if sys.argv[1:] in (["--install"], ["--remove"]):
        install(sys.argv[1] == "--remove")
        sys.exit()
    places = [pathlib.Path(p).expanduser() for p in sys.argv[1:]]
    for p in places:
        if not p.exists():
            sys.exit(f"{p} is not there.")
    FILMS = list(films(places or [pathlib.Path(__file__).resolve().parent]))
    WORD = secrets.token_urlsafe(12)
    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    server.daemon_threads = True
    url = f"http://127.0.0.1:{server.server_port}/{WORD}/"
    print(f"@NAME@ is open at {url}\nIt closes itself when you close the page.")
    threading.Thread(target=close_with_page, daemon=True).start()
    webbrowser.open(url)
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        print()
