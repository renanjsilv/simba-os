-- Keep only your personal keybinding overrides here. Add new bindings or
-- unbind defaults before replacing them.

-- See current bindings and descriptions:
--   simba menu keybindings --print

-- To disable every Simba default binding, set this in
-- ~/.config/compositor/compositor.lua before require("default.compositor.simba"), then add
-- only the bindings you want below:
--   simba_default_bindings = false

-- To disable all preinstalled app/webapp bindings, set:
--   simba_preinstalled_bindings = false

-- Add a new binding.
-- o.bind("SUPER + SHIFT + R", "SSH", "alacritty -e ssh your-server")

-- Change an existing binding by unbinding it first, then binding the key again.
-- This example changes SUPER+SPACE from the launcher to the Simba root menu.
-- simba.unbind("SUPER + SPACE")
-- o.bind("SUPER + SPACE", "Simba menu", "simba-menu toggle root")

-- Disable a default binding without replacing it.
-- simba.unbind("SUPER + SHIFT + B")

-- Logitech MX Keys examples:
-- o.bind("SUPER + SHIFT + S", nil, "simba-capture-screenshot")
-- o.bind("SUPER + H", nil, "voxtype record toggle")
-- o.bind("SUPER + PERIOD", nil, "simba-shell shell toggle simba.emojis")
