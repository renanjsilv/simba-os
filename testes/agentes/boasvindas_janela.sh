#!/bin/bash
# Roda boasvindas_janela.py sem abrir nada na tela (GTK no Broadway).
set -u
aqui=$(dirname "$(readlink -f "$0")")
porta=$((20000 + RANDOM % 20000)); tela=":$((porta - 8080))"
gtk4-broadwayd --port "$porta" "$tela" >/dev/null 2>&1 & bw=$!
trap 'kill $bw 2>/dev/null' EXIT
sleep 0.5
GDK_BACKEND=broadway BROADWAY_DISPLAY="$tela" timeout 90 python3 "$aqui/boasvindas_janela.py"
