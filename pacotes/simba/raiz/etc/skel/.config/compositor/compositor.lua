
-- Simba's bootstrap keeps path setup out of this user config.
dofile((os.getenv("SIMBA_PATH") or "/usr/share/simba") .. "/default/compositor/bootstrap.lua")

-- Disable all Simba default bindings. Add your own in compositor/bindings.lua.
-- simba_default_bindings = false
--
-- Or disable only bindings for Simba's preinstalled apps/web apps while
-- keeping core window-manager bindings:
-- simba_preinstalled_bindings = false

-- Load Simba defaults.
require("default.compositor.simba")

-- Put your personal overrides in these files. They're loaded after Simba's
-- defaults so package updates can improve the defaults without rewriting your
-- ~/.config/compositor files.
require("compositor.monitors")
require("compositor.input")
require("compositor.bindings")
require("compositor.looknfeel")
require("compositor.autostart")

-- Toggle config flags dynamically.
require("default.compositor.toggles")

-- Add any other personal Simba configuration below.
-- o.window("qemu", { workspace = "5" })

