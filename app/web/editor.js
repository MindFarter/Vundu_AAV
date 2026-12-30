"use strict";
/* The music video editor. A song, and pictures and clips one after another along it.
 * Nothing here changes anybody's files: it only makes a list of what to show and when. The server does the rest. */
(() => {
const box = $("#music"), form = $("form.last", box), stage = $("#stage"), pen = stage.getContext("2d"), lane = $("#lane"), line = $("#line"), wave = $("#wave"), chosen = $("#chosen");
/** Every file in use: { id, from, name, clip, long, url, ready, bad } */
let files = [];
/** What is shown, in order: { id, file, seconds, start, fill, zoom, turn, turnLong }. turn is the transition from the one before it. */
let shots = [];
let song = null, others = [], beats = [], peaks = null, auto = true, at = null, scale = 0, past = [], future = [], opened = false, loaded = false, next = 1;
const audio = new Audio();
audio.preload = "auto";

const fileOf = s => files.find(f => f.id === s.file);
const songLong = () => song?.ok ? song.is.seconds : 0;
const starts = () => { let t = 0; return shots.map(s => { const a = t; t += s.seconds; return a; }); };
const total = () => shots.reduce((t, s) => t + s.seconds, 0);
const link = (what, f, more = {}) => `/api/${what}?${new URLSearchParams({ ...f.from, ...more })}`;
const round = v => Math.round(v * 100) / 100;
const SHORTEST = .3;

/* ---- Changing the list ---- */

/** Remembers how things are, so the next change can be undone. */
function mark() { past.push(JSON.stringify([shots, auto])); if (past.length > 200) past.shift(); future = []; }
function back(from, to) {
  if (!from.length) return;
  to.push(JSON.stringify([shots, auto]));
  [shots, auto] = JSON.parse(from.pop());
  shots = shots.filter(fileOf);
  draw();
}
/** The longest a shot can be: a clip ends, a picture does not. */
const most = s => { const f = fileOf(s); return f?.clip ? Math.max(SHORTEST, f.long - s.start) : 36000; };
const nearBeat = (t, within) => { let best = t, d = within; for (const b of beats) if (Math.abs(b - t) < d) { d = Math.abs(b - t); best = b; } return best; };
const snapping = () => $("#snap").checked && beats.length > 0;

/** Clips keep their length, and the pictures share what is left of the song. */
function share() {
  const pics = shots.filter(s => !fileOf(s).clip), clips = shots.filter(s => fileOf(s).clip), long = songLong();
  if (!long || !shots.length) return;
  // In a short song the clips are shortened too, so that everything is seen.
  const all = clips.reduce((t, s) => t + (auto ? s.seconds = Math.min(most(s), 10) : s.seconds), 0), room = long - 2 * pics.length;
  const less = all > room && room > clips.length ? room / all : 1;
  if (less < 1) clips.forEach(s => { s.seconds *= less; });
  const each = Math.max(2, (long - all * less) / Math.max(1, pics.length));
  let t = 0;
  shots.forEach((s, i) => {
    if (!fileOf(s).clip) s.seconds = each;
    // Each change of picture moves to the nearest beat. The last one ends with the song.
    if (snapping() && i < shots.length - 1) { const e = nearBeat(t + s.seconds, each / 2); if (e - t >= SHORTEST) s.seconds = Math.min(most(s), e - t); }
    t += s.seconds;
  });
  const last = shots[shots.length - 1];
  if (!fileOf(last).clip) last.seconds = Math.max(SHORTEST, last.seconds + long - t);
  shots.forEach(s => { s.seconds = round(s.seconds); });
}
function changed() { if (auto) share(); draw(); }

/** Makes a whole video: every so many beats comes the next picture or clip, until the song ends. */
function make(every) {
  const long = songLong(), kinds = [], used = {};
  for (const s of shots) if (!kinds.some(k => k.file === s.file)) kinds.push(s);
  if (!kinds.length || !long) return;
  mark();
  const cuts = [0];
  if (beats.length > every) { for (let i = every; i < beats.length; i += every) if (long - beats[i] > 1) cuts.push(beats[i]); }
  else for (let t = every / 2; long - t > 1; t += every / 2) cuts.push(t); // no beat was found: half a second for each
  shots = cuts.map((t, i) => {
    const k = kinds[i % kinds.length], f = fileOf(k), want = (cuts[i + 1] ?? long) - t, s = { ...k, id: next++, seconds: round(want) };
    if (f.clip) {
      // A clip carries on from where it was last time, so nothing is seen twice until it has all been seen.
      let from = used[f.id] ?? k.start;
      if (from + want > f.long) from = Math.max(0, Math.min(k.start, f.long - want));
      s.start = round(from); used[f.id] = from + want;
      s.seconds = Math.min(s.seconds, round(f.long - s.start));
    } else if (kinds.length > 1) s.zoom = i % 2 ? "out" : "in";
    return s;
  });
  auto = false; at = null;
  draw();
  say(`Made with ${shots.length} pieces. Press play to see it. Undo brings the old one back.`);
}

function split() {
  const t = audio.currentTime || 0, from = starts(), i = from.findLastIndex(a => a <= t), s = shots[i];
  if (!s) return;
  const d = round(t - from[i]);
  if (d < SHORTEST || s.seconds - d < SHORTEST) return say("Move the line to where the cut should be, inside a picture or clip.");
  mark();
  const b = { ...s, id: next++, seconds: round(s.seconds - d), start: fileOf(s).clip ? round(s.start + d) : 0, turn: "" }; // it carries on, so nothing is seen of the cut
  s.seconds = d; shots.splice(i + 1, 0, b); at = b.id; auto = false;
  draw();
}
function remove() {
  const i = shots.findIndex(s => s.id === at); if (i < 0) return;
  mark(); shots.splice(i, 1); at = (shots[i] || shots[i - 1])?.id ?? null;
  tidyFiles(); changed();
}
function copy() { const i = shots.findIndex(s => s.id === at); if (i < 0) return; mark(); const b = { ...shots[i], id: next++ }; shots.splice(i + 1, 0, b); at = b.id; changed(); }
function move(by) { const i = shots.findIndex(s => s.id === at), j = i + by; if (i < 0 || !(j in shots)) return; mark(); shots.splice(j, 0, ...shots.splice(i, 1)); changed(); $(`[data-id="${at}"]`, lane)?.focus(); }
/** Files stay known for as long as undo might need them. Ones that never arrived are forgotten. */
function tidyFiles() { files = files.filter(f => !f.bad || shots.some(s => s.file === f.id)); }

/* ---- Adding ---- */

const CLIP = KINDS.video;
taken.scene = async list => {
  if (list.some(p => !KINDS.scene.test(p.name))) say("Some of those are not pictures or videos, so they were left out.");
  mark();
  await Promise.all(list.filter(p => KINDS.scene.test(p.name)).map(async p => {
    const f = { id: next++, name: tidy(p.name), clip: CLIP.test(p.name), long: 0, from: p.from, url: p.file ? URL.createObjectURL(p.file) : "", ready: false, sent: 0 };
    if (!f.url) f.url = link("media", f);
    const s = { id: next++, file: f.id, seconds: 4, start: 0, fill: false, zoom: "", turn: turns.value === "mixed" ? "fade" : turns.value, turnLong: long1() };
    files.push(f); shots.push(s); changed();
    try {
      if (p.file) f.from = await send(p.file, v => { f.sent = v; const b = $(`[data-id="${s.id}"] progress`, lane); if (b) b.value = v; }, () => !files.includes(f));
      if (f.clip) {
        const is = await api("/api/look", f.from);
        if (is.kind !== "video") throw new Error(f.name + " has no pictures in it.");
        f.long = is.seconds;
        // A long clip starts with its first part. The rest is there to pull out.
        s.seconds = round(Math.min(f.long, 10));
      }
      f.ready = true; changed();
    } catch (e) {
      f.bad = true; shots = shots.filter(x => x.file !== f.id); tidyFiles();
      if (e.message !== "Stopped.") say(e.message);
      changed();
    }
  }));
};
taken.music = ([p]) => { if (!p) return; song?.drop(); song = p; beats = []; peaks = null; take(p, $(".song", box), gotSong); };
taken.version = list => list.forEach(p => { others.push(p); take(p, $(".versions", box), p => { others = others.filter(o => !o.gone); if (p.ok && p.is.kind !== "music") { p.drop(); say("That file is not a song."); } ready(); keep(); });
  p.label = el("input", { value: p.label || (/instru|karaoke|backing/i.test(p.name) ? "Instrumental" : tidy(p.name)), ariaLabel: "Name of this version", maxLength: 60, style: "width:190px" });
  p.label.onchange = keep; $(".side", p.row).prepend(p.label); });

async function gotSong(p) {
  if (p.gone) { if (song === p) { song = null; audio.pause(); audio.removeAttribute("src"); beats = []; peaks = null; } return changed(); }
  if (!p.ok || p !== song) return ready();
  const f = form.elements, t = p.is.tags || {};
  if (!p.kept) { f.title.value = t.title || tidy(p.name); for (const k of ["artist", "album", "year"]) f[k].value = t[k] || ""; }
  p.kept = false;
  audio.src = p.file ? URL.createObjectURL(p.file) : link("media", p);
  scale = 0; tellSound(); changed();
  try { await hear(p); } catch { $("#beat").textContent = "This browser cannot draw this song, but the video will be fine."; }
  if (p === song) changed();
}

/* ---- Listening to the song: its shape and its beat ---- */

async function hear(p) {
  $("#beat").textContent = "Listening for the beat…";
  const hz = 11025, d = await new OfflineAudioContext(1, 1, hz).decodeAudioData(p.file ? await p.file.arrayBuffer() : await (await fetch(link("media", p))).arrayBuffer());
  if (p !== song) return;
  const x = d.getChannelData(0), n = 4000, w = new Float32Array(n);
  for (let i = 0; i < x.length; i++) { const k = i * n / x.length | 0, v = Math.abs(x[i]); if (v > w[k]) w[k] = v; }
  peaks = w; draw();
  await new Promise(r => setTimeout(r)); // lets the page show it first
  beats = findBeats(x, hz);
  const gaps = beats.slice(1).map((b, i) => b - beats[i]).sort((a, b) => a - b), bpm = gaps.length ? Math.round(60 / gaps[gaps.length >> 1]) : 0;
  $("#beat").textContent = beats.length ? `About ${bpm} beats a minute.` : "No steady beat was found, so cuts go wherever you put them.";
}
/** Where the beats are, in seconds. Finds the usual gap between sudden sounds, then follows them through the song. */
function findBeats(x, hz) {
  const hop = 128, n = Math.floor(x.length / hop), e = new Float32Array(n);
  let low = 0, was = 0, wasLow = 0;
  for (let i = 0; i < n; i++) {
    let a = 0, b = 0;
    for (let k = i * hop; k < (i + 1) * hop; k++) { low += (x[k] - low) * .09; a += x[k] * x[k]; b += low * low; } // drums live below about 150 Hz
    a = Math.log(1e-4 + a / hop); b = Math.log(1e-4 + b / hop);
    e[i] = i ? Math.max(0, a - was) + 1.5 * Math.max(0, b - wasLow) : 0;
    was = a; wasLow = b;
  }
  const fps = hz / hop, mean = e.reduce((a, b) => a + b, 0) / n;
  // Without sudden sounds there is no beat, only a hum.
  if (n < fps * 4 || Float32Array.from(e).sort()[Math.floor(n * .97)] < .25) return [];
  for (let i = 0; i < n; i++) e[i] -= mean;
  let best = 0, gap = 0, zero = 0;
  for (let i = 0; i < n; i++) zero += e[i] * e[i];
  for (let l = Math.floor(fps * 60 / 180); l <= fps * 60 / 60; l++) {
    let s = 0;
    for (let i = l; i < n; i++) s += e[i] * (e[i - l] + .5 * (e[i - 2 * l] || 0));
    // People tend to feel a beat near 120 a minute.
    s *= Math.exp(-.5 * (Math.log2(60 * fps / l / 120) / .6) ** 2);
    if (s > best) { best = s; gap = l; }
  }
  if (best < zero * .08) return [];
  const sum = new Float32Array(n), from = new Int32Array(n).fill(-1);
  const cost = Float32Array.from({ length: gap * 2 + 1 }, (_, d) => d ? -(Math.log(d / gap) ** 2) * mean * 60 : -1e9);
  for (let i = 0; i < n; i++) {
    let b = 0;
    for (let d = gap >> 1; d <= gap * 2 && d <= i; d++) { const v = sum[i - d] + cost[d]; if (v > b) { b = v; from[i] = i - d; } }
    sum[i] = e[i] + b;
  }
  let i = n - 1;
  for (let k = n - 1; k > n - gap * 2 && k > 0; k--) if (sum[k] > sum[i]) i = k;
  const out = [];
  for (; i >= 0; i = from[i]) out.push(i / fps);
  return out.reverse();
}

/* ---- The line: the song on top, and the pictures and clips under it ---- */

const wide = () => Math.max($("#scroll").clientWidth - 2, 200);
const perSecond = () => (scale || 1) * wide() / Math.max(songLong(), 1);
function draw() {
  $("#edit").hidden = !shots.length && !song;
  const long = Math.max(songLong(), 1), k = perSecond(), w = Math.max(wide(), Math.round(Math.max(long, scale ? 0 : long) * k));
  line.style.width = w + "px";
  drawWave(w, k, long);
  const from = starts();
  lane.replaceChildren(...shots.map((s, i) => {
    const f = fileOf(s), over = from[i] >= long - .01;
    const b = el("div", { className: "shot" + (s.id === at ? " on" : "") + (over ? " over" : ""), tabIndex: 0, title: f.name });
    b.setAttribute("role", "button"); b.setAttribute("aria-pressed", s.id === at);
    b.ariaLabel = `${f.name}, ${clock(from[i])}, ${s.seconds.toFixed(1)} seconds`;
    b.dataset.id = s.id;
    b.style.left = from[i] * k + "px"; b.style.width = Math.max(3, s.seconds * k - 2) + "px";
    const strip = el("div", { className: "strip" }), many = f.clip ? Math.min(12, Math.ceil(s.seconds * k / 104)) : 1;
    if (!f.clip) strip.style.backgroundImage = `url("${f.url}")`;
    else if (f.ready) for (let n = 0; n < many; n++) strip.append(el("img", { alt: "", loading: "lazy", draggable: false, src: link("still", f, { at: round(s.start + s.seconds * (n + .1) / many) }) }));
    b.append(strip, el("span", { textContent: `${f.clip ? "▶ " : ""}${f.name}` }), el("i", { className: "right" }));
    if (f.clip) b.append(el("i", { className: "left" }));
    if (!f.ready && !f.from) b.append(el("progress", { max: 1, value: f.sent, ariaLabel: "Sending" }));
    b.onpointerdown = e => hold(e, s, b);
    b.onfocus = () => { if (at !== s.id) { at = s.id; choose(); } };
    b.onkeydown = e => { const by = { ArrowLeft: -1, ArrowRight: 1 }[e.key]; if (!by) return; e.preventDefault(); if (e.shiftKey) move(by); else (by < 0 ? b.previousElementSibling : b.nextElementSibling)?.focus(); };
    return b;
  }), ...shots.slice(1).map((s, i) => join(s, from[i + 1] * k)).filter(b => b));
  tellTurns();
  const t = total(), n = $("#left");
  n.textContent = !shots.length ? "Add pictures or clips below, and they appear here." : !songLong() ? "Add the song to see how they fit." : t < long - .05 ? `They end at ${clock(t)}, and the song at ${clock(long)}. They will start again from the first one.` : t > long + .05 ? `The song ends at ${clock(long)}. What comes after it is not used.` : "They fill the whole song.";
  $("#fill").disabled = !shots.length || !songLong() || Math.abs(t - long) < .05;
  $("#undo").disabled = !past.length; $("#redo").disabled = !future.length;
  choose(); ready(); show(); keep();
}
/** The round mark where two meet. Left out where there is no room for it. */
function join(s, x) {
  const i = shots.indexOf(s);
  if (Math.min(s.seconds, shots[i - 1].seconds) * perSecond() < 34) return null;
  const b = el("button", { type: "button", className: "join" + (s.id === at ? " on" : ""), textContent: MARKS[s.turn], title: `Transition: ${NAMES[s.turn]}`, ariaLabel: `Transition before ${fileOf(s).name}: ${NAMES[s.turn]}` });
  b.style.left = x + "px"; b.dataset.join = s.id;
  b.onclick = () => { at = s.id; draw(); seek(Math.max(0, starts()[i] - .6)); $("[name=turn]", chosen).focus(); };
  return b;
}
/** Shows what all the transitions have in common. */
function tellTurns() {
  const t = new Set(shots.slice(1).map(s => s.turn)), n = new Set(shots.slice(1).map(s => s.turnLong));
  if (t.size) turns.value = t.size > 1 ? "mixed" : [...t][0];
  if (n.size === 1 && document.activeElement !== $("#turnlong")) $("#turnlong").value = [...n][0];
  $("#turnlong").disabled = turns.value === "";
}
function drawWave(w, k, long) {
  const c = wave, h = 62, dpr = Math.min(2, devicePixelRatio || 1), sharp = Math.min(16000, w * dpr), z = sharp / w;
  c.width = sharp; c.height = h * dpr; c.style.width = w + "px";
  const g = c.getContext("2d"); g.scale(z, dpr);
  const css = n => getComputedStyle(document.documentElement).getPropertyValue(n);
  if (beats.length && beats.length * 4 < w) { g.fillStyle = "#ffffff1c"; beats.forEach((b, i) => { if (i % 4 === 0 || beats.length * 9 < w) g.fillRect(b * k, 18, 1, h - 18); }); }
  if (peaks) { g.fillStyle = css("--hot"); g.globalAlpha = .75; const end = long * k; for (let x = 0; x < end; x += 2) { const v = peaks[Math.min(peaks.length - 1, x / end * peaks.length | 0)], y = Math.max(1, v * 38); g.fillRect(x, 40 - y / 2, 1.4, y); } g.globalAlpha = 1; }
  g.fillStyle = css("--faint"); g.font = "11px system-ui,sans-serif";
  const step = [1, 2, 5, 10, 15, 30, 60, 120, 300, 600].find(s => s * k > 62) || 1200;
  for (let t = 0; t <= long; t += step) { g.fillRect(t * k, 0, 1, 5); g.fillText(clock(t), t * k + 3, 11); }
}

/** Holding a picture or clip: its edges change its length, the rest of it moves it. */
function hold(e, s, b) {
  if (e.button) return;
  at = s.id; choose(); $$(".shot", lane).forEach(x => x.classList.toggle("on", x === b));
  const f = fileOf(s), edge = e.target.className, x0 = e.clientX, was = { ...s }, k = perSecond(), from = starts()[shots.indexOf(s)];
  let moved = false;
  b.setPointerCapture(e.pointerId);
  const drag = m => {
    const dx = m.clientX - x0;
    if (!moved) { if (Math.abs(dx) < 4) return; moved = true; mark(); b.classList.add("held"); }
    const d = dx / k;
    if (edge === "right") {
      let end = from + was.seconds + d;
      if (snapping()) end = nearBeat(end, 9 / k); else if (Math.abs(end - songLong()) < 9 / k) end = songLong();
      s.seconds = round(Math.max(SHORTEST, Math.min(most(s), end - from))); auto = false;
      follow(from + s.seconds - .05);
    } else if (edge === "left") {
      const by = Math.max(-was.start, Math.min(was.seconds - SHORTEST, d));
      s.start = round(was.start + by); s.seconds = round(was.seconds - by); auto = false;
      follow(from + .01);
    } else {
      const x = m.clientX - lane.getBoundingClientRect().left, now = starts(), i = shots.indexOf(s);
      // It swaps places once it is dragged past the middle of the one beside it.
      if (i > 0 && x < (now[i - 1] + shots[i - 1].seconds / 2) * k) shots.splice(i - 1, 0, ...shots.splice(i, 1));
      else if (i < shots.length - 1 && x > (now[i + 1] + shots[i + 1].seconds / 2) * k) shots.splice(i + 1, 0, ...shots.splice(i, 1));
    }
    place();
  };
  const done = () => { b.onpointermove = b.onpointerup = b.onpointercancel = null; if (moved) changed(); else { seek(Math.max(from, Math.min(from + s.seconds - .05, (e.clientX - lane.getBoundingClientRect().left) / k))); } };
  b.onpointermove = drag; b.onpointerup = b.onpointercancel = done;
}
/** Moves the blocks without making them again, which would let go of the one being held. */
function place() {
  const from = starts(), k = perSecond();
  shots.forEach((s, i) => { const b = $(`[data-id="${s.id}"]`, lane); if (b) { b.style.left = from[i] * k + "px"; b.style.width = Math.max(3, s.seconds * k - 2) + "px"; } const j = $(`[data-join="${s.id}"]`, lane); if (j) { j.style.left = from[i] * k + "px"; j.hidden = !i; } });
  chosenNumbers(); show();
}
function follow(t) { if (audio.paused && songLong()) audio.currentTime = Math.max(0, Math.min(t, songLong() - .05)); }

/* ---- The one that is chosen ---- */

function choose() {
  const s = shots.find(s => s.id === at), f = s && fileOf(s);
  $$(".shot", lane).forEach(b => { const on = +b.dataset.id === at; b.classList.toggle("on", on); b.setAttribute("aria-pressed", on); });
  chosen.hidden = !s;
  for (const b of ["#copy", "#remove"]) $(b).disabled = !s;
  if (!s) return;
  $("b", chosen).textContent = f.name; $("b", chosen).title = f.name;
  $(".start", chosen).hidden = !f.clip; $(".zoom", chosen).hidden = f.clip;
  $("[name=fill]", chosen).value = s.fill ? "yes" : ""; $("[name=zoom]", chosen).value = s.zoom;
  // The very first one simply starts. It has a transition only when they all start again.
  $(".turn", chosen).hidden = !turnsBefore(s); $(".turnlong", chosen).hidden = !turnsBefore(s) || !s.turn; $("[name=turn]", chosen).value = s.turn;
  $$(".join", lane).forEach(b => b.classList.toggle("on", +b.dataset.join === at));
  $("[name=seconds]", chosen).max = most(s);
  chosenNumbers();
}
function chosenNumbers() {
  const s = shots.find(s => s.id === at); if (!s) return;
  const set = (n, v) => { const i = $(`[name=${n}]`, chosen); if (document.activeElement !== i) i.value = v; };
  set("seconds", s.seconds); set("start", s.start); set("turnLong", s.turnLong);
  const f = fileOf(s); $(".long", chosen).textContent = f.clip ? `The clip is ${f.long.toFixed(1)} seconds long.` : "";
}
chosen.onchange = e => {
  const s = shots.find(s => s.id === at), n = e.target.name; if (!s) return;
  mark();
  if (n === "seconds") { s.seconds = round(Math.max(SHORTEST, Math.min(most(s), +e.target.value || SHORTEST))); auto = false; }
  if (n === "start") { const f = fileOf(s); s.start = round(Math.max(0, Math.min(f.long - SHORTEST, +e.target.value || 0))); s.seconds = Math.min(s.seconds, round(most(s))); }
  if (n === "fill") s.fill = e.target.value === "yes";
  if (n === "zoom") s.zoom = e.target.value;
  if (n === "turn") s.turn = e.target.value;
  if (n === "turnLong") s.turnLong = turnTime(e.target.value);
  e.target.blur(); draw();
  if (/^turn/.test(n)) watch(s);
};
$("#everyone").onclick = () => { const s = shots.find(s => s.id === at); if (!s) return; mark(); for (const o of shots) { o.fill = s.fill; if (!fileOf(o).clip && !fileOf(s).clip) o.zoom = s.zoom; } draw(); say("All of them are shown the same way now."); };

/* ---- Transitions ---- */

const turns = $("#turns"), NAMES = Object.fromEntries([...turns.options].map(o => [o.value, o.text])), MARKS = { "": "|", fade: "◐", black: "●", flip: "⇋", zoomin: "+", zoomout: "−", slide: "←" };
const turnTime = v => round(Math.max(.2, Math.min(3, +v || 1))), long1 = () => turnTime($("#turnlong").value);
const turnsBefore = s => shots[0] !== s || total() < songLong() - .05;
/** How long one takes to take over from the one before. Never more than half of it. `turning` in film.rs does the same. */
const turning = s => s.turn ? Math.min(s.turnLong, s.seconds / 2) : 0;
/** What is drawn on black, `k` of the way through: [new one?, width, height, moved sideways, how solid]. The same as `layers` in film.rs. */
function layers(turn, k) {
  const e = k * k * (3 - 2 * k), c = Math.abs(Math.cos(Math.PI * e)), b = k >= .5;
  return { fade: [[false, 1, 1, 0, 1], [true, 1, 1, 0, k]], black: [[b, 1, 1, 0, Math.abs(2 * k - 1)]], flip: [[b, c, .9 + .1 * c, 0, .35 + .65 * c]],
    zoomin: [[false, 1 + .8 * e, 1 + .8 * e, 0, 1], [true, 1.8 - .8 * e, 1.8 - .8 * e, 0, Math.max(0, Math.min(1, (k - .3) / .4))]],
    zoomout: [[b, c, c, 0, 1]], slide: [[false, 1, 1, -e, 1], [true, 1, 1, 1 - e, 1]] }[turn];
}
/** Plays a transition once, so it is seen as soon as it is chosen. */
let stopAt = 0;
function watch(s) {
  const t = starts()[shots.indexOf(s)] || total();
  if (!song?.ok || !audio.paused || t >= songLong()) return;
  seek(Math.max(0, t - .6)); play(); stopAt = t + turning(s) + .5;
}
turns.onchange = () => { mark(); for (const s of shots) { s.turn = turns.value; s.turnLong = long1(); } draw(); if (shots[1]) watch(shots.find(s => s.id === at && s !== shots[0]) || shots[1]); };
$("#turnlong").onchange = e => { e.target.value = long1(); mark(); for (const s of shots) s.turnLong = long1(); draw(); };

/* ---- Seeing it before it is made ---- */

const SHAPES = { wide: [960, 540], square: [540, 540], tall: [360, 640] }, seen = new Map();
/** What to draw for a file at a moment: a picture, a playing clip, or a still from a clip this browser cannot play. */
function look2(f, i, t, live) {
  if (!f.clip) {
    let m = seen.get(f.id);
    if (!m) { m = new Image(); m.onload = show; m.src = f.url; seen.set(f.id, m); }
    return m.complete && m.naturalWidth ? m : null;
  }
  if (f.dull) {
    if (!f.ready) return null;
    const key = f.id + "@" + Math.round(t * 2) / 2;
    let m = seen.get(key);
    if (!m) { m = new Image(); m.onload = show; m.src = link("still", f, { at: Math.round(t * 2) / 2 }); seen.set(key, m); }
    return m.complete && m.naturalWidth ? f.last = m : f.last;
  }
  // Two players for each clip, so one piece of it can turn into another.
  const key = f.id + "/" + i % 2;
  let v = seen.get(key);
  if (!v) {
    v = Object.assign(document.createElement("video"), { muted: true, playsInline: true, preload: "auto", src: f.url });
    v.onerror = () => { f.dull = true; show(); }; v.onseeked = v.onloadeddata = () => { if (audio.paused) show(); };
    seen.set(key, v);
  }
  if (v.readyState >= 1 && !v.seeking && Math.abs(v.currentTime - t) > (live ? .3 : .04)) v.currentTime = Math.min(t, (v.duration || t) - .03);
  // A clip that has ended must not be started again: that would show its beginning.
  if (live && v.paused && !v.ended && !(t > v.duration - .15)) v.play().catch(() => {}); else if (!live && !v.paused) v.pause();
  v.used = turn;
  return v.readyState >= 2 && v.videoWidth ? v : null;
}
let turn = 0;
const spare = [0, 1].map(() => document.createElement("canvas").getContext("2d"));
/** `more`: how long it stays in sight after its time, while the next one takes over. */
function put(pen, s, m, since, w, h, more) {
  const long = s.seconds + more;
  const mw = m.videoWidth || m.naturalWidth, mh = m.videoHeight || m.naturalHeight, big = Math.max(w / mw, h / mh), small = Math.min(w / mw, h / mh);
  const near = s.zoom ? 1 + .15 * (s.zoom === "in" ? Math.min(1, since / long) : 1 - Math.min(1, since / long)) : 1;
  const one = (k, b) => { const x = mw * k * near, y = mh * k * near; if (b) pen.filter = `blur(${w / 45}px) brightness(.8)`; pen.drawImage(m, (w - x) / 2, (h - y) / 2, x, y); pen.filter = "none"; };
  if (!s.fill && big / small > 1.01) { one(big * 1.05, true); one(small); } else one(big);
}
function show() {
  turn++;
  const [w, h] = SHAPES[form.elements.shape.value] || SHAPES.wide;
  if (stage.width !== w || stage.height !== h) { stage.width = w; stage.height = h; stage.style.aspectRatio = `${w}/${h}`; }
  const live = !audio.paused, now = audio.currentTime || 0, from = starts(), long = total();
  // After the last one they start again from the first.
  const n = shots.length, t = long > .5 ? now % long : 0, i = from.findLastIndex(a => a <= t + 1e-6), again = long > .5 ? Math.floor(now / long) : 0;
  pen.fillStyle = "#000"; pen.fillRect(0, 0, w, h);
  if (i >= 0) {
    // Counted along the whole song, so that one and the next always use different players.
    const g = again * n + i, s = shots[i], since = t - from[i], p = g > 0 && shots[(i + n - 1) % n], next = shots[(i + 1) % n], takes = p ? turning(s) : 0;
    const a = look2(fileOf(s), g, s.start + since, live);
    if (since < takes) {
      const f = fileOf(p), b = look2(f, g - 1, Math.min(p.start + p.seconds + since, f.clip ? f.long - .05 : 1e9), live);
      const both = [b && [p, b, p.seconds + since, takes], a && [s, a, since, turning(next)]].map((x, j) => {
        const c = spare[j];
        if (c.canvas.width !== w || c.canvas.height !== h) { c.canvas.width = w; c.canvas.height = h; }
        c.fillStyle = "#000"; c.fillRect(0, 0, w, h);
        if (x) put(c, x[0], x[1], x[2], w, h, x[3]);
        return x && c.canvas;
      });
      for (const [fresh, x, y, aside, solid] of layers(s.turn, since / takes)) {
        const m = both[+fresh]; if (!m) continue;
        pen.globalAlpha = solid; pen.drawImage(m, (w - w * x) / 2 + aside * w, (h - h * y) / 2, w * x, h * y);
      }
      pen.globalAlpha = 1;
    } else if (a) put(pen, s, a, since, w, h, turning(next));
    // Gets the next clip ready before it is needed.
    const f = fileOf(next);
    if (live && f.clip && !f.dull && from[i] + s.seconds - t < 2) { const v = seen.get(f.id + "/" + (g + 1) % 2); if (!v || v.used !== turn) look2(f, g + 1, next.start, false); }
  }
  for (const v of seen.values()) if (v.pause && v.used !== turn && !v.paused) v.pause();
  $("#head").style.left = now * perSecond() + "px";
  $("#clock").textContent = `${clock(Math.floor(now))} / ${clock(songLong())}`;
  $("#play").textContent = live ? "Pause" : "Play"; $("#play").disabled = !song?.ok;
}
(function run() { requestAnimationFrame(run); if (!audio.paused) { if (stopAt && audio.currentTime >= stopAt) audio.pause(); show(); const s = $("#scroll"), x = audio.currentTime * perSecond(); if (x > s.scrollLeft + s.clientWidth - 30 || x < s.scrollLeft) s.scrollLeft = x - 40; } })();
function seek(t) { if (!songLong()) return; audio.currentTime = Math.max(0, Math.min(t, songLong() - .02)); show(); }
function play() { stopAt = 0; if (!song?.ok) return; if (audio.paused) audio.play().catch(() => say("This browser cannot play this song, but the video will be fine.")); else audio.pause(); }
audio.onseeked = audio.onpause = audio.onplay = show;

/* ---- Buttons ---- */

$("#play").onclick = play; $("#split").onclick = split; $("#copy").onclick = copy; $("#remove").onclick = remove;
$("#undo").onclick = () => back(past, future); $("#redo").onclick = () => back(future, past);
$("#fill").onclick = () => {
  mark();
  // With only clips there is nothing to stretch, so they are simply repeated.
  if (shots.every(s => fileOf(s).clip)) { const all = shots.map(s => ({ ...s })); for (let n = 0; total() < songLong() - .05 && n < 2000; n++) { const s = { ...all[n % all.length], id: next++ }; s.seconds = round(Math.min(s.seconds, Math.max(SHORTEST, songLong() - total()))); shots.push(s); } }
  else share();
  auto = false; draw();
};
$("#make").onclick = () => make(+$("#every").value);
$("#snap").onchange = () => { if (auto && $("#snap").checked) changed(); };
const zoom = by => { const m = (scale || 1) * by; scale = m <= 1.05 ? 0 : Math.min(m, Math.max(1, songLong() * 120 / wide())); draw(); const s = $("#scroll"); s.scrollLeft = audio.currentTime * perSecond() - s.clientWidth / 2; };
$("#nearer").onclick = () => zoom(1.6); $("#further").onclick = () => zoom(1 / 1.6);
wave.onpointerdown = e => { wave.setPointerCapture(e.pointerId); const go = e => seek((e.clientX - wave.getBoundingClientRect().left) / perSecond()); go(e); wave.onpointermove = go; wave.onpointerup = wave.onpointercancel = () => { wave.onpointermove = null; }; };
document.addEventListener("keydown", e => {
  if (box.hidden || document.querySelector("dialog[open]") || /^(INPUT|SELECT|TEXTAREA)$/.test(e.target.tagName) && e.target.type !== "checkbox") return;
  const cmd = e.ctrlKey || e.metaKey, key = e.key.toLowerCase();
  const does = cmd ? { z: () => e.shiftKey ? back(future, past) : back(past, future), y: () => back(future, past) }[key]
    : { " ": e.target.tagName !== "BUTTON" && !e.repeat && play, s: !e.repeat && split, delete: remove, backspace: remove }[key];
  if (does) { e.preventDefault(); does(); }
});
addEventListener("resize", () => { if (!box.hidden) draw(); });
new MutationObserver(() => { if (box.hidden) audio.pause(); else draw(); }).observe(box, { attributes: true, attributeFilter: ["hidden"] });

/* ---- What the choice of sound means for this very song ---- */

function tellSound() {
  const s = song?.ok && song.is, t = s && s.tracks[0], v = value(form, "sound"), same = t && ["mp3", "opus"].includes(t.codec);
  $(".heard", form).textContent = !s ? "" : v !== "lossless" ? `About ${MB(v * 125 * s.seconds)} of sound.${t.whole ? "" : ` Your song is already an ${heard(t)}, so Lossless keeps it closest to how it is now.`}`
    : same ? `Your ${heard(t)} goes in exactly as it is, ${MB(s.bytes)}. Nothing is lost.` : t.whole ? `Every sample is kept: ${heard(t)}. The file will be several times bigger than at 320 kbps.` : "Nothing more is lost, but the file will be much bigger than your song. 320 kbps sounds the same.";
}
function ready() {
  $("[data-kinds=music]", box).hidden = !!song;
  const waiting = shots.some(s => !fileOf(s).ready) || others.some(o => !o.ok);
  $("button.hot", form).disabled = !song?.ok || !shots.length || waiting;
  $("#why").textContent = !song ? "Add a song first." : !shots.length ? "Add a picture or a clip." : waiting || !song.ok ? "Waiting for your files to arrive." : "";
}
form.onchange = () => { tellSound(); show(); keep(); };
form.onsubmit = e => { e.preventDefault(); doing($("button.hot", form), async () => {
  const d = { kind: "music" }; for (const k of ["title", "artist", "album", "year"]) d[k] = value(form, k);
  await keep(true);
  await api("/api/make", { from: song.from, pictures: shots.map(s => ({ from: fileOf(s).from, seconds: s.seconds, start: s.start, fill: s.fill, zoom: s.zoom, turn: s.turn, turn_long: s.turnLong })), again: true, shape: value(form, "shape"), height: +value(form, "height"), quality: value(form, "quality"), effort: 0, sound: value(form, "sound"), details: d, versions: others.map(o => ({ from: o.from, label: o.label.value.trim() })) });
  audio.pause(); await window.look(); go("library");
  say("It is being made. It also stays in the editor, so you can change it and make it again.");
}).then(ready); };

/* ---- Keeping it, so closing the page loses nothing ---- */

const FIELDS = ["title", "artist", "album", "year", "shape", "height", "quality", "sound"];
let saving, saved = "null";
/** Files are kept by where they are on the server, so only ones that have arrived. */
function keep(now) {
  clearTimeout(saving);
  if (!loaded) return;
  const go = async () => {
    const f = {}; for (const k of FIELDS) f[k] = form.elements[k].value;
    const d = shots.length || song ? { version: 1, song: song?.from ? { from: song.from, name: song.name } : null, files: files.filter(f => f.ready).map(({ id, from, name, clip, long }) => ({ id, from, name, clip, long })), shots: shots.filter(s => fileOf(s)?.ready), others: others.filter(o => o.ok).map(o => ({ from: o.from, name: o.name, label: o.label.value })), auto, form: f } : null, t = JSON.stringify(d);
    if (t !== saved) { await api("/api/draft", d ?? {}, "PUT"); saved = t; }
  };
  if (now === true) return go();
  saving = setTimeout(() => go().catch(() => {}), 900);
}
async function open() {
  if (opened) return;
  opened = true;
  let d;
  // Until what was kept is known, nothing may be saved over it.
  try { d = await api("/api/draft"); } catch { opened = false; return; }
  loaded = true;
  if (d?.version !== 1 || song || shots.length) return ready();
  for (const k of FIELDS) if (d.form?.[k] != null) form.elements[k].value = d.form[k];
  files = d.files.map(f => ({ ...f, url: link("media", f), ready: true, sent: 1 })); shots = d.shots.filter(s => files.some(f => f.id === s.file)).map(s => ({ turn: d.form?.fade === false ? "" : "fade", turnLong: 1, ...s })); auto = d.auto;
  next = Math.max(0, ...files.map(f => f.id), ...shots.map(s => s.id)) + 1;
  if (d.song) { song = { ...d.song, kept: true }; take(song, $(".song", box), gotSong); }
  if (d.others?.length) taken.version(d.others.map(o => ({ ...o })));
  draw();
}
$("#fresh").onclick = () => {
  if ((shots.length || song) && !confirm("Start a new music video? The one in the editor is forgotten. Videos you have already made stay in your library.")) return;
  audio.pause(); past = []; future = []; shots = []; files = []; seen.clear(); others.forEach(o => o.drop()); others = [];
  song?.drop(); song = null; at = null; auto = true; scale = 0; beats = []; peaks = null; form.reset(); turns.value = "fade"; $("#turnlong").value = 1; $("#beat").textContent = "";
  draw();
};
window.openEditor = open;
if (!box.hidden) open();
draw();
})();
