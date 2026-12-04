// UI of the web app. The Rust side (src/lib.rs, built into pkg/) does the work.
import init, { render_report } from "./pkg/my_web.js";

const $ = (id) => document.getElementById(id);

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
    status(`✗ ${e.message ?? e}`);
  } finally {
    controls.forEach((c) => (c.disabled = false));
  }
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

$("stats-file").addEventListener("change", (ev) => {
  const file = ev.target.files[0];
  if (!file) return;
  run(async () => {
    showReport(await file.text());
    status(`Report from ${file.name}`);
  });
});

await init();
