/* AAV Player 0.0.5: plays .vav films in any modern browser. MIT, (c) 2026 MindFarter.
 * https://github.com/MindFarter/Vundu_AAV
 *
 *   <script src="aav-player.js"></script>
 *   <aav-player src="film.vav"></aav-player>
 */
(() => {
"use strict";
const WASM = "@WASM@";
// Bytes of finished pictures to keep ready, at most. Big pictures need more, or the workers would stand idle.
const ahead = size => Math.min(Math.max(3e8, size * 100), 1.2e9, (navigator.deviceMemory || 8) * 1.5e8);

/* ---- The part that decodes, in workers of its own ---- */

const worker = () => {
  let m, p = 0, w, h, size, job = 0, room = 0, wake;
  const wait = () => new Promise(r => { wake = r; });
  onmessage = async ({ data: d }) => {
    if (d.wasm) {
      m = (await WebAssembly.instantiate(d.wasm, {})).instance.exports;
      p = m.vav_new(w = d.w, h = d.h);
      size = w * h * 1.5;
      postMessage({ ready: 1 });
    } else if (d.more !== undefined) {
      if (d.job === job) { room += d.more; wake?.(); }
    } else if (d.stop) {
      job = 0; wake?.();
    } else {
      const me = job = d.job;
      room = d.room;
      const n = d.data.byteLength, at = m.vav_room(p, n);
      new Uint8Array(m.memory.buffer, at, n).set(new Uint8Array(d.data));
      if (m.vav_check(p) >>> 0 !== d.check) { postMessage({ job: me, bad: 1 }); return; }
      for (let i = d.first; me === job;) {
        while (room <= 0 && me === job) await wait();
        if (me !== job) break;
        const r = m.vav_next(p);
        if (r <= 0) { postMessage({ job: me, done: 1, bad: r < 0 }); break; }
        // Pictures before the one asked for are needed to make it, but not to show.
        if (i >= d.from) {
          const px = new Uint8Array(size);
          px.set(new Uint8Array(m.memory.buffer, m.vav_out(p), size));
          room--;
          postMessage({ job: me, i, px }, [px.buffer]);
        }
        // Lets messages in, such as stop, between pictures.
        if (++i % 4 === 0) await new Promise(r => setTimeout(r));
      }
    }
  };
};

/* ---- Reading, from a file on this computer or from a website ---- */

const local = f => ({ size: f.size, name: f.name, read: async (a, n) => (await f.slice(a, a + n).arrayBuffer()), blob: async (a, n) => f.slice(a, a + n, heard(await f.slice(a, a + 4).arrayBuffer())) });
// The sound is an ordinary Opus, FLAC or MP3 file, and says which in its first letters.
const heard = d => ({ OggS: "audio/ogg", fLaC: "audio/flac" })[String.fromCharCode(...new Uint8Array(d, 0, 4))] || "audio/mpeg";

const remote = async url => {
  const get = async (a, n) => {
    const r = await fetch(url, { headers: { Range: `bytes=${a}-${a + n - 1}` } });
    if (!r.ok) throw Error("The film could not be reached.");
    if (r.status === 206) return r;
    // This website cannot send parts, so take all of it once.
    const b = await r.blob();
    whole = local(new File([b], name));
    return new Response(b.slice(a, a + n));
  };
  let whole;
  const name = decodeURIComponent(new URL(url, location.href).pathname.split("/").pop());
  const read = async (a, n) => whole ? whole.read(a, n) : (await get(a, n)).arrayBuffer();
  return { name, read, blob: async (a, n) => { const d = await read(a, n); return new Blob([d], { type: heard(d) }); } };
};

const u32 = (v, o) => v.getUint32(o, true), u64 = (v, o) => Number(v.getBigUint64(o, true));

async function open(from) {
  const v = new DataView(await from.read(0, 64));
  if (v.byteLength < 64 || u32(v, 0) !== 0x31564156) throw Error("This is not a .vav film.");
  if (v.getUint8(4) > 1) throw Error("This film needs a newer AAV Player.");
  const f = { w: v.getUint16(8, true), h: v.getUint16(10, true), fps: u32(v, 12) / u32(v, 16), pictures: u32(v, 20), at: u64(v, 24), sound: [u64(v, 32), u64(v, 40)], details: {} };
  const info = [u64(v, 48), u32(v, 56)];
  if (!f.at || !(f.fps > 0 && f.fps <= 240) || f.w < 16 || f.h < 16 || f.w > 8192 || f.h > 8192 || f.w % 2 || f.h % 2) throw Error("This film was not finished, or it is damaged.");
  const head = new DataView(await from.read(f.at, 8));
  if (head.byteLength < 8 || u32(head, 0) !== 0x58444956 || u32(head, 4) > 1e6) throw Error("The end of this film is missing.");
  const list = new DataView(await from.read(f.at + 8, u32(head, 4) * 24));
  if (list.byteLength < u32(head, 4) * 24) throw Error("The end of this film is missing.");
  f.groups = Array.from({ length: u32(head, 4) }, (_, i) => ({ first: u32(list, i * 24), count: u32(list, i * 24 + 4), at: u64(list, i * 24 + 8), size: u32(list, i * 24 + 16), check: u32(list, i * 24 + 20) }));
  if (!f.groups.length) throw Error("There are no pictures in this film.");
  if (info[0] && info[1] > 12 && info[1] <= 1 << 26) try { // a film still plays without its details
    const d = new DataView(await from.read(...info)), n = u32(d, 4);
    if (u32(d, 0) === 0x54454456 && d.byteLength === info[1]) {
      f.details = JSON.parse(new TextDecoder().decode(new Uint8Array(d.buffer, 8, n)));
      if (info[1] - 12 - n > 0) f.cover = new Blob([new Uint8Array(d.buffer, 8 + n, info[1] - 12 - n)]);
    }
  } catch {}
  return f;
}

/* ---- Showing pictures ---- */

function screen(canvas, w, h) {
  canvas.width = w; canvas.height = h;
  const g = canvas.getContext("webgl", { alpha: false, antialias: false, preserveDrawingBuffer: true });
  if (!g) {
    const c = canvas.getContext("2d"), img = c.createImageData(w, h);
    return px => {
      const o = img.data, u = w * h, v = u * 1.25, half = w >> 1;
      for (let y = 0, i = 0; y < h; y++) for (let x = 0; x < w; x++, i += 4) {
        const k = (y >> 1) * half + (x >> 1), l = 1.1644 * (px[y * w + x] - 16), a = px[u + k] - 128, b = px[v + k] - 128;
        o[i] = l + 1.7927 * b; o[i + 1] = l - 0.2132 * a - 0.5329 * b; o[i + 2] = l + 2.1124 * a; o[i + 3] = 255;
      }
      c.putImageData(img, 0, 0);
    };
  }
  const prog = g.createProgram();
  for (const [kind, src] of [[g.VERTEX_SHADER, "attribute vec2 p;varying vec2 t;void main(){t=vec2(p.x,1.-p.y);gl_Position=vec4(p*2.-1.,0,1);}"],
    // BT.709, the colours of HD video
    [g.FRAGMENT_SHADER, "precision mediump float;varying vec2 t;uniform sampler2D a,b,c;void main(){float y=1.1644*(texture2D(a,t).r-.0627);float u=texture2D(b,t).r-.502;float v=texture2D(c,t).r-.502;gl_FragColor=vec4(y+1.7927*v,y-.2132*u-.5329*v,y+2.1124*u,1);}"]]) {
    const s = g.createShader(kind); g.shaderSource(s, src); g.compileShader(s); g.attachShader(prog, s);
  }
  g.linkProgram(prog); g.useProgram(prog);
  g.bindBuffer(g.ARRAY_BUFFER, g.createBuffer());
  g.bufferData(g.ARRAY_BUFFER, new Float32Array([0, 0, 1, 0, 0, 1, 1, 1]), g.STATIC_DRAW);
  const p = g.getAttribLocation(prog, "p");
  g.enableVertexAttribArray(p); g.vertexAttribPointer(p, 2, g.FLOAT, false, 0, 0);
  g.pixelStorei(g.UNPACK_ALIGNMENT, 1);
  ["a", "b", "c"].forEach((n, i) => {
    g.activeTexture(g.TEXTURE0 + i); g.bindTexture(g.TEXTURE_2D, g.createTexture());
    for (const [k, v] of [[g.TEXTURE_MIN_FILTER, g.LINEAR], [g.TEXTURE_MAG_FILTER, g.LINEAR], [g.TEXTURE_WRAP_S, g.CLAMP_TO_EDGE], [g.TEXTURE_WRAP_T, g.CLAMP_TO_EDGE]]) g.texParameteri(g.TEXTURE_2D, k, v);
    g.uniform1i(g.getUniformLocation(prog, n), i);
  });
  g.viewport(0, 0, w, h);
  return px => {
    let o = 0;
    for (let i = 0; i < 3; i++) {
      const sw = i ? w / 2 : w, sh = i ? h / 2 : h;
      g.activeTexture(g.TEXTURE0 + i);
      g.texImage2D(g.TEXTURE_2D, 0, g.LUMINANCE, sw, sh, 0, g.LUMINANCE, g.UNSIGNED_BYTE, px.subarray(o, o += sw * sh));
    }
    g.drawArrays(g.TRIANGLE_STRIP, 0, 4);
  };
}

/* ---- Subtitles ---- */

/** Reads SRT or WebVTT: [{ from, to, text }] */
function cues(text) {
  const time = t => t.trim().replace(",", ".").split(":").reduce((a, b) => a * 60 + parseFloat(b), 0), out = [];
  for (const block of text.replace(/^\uFEFF/, "").replace(/\r\n?/g, "\n").split(/\n{2,}/)) {
    const lines = block.split("\n"), i = lines.findIndex(l => l.includes("-->"));
    if (i < 0) continue;
    const [a, b] = lines[i].split("-->"), from = time(a), to = time(b.trim().split(/\s/)[0]);
    if (to > from) out.push({ from, to, text: lines.slice(i + 1).join("\n").trim() });
  }
  return out.sort((a, b) => a.from - b.from);
}
/** Shows a line of subtitles. Only italics, bold and underline are kept, and nothing in it can run. */
function write(to, text) {
  to.textContent = "";
  let at = to;
  const plain = document.createElement("textarea");
  for (const bit of text.replace(/\{\\[^}]*\}/g, "").split(/(<[^>]*>)/)) {
    const tag = /^<(\/?)([ibu])\b/i.exec(bit);
    if (tag) { if (tag[1]) at = at === to ? to : at.parentNode; else at = at.appendChild(document.createElement(tag[2])); }
    else if (bit && bit[0] !== "<") { plain.innerHTML = bit; at.append(plain.value); }
  }
}

/* ---- Words ---- */

const WORDS = {
  en: { play: "Play", pause: "Pause", back: "Back 10 seconds", on: "Forward 10 seconds", before: "Previous", next: "Next", mute: "Mute", sound: "Sound on", volume: "Volume", full: "Full screen", more: "Settings", place: "Place in the film", speed: "Speed", normal: "Normal", subs: "Subtitles", off: "Off", size: "Subtitle size", small: "Small", medium: "Medium", large: "Large", add: "Add a subtitle file", chapters: "Chapters", chapter: "Chapter", loop: "Play again at the end", opening: "Opening the film…", damaged: "Part of this film is damaged.", lost: "The film could not be reached. Check the connection, then press play.", open: "Open films", drop: "Drop your films here", drop2: "or press Open films. Nothing is uploaded: they play on this device.", list: "Your films" },
  es: { play: "Reproducir", pause: "Pausa", back: "Atrás 10 segundos", on: "Adelante 10 segundos", before: "Anterior", next: "Siguiente", mute: "Silenciar", sound: "Activar sonido", volume: "Volumen", full: "Pantalla completa", more: "Ajustes", place: "Posición en la película", speed: "Velocidad", normal: "Normal", subs: "Subtítulos", off: "No", size: "Tamaño de los subtítulos", small: "Pequeño", medium: "Mediano", large: "Grande", add: "Añadir un archivo de subtítulos", chapters: "Capítulos", chapter: "Capítulo", loop: "Repetir al terminar", opening: "Abriendo la película…", damaged: "Una parte de esta película está dañada.", lost: "No se pudo acceder a la película. Comprueba la conexión y pulsa reproducir.", open: "Abrir películas", drop: "Suelta aquí tus películas", drop2: "o pulsa Abrir películas. No se sube nada: se reproducen en este dispositivo.", list: "Tus películas" },
  fr: { play: "Lecture", pause: "Pause", back: "Reculer de 10 secondes", on: "Avancer de 10 secondes", before: "Précédent", next: "Suivant", mute: "Couper le son", sound: "Activer le son", volume: "Volume", full: "Plein écran", more: "Réglages", place: "Position dans le film", speed: "Vitesse", normal: "Normale", subs: "Sous-titres", off: "Non", size: "Taille des sous-titres", small: "Petite", medium: "Moyenne", large: "Grande", add: "Ajouter un fichier de sous-titres", chapters: "Chapitres", chapter: "Chapitre", loop: "Rejouer à la fin", opening: "Ouverture du film…", damaged: "Une partie de ce film est endommagée.", lost: "Le film est inaccessible. Vérifiez la connexion, puis appuyez sur lecture.", open: "Ouvrir des films", drop: "Déposez vos films ici", drop2: "ou appuyez sur Ouvrir des films. Rien n’est envoyé : ils sont lus sur cet appareil.", list: "Vos films" },
  de: { play: "Abspielen", pause: "Pause", back: "10 Sekunden zurück", on: "10 Sekunden vor", before: "Zurück", next: "Weiter", mute: "Stumm", sound: "Ton an", volume: "Lautstärke", full: "Vollbild", more: "Einstellungen", place: "Stelle im Film", speed: "Geschwindigkeit", normal: "Normal", subs: "Untertitel", off: "Aus", size: "Größe der Untertitel", small: "Klein", medium: "Mittel", large: "Groß", add: "Untertiteldatei hinzufügen", chapters: "Kapitel", chapter: "Kapitel", loop: "Am Ende wiederholen", opening: "Film wird geöffnet…", damaged: "Ein Teil dieses Films ist beschädigt.", lost: "Der Film ist nicht erreichbar. Prüfe die Verbindung und drücke dann auf Abspielen.", open: "Filme öffnen", drop: "Filme hier ablegen", drop2: "oder auf Filme öffnen drücken. Nichts wird hochgeladen: Sie laufen auf diesem Gerät.", list: "Deine Filme" },
  it: { play: "Riproduci", pause: "Pausa", back: "Indietro di 10 secondi", on: "Avanti di 10 secondi", before: "Precedente", next: "Successivo", mute: "Disattiva audio", sound: "Attiva audio", volume: "Volume", full: "Schermo intero", more: "Impostazioni", place: "Posizione nel film", speed: "Velocità", normal: "Normale", subs: "Sottotitoli", off: "No", size: "Dimensione dei sottotitoli", small: "Piccola", medium: "Media", large: "Grande", add: "Aggiungi un file di sottotitoli", chapters: "Capitoli", chapter: "Capitolo", loop: "Ripeti alla fine", opening: "Apertura del film…", damaged: "Una parte di questo film è danneggiata.", lost: "Il film non è raggiungibile. Controlla la connessione, poi premi Riproduci.", open: "Apri film", drop: "Trascina qui i tuoi film", drop2: "oppure premi Apri film. Non viene caricato nulla: si vedono su questo dispositivo.", list: "I tuoi film" },
  pt: { play: "Reproduzir", pause: "Pausa", back: "Recuar 10 segundos", on: "Avançar 10 segundos", before: "Anterior", next: "Seguinte", mute: "Sem som", sound: "Ligar o som", volume: "Volume", full: "Ecrã inteiro", more: "Definições", place: "Posição no filme", speed: "Velocidade", normal: "Normal", subs: "Legendas", off: "Não", size: "Tamanho das legendas", small: "Pequeno", medium: "Médio", large: "Grande", add: "Adicionar um ficheiro de legendas", chapters: "Capítulos", chapter: "Capítulo", loop: "Repetir no fim", opening: "A abrir o filme…", damaged: "Parte deste filme está danificada.", lost: "Não foi possível aceder ao filme. Verifique a ligação e prima reproduzir.", open: "Abrir filmes", drop: "Largue aqui os seus filmes", drop2: "ou prima Abrir filmes. Nada é enviado: são vistos neste dispositivo.", list: "Os seus filmes" },
};

/* ---- The player ---- */

const STYLE = `
:host{--hot:var(--aav-accent,#ff8a1f);--ink:var(--aav-ink,#1b1105);--words:var(--aav-text,#eceef2);--shade:var(--aav-bar,#000);--round:var(--aav-round,50%);
display:block;position:relative;background:#000;color:var(--words);font:14px/1.4 system-ui,"Ubuntu","Segoe UI",sans-serif;overflow:hidden;min-height:120px;user-select:none;-webkit-user-select:none;container-type:inline-size}
canvas{display:block;width:100%;max-height:100vh;object-fit:contain}
:host(:fullscreen) canvas{position:absolute;inset:0;height:100%}
[hidden]{display:none!important}
.bar,.top{position:absolute;inset:auto 0 0;transition:opacity .25s;background:linear-gradient(transparent,color-mix(in srgb,var(--shade) 85%,transparent));padding:30px 12px 8px}
.top{inset:0 0 auto;display:flex;align-items:center;gap:12px;background:linear-gradient(color-mix(in srgb,var(--shade) 80%,transparent),transparent);padding:12px 16px 34px;pointer-events:none}
.top img{height:30px;max-width:140px;object-fit:contain}
.top b{display:block;font-size:16px}.top div{min-width:0;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;text-shadow:0 1px 3px #000a}
.away .bar:not(:focus-within),.away .top{opacity:0}
.line{display:flex;align-items:center;gap:4px}
.gap{flex:1}
button{background:none;border:0;color:inherit;width:40px;height:40px;border-radius:var(--round);cursor:pointer;display:grid;place-items:center;flex:none;padding:0}
button:hover{background:#fff2}
svg{width:26px;height:26px;fill:currentColor;pointer-events:none}
svg text{font:700 8px system-ui,sans-serif;text-anchor:middle}
input{accent-color:var(--hot);cursor:pointer;margin:0;height:24px}
.seek{width:100%;display:block}.vol{width:80px}
:focus-visible{outline:2px solid var(--hot);outline-offset:2px}
time{font-variant-numeric:tabular-nums;white-space:nowrap;margin:0 8px}
.say{position:absolute;inset:0;display:grid;place-items:center;text-align:center;padding:20px;pointer-events:none}
.say span{background:#14161be6;color:#eceef2;padding:10px 16px;border-radius:8px;max-width:44ch}
.big{position:absolute;inset:0;margin:auto;width:84px;height:84px;background:var(--hot);color:var(--ink)}
.big:hover{background:var(--hot);filter:brightness(1.15)}.big svg{width:44px;height:44px}
.subs{position:absolute;inset:auto 5% 92px;text-align:center;pointer-events:none;font-size:calc(max(15px,2.900cqw)*var(--size,1));line-height:1.35;white-space:pre-line}
.away .subs{bottom:5%}
.subs span{background:#000b;color:#fff;padding:.1em .45em;border-radius:.2em;box-decoration-break:clone;-webkit-box-decoration-break:clone}
.menu{position:absolute;right:12px;bottom:92px;max-height:calc(100% - 110px);overflow:auto;background:#1d2027f5;color:#eceef2;border-radius:10px;padding:14px;width:min(300px,calc(100% - 24px));display:grid;gap:10px;box-sizing:border-box;box-shadow:0 8px 30px #0008}
.menu label{display:grid;gap:3px;color:#a3a9b7}.menu .row{display:flex;align-items:center;gap:8px;color:#eceef2}
select,.file{font:inherit;color:#eceef2;background:#282c35;border:1px solid #363b47;border-radius:7px;padding:7px 9px;width:100%;box-sizing:border-box;cursor:pointer}
.file input{position:absolute;opacity:0;width:1px;height:1px}.file:focus-within{outline:2px solid var(--hot)}
@container(max-width:520px){.vol{display:none}button{width:36px}time{margin:0 4px;font-size:12px}}
@media(prefers-reduced-motion:reduce){.bar,.top{transition:none}}`;
const icon = (d, more = "") => `<svg viewBox="0 0 24 24" aria-hidden="true"><path d="${d}"/>${more}</svg>`;
const PLAY = icon("M8 5v14l11-7z"), PAUSE = icon("M6 5h4v14H6zM14 5h4v14h-4z"), LOUD = icon("M3 9v6h4l5 5V4L7 9zM16.5 12A4.5 4.5 0 0 0 14 8v8a4.500 4.500 0 0 0 2.500-4zM14 3.200v2.100a7 7 0 0 1 0 13.400v2.100a9 9 0 0 0 0-17.600z"),
  MUTE = icon("M3 9v6h4l5 5V4L7 9zM21 9.400 19.600 8 17 10.600 14.400 8 13 9.400l2.600 2.600L13 14.600 14.400 16l2.600-2.600L19.600 16l1.400-1.400-2.600-2.600z"), FULL = icon("M5 14H3v7h7v-2H5zM3 10h2V5h5V3H3zM19 19h-5v2h7v-7h-2zM14 3v2h5v5h2V3z"),
  BACK = icon("M12 5V1L7 6l5 5V7a6.500 6.500 0 1 1-6.500 6.500h-2A8.500 8.500 0 1 0 12 5z", '<text x="12" y="16.400">10</text>'), ON = icon("M12 5V1l5 5-5 5V7a6.500 6.500 0 1 0 6.500 6.500h2A8.500 8.500 0 1 1 12 5z", '<text x="12" y="16.400">10</text>'),
  BEFORE = icon("M6 6h2v12H6zM9.500 12 18 18V6z"), NEXT = icon("M16 6h2v12h-2zM6 18l8.500-6L6 6z"),
  MORE = icon("M19.400 13a7.700 7.700 0 0 0 0-2l2-1.600-2-3.400-2.400 1a7.500 7.500 0 0 0-1.700-1L15 3.500h-4l-.400 2.500a7.500 7.500 0 0 0-1.700 1l-2.400-1-2 3.400 2 1.600a7.700 7.700 0 0 0 0 2l-2 1.600 2 3.400 2.400-1a7.500 7.500 0 0 0 1.700 1l.400 2.500h4l.400-2.500a7.500 7.500 0 0 0 1.700-1l2.400 1 2-3.400zM13 15.500a3.500 3.500 0 1 1 0-7 3.500 3.500 0 0 1 0 7z");
const clock = s => { s = Math.max(0, Math.round(s)); const p = n => String(n).padStart(2, "0"), h = s / 3600 | 0; return (h ? h + ":" + p(s / 60 % 60 | 0) : (s / 60 | 0)) + ":" + p(s % 60); };
/** Black or white, whichever is easier to read on this colour. */
const ink = c => { const n = parseInt(c.slice(1), 16), l = [n >> 16, n >> 8 & 255, n & 255].map(v => (v /= 255) <= .04045 ? v / 12.92 : ((v + .055) / 1.055) ** 2.4); return .2126 * l[0] + .7152 * l[1] + .0722 * l[2] > .18 ? "#111" : "#fff"; };

class AAVPlayer extends HTMLElement {
  static observedAttributes = ["src"];
  static words = WORDS;
  #film; #from; #crew = []; #jobs = []; #ready = new Map(); #draw; #audio; #url; #cover; #playing = false; #now = 0; #then = 0; #shown = -1; #want = 0; #turn = 0; #load = 0; #stuck = false; #seeking = false; #late = 0; #hide;
  #rate = 1; #muted = false; #early = false; #turned = -1e9; #list = []; #at = 0; #subs = []; #cues = []; #line; #t = WORDS.en; #show = {};
  constructor() {
    super();
    const s = this.attachShadow({ mode: "open" });
    s.innerHTML = `<style>${STYLE}</style><div class="all"><canvas></canvas><div class="subs" hidden><span></span></div><div class="say" role="status" hidden><span></span></div><button class="big" data-t="play" hidden>${PLAY}</button>
<div class="top" hidden><img alt="" hidden><div><b></b><span></span></div></div>
<div class="bar" hidden><input class="seek" data-t="place" type="range" min="0" max="1" step="any" value="0">
<div class="line"><button class="before" data-t="before" hidden>${BEFORE}</button><button class="play" data-t="play">${PLAY}</button><button class="next" data-t="next" hidden>${NEXT}</button><button class="back" data-t="back">${BACK}</button><button class="on" data-t="on">${ON}</button><button class="mute" data-t="mute">${LOUD}</button><input class="vol" data-t="volume" type="range" min="0" max="1" step="0.01" value="1"><time>0:00</time><span class="gap"></span><button class="more" data-t="more" aria-expanded="false">${MORE}</button><button class="full" data-t="full">${FULL}</button></div></div>
<div class="menu" hidden><label class="m-speed"><span data-w="speed"></span><select class="speed">${[.5, .75, 1, 1.25, 1.5, 1.75, 2].map(v => `<option value="${v}"${v === 1 ? " selected" : ""}>${v}×</option>`).join("")}</select></label>
<label class="m-subs"><span data-w="subs"></span><select class="which"></select></label><label class="m-subs"><span data-w="size"></span><select class="size"><option value=".75" data-w="small"></option><option value="1" data-w="medium" selected></option><option value="1.4" data-w="large"></option></select></label>
<label class="file m-subs"><span data-w="add"></span><input type="file" accept=".srt,.vtt"></label><label class="m-chapters"><span data-w="chapters"></span><select class="chapters"></select></label><label class="row"><input type="checkbox" class="loop"><span data-w="loop"></span></label></div></div>`;
    const q = c => s.querySelector(c), u = this.ui = {};
    for (const c of ["all", "canvas", "subs", "say", "big", "top", "bar", "seek", "before", "play", "next", "back", "on", "mute", "vol", "more", "full", "menu", "speed", "which", "size", "chapters", "loop"]) u[c] = q(c === "canvas" ? c : "." + c);
    u.time = q("time"); u.logo = q(".top img"); u.title = q(".top b"); u.by = q(".top div span"); u.file = q(".file input");
    const flip = () => this.paused ? this.play() : this.pause();
    u.canvas.onclick = () => { if (!u.menu.hidden) return this.#menu(false); flip(); };
    u.play.onclick = flip;
    u.big.onclick = () => { this.play(); this.focus(); };
    u.canvas.ondblclick = u.full.onclick = () => this.fullscreen();
    u.back.onclick = () => { this.currentTime -= 10; }; u.on.onclick = () => { this.currentTime += 10; };
    u.before.onclick = () => this.previous(); u.next.onclick = () => this.next();
    u.seek.oninput = () => { this.#seeking = true; this.currentTime = +u.seek.value; };
    u.seek.onchange = () => { this.#seeking = false; };
    u.vol.oninput = () => { this.muted = false; this.volume = +u.vol.value; };
    u.mute.onclick = () => { this.muted = !this.muted; };
    u.more.onclick = () => this.#menu(u.menu.hidden);
    u.speed.onchange = () => { this.playbackRate = +u.speed.value; };
    u.which.onchange = () => this.subtitles(+u.which.value);
    u.size.onchange = () => this.style.setProperty("--size", u.size.value);
    u.chapters.onchange = () => { this.currentTime = +u.chapters.value; };
    u.file.onchange = async () => { const f = u.file.files[0]; if (f) this.addSubtitles(await f.text(), f.name.replace(/\.\w+$/, "")); u.file.value = ""; };
    this.addEventListener("pointermove", () => this.#awake());
    // A button that was clicked must not stay selected, or Space and Enter would press it again.
    u.all.addEventListener("click", e => { if (e.detail && e.target.closest("button") && u.menu.hidden) this.focus(); });
    this.addEventListener("keydown", e => {
      // A key that is held or stuck counts once, except for skipping and volume. Otherwise full screen flashes on and off.
      if (e.repeat && !e.key.startsWith("Arrow") && e.composedPath()[0]?.type !== "text") return e.preventDefault();
      if (e.ctrlKey || e.metaKey || e.altKey || !this.#film) return;
      const on = e.composedPath()[0], slider = on?.type === "range", form = on?.tagName === "SELECT" || on?.type === "checkbox" || on?.type === "file";
      const does = { " ": on?.tagName !== "BUTTON" && flip, k: flip, ArrowLeft: () => { this.currentTime -= 10; }, ArrowRight: () => { this.currentTime += 10; }, ArrowUp: () => { this.volume += .1; }, ArrowDown: () => { this.volume -= .1; }, f: () => this.fullscreen(), m: () => { this.muted = !this.muted; }, c: () => { const n = this.#subs.length; if (n) this.subtitles(+u.which.value < 0 ? 0 : -1); }, n: () => this.next(), p: () => this.previous(), Escape: !u.menu.hidden && (() => { this.#menu(false); u.more.focus(); }) }[e.key];
      if (!does || (e.key !== "Escape" && (form || (slider && e.key.startsWith("Arrow"))))) return;
      e.preventDefault(); does(); this.#awake();
    });
    if (!this.hasAttribute("tabindex")) this.tabIndex = 0;
    this.config = globalThis.AAV_PLAYER || {};
  }
  attributeChangedCallback(_, __, src) { if (src) this.open(src); }
  disconnectedCallback() { this.close(); }

  /** Colours, words and which buttons to show. See the README. */
  set config(c) {
    this.#show = { skip: true, subtitles: true, speed: true, volume: true, full: true, title: true, ...c.show };
    this.#t = { ...WORDS.en, ...WORDS[c.lang] };
    const u = this.ui, set = (k, v) => v && this.style.setProperty(k, v);
    set("--aav-accent", c.accent); set("--aav-text", c.text); set("--aav-bar", c.bar); set("--aav-round", c.round === false ? "8px" : c.round && "50%");
    if (/^#[0-9a-f]{6}$/i.test(c.accent)) set("--aav-ink", ink(c.accent));
    for (const e of this.shadowRoot.querySelectorAll("[data-t]")) e.title = e.ariaLabel = this.#t[e.dataset.t];
    for (const e of this.shadowRoot.querySelectorAll("[data-w]")) e.textContent = this.#t[e.dataset.w];
    u.back.hidden = u.on.hidden = !this.#show.skip;
    u.mute.hidden = u.vol.hidden = !this.#show.volume;
    u.full.hidden = !this.#show.full;
    this.shadowRoot.querySelector(".m-speed").hidden = !this.#show.speed;
    this.shadowRoot.querySelectorAll(".m-subs").forEach(e => { e.hidden = !this.#show.subtitles; });
    u.logo.hidden = !c.logo; if (c.logo) u.logo.src = c.logo;
  }
  get words() { return this.#t; }

  /** Opens a film, or a list of them to play one after another: addresses, or Files chosen on this device. */
  async open(what) {
    this.#list = Array.isArray(what) ? what : [what];
    return this.#pick(0);
  }
  /** Goes to a film in the list. */
  go(i, play = !this.paused) { if (i in this.#list) return this.#pick(i, play); }
  next() { return this.go(this.#at + 1, true); }
  previous() { if (this.currentTime > 5 || !this.#at) { this.currentTime = 0; return; } return this.go(this.#at - 1, true); }
  get index() { return this.#at; }
  async #pick(i, play) {
    this.#at = i;
    const what = this.#list[i];
    this.close();
    const turn = this.#load, u = this.ui;
    this.#say(this.#t.opening);
    this.dispatchEvent(new Event("change"));
    try {
      const from = typeof what === "string" ? await remote(what) : local(what);
      const film = await open(from);
      if (turn !== this.#load) return;
      this.#film = film; this.#from = from;
      u.canvas.style.aspectRatio = film.w + "/" + film.h;
      this.#draw = screen(u.canvas, film.w, film.h);
      if (film.sound[1]) {
        const a = new Audio();
        a.preload = "auto"; a.volume = u.vol.value; a.muted = this.#muted;
        a.src = this.#url = URL.createObjectURL(await from.blob(...film.sound));
        if (turn !== this.#load) { URL.revokeObjectURL(a.src); return; }
        a.defaultPlaybackRate = a.playbackRate = this.#rate;
        a.onerror = () => { this.#now = this.currentTime; this.#audio = null; }; // carry on without sound
        this.#audio = a;
      }
      const code = Uint8Array.from(atob(WASM), c => c.charCodeAt(0));
      const url = URL.createObjectURL(new Blob([`(${worker})()`], { type: "text/javascript" }));
      const n = Math.max(1, Math.min(film.w * film.h > 1.5e6 ? 8 : 4, (navigator.hardwareConcurrency || 2) - 1, film.groups.length));
      await Promise.all(Array.from({ length: n }, (_, i) => new Promise((ok, no) => {
        const w = new Worker(url);
        this.#crew.push(w);
        w.onerror = () => no(Error("This browser could not start the player."));
        w.onmessage = ({ data }) => data.ready ? ok() : this.#got(i, data);
        w.postMessage({ wasm: code, w: film.w, h: film.h });
      })));
      URL.revokeObjectURL(url);
      if (turn !== this.#load) return;
      this.#about();
      u.seek.max = this.duration;
      u.bar.hidden = u.big.hidden = false;
      u.before.hidden = u.next.hidden = this.#list.length < 2;
      this.#say();
      this.#jump(0);
      this.#tick(turn);
      this.dispatchEvent(new Event("loadedmetadata"));
      if (play || this.#early || this.hasAttribute("autoplay")) this.play();
    } catch (e) {
      if (turn !== this.#load) return;
      this.close();
      this.#say(e.message || "This film could not be opened.");
      this.dispatchEvent(new CustomEvent("error", { detail: e.message }));
    }
  }
  /** Fills in the title, the subtitles, the chapters and the phone's or keyboard's media keys. */
  #about() {
    const d = this.#film.details, u = this.ui, title = d.title || this.#from.name.replace(/\.vav$/i, ""), by = [d.artist, d.album, d.year].filter(Boolean).join(" · ");
    u.title.textContent = title; u.by.textContent = by;
    u.top.hidden = !this.#show.title;
    this.#subs = (Array.isArray(d.subtitles) ? d.subtitles : []).map(s => ({ name: s.label || this.#language(s.lang), text: String(s.text) }));
    this.#listSubs(-1);
    const c = Array.isArray(d.chapters) ? d.chapters : [];
    this.shadowRoot.querySelector(".m-chapters").hidden = !c.length;
    u.chapters.replaceChildren(...c.map((c, i) => new Option(`${clock(c.at)}  ${c.title || this.#t.chapter + " " + (i + 1)}`, c.at)));
    this.#cover = this.#film.cover && URL.createObjectURL(this.#film.cover);
    if ("mediaSession" in navigator && globalThis.MediaMetadata) {
      const m = navigator.mediaSession;
      m.metadata = new MediaMetadata({ title, artist: d.artist || "", album: d.album || "", artwork: this.#cover ? [{ src: this.#cover }] : [] });
      const on = (k, f) => { try { m.setActionHandler(k, f); } catch {} };
      on("play", () => this.play()); on("pause", () => this.pause());
      on("seekbackward", () => { this.currentTime -= 10; }); on("seekforward", () => { this.currentTime += 10; });
      on("previoustrack", this.#list.length > 1 ? () => this.previous() : null); on("nexttrack", this.#list.length > 1 ? () => this.next() : null);
    }
  }
  #language(code) { try { return new Intl.DisplayNames([document.documentElement.lang || "en"], { type: "language" }).of(code); } catch { return code || "?"; } }
  #listSubs(pick) {
    this.ui.which.replaceChildren(new Option(this.#t.off, -1), ...this.#subs.map((s, i) => new Option(s.name, i)));
    this.subtitles(pick);
  }
  /** Shows subtitles number i, or none with -1. */
  subtitles(i) { this.#cues = this.#subs[i] ? cues(this.#subs[i].text) : []; this.#line = null; this.ui.which.value = i in this.#subs ? i : -1; }
  /** Adds subtitles from the text of an SRT or WebVTT file, and shows them. */
  addSubtitles(text, name = "+") { this.#subs.push({ name, text }); this.#listSubs(this.#subs.length - 1); }
  /** Title, artist, album, year, genre, description, chapters. */
  get details() { return this.#film?.details ?? {}; }
  get cover() { return this.#cover; }

  close() {
    this.#load++;
    this.#crew.forEach(w => w.terminate());
    this.#audio?.pause();
    if (this.#url) URL.revokeObjectURL(this.#url);
    if (this.#cover) URL.revokeObjectURL(this.#cover);
    this.#crew = []; this.#jobs = []; this.#ready.clear(); this.#film = this.#audio = this.#url = this.#cover = null;
    this.#playing = false; this.#now = 0; this.#shown = -1; this.#late = 0; this.#cues = []; this.#subs = [];
    for (const k of ["bar", "big", "top", "menu", "subs"]) this.ui[k].hidden = true;
    this.#buttons();
    this.#say();
  }
  get duration() { return this.#film ? this.#film.pictures / this.#film.fps : 0; }
  get paused() { return !this.#playing; }
  get videoWidth() { return this.#film?.w ?? 0; }
  get videoHeight() { return this.#film?.h ?? 0; }
  /** Pictures left out because the computer was too busy. */
  get late() { return this.#late; }
  get currentTime() { return this.#audio && !this.#audio.ended && !this.#stuck ? this.#audio.currentTime : this.#now; }
  set currentTime(s) { if (this.#film) this.#jump(Math.min(Math.max(0, s || 0), Math.max(0, this.duration - 1 / this.#film.fps))); }
  get volume() { return +this.ui.vol.value; }
  set volume(v) { v = Math.min(1, Math.max(0, v)); this.ui.vol.value = v; if (this.#audio) this.#audio.volume = v; }
  get muted() { return this.#muted; }
  set muted(m) { this.#muted = !!m; if (this.#audio) this.#audio.muted = m; const b = this.ui.mute; b.innerHTML = m ? MUTE : LOUD; b.title = b.ariaLabel = m ? this.#t.sound : this.#t.mute; }
  get playbackRate() { return this.#rate; }
  set playbackRate(v) { this.#rate = v = Math.min(4, Math.max(.25, v || 1)); this.ui.speed.value = v; if (this.#audio) this.#audio.defaultPlaybackRate = this.#audio.playbackRate = v; }
  get loop() { return this.ui.loop.checked; }
  set loop(v) { this.ui.loop.checked = v; }
  play() {
    this.#early = !this.#film; // too early: it starts when the film is open
    if (!this.#film) return;
    if (this.currentTime >= this.duration - 1.5 / this.#film.fps) this.#jump(0);
    this.#playing = true; this.#stuck = true; // the first pictures may not be ready yet
    this.ui.big.hidden = true;
    this.#buttons(); this.#awake();
    this.dispatchEvent(new Event("play"));
  }
  pause() {
    this.#early = false;
    if (!this.#film) return;
    this.#now = this.currentTime;
    this.#playing = false; this.#stuck = false;
    this.#audio?.pause();
    this.#buttons(); this.#awake();
    this.dispatchEvent(new Event("pause"));
  }
  fullscreen() {
    if (performance.now() - this.#turned < 600) return; // a key or mouse that bounces
    this.#turned = performance.now();
    document.fullscreenElement ? document.exitFullscreen() : this.requestFullscreen?.();
  }

  #menu(open) { this.ui.menu.hidden = !open; this.ui.more.ariaExpanded = open; if (open) this.ui.menu.querySelector("label:not([hidden]) select,input")?.focus(); this.#awake(); }
  #say(t) { this.ui.say.hidden = !t; this.ui.say.firstChild.textContent = t || ""; }
  #buttons() { const b = this.ui.play; b.innerHTML = this.#playing ? PAUSE : PLAY; b.title = b.ariaLabel = this.#playing ? this.#t.pause : this.#t.play; }
  #awake() {
    this.ui.all.classList.remove("away"); this.style.cursor = "";
    clearTimeout(this.#hide);
    this.#hide = setTimeout(() => { if (this.#playing && this.ui.menu.hidden) { this.ui.all.classList.add("away"); this.style.cursor = "none"; } }, 2500);
  }

  #group(i) { const g = this.#film.groups; let a = 0, b = g.length - 1; while (a < b) { const m = (a + b + 1) >> 1; if (g[m].first <= i) a = m; else b = m - 1; } return a; }
  #jump(s) {
    this.#now = s;
    if (this.#audio) { this.#audio.pause(); this.#audio.currentTime = s; }
    this.#want = Math.min(this.#film.pictures - 1, Math.floor(s * this.#film.fps + 1e-3));
    const g = this.#group(this.#want);
    // Keep what is already here if the jump is a short one forwards.
    if (this.#ready.has(this.#want)) { this.#drop(this.#want); }
    else {
      this.#ready.clear();
      this.#crew.forEach(w => w.postMessage({ stop: 1 }));
      this.#jobs = this.#crew.map(() => null);
      this.#turn = g;
    }
    this.#stuck = true; this.#shown = -1;
    this.#hire();
  }
  get #limit() { return Math.max(8, Math.floor(ahead(this.#film.w * this.#film.h * 1.5) / (this.#film.w * this.#film.h * 1.5) / this.#crew.length)); }
  /** Gives each idle worker the next group. */
  #hire() {
    const f = this.#film;
    this.#jobs.forEach((j, i) => {
      if (j || this.#turn >= f.groups.length) return;
      const g = f.groups[this.#turn++], job = { id: Math.random() + 1, last: g.first + g.count - 1, held: 0 }, load = this.#load;
      this.#jobs[i] = job;
      this.#from.read(g.at, g.size).then(data => {
        if (load === this.#load && this.#jobs[i] === job) this.#crew[i].postMessage({ job: job.id, data, check: g.check, first: g.first, from: this.#want, room: this.#limit }, [data]);
      }, () => { if (load === this.#load) this.#say(this.#t.lost); });
    });
  }
  #got(i, d) {
    const j = this.#jobs[i];
    if (!j || j.id !== d.job) return;
    if (d.px) {
      if (d.i < this.#want) { this.#crew[i].postMessage({ job: j.id, more: 1 }); return; }
      this.#ready.set(d.i, { px: d.px, i, job: j.id });
    } else {
      if (d.bad) { // show what comes after the damage
        this.#say(this.#t.damaged);
        setTimeout(() => this.#say(), 3000);
        const last = [...this.#ready.keys()].filter(k => k <= j.last).pop();
        if (this.#want <= j.last && last === undefined) { this.#jobs[i] = null; this.#jump((j.last + 1.01) / this.#film.fps); return; }
        this.#want = Math.max(this.#want, j.last);
      }
      this.#jobs[i] = null;
      this.#hire();
    }
  }
  #drop(before) {
    for (const [k, p] of this.#ready) if (k < before) { this.#ready.delete(k); this.#crew[p.i].postMessage({ job: p.job, more: 1 }); }
  }
  #tick(turn) {
    if (turn !== this.#load) return;
    requestAnimationFrame(() => this.#tick(turn));
    const f = this.#film, t = performance.now(), gone = (t - this.#then) / 1000;
    this.#then = t;
    if (this.#stuck) {
      // Start once a little is ready, so it does not stop again at once.
      const need = this.#playing ? Math.min(f.pictures - this.#want, Math.ceil(f.fps / 3), this.#limit) : 1;
      let have = 0;
      while (have < need && this.#ready.has(this.#want + have)) have++;
      if (have >= need) {
        this.#stuck = false; this.#say();
        if (this.#playing && this.#audio) this.#audio.play().catch(() => this.pause());
      } else if (!this.#ready.has(this.#want)) return;
    } else if (this.#playing) {
      // Sound is the clock. Without sound, or after it ends, the computer's own clock takes over.
      if (this.#audio && !this.#audio.ended) this.#now = Math.max(this.#now - .25, this.#audio.currentTime);
      else this.#now += Math.min(gone, .25) * this.#rate;
      const next = Math.floor(this.#now * f.fps + 1e-3);
      if (next >= f.pictures) {
        if (this.loop && this.#list.length < 2) { this.#jump(0); return; }
        this.pause(); this.#now = this.duration; this.ui.big.hidden = false; this.#awake();
        this.dispatchEvent(new Event("ended"));
        if (this.#at + 1 < this.#list.length) this.next(); else if (this.loop) this.go(0, true);
        return;
      }
      if (next > this.#want) {
        if (!this.#ready.has(next)) {
          // Not ready: wait for it, sound too.
          const there = [...this.#ready.keys()].filter(k => k > this.#want && k < next).pop();
          this.#want = there ?? this.#want + 1;
          this.#now = this.#want / f.fps;
          if (this.#audio && !this.#audio.ended) { this.#audio.pause(); this.#audio.currentTime = this.#now; }
          this.#stuck = true;
        } else { this.#late += next - this.#want - 1; this.#want = next; }
      }
    }
    if (this.#shown !== this.#want) {
      const p = this.#ready.get(this.#want);
      if (p) { this.#draw(p.px); this.#shown = this.#want; this.#drop(this.#want); this.dispatchEvent(new Event("timeupdate")); }
    }
    const now = this.currentTime, line = this.#cues.filter(c => c.from <= now && now < c.to).map(c => c.text).join("\n");
    if (line !== this.#line) { this.#line = line; this.ui.subs.hidden = !line; write(this.ui.subs.firstChild, line); }
    if (!this.#seeking) this.ui.seek.value = this.currentTime;
    this.ui.time.textContent = clock(this.currentTime) + " / " + clock(this.duration);
    this.ui.seek.ariaValueText = this.ui.time.textContent;
  }
}
customElements.define("aav-player", AAVPlayer);
})();
