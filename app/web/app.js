"use strict";
const $ = (q, e = document) => e.querySelector(q), $$ = (q, e = document) => [...e.querySelectorAll(q)];
/** Makes an element. Words always go in as text, never as HTML. */
const el = (tag, props = {}, ...kids) => { const e = Object.assign(document.createElement(tag), props); e.append(...kids.filter(k => k != null && k !== "")); return e; };
const MB = b => b >= 1e9 ? (b / 1e9).toFixed(2) + " GB" : b >= 1e7 ? Math.round(b / 1e6) + " MB" : (b / 1e6).toFixed(1) + " MB";
const clock = s => { s = Math.round(s); const h = Math.floor(s / 3600), m = Math.floor(s / 60) % 60, x = String(s % 60).padStart(2, "0"); return h ? `${h}:${String(m).padStart(2, "0")}:${x}` : `${m}:${x}`; };
const long = s => s < 50 ? "less than a minute" : s < 3600 ? `about ${Math.max(1, Math.round(s / 60))} min` : s < 172800 ? `about ${Math.floor(s / 3600)} h ${Math.round(s % 3600 / 60)} min` : `about ${Math.round(s / 86400)} days`;
const tidy = n => n.replace(/^.*[\\/]/, "").replace(/\.\w{2,4}$/, "").replace(/[._]+/g, " ").trim();
let me = {}, state = { films: [], jobs: [] };

let hush;
function say(t) { const s = $("#say"); s.textContent = t; s.hidden = false; clearTimeout(hush); hush = setTimeout(() => { s.hidden = true; }, 6000); }

async function api(path, body, method = body === undefined ? "GET" : "POST") {
  let r;
  try { r = await fetch(path, body === undefined ? { method } : { method, headers: { "content-type": "application/json" }, body: JSON.stringify(body) }); }
  catch { throw new Error("The server cannot be reached. Is it still running?"); }
  if (r.ok) return r.headers.get("content-type")?.includes("json") ? r.json() : r;
  if (r.status === 401) start();
  throw new Error((await r.json().catch(() => ({}))).error || "The server could not do that.");
}
/** Runs something from a button: no double presses, and problems are told to the person. */
async function doing(button, f) {
  if (button) button.disabled = true;
  try { return await f(); } catch (e) { say(e.message); } finally { if (button) button.disabled = false; }
}

/* ---- Moving about ---- */
function go(to) {
  if (!["library", "film", "music", "player", "settings"].includes(to)) to = "library";
  $$("main > section").forEach(s => { s.hidden = s.id !== to; });
  $$("nav button").forEach(b => { if (b.dataset.to === to) b.setAttribute("aria-current", "page"); else b.removeAttribute("aria-current"); });
  if (location.hash.slice(1) !== to) history.pushState(null, "", "#" + to);
  if (to === "player") preview(); else $("#look aav-player").pause();
  scrollTo(0, 0);
}
document.addEventListener("click", e => { const b = e.target.closest("[data-to]"); if (b) go(b.dataset.to); });
addEventListener("popstate", () => me.in && go(location.hash.slice(1)));
$$("dialog .close").forEach(b => { b.onclick = () => b.closest("dialog").close(); });

/* ---- Signing in ---- */
async function start() {
  try { me = await api("/api/session"); } catch (e) { say(e.message); setTimeout(start, 3000); return; }
  $("header").hidden = $("main").hidden = !me.in; $("#gate").hidden = me.in;
  if (!me.in) {
    const g = $("#gate"), f = $("form", g);
    $("h2", g).textContent = me.setup ? "Welcome to Vundu_AAV" : "Sign in";
    $("p", g).textContent = me.setup ? "Type the setup code from the terminal, and choose a password of at least 10 characters." : "";
    $("#g-code").hidden = !me.setup; f.code.required = me.setup;
    f.password.autocomplete = me.setup ? "new-password" : "current-password"; f.password.minLength = me.setup ? 10 : 0;
    $("button", f).textContent = me.setup ? "Start" : "Sign in";
    (me.setup ? f.code : f.password).focus();
    return;
  }
  $$(".cpu").forEach(p => { p.textContent = `How long it takes depends on the speed of the processor. This one has ${me.cores} core${me.cores > 1 ? "s" : ""}. A whole film can take hours, and longer in 2K and 4K. You can close this page: it keeps working.`; });
  $("#alone").hidden = !me.local; $("#account").hidden = me.local;
  $("#version").textContent = `Vundu_AAV ${me.version}. Free and open source.`;
  $("#newkey").hidden = !window.PublicKeyCredential; $("#nokeys").hidden = !!window.PublicKeyCredential;
  $("#account .list").replaceChildren(...me.keys.map(k => el("div", { className: "item" }, el("span"), el("span", { className: "name", textContent: k.name }), el("button", { className: "quiet", textContent: "Remove", onclick: e => removeKey(e.target, k) }))));
  $$(".drop").forEach(d => { if (!$("div", d)) chooser(d); });
  go(location.hash.slice(1) || "library"); watchState();
}

const bytes = s => Uint8Array.from(atob(s.replace(/-/g, "+").replace(/_/g, "/")), c => c.charCodeAt(0));
const b64 = b => b && btoa(String.fromCharCode(...new Uint8Array(b))).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
async function ask(kind, q) {
  const k = { ...q.publicKey, challenge: bytes(q.publicKey.challenge) };
  if (k.user) k.user = { ...k.user, id: bytes(k.user.id) };
  for (const l of ["allowCredentials", "excludeCredentials"]) if (k[l]) k[l] = k[l].map(c => ({ ...c, id: bytes(c.id) }));
  let c;
  try { c = await navigator.credentials[kind]({ publicKey: k }); } catch (e) { throw new Error(e.name === "InvalidStateError" ? "That passkey is already here." : "The passkey was not used. Try again."); }
  const r = c.response;
  return { id: c.id, rawId: b64(c.rawId), type: c.type, extensions: {}, response: kind === "create" ? { attestationObject: b64(r.attestationObject), clientDataJSON: b64(r.clientDataJSON), transports: r.getTransports?.() } : { authenticatorData: b64(r.authenticatorData), clientDataJSON: b64(r.clientDataJSON), signature: b64(r.signature), userHandle: b64(r.userHandle) } };
}
$("#gate form").onsubmit = async e => {
  e.preventDefault(); const f = e.target, bad = $(".bad", f), b = $("button", f); bad.hidden = true; b.disabled = true;
  try {
    let r = await api(me.setup ? "/api/setup" : "/api/login", { code: f.code.value, password: f.password.value });
    if (r.question) {
      if (location.origin !== r.question.address || !window.PublicKeyCredential) throw new Error(`Your passkey only works at ${r.question.address}. Open the page there.`);
      $("p", $("#gate")).textContent = "Now use your passkey.";
      r = await api("/api/login/passkey", { ticket: r.ticket, answer: await ask("get", r.question) });
    }
    f.reset(); await start();
  } catch (x) { bad.textContent = x.message; bad.hidden = false; $("#gate p").textContent = ""; }
  b.disabled = false;
};
$("#newkey").onsubmit = e => { e.preventDefault(); const f = e.target; doing($("button", f), async () => {
  const answer = await ask("create", await api("/api/passkey", {}));
  await api("/api/passkey/done", { name: f.name.value || "Passkey", answer }); f.reset(); say("Passkey added. You will need it the next time you sign in."); await start();
}); };
async function removeKey(b, k) {
  const password = await secret(`Type your password to remove "${k.name}".`);
  if (password) doing(b, async () => { await api("/api/passkey/remove", { id: k.id, password }); await start(); });
}
function secret(words) {
  return new Promise(done => {
    const i = el("input", { type: "password", autocomplete: "current-password", ariaLabel: "Password" }), d = el("dialog", {}, el("form", { className: "stack", method: "dialog", onsubmit: () => done(i.value) }, el("p", { textContent: words }), i, el("div", { className: "row" }, el("button", { className: "hot", textContent: "Remove" }), el("button", { type: "button", className: "quiet", textContent: "Cancel", onclick: () => d.close() }))));
    d.onclose = () => { done(""); d.remove(); }; document.body.append(d); d.showModal();
  });
}
$("#newpass").onsubmit = e => { e.preventDefault(); const f = e.target; doing($("button", f), async () => { await api("/api/password", { password: f.password.value, new: f.new.value }); f.reset(); say("The password is changed. Everyone else is signed out."); }); };
$("#out").onclick = () => doing(null, async () => { await api("/api/logout", {}); location.hash = ""; await start(); });

/* ---- Sending files ---- */
const PIECE = 16 << 20;
/** Sends a file in pieces and carries on after a lost connection. */
async function send(file, told, gone = () => false) {
  const id = [...crypto.getRandomValues(new Uint8Array(16))].map(x => x.toString(16).padStart(2, "0")).join("");
  let at = 0, tries = 0;
  do {
    if (gone()) throw new Error("Stopped.");
    let r;
    try {
      r = await fetch(`/api/upload/${id}?${new URLSearchParams({ name: file.name, at })}`, { method: "PUT", body: file.slice(at, at + PIECE) });
      if (r.status >= 500) throw 0;
    } catch { if (++tries > 8) throw new Error("The connection was lost while sending " + file.name + "."); await new Promise(f => setTimeout(f, 800 * tries)); continue; }
    if (r.status === 401) start();
    const a = await r.json(); if (!r.ok) throw new Error(a.error);
    if (a.at > at) tries = 0; else if (file.size && ++tries > 8) throw new Error(file.name + " could not be sent.");
    at = a.at; told(at / (file.size || 1));
  } while (at < file.size);
  return { upload: id };
}

const KINDS = { video: /\.(mp4|mkv|mov|avi|webm|m4v|ts|m2ts|mpe?g|wmv|flv|ogv|3gp|vob|mts)$/i, music: /\.(mp3|flac|wav|ogg|opus|m4a|aac|wma|aiff)$/i, picture: /\.(jpe?g|png|webp|bmp)$/i };
const ACCEPT = { video: "video/*,.mkv,.avi,.ts,.m2ts,.vob,.flv,.wmv", music: "audio/*,.flac,.opus,.m4a", picture: "image/*" };
const taken = {};
/** Fills a drop area: files from this device, from the videos folder, or by path on your own computer. */
function chooser(d) {
  const kind = d.dataset.kinds, many = kind !== "music", got = f => taken[kind](f);
  const input = el("input", { type: "file", accept: ACCEPT[kind], multiple: many, onchange: () => { got([...input.files].map(file => ({ file, name: file.name }))); input.value = ""; } });
  const row = el("div", { className: "row" }, el("label", { className: "pick hot" }, many ? "Choose files" : "Choose a file", input), el("button", { type: "button", textContent: "From the videos folder", onclick: e => doing(e.target, () => folder(kind, many, got)) }));
  d.append(row);
  if (me.local) {
    const path = el("input", { placeholder: "Or type where it is, such as /home/me/Videos/" + { video: "film.mp4", music: "song.mp3", picture: "cover.jpg" }[kind], ariaLabel: "Path of the file" });
    d.append(el("form", { className: "row", style: "width:min(100%,560px);flex-wrap:nowrap", onsubmit: e => { e.preventDefault(); if (path.value.trim()) got([{ from: { path: path.value.trim() }, name: path.value.trim() }]); path.value = ""; } }, path, el("button", { textContent: "Use" })));
  }
  d.ondragover = e => { e.preventDefault(); d.classList.add("over"); }; d.ondragleave = () => d.classList.remove("over");
  d.ondrop = e => { e.preventDefault(); d.classList.remove("over"); got([...e.dataTransfer.files].slice(0, many ? 1000 : 1).map(file => ({ file, name: file.name }))); };
}
// A miss should not make the browser leave the page.
for (const k of ["dragover", "drop"]) addEventListener(k, e => { if (!e.target.closest?.(".drop")) e.preventDefault(); });
async function folder(kind, many, got) {
  const all = (await api("/api/videos")).filter(f => KINDS[kind].test(f.path)), d = $("#folder"), l = $(".list", d), s = $("input", d);
  if (!all.length) return say("There is nothing like that in the videos folder.");
  l.replaceChildren(...all.map(f => el("label", { className: "item" }, Object.assign(el("input", { type: many ? "checkbox" : "radio", name: "f" }), { film: f }), el("span", { className: "name", textContent: f.path, title: f.path }), el("span", { className: "faint small", textContent: MB(f.bytes) }))));
  s.value = ""; s.oninput = () => $$(".item", l).forEach(i => { i.hidden = !i.textContent.toLowerCase().includes(s.value.toLowerCase()); });
  $(".hot", d).onclick = () => { d.close(); got($$("input:checked", l).map(i => ({ from: { videos: i.film.path }, name: i.film.path }))); };
  d.showModal();
}
/** One chosen file: sends it if it has to, then asks what is in it. */
function take(p, list, done, thumb) {
  const bar = el("progress", { max: 1, value: 0 }), note = el("div", { className: "faint small", textContent: p.file ? "Sending" : "Looking" });
  p.row = el("div", { className: "item" }, thumb ? el("img", { alt: "", src: p.file ? (p.url = URL.createObjectURL(p.file)) : "data:image/gif;base64,R0lGODlhAQABAAAAACw=" }) : el("span"), el("div", { style: "min-width:0" }, el("div", { className: "name", textContent: p.name, title: p.name }), note, p.file ? bar : ""), el("div", { className: "row side" }));
  p.drop = () => { p.gone = true; p.row.remove(); if (p.url) URL.revokeObjectURL(p.url); done(p); };
  $(".side", p.row).append(el("button", { type: "button", className: "quiet", textContent: "Remove", onclick: p.drop }));
  list.append(p.row);
  p.ready = (async () => {
    try {
      if (p.file) { p.from = await send(p.file, v => { bar.value = v; note.textContent = v < 1 ? `Sending ${Math.round(v * 100)}%` : "Looking"; }, () => p.gone); bar.remove(); }
      if (p.gone) return;
      if (!thumb) { p.is = await api("/api/look", p.from); }
      note.textContent = p.is ? [p.is.seconds && clock(p.is.seconds), p.is.kind === "music" && heard(p.is), p.is.kind === "video" && `${p.is.w}x${p.is.h}`, p.is.hdr && "HDR", MB(p.is.bytes), p.is.subtitles && `subtitles: ${p.is.subtitles}`, p.is.chapters && `chapters: ${p.is.chapters}`].filter(Boolean).join(", ") : "";
      p.ok = true;
    } catch (e) { if (!p.gone) { bar.remove(); note.textContent = e.message; note.className = "bad small"; } }
    if (!p.gone) done(p);
  })();
}

const heard = s => s.codec.replace(/^pcm_.*/, "WAV").replace(/_.*/, "").toUpperCase() + (s.whole ? `, ${s.deep ? 24 : 16}-bit, ${s.hz / 1000} kHz` : "");
/** What the choice of sound means for this very song. */
function tellSound() {
  const f = songForm, s = song?.ok && song.is, v = value(f, "sound"), same = s && ["mp3", "opus"].includes(s.codec);
  $(".heard", f).textContent = !s ? "" : v !== "lossless" ? `About ${MB(v * 125 * s.seconds)} of sound.${s.whole ? "" : ` Your song is already an ${heard(s)}, so Lossless keeps it closest to how it is now.`}`
    : same ? `Your ${heard(s)} goes in exactly as it is, ${MB(s.bytes)}. Nothing is lost.` : s.whole ? `Every sample is kept: ${heard(s)}. The file will be several times bigger than at 320 kbps.` : "Nothing more is lost, but the file will be much bigger than your song. 320 kbps sounds the same.";
}

/* ---- Making a film ---- */
let films = [];
const filmForm = $("#film form"), value = (f, k) => f.elements[k].value.trim();
taken.video = l => l.forEach(p => { films.push(p); take(p, $("#film .picked"), changedFilms); });
function changedFilms() {
  films = films.filter(p => !p.gone); const ok = films.filter(p => p.ok), f = filmForm;
  f.hidden = !ok.length; $$(".one", f).forEach(l => { l.hidden = films.length > 1; });
  $("button.hot", f).textContent = ok.length > 1 ? `Make ${ok.length} films` : "Make the film";
  if (films.length === 1 && ok.length && f.of !== ok[0]) { f.of = ok[0]; const t = ok[0].is.tags || {}; f.elements.title.value = t.title || tidy(ok[0].name); for (const k of ["artist", "year", "description"]) f.elements[k].value = t[k] || ""; }
  const tall = Math.max(0, ...ok.map(p => Math.max(p.is.h, p.is.w * 9 / 16)));
  $$("[name=height] option", f).forEach(o => { o.disabled = !!o.value && +o.value > 720 && +o.value > tall * 1.05; if (o.disabled && o.selected) f.elements.height.value = ""; });
  guess();
}
function filmOrder(p, one) {
  const f = filmForm, q = value(f, "quality"), d = {};
  if (one) for (const k of ["title", "artist", "year", "description"]) d[k] = value(f, k);
  else d.title = p.is.tags?.title || tidy(p.name);
  return { from: p.from, pictures: null, quality: q === "size" ? "good" : q, mb: q === "size" ? +value(f, "mb") : null, height: +value(f, "height") || null, effort: +value(f, "effort"), sound: value(f, "sound"), details: d };
}
let asked = 0, wait;
function guess() {
  const f = filmForm, t = $(".time", f), ok = films.filter(p => p.ok), n = ++asked;
  $(".mb", f).hidden = value(f, "quality") !== "size"; clearTimeout(wait); t.textContent = "";
  if (!ok.length) return;
  t.textContent = "Working out how long it will take…"; t.className = "time faint";
  wait = setTimeout(async () => {
    try {
      // The first is tried for real. The others are worked out from its speed.
      const r = await api("/api/estimate", filmOrder(ok[0], false)); if (n !== asked) return;
      const all = r.seconds * ok.reduce((s, p) => s + p.is.seconds, 0) / (ok[0].is.seconds || 1) * (value(f, "quality") === "size" ? 1.15 : 1);
      const words = long(all); t.textContent = `${words[0].toUpperCase()}${words.slice(1)} on this processor${r.busy ? ", or less: it is busy with another film now" : ""}.`; t.className = "time";
      if (ok.length > 1 || value(f, "quality") === "size") return;
      const time = t.textContent; t.textContent = time + " Trying short pieces to see how big it will be…";
      try {
        const e = await api("/api/expect", filmOrder(ok[0], false)); if (n !== asked) return;
        t.textContent = `${time} The film should be about ${MB(e.bytes)}${value(f, "sound") === "lossless" ? ", and the lossless sound on top" : ""}. Your video is ${MB(ok[0].is.bytes)}.`;
      } catch { if (n === asked) t.textContent = time; }
    } catch (e) { if (n === asked) t.textContent = ""; }
  }, 500);
}
filmForm.onchange = e => { if (["height", "quality", "effort", "sound"].includes(e.target.name)) guess(); };
filmForm.onsubmit = e => { e.preventDefault(); doing($("button.hot", filmForm), async () => {
  const ok = films.filter(p => p.ok), one = films.length === 1;
  for (const p of ok) { if (p.is.kind === "vav") await api("/api/import", p.from); else await api("/api/make", filmOrder(p, one)); p.drop(); }
  filmForm.of = null; await look(); go("library");
}); };

/* ---- Making a music video ---- */
let song = null, pictures = [];
const songForm = $("#music form");
taken.music = ([p]) => { if (!p) return; song?.drop(); song = p; take(p, $("#music .song"), changedSong); };
taken.picture = l => l.forEach(p => { pictures.push(p); take(p, $("#music .pictures"), changedSong, true); const s = $(".side", p.row);
  p.seconds = el("input", { type: "number", min: 0, step: "any", placeholder: "Shared", ariaLabel: "Seconds for this picture", style: "width:100px" });
  const move = by => { const i = pictures.indexOf(p), j = i + by; if (!(j in pictures)) return; pictures.splice(i, 1); pictures.splice(j, 0, p); $("#music .pictures").append(...pictures.map(q => q.row)); };
  s.prepend(p.seconds, el("button", { type: "button", className: "quiet", textContent: "↑", ariaLabel: "Earlier", onclick: () => move(-1) }), el("button", { type: "button", className: "quiet", textContent: "↓", ariaLabel: "Later", onclick: () => move(1) })); });
function changedSong(p) {
  if (song?.gone) song = null; pictures = pictures.filter(p => !p.gone);
  if (p === song && song?.ok) { const t = song.is.tags || {}; songForm.elements.title.value = t.title || tidy(song.name); for (const k of ["artist", "album", "year"]) songForm.elements[k].value = t[k] || ""; }
  tellSound();
  $("button.hot", songForm).disabled = !song?.ok || !pictures.length || pictures.some(p => !p.ok);
}
songForm.onchange = tellSound;
songForm.onsubmit = e => { e.preventDefault(); const f = songForm; doing($("button.hot", f), async () => {
  const d = { kind: "music" }; for (const k of ["title", "artist", "album", "year"]) d[k] = value(f, k);
  await api("/api/make", { from: song.from, pictures: pictures.map(p => ({ from: p.from, seconds: +p.seconds.value || 0 })), fade: f.elements.fade.checked, shape: value(f, "shape"), height: +value(f, "height"), quality: value(f, "quality"), effort: 0, sound: value(f, "sound"), details: d });
  [song, ...pictures].forEach(p => p.drop()); f.reset(); await look(); go("library");
}).then(() => changedSong()); };

/* ---- The library ---- */
const PLAY = '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M8 5l11 7-11 7z"/></svg>';
let drawn = "", timer;
async function look() {
  state = await api("/api/state");
  const q = $("#queue"), n = state.now; q.hidden = !state.jobs.length;
  $(".list", q).replaceChildren(...state.jobs.map(j => {
    const on = n?.id === j.id, left = on && n.done > .02 && n.seconds > 8 ? n.seconds / n.done * (1 - n.done) : 0;
    const words = j.problem || (on ? [n.stage, n.done ? Math.floor(n.done * 100) + "%" : "", left ? long(left) + " left" : "", n.speed ? n.speed.toFixed(1) + " pictures a second" : "", n.w ? `${n.w}x${n.h}` : ""].filter(Boolean).join(", ") : "Waiting");
    return el("div", { className: "item" }, el("span"), el("div", { style: "min-width:0" }, el("div", { className: "name", textContent: j.name }), el("div", { className: j.problem ? "bad small" : "faint small", textContent: words }), on ? el("progress", { max: 1, value: n.done || 0, ariaLabel: "Done" }) : ""),
      el("div", { className: "row" }, j.problem ? el("button", { textContent: "Try again", onclick: e => doing(e.target, async () => { await api(`/api/job/${j.id}/again`, {}); await look(); }) }) : "", el("button", { className: "quiet", textContent: on ? "Stop" : "Remove", onclick: e => doing(e.target, async () => { await api(`/api/job/${j.id}`, undefined, "DELETE"); await look(); }) })));
  }));
  $(".time", q).textContent = n ? "The time depends on the speed of the processor. You can close this page: it keeps working." : "";
  draw();
}
function draw() {
  const s = $("#find input").value.toLowerCase(), kind = $("#find select").value;
  const list = state.films.filter(f => (!kind || f.kind === kind) && (f.title + " " + f.by).toLowerCase().includes(s));
  $("#find").hidden = state.films.length < 6; $("#empty").hidden = state.films.length > 0 || state.jobs.length > 0;
  const now = JSON.stringify(list); if (now === drawn) return; drawn = now;
  $(".films").replaceChildren(...list.map(f => {
    const art = el("button", { className: "art", innerHTML: PLAY, ariaLabel: "Play " + f.title, onclick: () => watch(f, list) });
    const img = el("img", { alt: "", src: `/api/film/${f.id}/cover?${f.bytes}`, onload: () => art.replaceChildren(img) });
    return el("div", { className: "film" }, art, el("div", { className: "name", textContent: f.title, title: f.title }), f.by ? el("div", { className: "name small", style: "margin:0;font-weight:400", textContent: f.by }) : "", el("div", { className: "faint small", textContent: `${clock(f.seconds)}, ${f.h}p, ${MB(f.bytes)}` }),
      el("div", { className: "row", style: "gap:2px;margin-left:-9px" }, el("button", { className: "quiet", textContent: "Download", onclick: () => save(`/api/film/${f.id}/film.vav?save`) }), el("button", { className: "quiet", textContent: "Details", onclick: e => doing(e.target, () => about(f)) })));
  }));
}
$("#find input").oninput = $("#find select").onchange = draw;
function watchState() { clearTimeout(timer); const again = async () => { if (me.in && !document.hidden) try { await look(); } catch { /* It says so when a button is pressed. */ } timer = setTimeout(again, state.now || state.jobs.some(j => !j.problem) ? 1000 : 5000); }; again(); }
function save(href, name = "") { el("a", { href, download: name }).click(); }
function watch(f, list) {
  const d = $("#watch"), p = $("aav-player", d);
  d.showModal();
  p.open(list.map(f => `/api/film/${f.id}/film.vav`)); if (list.indexOf(f)) p.go(list.indexOf(f), true); p.focus();
  const name = () => { $("b", d).textContent = list[p.index]?.title || ""; }; name();
  p.addEventListener("change", name);
  const shape = () => d.style.setProperty("--shape", p.videoWidth / p.videoHeight); p.addEventListener("loadedmetadata", shape);
  d.onclose = () => { p.close(); p.removeEventListener("change", name); p.removeEventListener("loadedmetadata", shape); };
}
$("#import").onchange = async e => { const files = [...e.target.files]; e.target.value = ""; for (const f of files) await doing(null, async () => { say(`Adding ${f.name}…`); await api("/api/import", await send(f, () => {})); await look(); say("Added."); }); };

const when = t => { const p = t.split(":").map(Number); return p.some(isNaN) ? NaN : p.reduce((a, b) => a * 60 + b, 0); };
async function about(f) {
  const { details: x, entry: n } = await api(`/api/film/${f.id}`), d = $("#about"), form = $("form", d), url = `/api/film/${f.id}`;
  for (const k of ["title", "artist", "album", "year", "genre", "description"]) form.elements[k].value = x[k] || (k === "title" ? n.title : "");
  form.elements.chapters.value = (x.chapters || []).map(c => clock(c.at) + " " + c.title).join("\n");
  $(".facts", d).textContent = [`${n.w}x${n.h}`, clock(n.seconds), MB(n.bytes), n.old ? `it was ${MB(n.old)}` : "", n.took > 60 ? `took ${long(n.took)} to make` : "", x.sound, n.note].filter(Boolean).join(", ");
  $(".subs", d).replaceChildren(...(x.subtitles || []).map((s, i) => el("div", { className: "item" }, el("span"), el("span", { className: "name", textContent: s.label || s.lang || `Subtitles ${i + 1}` }), el("button", { type: "button", className: "quiet", textContent: "Remove", onclick: e => doing(e.target, async () => { await api(`${url}/subtitles/${i}`, undefined, "DELETE"); await about(f); }) }))));
  form.onsubmit = e => { e.preventDefault(); doing($("button.hot", form), async () => {
    const o = {}; for (const k of ["title", "artist", "album", "year", "genre", "description"]) o[k] = value(form, k);
    // Chapters are only sent when they were changed: this page shows whole seconds, the film keeps finer ones.
    const old = (x.chapters || []).map(c => clock(c.at) + " " + c.title).join("\n"), text = value(form, "chapters");
    if (text !== old) o.chapters = text.split("\n").filter(l => l.trim()).map(l => { const [t, ...r] = l.trim().split(/\s+/), at = when(t); if (isNaN(at)) throw new Error(`"${l.trim()}" should start with a time, such as 4:30.`); return { at, title: r.join(" ") }; });
    await api(url, o); d.close(); await look();
  }); };
  const sub = $(".addsubs", d); sub.onchange = () => { const s = sub.files[0]; sub.value = ""; if (s) doing(null, async () => { const name = tidy(s.name); await api(`${url}/subtitles`, { text: await s.text(), label: name, lang: (s.name.match(/[._-]([a-z]{2,3})\.\w+$/i) || [])[1]?.toLowerCase() || "" }); await about(f); }); };
  const c = $(".cover", d); c.onchange = () => { const s = c.files[0]; c.value = ""; if (s) doing(null, async () => { await api(`${url}/cover`, await send(s, () => {})); await look(); say("The cover is changed."); }); };
  $(".delete", d).onclick = e => { if (confirm(`Delete "${n.title}"? This cannot be undone.`)) doing(e.target, async () => { await api(url, undefined, "DELETE"); d.close(); await look(); }); };
  if (!d.open) d.showModal();
}

/* ---- Building a player ---- */
const pf = $("#player form"), SHOW = ["skip", "subtitles", "speed", "volume", "full", "title"];
let logo = "";
try { const c = JSON.parse(localStorage.player || "{}"); for (const k of ["name", "lang", "accent", "back", "text", "bar"]) if (c[k]) pf.elements[k].value = c[k]; for (const k of SHOW) if (c.show) pf.elements[k].checked = c.show[k]; if ("round" in c) pf.elements.round.checked = c.round; logo = c.logo || ""; } catch { /* Start with the usual colours. */ }
function config() { const c = { round: pf.elements.round.checked, logo, show: {} }; for (const k of ["name", "lang", "accent", "back", "text", "bar"]) c[k] = pf.elements[k].value; for (const k of SHOW) c.show[k] = pf.elements[k].checked; return c; }
let shown = "";
function preview() {
  const c = config(), d = $("#look"), p = $("aav-player", d), f = state.films[0];
  // On this page the logo is shown above the film, as it will be in the player.
  p.config = { ...c, logo: "" }; d.style.background = c.back; d.style.color = c.text;
  $(".top span", d).textContent = c.name || "AAV Player"; const i = $(".top img", d); i.hidden = !logo; if (logo) i.src = logo; $("#nologo").hidden = !logo;
  p.hidden = !f; $("#nofilm").hidden = !!f; if (f && shown !== f.id) { shown = f.id; p.open(`/api/film/${f.id}/film.vav`); }
  try { localStorage.player = JSON.stringify(c); } catch { /* Only a convenience. */ }
}
pf.oninput = e => { if (e.target.type !== "file") preview(); };
pf.onsubmit = e => e.preventDefault();
pf.elements.logo.onchange = async e => {
  const f = e.target.files[0]; e.target.value = ""; if (!f) return;
  try { // Made small, because it goes inside the player.
    const b = await createImageBitmap(f), k = Math.min(1, 160 / b.height, 640 / b.width), c = el("canvas", { width: Math.max(1, b.width * k), height: Math.max(1, b.height * k) }); c.getContext("2d").drawImage(b, 0, 0, c.width, c.height); logo = c.toDataURL("image/png"); preview();
  } catch { say("That picture could not be opened. Use PNG, JPG or WebP."); }
};
$("#nologo").onclick = () => { logo = ""; preview(); };
$$("[data-kind]").forEach(b => { b.onclick = () => doing(b, async () => {
  const r = await api("/api/player", { kind: b.dataset.kind, config: config() }), u = URL.createObjectURL(await r.blob());
  save(u, decodeURIComponent(r.headers.get("content-disposition").split("''")[1])); setTimeout(() => URL.revokeObjectURL(u), 60000);
}); });
start();
