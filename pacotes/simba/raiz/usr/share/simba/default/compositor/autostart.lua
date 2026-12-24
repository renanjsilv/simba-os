simba.on("compositor.start", function()

  -- Slow app launch fix -- set systemd vars before starting session services.
  simba.exec_cmd("systemctl --user import-environment $(env | cut -d'=' -f 1)")
  simba.exec_cmd("dbus-update-activation-environment --systemd --all")

  simba.exec_cmd("simba-provision-first-run")
  simba.exec_cmd("simba-powerprofiles-init")
  simba.exec_cmd(o.launch("simba-compositor-monitor-watch"))
  simba.exec_cmd(o.launch("udiskie --automount --no-notify --no-tray"))

  -- Run post-boot hooks after startup config has loaded.
  simba.exec_cmd("sleep 2 && simba-hook post-boot")
end)
