/** The page inside the web view. It has what React Native lacks: a video decoder, and encryption
 *  that is not slow JavaScript. It opens the pictures, shows them, and turns touches into input.
 *
 *  It is told `{"key": …}` when pictures begin, `{"off": true}` when they stop, `{"fill": …}`
 *  whether to stretch them over the whole phone, `{"hear": …}` whether to play the sound, and
 *  `{"whole": true}` to show all of the picture again; everything else is a sealed piece of a
 *  picture, or sound. It says `ready` with its room in pixels, `felt` for a
 *  vibration, `trouble` with a reason, and otherwise what the computer is to be told. */
export const PAGE = `<!doctype html><html><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1,maximum-scale=1,user-scalable=no">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'">
<style>
html,body{margin:0;height:100%;overflow:hidden;background:#000000;touch-action:none;
-webkit-user-select:none;user-select:none;-webkit-touch-callout:none;-webkit-tap-highlight-color:transparent}
canvas{position:absolute;left:0;top:0;transform-origin:0 0;transition:opacity .2s}
.off{opacity:.35}
p{position:absolute;inset:0;margin:0;display:flex;align-items:center;justify-content:center;
color:#a3b4bf;font:16px system-ui}
</style></head><body><canvas width="2" height="2" class="off"></canvas><p>Opening the screen…</p><script>
"use strict";
const canvas = document.querySelector("canvas"), words = document.querySelector("p");
const draw = canvas.getContext("2d", { alpha: false, desynchronized: true });
const native = window.ReactNativeWebView;
const say = (m) => native ? native.postMessage(JSON.stringify(m)) : parent.postMessage(JSON.stringify(m), "*");
const limit = (v, low, high) => Math.min(high, Math.max(low, v));

// Where the picture is
let filled = false, zoom = 1, left = 0, top_ = 0, wide = 0, high = 0, asked = "";
const LARGEST = 6;
function place() {
  const W = innerWidth, H = innerHeight;
  let fit = Math.min(W / canvas.width, H / canvas.height);
  // Text stays sharp when a picture that nearly fits is not scaled.
  const exact = 1 / devicePixelRatio;
  if (fit > exact && fit < exact * 1.02) fit = exact;
  const x = (filled ? W / canvas.width : fit) * zoom, y = (filled ? H / canvas.height : fit) * zoom;
  wide = canvas.width * x;
  high = canvas.height * y;
  left = wide <= W ? (W - wide) / 2 : limit(left, W - wide, 0);
  top_ = high <= H ? (H - high) / 2 : limit(top_, H - high, 0);
  canvas.style.transform = "translate(" + left + "px," + top_ + "px) scale(" + x + "," + y + ")";
}
function room() {
  // Zoomed in, more pixels show more.
  const dense = devicePixelRatio * (zoom > 1.3 ? 2 : 1);
  const size = (v) => Math.round(limit(v * dense, 1, 8000));
  return { w: size(innerWidth), h: size(innerHeight) };
}
let settling, across = innerWidth;
function resized() {
  // Turning the phone starts over with the whole picture. The keyboard only takes height.
  if (across !== innerWidth) { across = innerWidth; zoom = 1; }
  place();
  clearTimeout(settling);
  settling = setTimeout(() => {
    const now = room();
    if (!now.w || !now.h || asked === now.w + " " + now.h) return;
    asked = now.w + " " + now.h;
    say({ t: "room", ...now });
  }, 300);
}
addEventListener("resize", resized);
// Some phones tell the new size before it is there.
new ResizeObserver(resized).observe(document.documentElement);

// Pictures
let decoder, codec = "", stamp = 0, shown = 0, unanswered = 0, software = false, started = false, since = [];
function close() {
  if (decoder && decoder.state !== "closed") decoder.close();
  decoder = undefined;
  codec = "";
}
function trouble(reason) {
  close();
  started = false;
  say({ t: "trouble", s: String(reason) });
}
function failed(reason) {
  if (software || !since) return trouble(reason);
  useSoftware();
}
/** Some video chips take pictures and give none back. */
function useSoftware() {
  software = true;
  close();
  unanswered = 0;
  try { for (const p of since || []) decode(p.whole, p.data); } catch (reason) { trouble(reason); }
}
function prepare(data) {
  // The unit after the first start code says which kind of H.264 follows.
  const kind = "avc1." + [...data.subarray(5, 8)].map((b) => b.toString(16).padStart(2, "0")).join("");
  if (kind === codec) return;
  close();
  const mine = new VideoDecoder({
    output(picture) {
      if (mine === decoder) {
        if (canvas.width !== picture.displayWidth || canvas.height !== picture.displayHeight) {
          canvas.width = picture.displayWidth;
          canvas.height = picture.displayHeight;
          place();
        }
        draw.drawImage(picture, 0, 0);
        unanswered = 0;
        if (!shown++) { canvas.className = ""; words.style.display = "none"; }
      }
      picture.close();
    },
    error(reason) { if (mine === decoder) failed(reason.message); },
  });
  decoder = mine;
  mine.configure({ codec: kind, optimizeForLatency: true, hardwareAcceleration: software ? "prefer-software" : "no-preference" });
  codec = kind;
}
function decode(whole, data) {
  if (whole) prepare(data);
  if (!decoder || decoder.state !== "configured") return;
  decoder.decode(new EncodedVideoChunk({ type: whole ? "key" : "delta", timestamp: stamp++ * 33333, data }));
}
async function show(whole, data) {
  if (whole) started = true;
  if (!started) return;
  if (shown > 60) since = undefined;
  else if (whole) since = [];
  if (since) since.push({ whole, data });
  try {
    decode(whole, data);
    if (++unanswered > 20 && !software && since) useSoftware();
  } catch (reason) { failed(reason); }
  while (decoder && decoder.decodeQueueSize > 1) {
    const mine = decoder;
    const late = await new Promise((done) => {
      const timer = setTimeout(() => done(true), 100);
      mine.ondequeue = () => { clearTimeout(timer); done(false); };
    });
    if (late) break;
  }
}

// Sound: two bytes for the left and two for the right, 48,000 times a second
const HERTZ = 48000, SOON = .08, LATE = .35;
let hears = false, player, until = 0;
function hear(on) {
  hears = on;
  if (on && !player) {
    until = 0;
    try { player = new AudioContext({ sampleRate: HERTZ, latencyHint: "interactive" }); } catch { hears = false; }
  } else if (!on && player) {
    player.close().catch(() => {});
    player = undefined;
  }
}
function play(data) {
  const length = data.length >> 2;
  if (!hears || !length) return;
  if (player.state !== "running") return void player.resume().catch(() => {});
  const now = player.currentTime;
  if (until < now) until = now + SOON;
  // Rather a gap than sound that runs behind the picture.
  if (until > now + LATE) return;
  const piece = player.createBuffer(2, length, HERTZ);
  const values = new DataView(data.buffer, data.byteOffset, length * 4);
  for (const side of [0, 1]) {
    const to = piece.getChannelData(side);
    for (let at = 0; at < length; at++) to[at] = values.getInt16(at * 4 + side * 2, true) / 32768;
  }
  const source = player.createBufferSource();
  source.buffer = piece;
  source.connect(player.destination);
  source.start(until);
  until += length / HERTZ;
}

// What is sealed
let key, count = 0, parts = [];
/** Pictures are shown one after another, while the sound among them goes on. */
let drawing = Promise.resolve();
const bytes = (text) => Uint8Array.fromBase64 ? Uint8Array.fromBase64(text) : Uint8Array.from(atob(text), (c) => c.charCodeAt(0));
async function begin(text) {
  await drawing;
  key = await crypto.subtle.importKey("raw", bytes(text), "AES-GCM", false, ["decrypt"]);
  count = stamp = shown = unanswered = 0;
  parts = [];
  since = [];
  started = false;
  close();
}
async function piece(text) {
  if (!key) return;
  const nonce = new Uint8Array(12);
  new DataView(nonce.buffer).setUint32(8, count++);
  let plain;
  try {
    plain = new Uint8Array(await crypto.subtle.decrypt({ name: "AES-GCM", iv: nonce }, key, bytes(text)));
  } catch {
    key = undefined;
    return trouble("the picture was damaged on its way");
  }
  if (plain[0] & 4) return play(plain.subarray(1));
  parts.push(plain.subarray(1));
  if (!(plain[0] & 2)) return;
  const data = new Uint8Array(parts.reduce((sum, part) => sum + part.length, 0));
  let at = 0;
  for (const part of parts) { data.set(part, at); at += part.length; }
  parts = [];
  const whole = (plain[0] & 1) === 1;
  drawing = drawing.then(() => show(whole, data)).then(() => say({ t: "seen" })).catch(trouble);
}
let work = Promise.resolve();
function heard(event) {
  const text = event.data;
  if (typeof text !== "string") return;
  if (text[0] !== "{") return void (work = work.then(() => piece(text)).catch(trouble));
  const order = JSON.parse(text);
  if (order.key) work = work.then(() => begin(order.key)).catch(trouble);
  if ("fill" in order && filled !== order.fill) { filled = order.fill; zoom = 1; resized(); }
  if ("hear" in order) hear(order.hear);
  if (order.whole) { zoom = 1; resized(); }
  if (order.off) { key = undefined; canvas.className = "off"; }
}
// Android gives messages to the document, everything else to the window.
if (native) document.addEventListener("message", heard);
addEventListener("message", heard);

// Input, once for each picture of the phone at most
let waiting = [], planned = false;
function flush() {
  planned = false;
  for (const m of waiting) {
    if (m.t === "scroll") {
      const near = (v) => limit(Math.round(v * 100) / 100, -2000, 2000);
      m.x = near(m.x); m.y = near(m.y);
      if (!m.x && !m.y) continue;
    }
    say(m);
  }
  waiting = [];
}
function tell(m) {
  const last = waiting[waiting.length - 1];
  if (last && last.t === m.t && m.t === "point") waiting.pop();
  if (last && last.t === m.t && m.t === "scroll") { last.x += m.x; last.y += m.y; }
  else waiting.push(m);
  if (m.t !== "point" && m.t !== "scroll") return flush();
  if (!planned) { planned = true; requestAnimationFrame(flush); }
}
const point = (at) => tell({ t: "point", x: limit((at.x - left) / wide, 0, 1), y: limit((at.y - top_) / high, 0, 1) });
const onPicture = (at) => at.x >= left - 12 && at.x <= left + wide + 12 && at.y >= top_ - 12 && at.y <= top_ + high + 12;
const click = (at, b) => { if (onPicture(at)) { point(at); tell({ t: "click", b }); say({ t: "felt" }); } };

const HOLD = 420, SLOP = 9;
let mode = "", first, last, began = 0, moved = 0, holding, apart = 0, tapped = { x: 0, y: 0, time: -1e9 };
let speed = { x: 0, y: 0 }, movedAt = 0, gliding = 0;
const fingers = (event) => Array.from(event.touches, (t) => ({ x: t.clientX, y: t.clientY }));
const middle = (all) => ({ x: all.reduce((s, t) => s + t.x, 0) / all.length, y: all.reduce((s, t) => s + t.y, 0) / all.length });
const spread = (all) => Math.hypot(all[0].x - all[1].x, all[0].y - all[1].y);
/** The page under the finger goes along with it. */
function scroll(x, y) {
  if (Math.abs(y) > Math.abs(x) * 2) x = 0;
  else if (Math.abs(x) > Math.abs(y) * 2) y = 0;
  const gain = -2.6 / Math.sqrt(zoom);
  tell({ t: "scroll", x: x * gain, y: y * gain });
}
function letGo() {
  clearTimeout(holding);
  if (mode === "drag") tell({ t: "hold", on: false });
}
document.addEventListener("touchstart", (event) => {
  event.preventDefault();
  cancelAnimationFrame(gliding);
  const all = fingers(event);
  if (all.length === 1) {
    [mode, first, last, began, moved] = ["one", all[0], all[0], event.timeStamp, 0];
    speed = { x: 0, y: 0 };
    holding = setTimeout(() => {
      if (mode !== "one" || !onPicture(first)) return;
      mode = "held";
      say({ t: "felt", strong: true });
    }, HOLD);
  } else if (all.length === 2 && (mode === "one" || mode === "slide" || mode === "pan" || mode === "held")) {
    clearTimeout(holding);
    mode = "two";
    first = last = middle(all);
    apart = spread(all);
    moved = 0;
  } else {
    letGo();
    mode = "done";
  }
}, { passive: false });
document.addEventListener("touchmove", (event) => {
  event.preventDefault();
  const all = fingers(event), now = middle(all);
  if (!last || mode === "done") return;
  if (all.length !== (["two", "roll", "pinch"].includes(mode) ? 2 : 1)) return;
  const x = now.x - last.x, y = now.y - last.y;
  const far = Math.hypot(now.x - first.x, now.y - first.y);
  moved = Math.max(moved, far);
  if (mode === "one" && far > SLOP) {
    clearTimeout(holding);
    mode = zoom > 1.01 ? "pan" : "slide";
    // Computers scroll what is under the pointer.
    if (mode === "slide" && onPicture(first)) point(first);
  } else if (mode === "held" && far > SLOP) {
    mode = "drag";
    point(first);
    tell({ t: "hold", on: true });
  } else if (mode === "two") {
    if (Math.abs(spread(all) - apart) > 18) { mode = "pinch"; apart = spread(all); }
    else if (far > SLOP) { mode = "roll"; if (onPicture(first)) point(first); }
    else return;
  }
  last = now;
  if (mode === "pan") {
    left += x; top_ += y;
    place();
  } else if (mode === "drag") point(now);
  else if (mode === "slide" || mode === "roll") {
    const gap = limit(event.timeStamp - movedAt, 4, 40);
    speed.x += (x / gap - speed.x) * .4;
    speed.y += (y / gap - speed.y) * .4;
    scroll(x, y);
  } else if (mode === "pinch") {
    const next = limit(zoom * spread(all) / apart, 1, LARGEST);
    apart = spread(all);
    // What is between the fingers stays there.
    left = now.x - (now.x - x - left) * next / zoom;
    top_ = now.y - (now.y - y - top_) * next / zoom;
    zoom = next;
    resized();
  }
  movedAt = event.timeStamp;
}, { passive: false });
function lifted(event) {
  event.preventDefault();
  if (event.touches.length) {
    if (mode === "drag") { letGo(); mode = "done"; }
    return;
  }
  const quick = event.timeStamp - began < 300, gone = event.type === "touchcancel";
  letGo();
  if (gone) {}
  else if (mode === "one") {
    // The second tap of a double click goes where the first one went.
    const near = event.timeStamp - tapped.time < 350 && Math.hypot(first.x - tapped.x, first.y - tapped.y) < 28;
    const at = near ? tapped : first;
    click(at, "left");
    tapped = { x: at.x, y: at.y, time: event.timeStamp };
  } else if (mode === "held") click(first, "right");
  else if (mode === "two" && quick) click(first, "right");
  else if ((mode === "slide" || mode === "roll") && event.timeStamp - movedAt < 90) {
    let before = performance.now();
    const glide = (now) => {
      const time = limit(now - before, 1, 50), keep = Math.exp(-time / 325);
      before = now;
      scroll(speed.x * time, speed.y * time);
      speed.x *= keep; speed.y *= keep;
      if (Math.hypot(speed.x, speed.y) > .02) gliding = requestAnimationFrame(glide);
    };
    if (Math.hypot(speed.x, speed.y) > .15) gliding = requestAnimationFrame(glide);
  }
  mode = "";
}
document.addEventListener("touchend", lifted, { passive: false });
document.addEventListener("touchcancel", lifted, { passive: false });
document.addEventListener("contextmenu", (event) => event.preventDefault());

if (!window.VideoDecoder || !window.crypto || !crypto.subtle) {
  words.textContent = "";
  trouble("old");
} else {
  const begun = room();
  asked = begun.w + " " + begun.h;
  say({ t: "ready", ...begun });
}
</script></body></html>`;
