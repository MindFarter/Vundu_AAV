# Vundu_AAV   [![Ask DeepWiki](https://deepwiki.com/badge.svg)](https://deepwiki.com/MindFarter/Vundu_AAV)

A new, open video format for everyone. Make films and music videos, keep them in your own library, and build your own player to watch them.

- **`.vav`** is the format: Vundu Audio Video.
- **Vundu_AAV** makes the films and keeps your library. It runs on your computer, or on a server online.
- **AAV Player** plays them in any modern web browser. Build your own, with your name and colours.

Everything here is free and open source, for any use. Please take it, build on it and help make it better.

![The library](docs/library.png)

The film in the pictures, and in `player/demo.vav`, is Big Buck Bunny, (c) 2008 Blender Foundation, [CC BY 3.0](https://creativecommons.org/licenses/by/3.0/). Shortened and re-encoded.

> [!NOTE]
> **This is an early version.** The format may still change, so keep your original videos.

## Contents

- [Start with Docker](#start-with-docker)
- [Put it online](#put-it-online)
- [Start without Docker](#start-without-docker)
- [Make a film](#make-a-film)
- [How long does it take?](#how-long-does-it-take)
- [Make a music video](#make-a-music-video)
- [Build a player](#build-a-player)
- [Watch a film](#watch-a-film)
- [Signing in](#signing-in)
- [How good is it?](#how-good-is-it)
- [How it works](#how-it-works)
- [Command line](#command-line)
- [Limits](#limits)
- [What comes next](#what-comes-next)
- [Floorplan](#floorplan)
- [Problems and fixes](#problems-and-fixes)
- [For developers](#for-developers)
- [Licence](#licence)

## Start with Docker

```
git clone https://github.com/MindFarter/Vundu_AAV.git
cd Vundu_AAV
docker compose up -d --build
docker compose logs vundu-aav
```

The first build takes a few minutes. The last command shows your **setup code**. Open `http://localhost:8570`, type the code, and choose a password.

To choose from videos and music you already have, say where they are. They are read, never changed:

```
VIDEOS=~/Videos docker compose up -d --build
```

| To do this | Run |
| --- | --- |
| Stop it | `docker compose down` |
| Update it | `git pull`, then `docker compose up -d --build` |
| Open it from other computers at home | Take `127.0.0.1:` out of `compose.yml`, then start it again |

Your library is kept in a Docker volume, so stopping and updating do not touch it. `docker compose down -v` **deletes** it.

## Put it online

You need a server with Docker, and a name that points at it, such as `films.example.com`. Ports 80 and 443 must be open.

```
SITE=films.example.com docker compose --profile online up -d --build
docker compose logs vundu-aav
```

The https certificate is made for you by [Caddy](https://caddyserver.com). Open `https://films.example.com`, type the setup code, choose a password, and then add a passkey in **Settings**.

Only you can sign in, and only you can see the library. To show a film to the world, put the film and a [player](#build-a-player) on your own website.

## Start without Docker

You need Rust 1.89 or newer, and FFmpeg. On Ubuntu, check what you already have:

```
cargo --version
ffmpeg -version
```

If FFmpeg is missing: `sudo apt install ffmpeg`. If Rust is missing or older, install it from [rustup.rs](https://rustup.rs). Then:

```
git clone https://github.com/MindFarter/Vundu_AAV.git
cd Vundu_AAV
cargo run --release
```

Your browser opens at `http://localhost:8570`. There is no password, because nothing else on your network can reach the page. Your library is the `Vundu_AAV` folder in your home folder. Press `Ctrl+C` in the terminal to stop it.

## Make a film

![Making a film](docs/film.png)

1. Open **Make a film**, and drop in a video of any kind. You can add many at once.
2. Check the title. It is found in the video when it is there, and so are subtitles, chapters and the year.
3. Choose the picture size and the quality, or a file size the film must fit.
4. Press **Make the film**.

| Setting | What it does |
| --- | --- |
| Picture size | 720p, 1080p, 2K (1440p) or 4K (2160p). **Chosen for you** keeps the original size, or picks one that suits the file size you typed. It never makes a small picture bigger |
| Quality | **Good** suits most films, and makes them about two thirds of the original size or less. **Best** keeps more. None of them makes a film bigger than the original. **Fit a file size** tries short pieces of the film first, to find the best quality that fits |
| Sound | 192, 256 or 320 kbps, or **Lossless**. **Chosen for you** is 128 kbps |
| Time spent | **Quick** is fastest. **Normal** makes files about a tenth smaller. **Thorough** and **Slowest** save a little more |

Films wait in a queue and are made one at a time. You can close the page: the server keeps working.

Press **Details** on a film to change its title, cover, chapters and subtitles. The film does not have to be made again.

## How long does it take?

**It depends on the speed of your processor.** The page tries a moment of your film, and tells you before you start. It then tries a few short pieces, and tells you about how big the film will be.

Making a film is hard work, and a whole film can take hours or even days. As a guide, a two-hour film with **Quick** and **Good**, on a slow server with two cores at 2.1 GHz:

| Size | Pictures a second | Two hours of film takes about |
| --- | --- | --- |
| 720p | 14 | 3 and a half hours |
| 1080p | 7 | 7 hours |
| 2K | 3 | 16 hours |
| 4K | 1.3 | a day and a half |

On an i7 about ten years old, with 8 threads, the page expected 4 hours 45 minutes for a film of 1 hour 36 minutes at 1080p, on **Normal**.

More cores and newer processors make it much faster, because each core works on its own part of the film. Choosing 720p is the easiest way to save time.

## Make a music video

![Making a music video](docs/music.png)

1. Open **Make a music video**, and add a song.
2. Add the album cover, or as many pictures as you like. They share the length of the song. To choose for yourself, type the seconds for a picture. The arrows change their order.
3. Choose the shape: wide for screens, square, or tall for phones.

A picture that does not fill the shape gets a soft copy of itself behind it.

**Choose the sound:**

| Sound | What it is | A 4-minute song takes about |
| --- | --- | --- |
| 192 kbps | Very good | 6 MB |
| 256 kbps | The usual choice | 8 MB |
| 320 kbps | As good as anyone can hear | 10 MB |
| **Lossless** | Every sample of your song, bit for bit, up to 24-bit and 192 kHz | 18 to 40 MB for CD quality, more for 24-bit |

The first three are [Opus](https://opus-codec.org), which can come out a little bigger or smaller than the number. Lossless is [FLAC](https://xiph.org/flac/). If your song is already an MP3 or Opus file, Lossless puts it in exactly as it is, at the same size.

The pictures take very little room. In a test, a 42 MB WAV with an album cover at 1080p became an 18 MB music video, and the picture was less than 0.1 MB of it. When the sound was taken out again, every sample was the same.

## Build a player

![Building a player](docs/build.png)

Choose a name, a logo, your colours, the language and which buttons to show. The player on the right changes as you go. Then download it:

| Kind | What you get | How to use it |
| --- | --- | --- |
| **Web page** | One HTML file | Open it on any computer and drop films in. It works without the internet |
| **Python 3** | One Python file | Put it beside your films and run `python3 My_Player.py`. It needs nothing else |
| **JavaScript** | A zip with the player and an example page | Put it on your own website |
| **Android** | A zip with a project | Open it in [Android Studio](https://developer.android.com/studio) and press **Run** |

**Open films with a double click (Linux).** Your computer does not know `.vav` yet, so it may call a film a "binary file". The film is fine. Build a **Python 3** player, then run this once, in the folder where you saved it:

```
python3 My_Player.py --install
```

From then on, `.vav` files show as films, and a double click plays them in your player. `python3 My_Player.py --remove` undoes it.

Then press **Download** on your films, and watch them wherever you want. The languages are English, Spanish, French, German, Italian and Portuguese.

## Watch a film

Press a film in your library, or open a player you built. There is also a ready one: open [`player/AAV_Player.html`](player/AAV_Player.html) and drop [`player/demo.vav`](player/demo.vav) on it.

![AAV Player](docs/player.png)

| Key | What it does |
| --- | --- |
| Space or K | Play or pause |
| Left and right | Back and forward 10 seconds |
| Up and down | Volume |
| N and P | Next and previous film |
| C | Subtitles on and off |
| M | Sound off and on |
| F, or double click | Full screen |

Speed, subtitles, chapters and playing again are behind the cog. You can add a `.srt` or `.vtt` file there too.

**On your own web page:**

```html
<script src="aav-player.js"></script>
<aav-player src="film.vav"></aav-player>
```

It works much like the `<video>` tag:

```js
const p = document.querySelector("aav-player");
p.play();
p.currentTime = 60;
p.playbackRate = 1.5;
p.open(["one.vav", "two.vav"]);   // one after another
p.config = { accent: "#33aaff", lang: "fr", show: { speed: false } };
p.addEventListener("ended", () => console.log("The end"));
```

Also there: `pause()`, `duration`, `paused`, `volume`, `muted`, `loop`, `videoWidth`, `videoHeight`, `details`, `cover`, `subtitles(number)`, `addSubtitles(text, name)`, `next()`, `previous()`, `go(number)`, `fullscreen()`, `close()`, the `autoplay` attribute, and the `loadedmetadata`, `timeupdate`, `change` and `error` events. Your web server should allow *range requests*, as nearly all do.

## Signing in

With Docker, or with `--public`, everyone who opens the page must sign in.

- **The setup code** is shown only in the terminal, so only the person who started the server can become its owner.
- **The password** needs at least 10 characters. It is stored as an Argon2 hash, never as it is.
- **A passkey** is your fingerprint, face, phone or USB key. Once you add one, you need the password **and** the passkey. Add two, in case you lose one.

Browsers only allow passkeys at `https://`, or at `http://localhost`. At a plain home network address, such as `http://192.168.1.20:8570`, only the password works, and it is not hidden from others on that network.

**Lost your password or passkey?** Your films are safe. Run these, and the log shows a new setup code:

```
docker compose exec vundu-aav vundu-aav reset-login
docker compose restart
docker compose logs vundu-aav
```

## How good is it?

How much data each format needs for the same measured quality at **1080p**, with H.264 as 100:

| Format | By VMAF | By PSNR |
| --- | --- | --- |
| H.264 (x264, slow) | 100 | 100 |
| H.265 (x265, slow) | 45 | 62 |
| **.vav 0.0.2** | **41** | **54** |
| AV1 (SVT-AV1, preset 6) | 31 | 45 |

So at 1080p a `.vav` film needs **less than half the data of H.264**, and about a tenth less than H.265. AV1 is still ahead: `.vav` needs about a third more than AV1. This is from two short clips of 65 pictures, a cartoon and an animated film, at four qualities, with **Normal**.

The same for smaller pictures, from version 0.0.1:

| Format | By VMAF | By PSNR |
| --- | --- | --- |
| H.264 (x264, slow) | 100 | 100 |
| H.265 (x265, slow) | 53 | 63 |
| **.vav 0.0.1** | **49** | **53** |
| AV1 (SVT-AV1, preset 6) | 38 | 43 |

The smaller pictures were four clips of 96 pictures each (a cartoon, a bird, an animated film and a street camera), 720x528 to 848x480. [VMAF](https://github.com/Netflix/vmaf) is Netflix's measure of how good a film looks to people. PSNR is a plain measure of how far the pixels are from the original. The other encoders used their usual settings, which aim for what looks good and not for the highest PSNR. A few short clips are a small test, and the encoder was tuned on some of them. Your films will differ.

**Measure your own:** `python3 tests/score.py film.mp4`. Please share what you find.

## How it works

1. **Big blocks that split.** The picture is cut into 64x64 blocks. Still sky stays one block. Faces and edges split down to 8x8.
2. **Keep it, move it, or send it.** Most of a picture is already in the one before. A block that did not change costs almost nothing. One that moved only stores where it came from.
3. **Guess, and store the surprises.** The encoder and the player make the same guesses. Only what they got wrong is stored, and the guesses learn as the film plays.
4. **Polish.** The encoder compares each finished picture with the original, and stores a tiny correction for smooth, busy and edge areas.
5. **More shades.** Colour has 10 bits inside, where most video has 8. This helps skies and dark scenes.

The first three ideas come from the animation format in [ESP_Media_Encoder](https://github.com/MindFarter/ESP_Media_Encoder), grown up for full-size films. The full details are in [docs/FORMAT.md](docs/FORMAT.md).

Many of these methods are well known from other video formats, such as H.265 and AV1. The format and all the code are our own. Sound is stored with [Opus](https://opus-codec.org) or [FLAC](https://xiph.org/flac/), which are open and already excellent.

## Command line

```
target/release/vundu-aav encode film.mp4                        # quality Good
target/release/vundu-aav encode film.mp4 small.vav --size 900M
target/release/vundu-aav encode film.mp4 --quality best --height 1080 --effort 0
target/release/vundu-aav music song.wav cover.jpg second.jpg --sound lossless
target/release/vundu-aav info film.vav
target/release/vundu-aav decode film.vav - | ffmpeg -i - film.mp4   # pictures only
target/release/vundu-aav --help
```

## Limits

- Only AAV Player plays `.vav`. VLC and televisions do not know it.
- **Playing needs a quick processor too.** 720p is comfortable on most computers. 1080p needs a fairly quick one with four cores or more. 4K needs a fast one with about eight cores: one core of a slow 2.1 GHz server managed 76 pictures a second at 720p, 30 at 1080p, 15 at 2K and 6 at 4K, and most films need 24.
- 10-bit videos are brought down to 8 bits, and HDR to ordinary colour.
- One sound track, in stereo. Lossless keeps surround. Up to 60 pictures a second.
- The sound is fetched before a film starts, so a long film with lossless sound is slow to open over the internet. Music videos are fine.
- Subtitles have to be text. Picture subtitles from discs are left out.
- One owner for each server. There are no accounts for other people yet.
- The Android project compiles, but has not been tried on a phone yet. If you try it, please say how it went.
- It has been tested in Chromium and Opera on Linux. Firefox, Safari, Windows and macOS have not been tried yet.
- Only one whole film has been made so far: 1 hour 36 minutes at 1080p. A 3.98 GB video became 552 MB, and it stayed in sync.
- No patent search has been made. Video formats are a busy area for patents, so take advice before building a business on it.

## What comes next

- **Faster**, in the encoder first.
- **Formula blocks.** Some researchers train a tiny formula to draw each picture ([Cool-chic](https://github.com/Orange-OpenSource/Cool-Chic) is one). The plan is to let formulas compete for each block: the encoder tries both ways, and the smaller one wins.
- More sound tracks and HDR.

Ideas, tests and code are all welcome.

## Floorplan

[![Floorplan of the project](docs/floorplan.png)](docs/floorplan.html)

| Part | Folder | What it does |
| --- | --- | --- |
| The format | `vav` | Makes and reads `.vav`. The encoder and every player share this code |
| The app | `app` | Makes films with FFmpeg's help, keeps the library, signs you in, and builds players |
| AAV Player | `player` | The decoder, built for browsers, with the controls around it |
| Tests | `tests`, `vav/src/encoder.rs` | Check that players show exactly what the encoder saw, use the whole app in a browser, and score it against other formats |

For the full map you can click through, download [docs/floorplan.html](docs/floorplan.html) and open it in a browser. It was made with the Floorplan plugin for Claude Code.

## Problems and fixes

| Problem | Fix |
| --- | --- |
| I cannot find the setup code | `docker compose logs vundu-aav`. It goes away once a password is set |
| "Your passkey only works at..." | Open the page at the address where you added the passkey |
| "The server stopped each time it made this film" | It ran out of memory. Choose a smaller picture size |
| "Vundu_AAV needs FFmpeg" | `sudo apt install ffmpeg` |
| "Port 8570 is busy" | It may already be open at `http://localhost:8570`. Or run `cargo run --release -- --port 8571` |
| The film looks softer than the original | The original was already packed small, and this one is smaller still. Choose **Best** |
| My computer calls the film a binary file | See [Build a player](#build-a-player): one command teaches it what `.vav` is |
| "The picture is rough" | The size was too small for the length. Choose a bigger one |
| It stops to load while playing | The film is too big for this computer. Make it again at 720p |
| "This film was not finished" | The encoder was stopped before the end. Make it again |
| Nothing plays from a file on a website | Check that the website sends the `.vav` file, and allows other sites if it is on a different one |

## For developers

```
cargo test
```

This checks that the player shows exactly what the encoder saw, and feeds the decoder thousands of damaged films.

```
python3 tests/app.py                       # the whole app, in a real browser
python3 tests/score.py film.mp4            # against H.264, H.265 and AV1
rustup target add wasm32-unknown-unknown   # once
player/build.sh                            # after changing the decoder or the player
node tests/browser.mjs film.vav            # the browser decoder against the app, picture by picture
```

The decoder is safe Rust with no dependencies, so it should build for almost anything. [CLAUDE.md](CLAUDE.md) has the rules to keep when changing the code.

## Licence

MIT, (c) 2026 [MindFarter](https://github.com/MindFarter). See [LICENSE](LICENSE).
