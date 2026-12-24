# Simba OS: planos de fundo animados (simba-fundo). Liga as capas animado-*.png às pastas de
# fundos dos temas; saem os papéis fixos que viraram animados (pixel-cidade/chuva/floresta/
# montanhas). Quem usava um deles passa para o animado equivalente.
command -v simba-papeis >/dev/null && simba-papeis >/dev/null 2>&1
bg="$HOME/.local/state/simba/current/background"
fixo="$HOME/.local/state/simba/papel-definido"
atual=$(readlink "$bg" 2>/dev/null)
case $(basename "${atual:-x}") in
  *pixel-cidade.png) novo=animado-cidade-lua ;;
  *pixel-chuva.png) novo=animado-janela-chuva ;;
  *pixel-montanhas.png) novo=animado-montanhas-lua ;;
  *pixel-floresta.png) novo=animado-claro-floresta ;;
  *) novo= ;;
esac
if [[ -n $novo && -f /usr/share/backgrounds/simba/$novo.png ]]; then
  ln -nsf "/usr/share/backgrounds/simba/$novo.png" "$bg"
  [[ -f $fixo ]] && printf '%s\n' "/usr/share/backgrounds/simba/$novo.png" >"$fixo"
  command -v simba-shell >/dev/null && simba-shell -q background set "/usr/share/backgrounds/simba/$novo.png" >/dev/null 2>&1
elif [[ -L $bg && ! -e $bg ]] && command -v simba-theme-bg-next >/dev/null; then
  simba-theme-bg-next >/dev/null 2>&1
fi
true
