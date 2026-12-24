o.bind("SUPER + W", "Close window", simba.dsp.window.close())
o.bind("CTRL + ALT + DELETE", "System menu", "simba-menu toggle system")
o.bind("SUPER + SHIFT + W", "Close all windows", "simba-compositor-window-close-all")

o.bind("SUPER + J", "Toggle window split", simba.dsp.layout("togglesplit"))
o.bind("SUPER + P", "Pseudo window", simba.dsp.window.pseudo())
o.bind("SUPER + T", "Toggle window floating/tiling", simba.dsp.window.float({ action = "toggle" }))
o.bind("SUPER + F", "Full screen", simba.dsp.window.fullscreen({ mode = "fullscreen" }))
o.bind("SUPER + CTRL + F", "Tiled full screen", "simba-compositor-window-tiled-fullscreen-toggle")
o.bind("SUPER + ALT + F", "Full width", simba.dsp.window.fullscreen({ mode = "maximized" }))
o.bind("SUPER + O", "Pop window out (float & pin)", "simba-compositor-window-pop")
o.bind("SUPER + ALT + Home", "Save window width", "simba-compositor-window-width save")
o.bind("SUPER + Home", "Restore window width", "simba-compositor-window-width restore")

o.bind("SUPER + LEFT", "Focus on left window", simba.dsp.focus({ direction = "l" }))
o.bind("SUPER + RIGHT", "Focus on right window", simba.dsp.focus({ direction = "r" }))
o.bind("SUPER + UP", "Focus on above window", simba.dsp.focus({ direction = "u" }))
o.bind("SUPER + DOWN", "Focus on below window", simba.dsp.focus({ direction = "d" }))

for workspace = 1, 10 do
  local key = "code:" .. tostring(workspace + 9)
  o.bind("SUPER + " .. key, "Switch to workspace " .. workspace, simba.dsp.focus({ workspace = tostring(workspace) }))
  o.bind("SUPER + SHIFT + " .. key, "Move window to workspace " .. workspace, simba.dsp.window.move({ workspace = tostring(workspace) }))
  o.bind("SUPER + SHIFT + ALT + " .. key, "Move window silently to workspace " .. workspace, simba.dsp.window.move({ workspace = tostring(workspace), follow = false }))
end

o.bind("SUPER + S", "Toggle scratchpad", simba.dsp.workspace.toggle_special("scratchpad"))
o.bind("SUPER + ALT + S", "Move window to scratchpad", simba.dsp.window.move({ workspace = "special:scratchpad", follow = false }))

o.bind("SUPER + TAB", "Next workspace", simba.dsp.focus({ workspace = "e+1" }))
o.bind("SUPER + SHIFT + TAB", "Previous workspace", simba.dsp.focus({ workspace = "e-1" }))
o.bind("SUPER + CTRL + TAB", "Former workspace", simba.dsp.focus({ workspace = "previous" }))

o.bind("SUPER + SHIFT + ALT + LEFT", "Move workspace to left monitor", simba.dsp.workspace.move({ monitor = "l" }))
o.bind("SUPER + SHIFT + ALT + RIGHT", "Move workspace to right monitor", simba.dsp.workspace.move({ monitor = "r" }))
o.bind("SUPER + SHIFT + ALT + UP", "Move workspace to up monitor", simba.dsp.workspace.move({ monitor = "u" }))
o.bind("SUPER + SHIFT + ALT + DOWN", "Move workspace to down monitor", simba.dsp.workspace.move({ monitor = "d" }))

o.bind("SUPER + SHIFT + LEFT", "Swap window to the left", simba.dsp.window.swap({ direction = "l" }))
o.bind("SUPER + SHIFT + RIGHT", "Swap window to the right", simba.dsp.window.swap({ direction = "r" }))
o.bind("SUPER + SHIFT + UP", "Swap window up", simba.dsp.window.swap({ direction = "u" }))
o.bind("SUPER + SHIFT + DOWN", "Swap window down", simba.dsp.window.swap({ direction = "d" }))

o.bind("ALT + TAB", "Focus on next window", simba.dsp.window.cycle_next())
o.bind("ALT + SHIFT + TAB", "Focus on previous window", simba.dsp.window.cycle_next({ next = false }))
o.bind("ALT + TAB", "Reveal active window on top", simba.dsp.window.bring_to_top())
o.bind("ALT + SHIFT + TAB", "Reveal active window on top", simba.dsp.window.bring_to_top())

o.bind("CTRL + ALT + TAB", "Focus on next monitor", simba.dsp.focus({ monitor = "+1" }))
o.bind("CTRL + ALT + SHIFT + TAB", "Focus on previous monitor", simba.dsp.focus({ monitor = "-1" }))

o.bind("SUPER + code:20", "Expand window left", simba.dsp.window.resize({ x = -100, y = 0, relative = true }))
o.bind("SUPER + code:21", "Shrink window left", simba.dsp.window.resize({ x = 100, y = 0, relative = true }))
o.bind("SUPER + SHIFT + code:20", "Shrink window up", simba.dsp.window.resize({ x = 0, y = -100, relative = true }))
o.bind("SUPER + SHIFT + code:21", "Expand window down", simba.dsp.window.resize({ x = 0, y = 100, relative = true }))

o.bind("SUPER + ALT + code:20", "Expand window left a little", simba.dsp.window.resize({ x = -25, y = 0, relative = true }))
o.bind("SUPER + ALT + code:21", "Shrink window left a little", simba.dsp.window.resize({ x = 25, y = 0, relative = true }))
o.bind("SUPER + SHIFT + ALT + code:20", "Shrink window up a little", simba.dsp.window.resize({ x = 0, y = -25, relative = true }))
o.bind("SUPER + SHIFT + ALT + code:21", "Expand window down a little", simba.dsp.window.resize({ x = 0, y = 25, relative = true }))

o.bind("SUPER + CTRL + code:20", "Expand window left a lot", simba.dsp.window.resize({ x = -300, y = 0, relative = true }))
o.bind("SUPER + CTRL + code:21", "Shrink window left a lot", simba.dsp.window.resize({ x = 300, y = 0, relative = true }))
o.bind("SUPER + CTRL + SHIFT + code:20", "Shrink window up a lot", simba.dsp.window.resize({ x = 0, y = -300, relative = true }))
o.bind("SUPER + CTRL + SHIFT + code:21", "Expand window down a lot", simba.dsp.window.resize({ x = 0, y = 300, relative = true }))

o.bind("SUPER + mouse_down", "Scroll active workspace forward", simba.dsp.focus({ workspace = "e+1" }))
o.bind("SUPER + mouse_up", "Scroll active workspace backward", simba.dsp.focus({ workspace = "e-1" }))

o.bind("SUPER + mouse:272", "Move window", simba.dsp.window.drag(), { mouse = true })
o.bind("SUPER + mouse:273", "Resize window", simba.dsp.window.resize(), { mouse = true })

o.bind("SUPER + G", "Toggle window grouping", simba.dsp.group.toggle())
o.bind("SUPER + ALT + G", "Move active window out of group", simba.dsp.window.move({ out_of_group = true }))

o.bind("SUPER + ALT + LEFT", "Move window to group on left", simba.dsp.window.move({ into_group = "l" }))
o.bind("SUPER + ALT + RIGHT", "Move window to group on right", simba.dsp.window.move({ into_group = "r" }))
o.bind("SUPER + ALT + UP", "Move window to group on top", simba.dsp.window.move({ into_group = "u" }))
o.bind("SUPER + ALT + DOWN", "Move window to group on bottom", simba.dsp.window.move({ into_group = "d" }))

o.bind("SUPER + ALT + TAB", "Next window in group", simba.dsp.group.next())
o.bind("SUPER + ALT + SHIFT + TAB", "Previous window in group", simba.dsp.group.prev())

o.bind("SUPER + CTRL + LEFT", "Move grouped window focus left", simba.dsp.group.prev())
o.bind("SUPER + CTRL + RIGHT", "Move grouped window focus right", simba.dsp.group.next())

o.bind("SUPER + ALT + mouse_down", "Next window in group", simba.dsp.group.next())
o.bind("SUPER + ALT + mouse_up", "Previous window in group", simba.dsp.group.prev())

for index = 1, 5 do
  o.bind("SUPER + ALT + code:" .. tostring(index + 9), "Switch to group window " .. index, simba.dsp.group.active({ index = index }))
end

o.bind("SUPER + SLASH", "Monitor scaling up", "simba-compositor-monitor-scaling up")
o.bind("SUPER + ALT + SLASH", "Monitor scaling down", "simba-compositor-monitor-scaling down")
