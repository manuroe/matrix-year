// UI of the web app. The Rust side (src/lib.rs, built into pkg/) does the work.
import init, { Login, Session, render_report } from "./pkg/my_web.js";

const $ = (id) => document.getElementById(id);
// `login`: a login in progress (server found); `session`: logged in.
let login, session;

function status(text) {
  $("status").textContent = text;
}

// Runs a task with the controls disabled, but those of class "live" (cancel
// buttons); errors go to the status line.
async function run(task) {
  const controls = document.querySelectorAll("button:not(.live), input");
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
  $("oauth").hidden = true;
  $("password").hidden = true;
  $("verify").hidden = true;
  $("session").hidden = !session;
  if (session) $("user-id").textContent = session.user_id;
}

function showReport(statsJson) {
  const html = render_report(statsJson, "html");
  const md = render_report(statsJson, "md");
  // Sandboxed: the report runs no script and cannot reach this page.
  $("report").srcdoc = html;
  $("report").hidden = false;

  // Same file names as the CLI.
  const { type, key } = JSON.parse(statsJson).scope;
  const name = type === "life" ? "my-life" : `my-${type}-${key}`;
  download("dl-stats", statsJson, "application/json", `stats-${key}.json`);
  download("dl-html", html, "text/html", `${name}.html`);
  download("dl-md", md, "text/markdown", `${name}.md`);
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
  const { server, user } = ev.target.elements;
  run(async () => {
    status("Finding the homeserver…");
    login = await Login.start(server.value, user.value);
    $("login").hidden = true;
    $(login.oauth ? "oauth" : "password").hidden = false;
    status("");
  });
});

// Back to the server form; the abandoned login's store goes at the next load.
for (const id of ["oauth-back", "password-back"]) {
  $(id).addEventListener("click", () => {
    login = undefined;
    showAccount();
  });
}

$("password").addEventListener("submit", (ev) => {
  ev.preventDefault();
  const { password } = ev.target.elements;
  run(async () => {
    status("Logging in…");
    const newSession = await login.password(password.value);
    password.value = "";
    await loggedIn(newSession);
  });
});

// The SDK keeps the pending OAuth login in this page's memory, so the
// homeserver's login page opens in a popup. It redirects the popup to
// oauth-callback.html, which sends its URL back here.
$("oauth-start").addEventListener("click", () => {
  // Opened now, empty: popup blockers allow it only during the click.
  const popup = window.open("", "matrix-year-oauth", "popup,width=600,height=700");
  run(async () => {
    if (!popup) throw new Error("The popup was blocked: allow popups for this site");
    try {
      status("Opening your homeserver's login page…");
      const url = await login.oauth_url();
      const callback = oauthCallback();
      popup.location.href = url;
      status("Log in in the popup window…");
      const callbackUrl = await callback;
      status("Logging in…");
      await loggedIn(await login.finish_oauth(callbackUrl));
    } finally {
      popup.close();
    }
  });
});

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
  status(`✓ Logged in as ${session.user_id}`);
  if (await session.needs_verification()) {
    $("oauth").hidden = true;
    $("password").hidden = true;
    $("verify").hidden = false;
  } else {
    showAccount();
  }
}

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

// Emoji (SAS) verification: this app sends the request to the user's other
// devices; one of them accepts it and shows the same 7 emojis.
$("verify-emoji").addEventListener("click", () => {
  run(async () => {
    $("verify").hidden = true;
    $("sas").hidden = false;
    status("Accept the verification request on one of your other devices…");
    const cancelled = new Promise((resolve) => ($("sas-cancel").onclick = () => resolve()));
    let verified = false;
    try {
      verified = await session.verify_with_emoji(compareEmojis, cancelled);
      status(verified ? "✓ Device verified" : "Emoji verification cancelled");
    } finally {
      $("sas").hidden = true;
      $("sas-match").hidden = $("sas-mismatch").hidden = true;
      $("sas-emojis").replaceChildren();
      if (verified) showAccount();
      else $("verify").hidden = false;
    }
  });
});

// Shows the 7 [symbol, description] pairs; resolves to whether the user says
// they match the other device's.
function compareEmojis(emojis) {
  $("sas-emojis").replaceChildren(
    ...emojis.map(([symbol, description]) => {
      const li = document.createElement("li");
      li.textContent = `${symbol} ${description}`;
      return li;
    }),
  );
  status("Do these emojis match the ones on your other device, in the same order?");
  $("sas-match").hidden = $("sas-mismatch").hidden = false;
  return new Promise((resolve) => {
    const answer = (match) => () => {
      $("sas-match").hidden = $("sas-mismatch").hidden = true;
      if (match) status("Waiting for the other device to confirm…");
      resolve(match);
    };
    $("sas-match").onclick = answer(true);
    $("sas-mismatch").onclick = answer(false);
  });
}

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
