// UI of the web app. The Rust side (src/lib.rs, built into pkg/) does the work.
import init, { Login, Session, render_report, render_cards, render_details } from "./pkg/my_web.js";

const $ = (id) => document.getElementById(id);
// `login`: a login in progress (server found); `session`: logged in.
let login, session;

// The home screen and the deck each have a status line.
function status(text) {
  $("status").textContent = $("deck-status").textContent = text;
}

// Runs a task with the controls disabled, but those of class "live" (cancel
// buttons, and the deck's chevrons, whose state go() sets); errors go to the
// status line.
async function run(task) {
  const controls = document.querySelectorAll("button:not(.live), input, select");
  controls.forEach((c) => (c.disabled = true));
  try {
    await task();
  } catch (e) {
    // Network errors carry a JS stack: first line here, all of it in the console.
    console.error(e);
    status(`✗ ${String(e.message ?? e).split("\n")[0]}`);
  } finally {
    controls.forEach((c) => (c.disabled = false));
  }
}

// The panels of the home screen; one shows at a time.
const PANELS = ["login", "oauth", "password", "verify", "recovery", "sas", "session"];
function show(panel) {
  for (const p of PANELS) $(p).hidden = p !== panel;
}

// Shows `panel`, by default the sign-in form or, once logged in, the period form.
function showAccount(panel) {
  show(panel ?? (session ? "session" : "login"));
  $("account").hidden = !session;
  if (session) $("user-id").textContent = session.user_id;
}

// The deck screen: the share cards in a carousel. `cards`: render_cards'
// output, each with a blob URL; `details`: render_details' output; `name`:
// the CLI's file name prefix (`my-year-2026`, `my-life`); `current`: index of
// the card shown; `open`: whether the details sheet is up.
const track = document.querySelector("#deck .track");
let cards = [];
let details = [];
let name;
let current = 0;
let open = false;

// `note`: a short line shown next to the period, e.g. "2 rooms skipped".
function showReport(statsJson, note = "") {
  const deck = JSON.parse(render_cards(statsJson));
  details = JSON.parse(render_details(statsJson));
  const html = render_report(statsJson, "html");
  const md = render_report(statsJson, "md");
  const { scope, account, coverage } = JSON.parse(statsJson);

  // Same file names as the CLI.
  const { type, key } = scope;
  name = type === "life" ? "my-life" : `my-${type}-${key}`;
  download("dl-stats", statsJson, "application/json", `stats-${key}.json`);
  download("dl-html", html, "text/html", `${name}.html`);
  download("dl-md", md, "text/markdown", `${name}.md`);
  $("deck-period").textContent = type === "life" ? "All time" : `${type[0].toUpperCase()}${type.slice(1)} ${key}`;
  const displayName = document.createElement("b");
  displayName.textContent = account.display_name ?? "";
  $("deck-account").replaceChildren(displayName, ` ${account.user_id}`);
  const utds = coverage.undecrypted_events;
  $("deck-notes").replaceChildren(
    ...[note, utds && `${utds} UTD${utds > 1 ? "s" : ""}`].filter(Boolean).map((text) => {
      const span = document.createElement("span");
      span.className = "note";
      span.textContent = text;
      return span;
    }),
  );

  cards.forEach((card) => URL.revokeObjectURL(card.url));
  cards = deck.map((card) => ({ ...card, url: URL.createObjectURL(new Blob([card.svg], { type: "image/svg+xml" })) }));
  // Card 9 is one figure; the switch picks its variant.
  const shown = cards.filter((card) => card.slug !== "9-terminal");
  track.replaceChildren(
    ...shown.map(() => {
      const figure = document.createElement("figure");
      figure.className = "card";
      figure.tabIndex = -1; // focus returns here when the details close
      figure.append(new Image());
      return figure;
    }),
  );
  shown.forEach((card, i) => showCard(track.children[i], card));
  showVariant("9-poster");
  document.querySelector("#deck .dots").replaceChildren(
    ...shown.map((_, i) => {
      const dot = document.createElement("button");
      dot.type = "button";
      dot.dataset.i = i;
      dot.setAttribute("aria-label", `Card ${i + 1}`);
      return dot;
    }),
  );

  closeSheet(false);
  $("deck-status").textContent = "";
  $("home").hidden = true;
  $("deck").hidden = false;
  track.style.scrollBehavior = "auto";
  go(0);
  track.style.scrollBehavior = "";
}

function showCard(figure, { slug, url, alt }) {
  figure.dataset.slug = slug;
  const img = figure.querySelector("img");
  img.src = url;
  img.alt = alt;
}

function showVariant(slug) {
  showCard(track.querySelector('[data-slug^="9-"]'), cards.find((card) => card.slug === slug));
  for (const b of $("variant").children) b.setAttribute("aria-pressed", b.dataset.slug === slug);
}
$("variant").addEventListener("click", (ev) => {
  const b = ev.target.closest("button");
  if (b) showVariant(b.dataset.slug);
});

function setCurrent(i) {
  const moved = i !== current;
  current = i;
  [...track.children].forEach((figure, k) => figure.classList.toggle("on", k === i));
  for (const dot of document.querySelectorAll("#deck .dots button")) dot.setAttribute("aria-current", +dot.dataset.i === i);
  for (const arrow of document.querySelectorAll("#deck [data-step]")) {
    arrow.disabled = +arrow.dataset.step < 0 ? i === 0 : i === track.children.length - 1;
  }
  const summary = track.children[i].dataset.slug.startsWith("9-");
  $("hint").hidden = summary;
  $("variant").hidden = !summary;
  // The sheet follows the card; card 9 has no details.
  if (open && moved) summary ? closeSheet() : showDetails();
}

// Scrolls card `i` to the centre and makes it current.
function go(i) {
  i = Math.max(0, Math.min(track.children.length - 1, i));
  const figure = track.children[i];
  track.scrollTo({ left: figure.offsetLeft - (track.clientWidth - figure.offsetWidth) / 2 });
  setCurrent(i);
}

// Swipes scroll the track natively; once it settles, the card nearest the centre is current.
let settle;
track.addEventListener(
  "scroll",
  () => {
    clearTimeout(settle);
    settle = setTimeout(() => {
      const mid = track.scrollLeft + track.clientWidth / 2;
      const distance = (figure) => Math.abs(figure.offsetLeft + figure.offsetWidth / 2 - mid);
      const nearest = [...track.children].reduce((best, figure, k, all) => (distance(figure) < distance(all[best]) ? k : best), 0);
      if (nearest !== current) setCurrent(nearest);
    }, 40);
  },
  { passive: true },
);

$("deck").addEventListener("click", (ev) => {
  const step = ev.target.closest("[data-step]");
  const dot = ev.target.closest(".dots button");
  const figure = ev.target.closest(".card");
  if (step) go(current + +step.dataset.step);
  else if (dot) go(+dot.dataset.i);
  else if (figure && figure !== track.children[current]) go([...track.children].indexOf(figure));
  // Tapping the current card toggles its details, unless the tap ended a swipe.
  else if (figure && performance.now() - lastSwipe > 400) open ? closeSheet() : openSheet();
});

document.addEventListener("keydown", (ev) => {
  if ($("deck").hidden || ev.altKey || ev.ctrlKey || ev.metaKey || $("actions").matches(":popover-open")) return;
  if (ev.key === "Escape" && open) return closeSheet();
  // In the sheet's tabs, arrows switch tabs.
  if (ev.target.closest("details, input, select, textarea")) return;
  if (ev.key === "ArrowLeft") go(current - 1);
  else if (ev.key === "ArrowRight") go(current + 1);
  else if (ev.key === "ArrowDown" && !open) openSheet();
  // ↑ scrolls the details back to the top first.
  else if (ev.key === "ArrowUp" && open && $("dbody").scrollTop <= 0) closeSheet();
  else return;
  ev.preventDefault();
});

// The details sheet: down opens, up closes.
// Open, the card shrinks above it to scale --s, so that it stays in view.
function showDetails() {
  const { title, html } = details.find((d) => d.slug === track.children[current].dataset.slug);
  $("dtitle").textContent = title;
  $("dbody").innerHTML = html; // render_details' output: its text is escaped
  $("dbody").scrollTop = 0;
  hideTip();
  // A chart value shows in #tip at once, not in the native <title> tooltip's delay.
  for (const title of $("dbody").querySelectorAll("[data-period] > title")) {
    title.parentElement.dataset.tip = title.textContent;
    title.parentElement.setAttribute("aria-label", title.textContent);
    title.remove();
  }
}

function setScale() {
  const card = track.children[current].offsetHeight + 24;
  const room = innerHeight * 0.4 - document.querySelector(".deckbar").offsetHeight - 54;
  $("deck").style.setProperty("--s", Math.max(0.25, Math.min(1, room / card)));
}
addEventListener("resize", () => open && setScale());

function openSheet() {
  if (open || $("deck").hidden || track.children[current].dataset.slug.startsWith("9-")) return;
  open = true;
  showDetails();
  setScale();
  $("deck").classList.add("open");
  $("sheet").inert = false;
  $("hint").setAttribute("aria-expanded", "true");
  $("close").focus({ preventScroll: true });
}

function closeSheet(refocus = true) {
  if (!open) return;
  open = false;
  hideTip();
  $("deck").classList.remove("open");
  $("sheet").inert = true;
  $("hint").setAttribute("aria-expanded", "false");
  if (refocus) track.children[current].focus({ preventScroll: true });
}

$("hint").addEventListener("click", openSheet);
$("close").addEventListener("click", () => closeSheet());

// A vertical swipe on the card or a drag of the sheet's edge: up opens, down
// closes. Horizontal swipes stay native scrolling (the track's touch-action:
// pan-x cancels the pointer when the browser takes them over).
let swipe;
let lastSwipe = -Infinity;
for (const el of [track, $("hint")]) {
  el.addEventListener("pointerdown", (ev) => (swipe = { x: ev.clientX, y: ev.clientY }));
}
addEventListener("pointercancel", () => (swipe = undefined));
addEventListener("pointerup", (ev) => {
  if (!swipe) return;
  const dx = ev.clientX - swipe.x;
  const dy = ev.clientY - swipe.y;
  swipe = undefined;
  // Any drag, a horizontal mouse drag included, is not a tap on the card.
  if (Math.abs(dx) > 10 || Math.abs(dy) > 10) lastSwipe = performance.now();
  if (Math.abs(dy) <= 40 || Math.abs(dy) <= 1.5 * Math.abs(dx)) return;
  dy < 0 ? openSheet() : closeSheet();
});
document.querySelector("#deck .stage").addEventListener(
  "wheel",
  (ev) => {
    if (ev.deltaY >= 20 && ev.deltaY > Math.abs(ev.deltaX)) openSheet();
  },
  { passive: true },
);

// Dragging the sheet's head down: the sheet follows, and closes past 70 px.
let dragFrom;
$("shead").addEventListener("pointerdown", (ev) => {
  if (!ev.target.closest("button")) dragFrom = ev.clientY;
});
addEventListener("pointermove", (ev) => {
  if (dragFrom === undefined) return;
  $("sheet").style.transition = "none";
  $("sheet").style.transform = `translateY(${Math.max(0, ev.clientY - dragFrom)}px)`;
});
addEventListener("pointerup", (ev) => {
  if (dragFrom === undefined) return;
  const dy = ev.clientY - dragFrom;
  dragFrom = undefined;
  $("sheet").style.transition = $("sheet").style.transform = "";
  if (dy > 70) closeSheet();
});

// Linked hover: a period's marks light up in every chart of the details.
const highlight = (key) => {
  for (const el of $("dbody").querySelectorAll("[data-period]")) el.classList.toggle("hl", el.dataset.period === key);
};
// The hovered mark's value, just above the pointer and kept in the viewport.
// Text, highlight and size change only with the mark; a move only places it.
let tipMark = null;
let tipWidth, tipHeight;
function showTip(ev) {
  const mark = ev.target.closest("[data-tip]");
  const tip = $("tip");
  if (mark !== tipMark) {
    tipMark = mark;
    highlight(mark?.dataset.period);
    tip.hidden = !mark;
    if (!mark) return;
    tip.textContent = mark.dataset.tip;
    [tipWidth, tipHeight] = [tip.offsetWidth, tip.offsetHeight];
  }
  if (!mark) return;
  tip.style.left = `${Math.max(4, Math.min(innerWidth - tipWidth - 4, ev.clientX - tipWidth / 2))}px`;
  tip.style.top = `${Math.max(4, ev.clientY - tipHeight - 12)}px`;
}
function hideTip() {
  tipMark = null;
  $("tip").hidden = true;
  highlight();
}
$("dbody").addEventListener("pointerover", showTip);
$("dbody").addEventListener("pointermove", showTip);
// A tapped mark's value stays until the next tap elsewhere, a scroll, a card change or the sheet closing.
$("dbody").addEventListener("pointerout", (ev) => ev.pointerType === "touch" || hideTip());
$("dbody").addEventListener("scroll", hideTip, { passive: true });
addEventListener("pointerdown", (ev) => ev.target.closest("[data-tip]") || hideTip());

// Card actions, on the card shown (card 9: the variant shown). The PNG is
// drawn when the menu opens, so Copy and Share run within the click's user
// activation.
const shownCard = () => cards.find((card) => card.slug === track.children[current].dataset.slug);
const action = (act) => $("actions").querySelector(`[data-act="${act}"]`);
action("copy").hidden = !window.ClipboardItem;
action("share").hidden = !navigator.canShare?.({ files: [new File([], "card.png", { type: "image/png" })] });
let png;
$("actions").addEventListener("toggle", (ev) => {
  if (ev.newState !== "open") return;
  // Just above the button, right-aligned with it.
  const button = $("cardbtn").getBoundingClientRect();
  const menu = $("actions");
  menu.style.left = `${Math.max(8, button.right - menu.offsetWidth)}px`;
  menu.style.top = `${Math.max(8, button.top - menu.offsetHeight - 8)}px`;
  png = svgToPng(shownCard().svg);
});
$("actions").addEventListener("click", (ev) => {
  const act = ev.target.closest("button")?.dataset.act;
  if (!act) return;
  $("actions").hidePopover();
  const { slug, svg } = shownCard();
  const file = `${name}-card-${slug}`;
  run(async () => {
    if (act === "copy") {
      // The promise itself: Safari needs the write within the click.
      await navigator.clipboard.write([new ClipboardItem({ "image/png": png })]);
      status("Copied");
    } else if (act === "png") {
      saveBlob(await png, `${file}.png`);
    } else if (act === "svg") {
      saveBlob(new Blob([svg], { type: "image/svg+xml" }), `${file}.svg`);
    } else {
      const files = [new File([await png], `${file}.png`, { type: "image/png" })];
      // Closing the share sheet is not an error.
      await navigator.share({ files }).catch((e) => {
        if (e.name !== "AbortError") throw e;
      });
    }
  });
});

$("dl-cards").addEventListener("click", () =>
  run(async () => {
    for (const { slug, svg } of cards) saveBlob(await svgToPng(svg), `${name}-card-${slug}.png`);
  }),
);
$("downloads").addEventListener("click", (ev) => {
  if (ev.target.closest("a, button")) $("downloads").open = false;
});

// SVG text to a 1080x1920 PNG, drawn locally.
async function svgToPng(svg) {
  const url = URL.createObjectURL(new Blob([svg], { type: "image/svg+xml" }));
  try {
    const img = new Image();
    img.src = url;
    await img.decode();
    const canvas = document.createElement("canvas");
    canvas.width = 1080;
    canvas.height = 1920;
    canvas.getContext("2d").drawImage(img, 0, 0, 1080, 1920);
    return await new Promise((resolve, reject) =>
      canvas.toBlob((b) => (b ? resolve(b) : reject(new Error("PNG export failed"))), "image/png"),
    );
  } finally {
    URL.revokeObjectURL(url);
  }
}

function saveBlob(blob, filename) {
  const a = document.createElement("a");
  a.href = URL.createObjectURL(blob);
  a.download = filename;
  a.click();
  setTimeout(() => URL.revokeObjectURL(a.href), 10000);
}

$("deck-back").addEventListener("click", () => {
  closeSheet(false);
  $("deck").hidden = true;
  $("home").hidden = false;
});

// Local blob link: the file never leaves the browser.
function download(id, text, type, filename) {
  const a = $(id);
  if (a.href) URL.revokeObjectURL(a.href);
  a.href = URL.createObjectURL(new Blob([text], { type }));
  a.download = filename;
}

// Deletes the IndexedDB databases of past sessions: a logout (its databases
// are still open until the reload) or a failed login.
async function deleteStaleStores(keep) {
  for (const { name } of (await indexedDB.databases?.()) ?? []) {
    if (name.startsWith("matrix-year-") && !(keep && name.startsWith(keep))) {
      indexedDB.deleteDatabase(name);
    }
  }
}

// One field, as on MAS's login page: a user ID or a server. The homeserver
// then says how to log in: OAuth 2.0 (MAS) or a password.
$("login").addEventListener("submit", (ev) => {
  ev.preventDefault();
  const { id } = ev.target.elements;
  run(async () => {
    status("Finding your homeserver…");
    login = await Login.start(id.value);
    status("");
    if (!login.oauth) {
      // The username field is editable only when a server alone was given.
      const { user } = $("password").elements;
      user.value = login.user_id ?? "";
      user.readOnly = !!login.user_id;
      show("password");
      return;
    }
    show("oauth");
    // Straight to the login page while the click still allows a popup
    // (browsers allow one for a few seconds); else the button opens it.
    const popup = openPopup();
    if (popup) await oauthLogin(popup);
  });
});

// Back to the first form; the abandoned login's store goes at the next load.
for (const back of document.querySelectorAll(".back")) {
  back.addEventListener("click", () => {
    login = undefined;
    status("");
    showAccount();
  });
}

$("password").addEventListener("submit", (ev) => {
  ev.preventDefault();
  const { user, password } = ev.target.elements;
  run(async () => {
    status("Signing in…");
    const newSession = await login.password(user.value, password.value);
    password.value = "";
    await loggedIn(newSession);
  });
});

// The SDK keeps the pending OAuth login in this page's memory, so the
// homeserver's login page opens in a popup. It redirects the popup to
// oauth-callback.html, which sends its URL back here. The popup is opened
// empty during the click: popup blockers allow nothing later.
const openPopup = () => window.open("", "matrix-year-oauth", "popup,width=600,height=700");
$("oauth-start").addEventListener("click", () => {
  const popup = openPopup();
  run(() => oauthLogin(popup));
});

async function oauthLogin(popup) {
  if (!popup) throw new Error("Popup blocked: allow popups for this site");
  try {
    status("Opening the login page…");
    const url = await login.oauth_url();
    const callback = oauthCallback();
    popup.location.href = url;
    status("Log in in the popup…");
    const callbackUrl = await callback;
    status("Signing in…");
    await loggedIn(await login.finish_oauth(callbackUrl));
  } finally {
    popup.close();
  }
}

// The callback URL from oauth-callback.html, or an error on Cancel.
// BroadcastChannel rather than window.opener: the login page may sever the
// opener (Cross-Origin-Opener-Policy). For the same reason popup.closed can't
// tell whether the user closed the popup, hence the Cancel button.
function oauthCallback() {
  return new Promise((resolve, reject) => {
    const channel = new BroadcastChannel("matrix-year-oauth");
    const cancel = $("oauth-cancel");
    const done = () => {
      channel.close();
      cancel.hidden = true;
      cancel.onclick = null;
    };
    channel.onmessage = (ev) => {
      done();
      resolve(ev.data);
    };
    cancel.onclick = () => {
      done();
      reject(new Error("Login cancelled"));
    };
    cancel.hidden = false;
  });
}

async function loggedIn(newSession) {
  session = newSession;
  login = undefined;
  status("");
  showAccount((await session.needs_verification()) ? "verify" : undefined);
}

// Verification, as in Element X's "Confirm your identity": another device
// (emojis) or the recovery key. No identity reset (golden rule 2).
$("verify-key").addEventListener("click", () => show("recovery"));
$("recovery-back").addEventListener("click", () => show("verify"));

$("recovery").addEventListener("submit", (ev) => {
  ev.preventDefault();
  const { key } = ev.target.elements;
  run(async () => {
    status("Verifying…");
    await session.recover(key.value);
    key.value = "";
    status("✓ Device verified");
    showAccount();
  });
});

function sasText(title, text) {
  $("sas-title").textContent = title;
  $("sas-text").textContent = text;
}

// Emoji (SAS) verification: this app sends the request to the user's other
// devices; one of them accepts it and shows the same 7 emojis.
$("verify-device").addEventListener("click", () => {
  run(async () => {
    sasText("Open the app on another verified device", "Waiting to accept request…");
    show("sas");
    const cancelled = new Promise((resolve) => ($("sas-cancel").onclick = () => resolve()));
    let verified = false;
    try {
      verified = await session.verify_with_emoji(compareEmojis, cancelled);
      status(verified ? "✓ Device verified" : "Verification cancelled");
    } finally {
      $("sas-match").hidden = $("sas-mismatch").hidden = true;
      $("sas-emojis").replaceChildren();
      showAccount(verified ? undefined : "verify");
    }
  });
});

// Shows the 7 [symbol, description] pairs; resolves to whether the user says
// they match the other device's.
function compareEmojis(emojis) {
  $("sas-emojis").replaceChildren(
    ...emojis.map(([symbol, description]) => {
      const li = document.createElement("li");
      const b = document.createElement("b");
      b.textContent = symbol;
      li.append(b, description);
      return li;
    }),
  );
  sasText("Compare emojis", "Confirm that the emojis below match those shown on your other device.");
  $("sas-match").hidden = $("sas-mismatch").hidden = false;
  return new Promise((resolve) => {
    const answer = (match) => () => {
      $("sas-match").hidden = $("sas-mismatch").hidden = true;
      if (match) sasText("Compare emojis", "Waiting for the other device…");
      resolve(match);
    };
    $("sas-match").onclick = answer(true);
    $("sas-mismatch").onclick = answer(false);
  });
}

$("skip").addEventListener("click", () => {
  status("Unverified: encrypted messages won't be counted.");
  showAccount();
});

// The period picker: native inputs whose values are window strings (2026,
// 2026-03, 2026-W12, 2026-03-15); "life" needs none. Browsers without a month
// or week picker show a text field, prefilled in the same format.
const pad = (n) => String(n).padStart(2, "0");
function isoWeek(d) {
  // An ISO week belongs to the year of its Thursday.
  const t = new Date(Date.UTC(d.getFullYear(), d.getMonth(), d.getDate() + 4 - (d.getDay() || 7)));
  const week = Math.ceil(((t - Date.UTC(t.getUTCFullYear(), 0, 1)) / 864e5 + 1) / 7);
  return `${t.getUTCFullYear()}-W${pad(week)}`;
}
function periodInput(kind) {
  const input = $("crawl").elements.window;
  const now = new Date();
  const [type, value] = {
    year: ["number", now.getFullYear()],
    month: ["month", `${now.getFullYear()}-${pad(now.getMonth() + 1)}`],
    week: ["week", isoWeek(now)],
    day: ["date", `${now.getFullYear()}-${pad(now.getMonth() + 1)}-${pad(now.getDate())}`],
  }[kind] ?? ["text", ""];
  input.type = type;
  input.value = value;
  input.placeholder = value;
  input.required = kind !== "life";
  $("which").hidden = kind === "life";
}
$("crawl").elements.kind.addEventListener("change", (ev) => periodInput(ev.target.value));

$("crawl").addEventListener("submit", (ev) => {
  ev.preventDefault();
  const { kind, window: which } = ev.target.elements;
  const scope = kind.value === "life" ? "life" : which.value.trim();
  run(async () => {
    status("Syncing room list…");
    $("crawl-title").textContent = `Scanning your rooms for ${kind.value === "life" ? "all time" : scope}`;
    $("crawl-count").textContent = "";
    $("crawl-bar").removeAttribute("value");
    $("room-log").replaceChildren();
    $("room-failed").replaceChildren();
    $("crawl-progress").hidden = false;
    // Like the CLI: one bar for the rooms, then the rooms in progress, each
    // with how far back it got towards the window start, then failures.
    // Room IDs the user skipped; the crawl checks it between batches.
    const skip = new Set();
    const rooms = roomList(skip);
    const timer = setInterval(rooms.render, 250);
    try {
      let skipped = 0;
      const stats = await session.crawl(scope, (progress) => {
        status(progress.phase ?? "");
        // While member lists are read, the bar counts them instead of the rooms crawl.
        const [done, total] = progress.members ?? [progress.done, progress.total];
        $("crawl-count").textContent = `${done} of ${total} rooms`;
        $("crawl-bar").max = Math.max(total, 1);
        $("crawl-bar").value = done;
        skipped = progress.skipped;
        rooms.update(progress);
      }, skip);
      const note = skipped ? `${skipped} room${skipped > 1 ? "s" : ""} skipped` : "";
      status(`✓ Scanned ${scope}${note && ` - ${note}`}`);
      showReport(stats, note);
    } finally {
      clearInterval(timer);
    }
  });
});

// The rooms in progress. A room shows once in progress for SHOW_AFTER_MS:
// most finish at once and would make the list bounce. Rows update in place.
// After SKIP_AFTER_MS a room offers Skip, which adds it to `skip`.
const SHOW_AFTER_MS = 1000;
const SKIP_AFTER_MS = 10_000;
function roomList(skip) {
  let last;
  const rows = new Map(); // room id → { since, li }
  function render() {
    if (!last) return;
    const now = performance.now();
    const ids = new Set(last.rooms.map((room) => room.id));
    for (const [id, row] of rows) {
      if (ids.has(id)) continue;
      row.li?.remove();
      rows.delete(id);
    }
    for (const room of last.rooms) {
      let row = rows.get(room.id);
      if (!row) rows.set(room.id, (row = { since: now }));
      if (now - row.since < SHOW_AFTER_MS) continue;
      row.li ??= $("room-log").appendChild(roomRow(room.id, skip));
      fillRoom(row.li, room, last.window_start, !!last.members);
      // A member list is one request: nothing to skip.
      row.li.querySelector("button").hidden = !!last.members || now - row.since < SKIP_AFTER_MS;
    }
    $("room-failed").replaceChildren(
      ...last.failed.map((text) => {
        const li = document.createElement("li");
        li.className = "failed";
        li.textContent = text;
        return li;
      }),
    );
  }
  return { render, update: (progress) => ((last = progress), render()) };
}

// A room in progress: its name, events seen and the oldest date reached, with
// a bar from its newest event back to the window start (none for all time).
const day = (ts) => new Date(ts).toLocaleDateString(undefined, { year: "numeric", month: "short", day: "numeric" });
function roomRow(id, skip) {
  const li = document.createElement("li");
  const reached = document.createElement("span");
  reached.className = "note num";
  const button = document.createElement("button");
  button.type = "button";
  button.className = "link live";
  button.textContent = "Skip";
  button.hidden = true;
  button.onclick = () => {
    skip.add(id);
    button.disabled = true;
    button.textContent = "Skipping…";
  };
  li.append(document.createElement("span"), reached, button, document.createElement("progress"));
  return li;
}
function fillRoom(li, { name, oldest_ts, newest_ts, events }, start, members) {
  const [label, reached, , bar] = li.children;
  label.textContent = name;
  reached.textContent = members
    ? "reading member list…"
    : oldest_ts
      ? `${events} events - back to ${day(oldest_ts)}`
      : "starting…";
  bar.hidden = !(start != null && oldest_ts && newest_ts > start);
  if (bar.hidden) return;
  bar.max = newest_ts - start;
  bar.value = Math.min(newest_ts - oldest_ts, bar.max);
}

$("logout").addEventListener("click", () => {
  if (!confirm(`Log out ${session.user_id}? This removes this device and its data from this browser.`)) return;
  run(async () => {
    await session.logout();
    location.reload();
  });
});

$("stats-file").addEventListener("change", (ev) => {
  const file = ev.target.files[0];
  if (!file) return;
  run(async () => {
    status(`Report from ${file.name}`);
    showReport(await file.text());
  });
});

await init();
status("");
periodInput("year");
await run(async () => {
  session = await Session.restore();
  await deleteStaleStores(session?.store);
});
showAccount();
