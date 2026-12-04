#!/usr/bin/env python3
"""Modo Distribuível: imprime (formato -ef do mksquashfs, com -wildcards) tudo de <pasta> que
NÃO está na lista do que pode entrar. Uso: permitir-home.py <pasta> <lista> <prefixo>"""
import fnmatch
import os
import re
import sys

pasta, lista, prefixo = sys.argv[1], sys.argv[2], sys.argv[3]
permitidos = []
for linha in open(lista, encoding="utf-8"):
    linha = linha.strip()
    if linha and not linha.startswith("#"):
        permitidos.append(linha.strip("/").split("/"))


def casa(partes, padrao):
    return len(padrao) >= len(partes) and all(
        fnmatch.fnmatchcase(a, b) for a, b in zip(partes, padrao))


def escapar(s):
    return re.sub(r"([*?\[\]\\])", r"\\\1", s)


def andar(rel):
    try:
        nomes = sorted(os.listdir(os.path.join(pasta, *rel)))
    except OSError:
        return
    for n in nomes:
        p = rel + [n]
        if any(len(a) == len(p) and casa(p, a) for a in permitidos):
            continue                       # liberado: entra inteiro
        if any(len(a) > len(p) and casa(p, a) for a in permitidos) and \
                os.path.isdir(os.path.join(pasta, *p)) and not os.path.islink(os.path.join(pasta, *p)):
            andar(p)                       # algo lá dentro é liberado
            continue
        print(prefixo + "/".join(escapar(x) for x in p))


andar([])
