#!/bin/bash
# Fotografa o assistente da nuvem, a Central e o login sem abrir nada na tela.
set -u
aqui=$(dirname "$(readlink -f "$0")")
n=$((40 + RANDOM % 50))
gtk4-broadwayd ":$n" >/dev/null 2>&1 & bw=$!
trap 'kill $bw 2>/dev/null' EXIT
sleep 0.4
GDK_BACKEND=broadway BROADWAY_DISPLAY=":$n" timeout ${IA_TIMEOUT:-200} python3 "$aqui/vitrine_nuvem.py" 2>&1 | grep -v "Gtk-WARNING\|Gdk-WARNING\|^$"
