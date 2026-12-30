# Changelog

## v0.0.8 (2026-12-30)

- **A ready-made Android app**, [`android/AAV_Player_v0.0.4.apk`](android/AAV_Player_v0.0.4.apk). It has been tested on a real phone.
- **The sound no longer cuts in and out on phones and slow computers.** The player used to stop the sound to wait for pictures. Now the sound always plays on, and pictures are left out until it keeps up. Films need no change, only the player.
- **Fewer frozen pictures in wild scenes on phones.** The player looks ahead at how much work each scene is, and shares it better between the processor's cores.
- **Films play with less work**, about a fifth to a third less, with exactly the same pictures.
- Skipping around in a film is quicker on slow computers.
- The size shown before you start now says roughly how much lossless sound adds, and that 720p is best for phones.
- **Fixed:** the Android player would have read films from the wrong place, because Android skips ahead by itself. Build your Android player again to get this.
- The Android player pauses when you leave it, knows the names of the films you choose, and has a proper icon.
- On phones, the middle of the empty player is a button that opens films.
- `tests/android.py` turns the Android project into an app with free tools only, without Android Studio.

## v0.0.7 (2026-12-30)

- **Transitions** between pictures and clips in a music video: Fade, Fade through black, Flip, Zoom in and out, Zoom out and in, and Slide. One for all of them, or a different one for each, from 0.2 to 3 seconds. They take the place of the tick for fading.
- The editor plays a transition as soon as you choose it.
- **Fixed:** in the editor, a clip shown to its very end could jump in the middle of a fade.
- Films and players from v0.0.6 are not affected. There is no need to build your players again.

## v0.0.6 (2026-12-30)

- **A music video editor.** Put pictures and video clips along your song, drag them into order, cut them, make them longer or shorter, and see it play before it is made. Pictures can move slowly closer or away.
- **Make it for me.** It finds the beat of your song and cuts a whole music video to it.
- The editor keeps your work when you close the page.
- **More sound tracks.** Keep other languages in a film, or add an instrumental to a music video. People choose in the player, behind the cog.
- **HDR.** HDR10 and HLG films keep their colours. The player brings them down softly for ordinary screens. 10-bit videos now keep their 10 bits while a film is made.
- **Faster.** Making a film is about a quarter quicker with Quick, and two fifths quicker with Normal, at the same size and quality.
- **The first formula blocks.** Colour can be drawn from brightness, and is used wherever that is smaller. Films are up to 1% smaller.
- **Fixed:** a player written straight into a web page, as the README shows, did not start in Chrome and Opera.
- **Build your players again.** Films from this version need the new player. Your older films play in the new one as before.

## v0.0.5 (2026-12-29)

- **Full screen no longer flashes on and off.** A held or sticking key could press the full screen button many times a second. It now counts once. Build your players again to get this.
- Space pauses the film again after you click a button. Before, it could press that button a second time.
- **The page says about how big the film will be**, by trying short pieces of it. Before, it only showed an upper limit, which was often far too high.

## v0.0.4 (2026-12-29)

- **A film is no longer bigger than the original.** Best, Good, Small and Tiny aimed too high, so a video that was already packed small could come out several times bigger. They now look at how much the original used, and stay under it. The page shows the most the film can be before you start.
- **Full screen** now fills the whole screen with the film. If you built a player before, build it again to get this.
- **Double click a `.vav` film** to play it, on Linux. Build a Python player and run it with `--install`. Your computer then knows `.vav` as a film, instead of calling it a binary file.
- The Python player closes itself when you close its page.
- Sound is never given more than the original had, unless you choose it.
- On the command line, a number for `--quality` still means exactly that quality, whatever size it needs.

## v0.0.3 (2026-12-29)

- **Lossless sound**, for music videos and films. Every sample is kept, up to 24-bit and 192 kHz. An MP3 or Opus song goes in exactly as it is.
- **Choose the sound:** 192, 256 or 320 kbps, or Lossless. Music videos now start at 256, up from 192. On the command line: `--sound 320` or `--sound lossless`.
- **Picture quality** can be chosen for music videos too.
- A music video with one picture is made about nine times faster, and its picture takes almost no room.
- Music videos with several pictures store fewer whole pictures, so they are smaller.
- **Details** says what kind of sound a film has.
- Players you built with v0.0.2 should play lossless sound too, but building yours again is safer.

## v0.0.2 (2026-12-28)

Films made with v0.0.1 still play.

- **Docker.** Run Vundu_AAV at home or on a server online, with https made for you.
- **Library.** Films are kept in one place, with covers. Many can wait in a queue, and a restart loses nothing.
- **Sign in** with a password and a passkey, whenever other computers can reach the page.
- **Music videos.** A song with its album cover, or as many pictures as you like, with fades. Wide, square or tall.
- **Build a player** with your own name, logo, colours, language and buttons. It comes as a web page, a Python 3 file, JavaScript, or an Android Studio project.
- **AAV Player** has 10 seconds back and forward, subtitles, chapters, speed, a list of films, titles, covers, and six languages.
- **Details inside the film:** title, artist, album, year, description, chapters, subtitles and cover. They come from your video when it has them, and you can change them later without making the film again.
- **720p, 1080p, 2K and 4K.** Smaller sizes are no longer offered on the page.
- **It says how long a film will take**, by trying a moment of it on your processor.
- HDR films are turned into ordinary colour properly, when FFmpeg can.
- The encoder is faster, with a new Quick setting. On the command line, `--effort` is now 0 to 3: the old 0, 1 and 2 are 1, 2 and 3.
- Films made on the page are now kept in the library (`Vundu_AAV` in your home folder), not beside the original.

## v0.0.1 (2026-12-28)

The first version.

- The `.vav` format: 64x64 blocks that split down to 8x8, movement in quarter pixels from up to two pictures, guesses that learn, and a polish worked out for each picture. 10-bit colour inside.
- An encoder with its own page. Choose a quality, or the size the film must fit. When you choose a size, it also picks the best picture size.
- Sound, stored as Opus.
- AAV Player for web browsers: one HTML file that works without the internet, and one JavaScript file for your own pages.
- A command line: `encode`, `decode` and `info`.
- `tests/score.py` compares a film with H.264, H.265 and AV1 at the same size.
