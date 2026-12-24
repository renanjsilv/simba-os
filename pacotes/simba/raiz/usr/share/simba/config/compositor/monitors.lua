-- List current monitors and supported resolutions with: simbactl monitors all

local simba_gdk_scale = 2
local simba_monitor_scale = "auto"

simba.env("GDK_SCALE", tostring(simba_gdk_scale))
simba.monitor({ output = "", mode = "preferred", position = "auto", scale = simba_monitor_scale })

-- Configure a specific monitor.
-- simba.monitor({ output = "DP-2", mode = "2560x1440@144", position = "0x0", scale = 1 })

-- Portrait/rotated secondary monitor (transform: 1 = 90°, 3 = 270°).
-- simba.monitor({ output = "DP-2", mode = "preferred", position = "auto", scale = 1, transform = 1 })
