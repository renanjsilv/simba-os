local paths = require("default.compositor.paths")
local require_optional = require("default.compositor.require_optional")

-- GUM environment variables for styling purposes.
require_optional.module("simba.current.theme.gum_env")

-- Cursor size.
simba.env("XCURSOR_SIZE", "24")

-- Force all apps to use Wayland.
simba.env("GDK_BACKEND", "wayland,x11,*")
simba.env("QT_QPA_PLATFORM", "wayland;xcb")
simba.env("QT_QPA_PLATFORMTHEME", "gtk3")
simba.env("MOZ_ENABLE_WAYLAND", "1")
simba.env("ELECTRON_OZONE_PLATFORM_HINT", "wayland")
simba.env("OZONE_PLATFORM", "wayland")
simba.env("XDG_SESSION_TYPE", "wayland")

-- Allow better support for screen sharing (Google Meet, Discord, etc).
simba.env("XDG_CURRENT_DESKTOP", "Simba")
simba.env("XDG_SESSION_DESKTOP", "Simba")

-- Use XCompose file.
simba.env("XCOMPOSEFILE", paths.home .. "/.XCompose")

-- simbactl setenv doesn't reach keybind dispatcher env; use simba.env.
simba.env("SIMBA_PATH", paths.simba_path)

local bin_dir = paths.simba_path .. "/bin"
local kept = {}
for entry in (os.getenv("PATH") or "/usr/local/bin:/usr/bin"):gmatch("[^:]+") do
  if entry ~= bin_dir then table.insert(kept, entry) end
end
table.insert(kept, 1, bin_dir)
simba.env("PATH", table.concat(kept, ":"))

-- sudo sem terminal (apps, agentes de IA, scripts do menu) pede a senha numa
-- janela (simba-senha, do pacote simba-apps). simba.env vale já no próximo reload.
local askpass = io.open("/usr/bin/simba-senha", "r")
if askpass then
  askpass:close()
  simba.env("SUDO_ASKPASS", "/usr/bin/simba-senha")
end

-- Hardware-specific environment.
require("default.compositor.nvidia")

simba.config({
  xwayland = {
    force_zero_scaling = true,
  },

  ecosystem = {
    no_update_news = true,
    no_donation_nag = true,
  },
})
