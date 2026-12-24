# Simba OS: o navegador padrão passa a ser o Simba Web, que já vem com "Definir como plano de
# fundo" (antes, uma extensão do Brave). Só troca para quem usava o padrão antigo; o Brave e os
# dados dele continuam no computador até a pessoa desinstalar.
if command -v simba-web >/dev/null && [[ $(simba-cmd-default-browser) =~ ^(brave-browser\.desktop)?$ ]]; then
  env -u BROWSER XDG_CURRENT_DESKTOP= xdg-settings set default-web-browser simba-web.desktop
  # ícone fixado na barra e no menu Iniciar: o novo entra no lugar do antigo, sem repetir
  for f in "$HOME/.config/simba/shell.json" "$HOME/.config/configuracoes/preferencias.json"; do
    [[ -f $f ]] && grep -q '"brave-browser"' "$f" || continue
    tmp=$(mktemp "$f.XXXXXX")
    if jq 'walk(if type == "object" and (.fixados | type) == "array" then
             .fixados |= (map(if . == "brave-browser" then "simba-web" else . end)
               | reduce .[] as $i ([]; if index([$i]) then . else . + [$i] end))
           else . end)' "$f" >"$tmp" && [[ -s $tmp ]]; then
      chmod --reference="$f" "$tmp"; mv "$tmp" "$f"
    else
      rm -f "$tmp"
    fi
  done
fi
true
