# The .vav file

Version 2, as made by Vundu_AAV 0.0.6 and newer. Films of version 1, from 0.0.1 to 0.0.5, are the same without the parts marked *new in 2*, and players must go on playing them. **It may still change before 1.0**, so keep your original videos. All numbers are little-endian. The code that decides every detail is in `vav/src`, and a player must do the same whole-number sums or the picture slowly goes wrong.

`.vav` stands for Vundu Audio Video.

## Layout

| Part | What |
| --- | --- |
| Header | 64 bytes |
| Sound | An ordinary Ogg Opus, FLAC or MP3 file, or nothing. More sound tracks can follow it, one after another |
| Groups | The pictures, up to about five seconds to a group |
| Index | Where each group is |
| Details | The title, subtitles, chapters and cover, or nothing |

### Header

| Offset | Size | What |
| --- | --- | --- |
| 0 | 4 | `VAV1` |
| 4 | 1 | Version, 1 or 2. A player must refuse a higher number |
| 5 | 1 | Colours: 0 ordinary, 1 HDR with the PQ curve, 2 HDR with the HLG curve. *New in 2* |
| 6 | 2 | Header size, 64 |
| 8, 10 | 2, 2 | Width and height, 16 to 8192, both even |
| 12, 16 | 4, 4 | Pictures a second, as a fraction: top, then bottom |
| 20 | 4 | Number of pictures |
| 24 | 8 | Where the index starts |
| 32, 40 | 8, 8 | Where the sound starts, and its size. 0 and 0 for no sound |
| 48, 56 | 8, 4 | Where the details start, and their size. 0 and 0 for none. Added in 0.0.2: older players do not look here |
| 60 | 4 | CRC-32 of the 60 bytes before |

The first four bytes of the sound say what it is: `OggS` is Opus, `fLaC` is FLAC, and anything else is MP3. Version 0.0.2 and older only made Opus.

Colours are BT.709, limited range, 4:2:0. HDR films use BT.2020 (non-constant luminance), limited range, 4:2:0, and their 10 bits should be kept when they are shown.

### Index

`VIDX`, a 4-byte count, then 24 bytes for each group: first picture (4), number of pictures (4), place in the file (8), size (4) and CRC-32 (4). A CRC-32 of the whole index comes last.

### Details

`VDET`, a 4-byte size, that many bytes of JSON, a picture for the cover (JPEG, or nothing), and a CRC-32 of all of it. A player that finds this part damaged should play the film without it. Changing the details adds a new part at the end of the file and points the header at it.

```json
{
  "kind": "film", "title": "", "artist": "", "album": "", "year": "", "genre": "", "description": "", "language": "", "sound": "Lossless FLAC, 24-bit, 96 kHz", "colour": "HDR10",
  "sounds": [{ "label": "", "lang": "eng", "what": "Opus, 128 kbps", "at": 64, "size": 1234567 }],
  "chapters": [{ "at": 0, "title": "Beginning" }],
  "subtitles": [{ "lang": "en", "label": "English", "text": "WEBVTT or SRT text" }]
}
```

`sounds` is there when a film has more than one sound track. `at` and `size` say where each file is. The first is the one the header points to, so players that do not know `sounds` play that one.

`kind` is `film` or `music`. Everything is optional. The words can come from anywhere, so show them as plain text and never as HTML.

### Groups

Each picture is a 4-byte size and then its bytes, in the order they are decoded. That is not the order they are shown. Every group can be decoded without the others, so a player can start at any of them, and can work on several at once.

## A picture

| Size | What |
| --- | --- |
| 1 | Bit 0: first of a group. Bits 1 to 3: how many earlier pictures it uses, 0 to 4. Bits 4 to 6: its level. Bit 7: formulas may be used in it, *new in 2* |
| 1 | Quality, 0 to 63 |
| 2 | Its place in the group, in showing order |
| 1 | The slot to keep it in, 0 to 7, or 255 |
| 1 each | The slots of the pictures it uses |
| the rest | One run of answers, read as below |

An encoder may use pictures from before and after. This one stores every 16th picture first, then the one halfway between, then halfway again. The level says how deep that goes.

## Guess, and store the surprises

Everything after the header is yes-or-no answers. Each kind of question has a *chance*, which is how likely "yes" is. The better the guess, the less the answer costs. Well guessed answers cost almost nothing. After each answer the chance moves towards what happened, so the guesses get better as the film plays. The same idea is in the `.lva` animations of [ESP_Media_Encoder](https://github.com/MindFarter/ESP_Media_Encoder).

- Each chance is the average of two, one that learns quickly and one slowly. See `entropy.rs`.
- Chances start from a list learned from other films, in `learned.rs`. Each level has its own.
- The order of the questions is in `syntax.rs`, with writing and reading side by side.

## Blocks

The picture is cut into 64x64 blocks, left to right and top to bottom. Each can split into four 32x32 blocks, those into 16x16, and those into 8x8. Every block is made in one of these ways:

| Way | What is stored |
| --- | --- |
| Skip | Only which nearby movement to copy. Nothing else, so still parts are nearly free |
| Moved | A movement, in quarter pixels, from one earlier picture or the average of two. Then what the guess missed |
| From nearby pixels | One of 35 directions to continue the pixels above and to the left. Then what the guess missed |

**The colour formula** (*new in 2*). In a block made from nearby pixels, colour can be guessed another way: the average of the colour beside it, plus the brightness of each place less the average brightness of the block, times a small number. That number is stored for each of the two colours, in eighths, from -31 to 31. See `tinted` in `block.rs`.

What the guess missed is stored as patterns (a whole-number DCT of 4 to 32 pixels), rounded to steps. The step size doubles for every 7 added to the quality number. Each 64x64 block can move its quality number up or down.

## Finishing

1. **Smoothing.** The joins between blocks are smoothed, more where the picture is coarse.
2. **Polish.** The encoder compares its picture with the original and works out a small correction for each of 15 kinds of area: five amounts of detail, times three directions. Each 64x64 block can turn it off.

Pixels have 10 bits inside. When they are shown with 8, a fine fixed pattern hides the steps, which helps skies and dark scenes.
