// UI of the web app. The Rust side (src/lib.rs, built into pkg/) does the work.
import init, { Login, Session, render_report, render_cards } from "./pkg/my_web.js";

const $ = (id) => document.getElementById(id);
// `login`: a login in progress (server found); `session`: logged in.
let login, session;

function status(text) {
  $("status").textContent = text;
}

// Runs a task with the controls disabled, but those of class "live" (cancel
// buttons); errors go to the status line.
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

// `note`: a short line shown next to the period, e.g. "2 rooms skipped".
function showReport(statsJson, note = "") {
  const html = render_report(statsJson, "html");
  const md = render_report(statsJson, "md");
  // Sandboxed: the report runs no script and cannot reach this page.
  $("report").srcdoc = html;

  // Same file names as the CLI.
  const { type, key } = JSON.parse(statsJson).scope;
  const name = type === "life" ? "my-life" : `my-${type}-${key}`;
  download("dl-stats", statsJson, "application/json", `stats-${key}.json`);
  download("dl-html", html, "text/html", `${name}.html`);
  download("dl-md", md, "text/markdown", `${name}.md`);
  // The share deck, one SVG file per card, named like the CLI's.
  cards = JSON.parse(render_cards(statsJson)).map(({ slug, svg }) => ({ file: `${name}-card-${slug}.svg`, svg }));
  $("report-period").textContent =
    type === "life" ? "All time" : `${type[0].toUpperCase()}${type.slice(1)} ${key}`;
  $("report-note").textContent = note;

  $("home").hidden = true;
  $("report-view").hidden = false;
}

$("report-close").addEventListener("click", () => {
  $("report-view").hidden = true;
  $("home").hidden = false;
});

// Local blob link: the file never leaves the browser.
let cards = [];
$("dl-cards").addEventListener("click", () => {
  for (const { file, svg } of cards) {
    const a = document.createElement("a");
    a.href = URL.createObjectURL(new Blob([svg], { type: "image/svg+xml" }));
    a.download = file;
    a.click();
    setTimeout(() => URL.revokeObjectURL(a.href), 10000);
  }
});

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
      showReport(stats, note);
      status(`✓ Scanned ${scope}${note && ` - ${note}`}`);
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
    showReport(await file.text());
    status(`Report from ${file.name}`);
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
