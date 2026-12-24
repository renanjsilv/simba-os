#!/bin/bash
# Fotografa a IA local (sessão sem censura + janela de modelos) sem abrir nada na tela.
set -u
aqui=$(dirname "$(readlink -f "$0")")
n=$((40 + RANDOM % 50))
gtk4-broadwayd ":$n" >/dev/null 2>&1 & bw=$!
trap 'kill $bw 2>/dev/null' EXIT
sleep 0.4
GDK_BACKEND=broadway BROADWAY_DISPLAY=":$n" timeout ${IA_TIMEOUT:-240} python3 "$aqui/vitrine_ia_local.py" 2>&1 | grep -v "Gtk-WARNING\|Gdk-WARNING\|^$"
