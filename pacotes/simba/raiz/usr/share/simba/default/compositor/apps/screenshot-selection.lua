-- Remove the 1px border around the simba-marcar region selection used by screenshots.
simba.layer_rule({ match = { namespace = "selection" }, no_anim = true, animation = "none" })
