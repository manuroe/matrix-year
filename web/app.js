// UI of the web app. The Rust side (src/lib.rs, built into pkg/) does the work.
import init, { Session, render_report } from "./pkg/my_web.js";

const $ = (id) => document.getElementById(id);
let session;

function status(text) {
  $("status").textContent = text;
}

// Runs a task with the controls disabled; errors go to the status line.
async function run(task) {
  const controls = document.querySelectorAll("button, input");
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

function showAccount() {
  $("login").hidden = !!session;
  $("verify").hidden = true;
  $("session").hidden = !session;
  if (session) $("user-id").textContent = session.user_id;
}

function showReport(statsJson) {
  // Markdown for now. Seam for the html renderer: see render_report in src/lib.rs.
  const report = render_report(statsJson);
  $("report").textContent = report;

  // Same file names as the CLI.
  const { type, key } = JSON.parse(statsJson).scope;
  const name = type === "life" ? "my-life" : `my-${type}-${key}`;
  download("dl-stats", statsJson, "application/json", `stats-${key}.json`);
  download("dl-report", report, "text/markdown", `${name}.md`);
  $("downloads").hidden = false;
}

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

$("login").addEventListener("submit", (ev) => {
  ev.preventDefault();
  const { server, user, password } = ev.target.elements;
  run(async () => {
    status("Logging in…");
    session = await Session.login(server.value, user.value, password.value);
    password.value = "";
    status(`✓ Logged in as ${session.user_id}`);
    if (await session.needs_verification()) {
      $("login").hidden = true;
      $("verify").hidden = false;
    } else {
      showAccount();
    }
  });
});

$("verify").addEventListener("submit", (ev) => {
  ev.preventDefault();
  const { key } = ev.target.elements;
  run(async () => {
    status("Unlocking secret storage with the recovery key…");
    await session.recover(key.value);
    key.value = "";
    status("✓ Device verified");
    showAccount();
  });
});

$("skip").addEventListener("click", () => {
  status("⚠ This device stays unverified: other clients may flag it, and encrypted history may not decrypt. Log out and in again to verify it.");
  showAccount();
});

$("crawl").addEventListener("submit", (ev) => {
  ev.preventDefault();
  const scope = ev.target.elements.window.value.trim();
  run(async () => {
    status("Syncing room list…");
    const stats = await session.crawl(scope, (done, total, message) =>
      status(`${done}/${total} ${message}`),
    );
    showReport(stats);
    status(`✓ Crawled ${scope}`);
  });
});

$("logout").addEventListener("click", () => {
  if (!confirm(`Log out ${session.user_id}? This deletes this device and the data crawled in this browser.`)) return;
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
$("crawl").elements.window.value = new Date().getFullYear();
await run(async () => {
  session = await Session.restore();
  await deleteStaleStores(session?.store);
});
showAccount();
