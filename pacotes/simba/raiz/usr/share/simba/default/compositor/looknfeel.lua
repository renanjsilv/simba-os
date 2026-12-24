
local active_border_color = { colors = { "rgba(33ccffee)", "rgba(00ff99ee)" }, angle = 45 }
local inactive_border_color = "rgba(595959aa)"

simba.config({
  general = {
    gaps_in = 5,
    gaps_out = 10,
    border_size = 2,

    col = {
      active_border = active_border_color,
      inactive_border = inactive_border_color,
    },

    resize_on_border = false,
    allow_tearing = false,
    layout = "dwindle",
  },

  decoration = {
    rounding = 0,

    shadow = {
      enabled = false,
    },

    blur = {
      enabled = false,
    },
  },

  group = {
    col = {
      border_active = active_border_color,
      border_inactive = inactive_border_color,
    },

    groupbar = {
      font_size = 12,
      font_family = "monospace",
      font_weight_active = "ultraheavy",
      font_weight_inactive = "normal",
      indicator_height = 1,
      indicator_gap = 5,
      height = 22,
      gaps_in = 5,
      gaps_out = 0,
      text_color = "rgb(ffffff)",
      text_color_inactive = "rgba(ffffff90)",
      col = {
        active = "rgba(00000040)",
        inactive = "rgba(00000020)",
      },
      gradients = true,
      gradient_rounding = 0,
      gradient_round_only_edges = false,
    },
  },

  animations = {
    enabled = true,
  },
})

-- Transições do Simba: rápidas no começo e com freio suave no fim (curvas "expo"),
-- para o app aparecer na hora mas sem "pular". Velocidade em décimos de segundo.
simba.curve("easeOutQuint", { type = "bezier", points = { { 0.23, 1 }, { 0.32, 1 } } })
simba.curve("easeInOutCubic", { type = "bezier", points = { { 0.65, 0.05 }, { 0.36, 1 } } })
simba.curve("linear", { type = "bezier", points = { { 0, 0 }, { 1, 1 } } })
simba.curve("almostLinear", { type = "bezier", points = { { 0.5, 0.5 }, { 0.75, 1.0 } } })
simba.curve("quick", { type = "bezier", points = { { 0.15, 0 }, { 0.1, 1 } } })
-- Entrada: dispara e desacelera (ease-out expo).
simba.curve("simbaEntra", { type = "bezier", points = { { 0.16, 1 }, { 0.3, 1 } } })
-- Saída: acelera para fora (ease-in), curta, para fechar não parecer lento.
simba.curve("simbaSai", { type = "bezier", points = { { 0.4, 0 }, { 0.9, 0.4 } } })
-- Movimento/encaixe de janelas e troca de área de trabalho (ease-out suave, sem quique).
simba.curve("simbaMove", { type = "bezier", points = { { 0.2, 0.9 }, { 0.25, 1 } } })

simba.animation({ leaf = "global", enabled = true, speed = 10, bezier = "default" })
simba.animation({ leaf = "border", enabled = true, speed = 5.39, bezier = "easeOutQuint" })
-- Abrir app: cresce de 92% com fade; fechar: encolhe para 92% e some.
simba.animation({ leaf = "windows", enabled = true, speed = 3.5, bezier = "simbaMove" })
simba.animation({ leaf = "windowsIn", enabled = true, speed = 3.2, bezier = "simbaEntra", style = "popin 92%" })
simba.animation({ leaf = "windowsOut", enabled = true, speed = 1.6, bezier = "simbaSai", style = "popin 92%" })
-- Encaixar (Super+setas), maximizar/restaurar e arrastar: desliza suave.
simba.animation({ leaf = "windowsMove", enabled = true, speed = 3.2, bezier = "simbaMove", style = "slide" })
simba.animation({ leaf = "fadeIn", enabled = true, speed = 2.2, bezier = "simbaEntra" })
simba.animation({ leaf = "fadeOut", enabled = true, speed = 1.5, bezier = "simbaSai" })
simba.animation({ leaf = "fade", enabled = true, speed = 3.03, bezier = "quick" })
-- Troca de foco entre apps: a opacidade ativa/inativa muda com fade curto, sem piscar.
simba.animation({ leaf = "fadeSwitch", enabled = true, speed = 2, bezier = "simbaMove" })
simba.animation({ leaf = "fadeDim", enabled = true, speed = 2.5, bezier = "simbaMove" })
simba.animation({ leaf = "layers", enabled = true, speed = 3.81, bezier = "easeOutQuint" })
simba.animation({ leaf = "layersIn", enabled = true, speed = 2.8, bezier = "simbaEntra", style = "fade" })
simba.animation({ leaf = "layersOut", enabled = true, speed = 1.5, bezier = "simbaSai", style = "fade" })
simba.animation({ leaf = "fadeLayersIn", enabled = true, speed = 2, bezier = "simbaEntra" })
simba.animation({ leaf = "fadeLayersOut", enabled = true, speed = 1.4, bezier = "simbaSai" })
-- Áreas de trabalho: desliza com fade parcial (slidefade), rápido.
simba.animation({ leaf = "workspaces", enabled = true, speed = 3.4, bezier = "simbaMove", style = "slidefade 12%" })
simba.animation({ leaf = "specialWorkspace", enabled = true, speed = 3, bezier = "simbaEntra", style = "slidevert" })

simba.config({
  dwindle = {
    preserve_split = true,
    force_split = 2,
  },

  scrolling = {
    column_width = 0.49,
  },

  master = {
    new_status = "master",
  },

  misc = {
    disable_compositor_logo = true,
    disable_splash_rendering = true,
    disable_scale_notification = true,
    focus_on_activate = true,
    anr_missed_pings = 3,
    on_focus_under_fullscreen = 1,
    initial_workspace_tracking = 0,
    -- Let a fresh shell re-acquire the session lock after the lock client
    -- died, so simba-restart-shell can recover the LOCK failsafe.
    allow_session_lock_restore = true,
  },

  cursor = {
    hide_on_key_press = true,
    warp_on_change_workspace = 1,
  },

  binds = {
    hide_special_on_workspace_change = true,
  },
})
