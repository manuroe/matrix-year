# [my] — My year, on Matrix

`matrix-year` (CLI: `my`) generates a **year-in-review** for your Matrix account: activity stats, highlights, and maybe fun insights.

## ✨ What do you get?

From your Matrix account, `my` generates:

- 📄 **Markdown report**
- 📊 **JSON stats**

HTML and GIF recaps are planned.

Examples of stats:
- Messages sent, active days, peak periods
- Activity by hour and weekday
- Top rooms (DMs, private and public) and messages by room type
- Reactions your messages received
- Rooms you created during the year

> **Note:** `my` also supports monthly, weekly, daily, and life-to-date reports. See [examples/](examples/) for sample outputs.

## 🚀 CLI usage

```bash
my login               # add a Matrix account
my 2026                # crawl 2026, write stats, render Markdown
```

Or step by step:

```bash
my crawl 2026          # incremental & resumable; writes .my/accounts/<account>/stats-2026.json
my render --stats .my/accounts/<account>/stats-2026.json --output reports
```

Full reference: [docs/CLI.md](docs/CLI.md).

## 📐 Stable stats model

- Spec: [docs/stats_spec.md](docs/stats_spec.md)
- JSON Schema (Draft-07): [docs/stats_schema.json](docs/stats_schema.json)
- Renderer-agnostic

## 🤝 Contributing / Agents

See [AGENTS.md](AGENTS.md).
