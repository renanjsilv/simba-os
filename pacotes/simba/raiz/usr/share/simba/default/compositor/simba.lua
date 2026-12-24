-- Simba Simba setup: helpers, defaults, and current theme overrides.

require("default.compositor.helpers")
local require_optional = require("default.compositor.require_optional")

-- Use Simba defaults, but don't edit these directly.
require("default.compositor.autostart")
if _G.simba_default_bindings ~= false then
  require("default.compositor.bindings.media")
  require("default.compositor.bindings.clipboard")
  require("default.compositor.bindings.tiling")
  require("default.compositor.bindings.utilities")
  require("default.compositor.bindings.voxtype")
  require_optional.module("default.compositor.bindings.applications")
  -- Ctrl + roda sobre a área de trabalho: ícones maiores/menores (ficou fora da lista e parou)
  require_optional.module("default.compositor.bindings.area-de-trabalho")
end
require("default.compositor.envs")
require("default.compositor.looknfeel")
require("default.compositor.input")
require("default.compositor.windows")

-- Current theme overrides.
require_optional.module("simba.current.theme.compositor")
