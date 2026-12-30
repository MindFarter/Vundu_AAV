# Vundu_AAV: notes for Claude Code

A new open video format (`.vav`), its encoder, and AAV Player for browsers. The owner is MindFarter. Words people see are plain and short, and pages are dark.

## Check your work

- `cargo test` checks that the player's pictures equal the encoder's, and that damaged films never crash the decoder. Tests run with overflow checks on.
- `player/build.sh` after any change in `vav/src` or `player/*.src.*`. It writes `aav-player.js`, `AAV_Player.html` and `template.html`, which are kept in Git so people need not build them. The app includes them, so build the app after it.
- `python3 tests/app.py` after any change to the page, the server, the player or the player builder. It uses the whole app in a real browser: signing in with a passkey, making films, playing them, and building and running each kind of player.
- `tests/android.py` makes an `.apk` from the Android zip with free tools. The owner's app is `dev.vundu.aavplayer`. Its key is never kept in this folder. `android/` holds the app as it was tested. Make a new one with a higher number after changing the player.
- `docker compose up -d --build` for the Docker image.
- `node tests/browser.mjs film.vav` compares the browser decoder with the app.
- `python3 tests/score.py video.mp4` for size and quality. `vav/examples/trial.rs` is quicker for tuning: raw 4:2:0 in, sizes and PSNR out.

## Rules

- The decoder uses whole numbers only. No floats in `block.rs`, `filter.rs`, `decoder.rs`, `entropy.rs` or the reading half of `syntax.rs`. (`entropy.rs` has a float table for costs, used only by the encoder.)
- In `syntax.rs`, writing and reading must ask the same questions in the same order. Change both together.
- Any change to what the decoder does with the same bytes breaks old films. That includes `learned.rs`, the tables and the filters. The owner has films, so old ones must go on playing: new things are only used where a picture's header says so (`formulas`), and `VERSION` in `file.rs` goes up. `vav/tests/old.vav` was made by 0.0.5 and is checked by `cargo test`.
- The decoder treats every file as damaged until proven otherwise. No `unsafe` outside `wasm.rs`. Limit anything read from a file before using it as a size or a place.
- The encoder makes blocks with the same functions as the decoder (`intra`, `inter`, `add_detail`). `Picker::attempt` must follow the same order as `decoder::make`.
- Every group can be decoded alone. The player uses this to share work between workers, and for skipping.
- Without `--public`, the page answers only this computer and needs no password. With it (Docker always), everything except `/`, the scripts, `/health` and signing in must stay inside the `signed_in` layer in `server.rs`.
- Every request is checked for `Host` or `Origin`, so other websites cannot use the server.
- The setup code is only ever printed in the terminal. A damaged `account.json` must stop the server, never look like a new one.
- People's files are reached only through `Library::find`. It keeps them inside the videos folder and the library.
- The page's security rules forbid inline scripts and `eval`. Words from people and films go in as text, never as HTML.
- What people type into the player builder ends up inside HTML, JavaScript, Python, Java and XML. `clean()` in `builder.rs` lets only known settings through, and each kind escapes the name its own way.
- `file.rs`: details are added after everything else and the header is changed last, so stopping half way leaves a good film.
- `panic = "abort"` must not come back in `Cargo.toml`: one bad file would stop the whole server.
- It never replaces a file that is already there. It writes to `.vav.part` and renames at the end.
- With a named quality, a film must never be bigger than its original (`ceiling()` in `film.rs`). Only an exact number, or a sound chosen by hand, may break that.
- Keys that repeat must be ignored in the player, except the arrows. A stuck Enter once flashed full screen on and off.
- Sound is the clock in the player, and never waits for pictures (only if none came for 8 seconds). On slow machines the workers leave out the deepest levels (`vav_top`, `leave_out`). Each level learns from its own pictures, so a level that is left out stays out until the next group. `#leave` decides from the bytes still to come, because a wild scene is four times the work of a calm one. `#share` gives the memory to the nearest groups first: shared out equally, a phone with many cores used only one.
- Android's web view skips ahead by itself when it sees a `Range` header. So the Android player puts the part it wants in the address (`ASK` in `builder.rs`, `answer` in `Player.java`). Change both together.
- A canvas can only be drawn on in one way. The player makes a new one when it changes between HDR and ordinary films.
- A new element may not change itself in its constructor, or `<aav-player>` in a page's HTML fails. That belongs in `connectedCallback`.
- The editor (`app/web/editor.js`) and `Reel` in `film.rs` must show the same thing: the same transitions (`layers` and `turning` in both), zooms and starting again. Change both together.
- `/api/media` and `/api/still` give out songs, pictures and clips only, never web pages or scripts, and only to this page.
- Files in `draft.json` are kept until the draft no longer names them.
- LosslessCut gave ideas for the editor. It is GPL, so no code from it may be used here.
- A new formula stays only if it measures smaller for the time it takes. `Motion` with zoom and turn was tried in 0.0.6: 1% on slow zooms, almost nothing elsewhere, and a fifth slower.
- Lossless must stay lossless: no filter, resampling or mixing down for songs. `tests/app.py` compares every sample.

## Not tested yet

- Firefox, Safari, Windows, macOS, iPhones, and Android phones other than the owner's.
- The Android project in Android Studio. The owner's app was made from the same project with `tests/android.py`.
- The online profile with Caddy. The Docker image itself has been built and used by the owner on Ubuntu.
- A real passkey. The test uses the browser's pretend one.
- Many whole films. The owner has made two: 1 h 36 min at 1080p, 3.98 GB down to 552 MB, and 1 h 38 min, 2.77 GB down to 489 MB at 1080p and 328 MB at 720p. Played in Opera and on a Nokia C21.
- 4K playing smoothly on a fast computer.
- HDR on a real HDR screen (`bright()` in the player, with WebGPU). Its picture was read back from the graphics card and is right. Real HDR10 and HLG films: only made-up ones were used.
- The editor with real songs and with clips from phones. Finding the beat was tested with drum patterns from 72 to 174 beats a minute. At 174 it follows every second beat.
- The learned list and the settings were tuned on a few short clips.
