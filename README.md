# Vundu_AAV   [![Ask DeepWiki](https://deepwiki.com/badge.svg)](https://deepwiki.com/MindFarter/Vundu_AAV)

A new, open video format for everyone. Make films and music videos, keep them in your own library, and build your own player to watch them.

- **`.vav`** is the format: Vundu Audio Video.
- **Vundu_AAV** makes the films and keeps your library. It runs on your computer, or on a server online.
- **AAV Player** plays them in any modern web browser, and on Android phones. Build your own, with your name and colours.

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
- [Watch on Android](#watch-on-android)
- [Signing in](#signing-in)
- [Tested with whole films](#tested-with-whole-films)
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
| Picture size | 720p, 1080p, 2K (1440p) or 4K (2160p). **For phones, choose 720p**. **Chosen for you** keeps the original size, or picks one that suits the file size you typed. It never makes a small picture bigger |
| Quality | **Good** suits most films, and makes them about two thirds of the original size or less. **Best** keeps more. None of them makes a film bigger than the original. **Fit a file size** tries short pieces of the film first, to find the best quality that fits |
| Sound | 192, 256 or 320 kbps, or **Lossless**. **Chosen for you** is 128 kbps |
| Colour | Only for HDR videos. **Keep the HDR**, or change it to ordinary colour |
| Sound tracks | Only for videos with more than one, such as other languages. Tick the ones to keep. Each adds about 58 MB an hour at 128 kbps |
| Time spent | **Quick** is fastest. **Normal** makes files about a tenth smaller. **Thorough** and **Slowest** save a little more |

**HDR** films (HDR10 and HLG) keep all their colours and brightness, with 10 bits. On an ordinary screen the player brings them down softly. On an HDR screen it shows the full brightness, in browsers that can, such as Chrome. HDR10+ and Dolby Vision films play as plain HDR10 when they have it inside.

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

These are from version 0.0.5. Version 0.0.6 is about a quarter quicker with **Quick**, and two fifths quicker with **Normal**.

On an i7 about ten years old, with 8 threads, version 0.0.5 expected 4 hours 45 minutes for a film of 1 hour 36 minutes at 1080p, on **Normal**. Version 0.0.7 made a film of 1 hour 38 minutes in **1 hour 32 minutes**, at 720p with **Tiny file**.

More cores and newer processors make it much faster, because each core works on its own part of the film. Choosing 720p is the easiest way to save time.

## Make a music video

![The music video editor](docs/music.png)

A small editor for musicians. Your song is on top, and your pictures and video clips go along under it.

1. Open **Make a music video**, and add your song.
2. Drop in pictures and clips, as many as you like. They share the length of the song by themselves.
3. Press **Play** to see it at once, before anything is made.
4. Change what you like, then press **Make the music video**.

**In a hurry?** Press **Make it** beside **Make it for me**. It listens for the beat, and changes picture every 2, 4, 8 or 16 beats until the song ends. Clips carry on from where they were last seen. If you do not like it, press **Undo**.

| To do this | Do this |
| --- | --- |
| Change the order | Drag a picture or clip along the line |
| Make one longer or shorter | Drag its right edge, or type the seconds |
| Start a clip later | Drag its left edge, or type where to start |
| Cut one in two | Click the song where the cut should be, then **Cut here** |
| Take out the middle of a clip | Cut on both sides of it, then **Remove** the piece |
| Make a picture move | Choose **Slowly closer** or **Slowly away** |
| Choose how one turns into the next | Beside **Transitions**, choose one for all of them. To change only one, click the round mark where two meet |
| Fill the whole screen | Choose **Fill the screen**. The edges are cut off. Otherwise all of it is seen, over a soft copy of itself |
| Look closer at the line | **+** and **−** |

**Transitions** (new in v0.0.7): Fade, Fade through black, Flip, Zoom in and out, Zoom out and in, Slide, or None. Each takes 0.2 to 3 seconds, and never more than half of the picture or clip it leads to. The editor plays one as soon as you choose it. A clip shown to its very end holds its last picture while it goes away. For a clip that loops, choose **None** between its copies, and the join cannot be seen.

**Cut on the beat** makes edges stick to the beat while you drag. Turn it off to put them anywhere. If your pictures end before the song, they start again from the first one, so the screen is never empty.

Keys: space plays, S cuts, Delete removes, Ctrl+Z undoes. The arrows go from one to the next, and Shift with an arrow moves it.

**Nothing is lost.** The editor keeps your work on the server, also when you close the page. After you make the video it stays there, so you can change it and make it again. **Start a new one** clears it. Your own files are never changed, and the sound of clips is left out: only your song is heard.

Some clips cannot be played by every browser, such as `.mkv`. The editor then shows still pictures from them. The finished video is not affected.

**Other versions of the song.** Add an instrumental, a live take or another language, and people can change to it in the player.

**Choose the sound:**

| Sound | What it is | A 4-minute song takes about |
| --- | --- | --- |
| 192 kbps | Very good | 6 MB |
| 256 kbps | The usual choice | 8 MB |
| 320 kbps | As good as anyone can hear | 10 MB |
| **Lossless** | Every sample of your song, bit for bit, up to 24-bit and 192 kHz | 18 to 40 MB for CD quality, more for 24-bit |

The first three are [Opus](https://opus-codec.org), which can come out a little bigger or smaller than the number. Lossless is [FLAC](https://xiph.org/flac/). If your song is already an MP3 or Opus file, Lossless puts it in exactly as it is, at the same size.

Still pictures take very little room. In a test, a 42 MB WAV with an album cover at 1080p became an 18 MB music video, and the picture was less than 0.1 MB of it. When the sound was taken out again, every sample was the same. Clips and moving pictures take more.

**To put it on your own website:** make the video, [build a player](#build-a-player) with your name and colours, choose **JavaScript**, and put both on your site.

## Build a player

![Building a player](docs/build.png)

Choose a name, a logo, your colours, the language and which buttons to show. The player on the right changes as you go. Then download it:

| Kind | What you get | How to use it |
| --- | --- | --- |
| **Web page** | One HTML file | Open it on any computer and drop films in. It works without the internet |
| **Python 3** | One Python file | Put it beside your films and run `python3 My_Player.py`. It needs nothing else |
| **JavaScript** | A zip with the player and an example page | Put it on your own website |
| **Android** | A zip with a project | Open it in [Android Studio](https://developer.android.com/studio) and press **Run**. Or use [the ready-made app](#watch-on-android) |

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

Speed, sound tracks, subtitles, chapters and playing again are behind the cog. You can add a `.srt` or `.vtt` file there too.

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

Also there: `pause()`, `duration`, `paused`, `volume`, `muted`, `loop`, `videoWidth`, `videoHeight`, `details`, `cover`, `soundTracks`, `soundTrack(number)`, `subtitles(number)`, `addSubtitles(text, name)`, `next()`, `previous()`, `go(number)`, `fullscreen()`, `close()`, the `autoplay` attribute, and the `loadedmetadata`, `timeupdate`, `change` and `error` events. Your web server should allow *range requests*, as nearly all do.

## Watch on Android

The app is ready to install: **[AAV_Player_v0.0.4.apk](android/AAV_Player_v0.0.4.apk)**, for Android 8 or newer. It is 125 KB, asks for no permissions and never goes online.

1. Open the link on your phone and press the **download** button.
2. Tap the file. If Android asks, allow your browser to install apps.
3. Copy a `.vav` film to the phone.
4. Open **AAV Player**, tap **Open films** and choose it.

**Make phone films at 720p.** See [the test below](#tested-with-whole-films) for the difference it makes.

If the phone cannot keep up, the app leaves some pictures out. The sound always plays on.

## Tested with whole films

Real films, made and watched by the owner. The computer has an Intel i7-4790S from 2014 and 16 GB of memory. The phone is a Nokia C21, a basic phone from 2022 with a 1600x720 screen.

| Film | Original | Settings | `.vav` | Result |
| --- | --- | --- | --- | --- |
| 1 h 36 min | 3.98 GB | 1080p, to fit a size | **552 MB** | In a browser: in sync to the end |
| 1 h 38 min, nature | 2.77 GB | 1080p (1920x824), Tiny file | **489 MB** | In a browser: as good as the original. On the phone: jerky in fast scenes |
| The same film | 2.77 GB | 720p (1280x550), Tiny file | **328 MB** | On the phone: smooth, also in fast scenes, with clear colours and sound |

**So which size?**

| To watch on | Make it at | Why |
| --- | --- | --- |
| A computer, in the browser | 1080p | The screen can show it, and the processor can keep up |
| A phone, above all an older one | 720p | Less than half the work. A 720p screen cannot show more anyway, and the file is smaller |

Google Play Protect checked the app when it was installed, and found no problem. "As good as the original" is what the owner saw, not a measurement. For measurements, see [How good is it?](#how-good-is-it)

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
4. **Let a formula try.** Where something new appears, its colour often follows its brightness. The encoder also tries a small formula that draws the colour from the brightness, and keeps whichever way is smaller.
5. **Polish.** The encoder compares each finished picture with the original, and stores a tiny correction for smooth, busy and edge areas.
6. **More shades.** Colour has 10 bits inside, where most video has 8. This helps skies and dark scenes.

The first three ideas come from the animation format in [ESP_Media_Encoder](https://github.com/MindFarter/ESP_Media_Encoder), grown up for full-size films. The full details are in [docs/FORMAT.md](docs/FORMAT.md).

Many of these methods are well known from other video formats, such as H.265 and AV1. The format and all the code are our own. Sound is stored with [Opus](https://opus-codec.org) or [FLAC](https://xiph.org/flac/), which are open and already excellent.

## Command line

```
target/release/vundu-aav encode film.mp4                        # quality Good
target/release/vundu-aav encode film.mp4 small.vav --size 900M
target/release/vundu-aav encode film.mp4 --quality best --height 1080 --effort 0
target/release/vundu-aav encode film.mkv --tracks 1,3          # keep two of its sound tracks
target/release/vundu-aav encode film.mkv --no-hdr              # change HDR to ordinary colour
target/release/vundu-aav music song.wav cover.jpg second.jpg --sound lossless
target/release/vundu-aav info film.vav
target/release/vundu-aav decode film.vav - | ffmpeg -i - film.mp4   # pictures only
target/release/vundu-aav --help
```

## Limits

- Only AAV Player plays `.vav`. VLC and televisions do not know it.
- **Playing needs a quick processor too.** 720p is comfortable on most computers. 1080p needs a fairly quick one with four cores or more. 4K needs a fast one with about eight cores: one core of a slow 2.1 GHz server managed 76 pictures a second at 720p, 30 at 1080p, 15 at 2K and 6 at 4K, and most films need 24.
- Films made with 0.0.6 need a player from 0.0.6 or newer, so **build your players again**. Older films play in both.
- HDR has been checked with test films on an ordinary screen. It has not been seen on a real HDR screen yet.
- Sound is stereo. Lossless keeps surround. Up to 60 pictures a second.
- The editor has one line of pictures, and keeps one music video at a time. Finding the beat works best with drums. It can be wrong with quiet or free music.
- A sound track is fetched before it starts, so a long film with lossless sound is slow to open over the internet. Music videos are fine.
- Subtitles have to be text. Picture subtitles from discs are left out.
- One owner for each server. There are no accounts for other people yet.
- The Android app has been tried on one phone, a Nokia C21. If you try it on another, please say how it went.
- It has been tested in Chromium and Opera on Linux. Firefox, Safari, Windows and macOS have not been tried yet.
- Only two whole films have been made so far. See [Tested with whole films](#tested-with-whole-films).
- No patent search has been made. Video formats are a busy area for patents, so take advice before building a business on it.

## What comes next

- **Faster still**, in the encoder and in the player.
- **More formulas.** The first one is in: colour from brightness, which makes films up to 1% smaller. A second one, for zooms and turns, was built and tested for 0.0.6. It saved too little for the time it took, so it was left out. Next are tiny trained formulas that draw a whole block, the idea behind [Cool-chic](https://github.com/Orange-OpenSource/Cool-Chic). Each one has to earn its place.
- **Words on music videos**, such as the title and the lyrics.

Ideas, tests and code are all welcome.

## Floorplan

[![Floorplan of the project](docs/floorplan.png)](docs/floorplan.html)

| Part | Folder | What it does |
| --- | --- | --- |
| The format | `vav` | Makes and reads `.vav`. The encoder and every player share this code |
| The app | `app` | Makes films with FFmpeg's help, holds the music video editor, keeps the library, signs you in, and builds players |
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
| The picture is jerky, but the sound is fine | The film is too much work for this computer or phone. Make it again at 720p |
| "This film needs a newer AAV Player" | The film was made with 0.0.6 or newer. Build your player again |
| My clip shows as still pictures in the editor | This browser cannot play that kind of video. The finished video is not affected |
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
tests/android.py Player.zip out.apk KEY.jks  # an Android app from the project, without Android Studio
node tests/browser.mjs film.vav            # the browser decoder against the app, picture by picture
```

The decoder is safe Rust with no dependencies, so it should build for almost anything. [CLAUDE.md](CLAUDE.md) has the rules to keep when changing the code.

## Licence

MIT, (c) 2026 [MindFarter](https://github.com/MindFarter). See [LICENSE](LICENSE).
