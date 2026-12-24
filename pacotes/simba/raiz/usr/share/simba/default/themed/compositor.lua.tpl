local active_border_color = {{ compositor_gradient compositor_active_border accent }}
local inactive_border_color = {{ compositor_gradient compositor_inactive_border rgba(595959aa) }}

simba.config({
  general = {
    col = {
      active_border = active_border_color,
      inactive_border = inactive_border_color,
    },
  },

  group = {
    col = {
      border_active = active_border_color,
      border_inactive = inactive_border_color,
    },
  },
})
