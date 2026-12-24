# Simba Shell: Bar and Idle

Read this before changing the status bar, notifications,
widgets, or idle/lock behavior.

The bar, notification daemon, settings panel, and assorted overlays all are
part of one native program, `simba-barra` (Rust). `simba-shell` sends it requests.

```
~/.config/simba/shell.json             # User overrides: bar, plugins, idle
$SIMBA_PATH/config/simba/shell.json  # Canonical defaults
```

The shell hot-reloads `shell.json` on save — no restart needed for layout
changes. `idle.screensaver` and `idle.lock` are seconds since user idle began.

**Commands:** `simba restart shell`, `simba refresh shell`

## Bar Layout

Use the `simba bar` group to move and manage widgets:

```bash
simba bar move simba.clock --section right
```

For layout edits beyond what the commands cover, edit the bar configuration
in `~/.config/simba/shell.json`; it hot-reloads on save.

## Widgets

Widgets are built in; there is no third-party plugin system. List them with
`simba-plugin-catalog`, and show or hide one with `simba plugin enable <id>` /
`simba plugin disable <id>`.

## Idle and Lock

Set `idle.screensaver` and `idle.lock` in `~/.config/simba/shell.json`,
in seconds since user idle began. Example: "lock after ten minutes" means
setting `idle.lock` to `600`.
