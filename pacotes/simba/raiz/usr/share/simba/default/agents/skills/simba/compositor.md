# Simba Configuration

Read this before changing keybindings, monitors, window rules, or any other
Simba (window manager) configuration.

Simba configures Simba in Lua. User files are loaded after Simba's
defaults, so overrides go here:

```
~/.config/compositor/
├── compositor.lua       # Main config (loads Simba defaults, then user files)
├── bindings.lua       # Keybindings
├── monitors.lua       # Display configuration
├── input.lua          # Keyboard/mouse settings
├── looknfeel.lua      # Appearance (gaps, borders, animations)
├── autostart.lua      # Startup applications
└── luz.conf           # Night light schedule
```

**Key behaviors (the `.lua` files):**
- Simba auto-reloads on config save (no restart needed for most changes)
- Use `simbactl reload` to force reload
- After ANY Simba Lua config change, validate with `simbactl reload` followed by `simbactl configerrors`
- If `simbactl configerrors` reports errors, address them and rerun validation until clean or until a real blocker is identified
- Use `simba refresh compositor` to reset the Lua config files to defaults

`luz.conf` (night light schedule) is read by the bar: apply changes with `simba restart luz`, reset with `simba refresh luz`.

## Keybindings

Edit `~/.config/compositor/bindings.lua`. Format:
```lua
o.bind("SUPER + SHIFT + R", "SSH", "alacritty -e ssh your-server")
o.bind("SUPER + B", "Browser", { launch = "chromium" })  -- launch wraps with simba-app
```

View current bindings: `simba menu keybindings --print`

**IMPORTANT: When re-binding an existing key:**

1. First check existing bindings: `simba menu keybindings --print`
2. If the key is already bound, you MUST call `simba.unbind(...)` BEFORE the new `o.bind(...)`
3. Inform the user what the key was previously bound to

Example - rebinding SUPER+F (which is bound to fullscreen by default):
```lua
-- Unbind existing SUPER+F (was: fullscreen)
simba.unbind("SUPER + F")
-- New binding for file manager
o.bind("SUPER + F", "File manager", { launch = "nautilus" })
```

Always tell the user: "Note: SUPER+F was previously bound to fullscreen. I've added an unbind to override it."

## Display/Monitors

Edit `~/.config/compositor/monitors.lua`. Format:
```lua
simba.monitor({ output = "eDP-1", mode = "1920x1080@60", position = "0x0", scale = 1 })
simba.monitor({ output = "HDMI-A-1", mode = "2560x1440@144", position = "1920x0", scale = 1 })
```

List monitors and supported modes: `simbactl monitors all`

## Window Rules

Window rules go in `~/.config/compositor/compositor.lua` or a required Lua module. Prefer Simba's `o.window(match, rules)` helper — see examples in `$SIMBA_PATH/default/compositor/windows.lua` and `$SIMBA_PATH/default/compositor/apps/`. The compositor is Simba's own: only what those files use is guaranteed to exist.
