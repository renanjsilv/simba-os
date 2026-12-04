# Simba OS: Configurações sem o log detalhado do Quickshell (debug de PipeWire/rede gravava
# ~36 MB por dia em /run/user, que fica na memória).
h="$HOME/.config/hypr/autostart.lua"
[[ -f $h ]] || exit 0
sed -i 's|qs -c configuracoes -n")$|qs -c configuracoes -n --no-detailed-logs")|' "$h"
true
