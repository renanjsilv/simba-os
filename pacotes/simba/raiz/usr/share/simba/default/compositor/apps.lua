-- App-specific tweaks.
local paths = require("default.compositor.paths")
local require_all = require("default.compositor.require_all")

require_all.files(paths.simba_path .. "/default/compositor/apps", "default.compositor.apps")
