#!/usr/bin/env python3
"""Loja do Simba OS — apps para Linux (Flathub) e Android (F-Droid, Google Play pela Aurora Store e .apk) num só lugar.

    simba-loja                         abre no Início
    simba-loja appstream://<id>        abre a página de um app do Flathub (usado pelo Menu Iniciar)
    simba-loja android://<pacote>      abre a página de um app Android (F-Droid)
    simba-loja buscar <termo>          abre já buscando
    simba-loja instalados|atualizacoes abre nessa aba
"""
import importlib.util
import json
import os
import re
import subprocess
import sys
import threading
import time
import weakref
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

BASE = Path(__file__).resolve().parent
sys.path.insert(0, str(BASE))
sys.path.insert(0, "/usr/share/simba-apps/idiomas")
try:
    from simba_i18n import t as _t, DECIMAL as _DEC  # noqa: E402
except ImportError:  # fora do Simba (testes)
    def _t(s, *a):
        for i, v in enumerate(a, 1):
            s = s.replace(f"%{i}", str(v))
        return s
    _DEC = ","

import gi  # noqa: E402
gi.require_version("Gtk", "4.0")
gi.require_version("Adw", "1")
gi.require_version("Graphene", "1.0")
from gi.repository import Adw, Gdk, Gio, GLib, GObject, Graphene, Gtk, Pango  # noqa: E402
import simba_canto  # noqa: E402,F401  (o canto da janela fecha)

import andamento  # noqa: E402
import fontes  # noqa: E402

APP_ID = os.environ.get("LOJA_APP_ID") or "com.simba.Loja"   # outro id só em testes
APK_DIR = Path(os.environ.get("SIMBA_APK_DIR", "/usr/share/simba-apps/apk"))


def _carregar_apk():
    """Módulo do instalador de APK (apk/app.py) — funções sem interface (Android/Waydroid)."""
    try:
        spec = importlib.util.spec_from_file_location("simba_apk", APK_DIR / "app.py")
        m = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(m)
        return m
    except Exception:  # noqa: BLE001
        return None


apkmod = _carregar_apk()


def _carregar_play():
    """apk/play.py: instala apps da Google Play pela Aurora Store, escondida (sem conta Google)."""
    try:
        sys.path.insert(0, str(APK_DIR))
        spec = importlib.util.spec_from_file_location("simba_play", APK_DIR / "play.py")
        m = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(m)
        return m
    except Exception:  # noqa: BLE001
        return None


playmod = _carregar_play()

CSS = """
/* ---------- estrutura: rail + conteúdo (estilo Fluent / Microsoft Store) */
window.background { background-color: @window_bg_color; }
.loja-conteudo { background-color: @view_bg_color; border-top-left-radius: 16px;
                 border-top: 1px solid alpha(currentColor, .08); border-left: 1px solid alpha(currentColor, .08); }
.loja-conteudo.estreito { border-radius: 0; border-left: none; }
.loja-rail { padding: 8px 6px 12px 6px; background-color: @window_bg_color; }
.loja-rail-item { min-width: 64px; padding: 10px 4px 8px 4px; border-radius: 12px; background: none; box-shadow: none;
                  transition: background-color 200ms ease-out, transform 200ms cubic-bezier(0.34, 1.56, 0.64, 1); }
.loja-rail-item:hover { background: alpha(currentColor, .08); transform: translateX(2px); }
.loja-rail-item:active { background: alpha(currentColor, .14); transform: scale(.93); }
.loja-rail-item.ativo { background: alpha(currentColor, .10); box-shadow: inset 3.5px 0 0 0 @accent_bg_color; }
.loja-rail-item image { transition: transform 280ms cubic-bezier(0.34, 1.56, 0.64, 1), color 200ms ease-out; }
.loja-rail-item:hover image { transform: scale(1.22) translateY(-2px); color: @accent_color; }
.loja-rail-item:active image { transform: scale(.90); }
.loja-rail-item.ativo image { color: @accent_color; }
.loja-rail-rotulo { font-size: 8pt; opacity: .85; transition: opacity 200ms ease-out, transform 200ms ease-out; }
.loja-rail-item:hover .loja-rail-rotulo { opacity: 1; transform: translateY(-1px); }
.loja-rail-item.ativo .loja-rail-rotulo { font-weight: 700; opacity: 1; }
.loja-barra-inferior { padding: 4px 6px; border-top: 1px solid alpha(currentColor, .08); background: @window_bg_color; }
.loja-barra-inferior .loja-rail-item.ativo { box-shadow: inset 0 3px 0 0 @accent_bg_color; }
.loja-badge { background: @accent_bg_color; color: @accent_fg_color; border-radius: 99px; min-width: 16px; min-height: 16px;
              font-size: 7.5pt; font-weight: 800; padding: 0 4px; }
.loja-busca { border-radius: 99px; min-height: 38px; padding: 0 16px; background: alpha(currentColor, .07);
              transition: background-color 200ms ease-out, transform 200ms ease-out; }
.loja-busca:hover { background: alpha(currentColor, .11); transform: translateY(-1px); box-shadow: 0 2px 8px alpha(black, .10); }
.loja-busca:focus-within { background: @view_bg_color; box-shadow: 0 0 0 2px alpha(@accent_bg_color, .75), 0 6px 20px alpha(black, .20); transform: none; }
.loja-marca { font-weight: 800; font-size: 11pt; }

/* ---------- herói do Início */
.loja-heroi { border-radius: 18px; }
.loja-fundo-captura { filter: blur(6px); opacity: .62; transform: scale(1.06); }
.loja-fundo-captura-mini { filter: blur(4px); opacity: .58; transform: scale(1.08); }
.loja-heroi-fundo { background-color: @accent_bg_color;
                    background-image: linear-gradient(125deg, shade(@accent_bg_color, 1.25) 0%, @accent_bg_color 40%, shade(@accent_bg_color, .45) 100%); }
.loja-heroi-veu { background-image: linear-gradient(90deg, alpha(black, .45) 0%, alpha(black, .15) 55%, transparent 100%); }
.loja-heroi-base { background-image: linear-gradient(180deg, transparent 50%, @view_bg_color 100%); }
.loja-heroi-texto { color: white; }
.loja-heroi-nome { font-size: 30pt; font-weight: 900; color: white; text-shadow: 0 2px 10px alpha(black, .45); }
.loja-heroi-resumo { font-size: 13pt; color: alpha(white, .92); text-shadow: 0 1px 6px alpha(black, .5); }
.loja-heroi-icone { filter: drop-shadow(0 10px 24px alpha(black, .45));
                    transition: transform 380ms cubic-bezier(0.34, 1.56, 0.64, 1); }
.loja-heroi:hover .loja-heroi-icone, .loja-heroi-icone:hover { transform: scale(1.08) translateY(-4px) rotate(2deg); filter: drop-shadow(0 18px 36px alpha(black, .60)); }
.loja-heroi .loja-selo, .loja-app-heroi .loja-selo { background: alpha(white, .22); color: white; }
.loja-botao-vidro { background: alpha(white, .18); color: white; border-radius: 99px; padding: 8px 20px;
                    transition: background-color 180ms ease-out, transform 160ms cubic-bezier(0.34, 1.56, 0.64, 1); }
.loja-botao-vidro:hover { background: alpha(white, .32); transform: scale(1.05); }
.loja-botao-vidro:active { transform: scale(.96); }
.loja-miniatura { padding: 0; border-radius: 12px; min-width: 190px; min-height: 110px; background: none;
                  box-shadow: 0 2px 8px alpha(black, .22); outline: none;
                  transition: transform 260ms cubic-bezier(0.34, 1.56, 0.64, 1); }
.loja-miniatura:hover { transform: translateY(-6px) scale(1.05); box-shadow: 0 14px 30px alpha(black, .45); }
.loja-miniatura:active { transform: scale(.97); }
.loja-miniatura.atual { box-shadow: 0 0 0 3px @accent_bg_color, 0 14px 30px alpha(black, .45); transform: translateY(-5px); }
.loja-miniatura-fundo { border-radius: 12px; }
.loja-miniatura-veu { border-radius: 12px; background-image: linear-gradient(180deg, transparent 25%, alpha(black, .65) 100%); }
.loja-miniatura-titulo { color: white; font-weight: 700; font-size: 10pt; text-shadow: 0 1px 4px alpha(black, .6); }
.loja-miniatura-icone { filter: drop-shadow(0 4px 10px alpha(black, .35));
                        transition: transform 300ms cubic-bezier(0.34, 1.56, 0.64, 1); }
.loja-miniatura:hover .loja-miniatura-icone { transform: scale(1.26) rotate(-7deg); filter: drop-shadow(0 8px 18px alpha(black, .6)); }

/* ---------- cartões de app (vertical, estilo Microsoft Store moderno) */
.loja-cartao { padding: 16px 14px 14px 14px; border-radius: 14px; background: @card_bg_color;
               box-shadow: 0 1px 3px alpha(black, .10), 0 0 0 1px alpha(currentColor, .06);
               transition: transform 260ms cubic-bezier(0.34, 1.56, 0.64, 1), background-color 200ms ease-out; }
.loja-cartao:hover { transform: translateY(-6px); background: mix(@card_bg_color, @accent_bg_color, .10);
                     box-shadow: 0 14px 32px alpha(black, .26), 0 0 0 1px alpha(@accent_bg_color, .42); }
.loja-cartao:active { transform: scale(.97); box-shadow: 0 2px 6px alpha(black, .18); }
.loja-cartao:focus-visible { box-shadow: 0 0 0 3px alpha(@accent_bg_color, .6); }
.loja-icone { transition: transform 300ms cubic-bezier(0.34, 1.56, 0.64, 1); }  /* filter/box-shadow animados derrubam o GTK 4.24 */
.loja-cartao:hover .loja-icone { transform: scale(1.16) translateY(-4px) rotate(-2deg); filter: drop-shadow(0 10px 20px alpha(black, .32)); }
.loja-icone:hover { transform: scale(1.22) translateY(-6px) rotate(2deg); filter: drop-shadow(0 14px 26px alpha(black, .42)); }
.loja-cartao-nome { font-weight: 700; font-size: 10.5pt; transition: color 180ms ease-out; }
.loja-cartao:hover .loja-cartao-nome { color: @accent_color; }
.loja-cartao-cat { font-size: 9pt; opacity: .65; }
@keyframes loja-entrar { from { opacity: 0; transform: translateY(12px) scale(.97); } to { opacity: 1; transform: none; } }
.loja-tile { padding: 14px; border-radius: 14px;
             transition: transform 240ms cubic-bezier(0.34, 1.56, 0.64, 1), background-color 200ms ease-out; }
.loja-tile:hover { transform: translateY(-3px) scale(1.02); box-shadow: 0 10px 26px alpha(black, .22); }
.loja-tile image { transition: transform 260ms cubic-bezier(0.34, 1.56, 0.64, 1); }
.loja-tile:hover image { transform: scale(1.18) rotate(-4deg); }
.loja-tile-nome { font-weight: 700; }
.loja-tile-resumo { opacity: .72; font-size: 9.5pt; }
.loja-seta { transition: transform 220ms cubic-bezier(0.34, 1.56, 0.64, 1), background-color 180ms ease-out; }
.loja-seta:hover { transform: scale(1.24); background-color: alpha(currentColor, .15); }
.loja-seta:active { transform: scale(.90); }

/* ---------- textos e blocos */
.loja-secao { font-size: 17pt; font-weight: 800; }
.loja-secao-sub { opacity: .65; }
.loja-ver-tudo { font-weight: 700; color: @accent_color;
                 transition: transform 200ms cubic-bezier(0.34, 1.56, 0.64, 1), color 160ms ease-out; }
.loja-ver-tudo:hover { transform: translateX(4px); }
.loja-selo { border-radius: 99px; padding: 2px 10px; font-size: 8pt; font-weight: 700;
             transition: transform 180ms ease-out; }
.loja-cartao:hover .loja-selo { transform: scale(1.04); }
.loja-selo-linux { background: alpha(@accent_bg_color, .22); }
.loja-selo-android { background: alpha(@success_bg_color, .26); }
.loja-icone-play { border-radius: 22%; }
.loja-selo-play { background: alpha(@warning_bg_color, .28); }
.loja-esqueleto { background: alpha(currentColor, .07); border-radius: 14px; min-height: 92px;
                  animation: loja-pulsar 1.4s ease-in-out infinite; }
@keyframes loja-pulsar { 0% { opacity: .45; } 50% { opacity: 1; } 100% { opacity: .45; } }
.loja-categoria { border-radius: 99px; padding: 7px 16px;
                  transition: transform 220ms cubic-bezier(0.34, 1.56, 0.64, 1), background-color 200ms ease-out; }
.loja-categoria:hover { transform: translateY(-3px) scale(1.04); box-shadow: 0 8px 18px alpha(black, .2); }
.loja-categoria:active { transform: scale(.96); }
.loja-categoria image { transition: transform 260ms cubic-bezier(0.34, 1.56, 0.64, 1), color 200ms ease-out; }
.loja-categoria:hover image { transform: scale(1.26) rotate(-8deg); color: @accent_color; }
.loja-banner { border-radius: 18px; padding: 20px 24px;
               background-image: linear-gradient(120deg, alpha(@success_bg_color, .22), alpha(@accent_bg_color, .16));
               transition: transform 240ms ease-out; }
.loja-banner:hover { transform: translateY(-3px); box-shadow: 0 12px 28px alpha(black, .20); }
.loja-banner image { transition: transform 350ms cubic-bezier(0.34, 1.56, 0.64, 1); }
.loja-banner:hover image { transform: scale(1.20) rotate(8deg); }
.loja-banner-titulo { font-size: 13pt; font-weight: 800; }
.loja-app-heroi { border-radius: 18px; padding: 28px 32px; color: white;
                  background-image: linear-gradient(115deg, @accent_bg_color, shade(@accent_bg_color, .5)); }
.loja-app-heroi .loja-sub { color: alpha(white, .85); opacity: 1; }
.loja-app-nome { font-size: 26pt; font-weight: 900; text-shadow: 0 2px 10px alpha(black, .35); }
.loja-sub { opacity: .7; }
.loja-captura { border-radius: 12px; background: alpha(currentColor, .05);
                transition: transform 260ms cubic-bezier(0.34, 1.56, 0.64, 1); }
.loja-captura:hover { transform: scale(1.025) translateY(-2px); box-shadow: 0 10px 24px alpha(black, .32); }
.loja-aviso { border-radius: 12px; padding: 10px 14px; background: alpha(@warning_bg_color, .16); }
.loja-progresso-texto { font-size: 9pt; opacity: .8; font-feature-settings: "tnum"; }
.loja-etapas { font-size: 8.5pt; }
.loja-etapa { opacity: .45; transition: opacity 250ms ease-out; }
.loja-etapa.feita { opacity: .7; }
.loja-etapa.agora { opacity: 1; font-weight: 700; }
.loja-etapa-seta { opacity: .35; }
.loja-osso { border-radius: 12px; background: alpha(currentColor, .10); animation: loja-pulsar 1.4s ease-in-out infinite; }
.loja-erro-fonte { border-radius: 12px; padding: 8px 14px; background: alpha(@error_bg_color, .12); }

/* ---------- cartão com a cor da marca (faixa do ícone) */
.loja-cartao.loja-cartao-novo { padding: 0; }
.loja-cartao-banda { min-height: 96px; border-radius: 14px 14px 0 0;
                     background-color: alpha(@accent_bg_color, .30);
                     background-image: linear-gradient(135deg, alpha(@accent_bg_color, .45), alpha(@accent_bg_color, .12)); }
.loja-cartao-veu { border-radius: 14px 14px 0 0;
                   background-image: linear-gradient(180deg, alpha(white, .10) 0%, transparent 45%, alpha(@card_bg_color, .55) 100%); }
.loja-cartao-corpo { padding: 10px 14px 14px 14px; }
.loja-cartao .loja-icone { filter: drop-shadow(0 6px 14px alpha(black, .35)); }
.loja-cartao-meta { font-size: 8.5pt; font-weight: 700; opacity: .8; }
.loja-estrela { color: #f5b301; }
.loja-verificado { color: @accent_color; }

/* ---------- entrada em cascata */
.loja-entrada { animation: loja-entrar 460ms cubic-bezier(0.16, 1, 0.3, 1) both; }
.loja-atraso-1 { animation-delay: 40ms; }  .loja-atraso-2 { animation-delay: 80ms; }
.loja-atraso-3 { animation-delay: 120ms; } .loja-atraso-4 { animation-delay: 160ms; }
.loja-atraso-5 { animation-delay: 200ms; } .loja-atraso-6 { animation-delay: 240ms; }
.loja-atraso-7 { animation-delay: 280ms; } .loja-atraso-8 { animation-delay: 320ms; }

/* ---------- coleções editoriais (cartões grandes) */
.loja-vitrine { padding: 0; border-radius: 20px; background: none; outline: none;
                box-shadow: 0 4px 14px alpha(black, .25);
                transition: transform 320ms cubic-bezier(0.34, 1.56, 0.64, 1); }
.loja-vitrine:hover { transform: translateY(-6px); box-shadow: 0 20px 44px alpha(black, .45); }
.loja-vitrine:active { transform: scale(.98); }
.loja-vitrine .loja-fundo-captura { transition: transform 1200ms cubic-bezier(0.16, 1, 0.3, 1), opacity 400ms ease-out; }
.loja-vitrine:hover .loja-fundo-captura { transform: scale(1.18); opacity: .75; }
.loja-vitrine-fundo, .loja-vitrine-veu { border-radius: 20px; }
.loja-vitrine-veu { background-image: linear-gradient(200deg, alpha(black, .02) 0%, alpha(black, .35) 45%, alpha(black, .78) 100%); }
.loja-vitrine-rotulo { font-size: 8pt; font-weight: 800; letter-spacing: 2px; color: alpha(white, .82); }
.loja-vitrine-titulo { font-size: 20pt; font-weight: 900; color: white; text-shadow: 0 2px 10px alpha(black, .5); }
.loja-vitrine-sub { color: alpha(white, .88); font-size: 10pt; }
.loja-vitrine-icone { border-radius: 24%; box-shadow: 0 0 0 2px alpha(white, .85), 0 6px 14px alpha(black, .45);
                      transition: transform 300ms cubic-bezier(0.34, 1.56, 0.64, 1); }
.loja-vitrine:hover .loja-vitrine-icone { transform: translateY(-4px) scale(1.06); }
.loja-vitrine-mais { background: alpha(white, .20); color: white; border-radius: 99px; padding: 4px 10px;
                     font-weight: 800; font-size: 9pt; }
.loja-vitrine-esqueleto { background: alpha(currentColor, .07); border-radius: 20px;
                          animation: loja-pulsar 1.4s ease-in-out infinite; }

/* ---------- ranking (Top no Brasil) */
.loja-rank { padding: 10px 14px; border-radius: 16px; background: alpha(currentColor, .035);
             transition: transform 240ms cubic-bezier(0.34, 1.56, 0.64, 1), background-color 200ms ease-out; }
.loja-rank:hover { background: alpha(@accent_bg_color, .14); transform: translateX(5px); }
.loja-rank:active { transform: scale(.98); }
.loja-rank-num { font-size: 24pt; font-weight: 900; min-width: 44px; color: alpha(currentColor, .30);
                 transition: color 200ms ease-out, transform 260ms cubic-bezier(0.34, 1.56, 0.64, 1); }
.loja-rank:hover .loja-rank-num { color: alpha(currentColor, .95); transform: scale(1.12); }
.loja-rank-ouro .loja-rank-num { color: #e8b931; }
.loja-rank-prata .loja-rank-num { color: #a9b6c2; }
.loja-rank-bronze .loja-rank-num { color: #d0874a; }
.loja-rank image { transition: transform 280ms cubic-bezier(0.34, 1.56, 0.64, 1); }
.loja-rank:hover image { transform: scale(1.10) rotate(-3deg); }
.loja-rank-nome { font-weight: 700; }
.loja-rank-meta { font-size: 9pt; opacity: .72; }
.loja-rank-seta { opacity: 0; transition: opacity 200ms ease-out, transform 240ms ease-out; }
.loja-rank:hover .loja-rank-seta { opacity: .8; transform: translateX(3px); }

/* ---------- herói: rótulo "em destaque" */
.loja-heroi-rotulo { font-size: 8.5pt; font-weight: 800; letter-spacing: 2px; color: alpha(white, .85); }

/* ---------- linhas de lista (Biblioteca e instalados) */
.loja-linha { transition: transform 200ms ease-out, background-color 200ms ease-out; }
.loja-linha:hover { transform: translateX(3px); }
.loja-linha-icone { transition: transform 260ms cubic-bezier(0.34, 1.56, 0.64, 1); }
.loja-linha:hover .loja-linha-icone { transform: scale(1.18) rotate(-4deg); }
"""

TRANSICAO = Gtk.StackTransitionType.CROSSFADE


# ================================================================= utilidades

def em_fundo(func, fim=None, *args):
    """Roda func(*args) numa thread e entrega (resultado, erro) a fim() na thread da interface."""
    def corre():
        try:
            r, e = func(*args), None
        except Exception as ex:  # noqa: BLE001
            r, e = None, ex
        if fim:
            GLib.idle_add(lambda: (fim(r, e), False)[1])
    threading.Thread(target=corre, daemon=True).start()


def tam(n):
    return fontes.tamanho(n, _DEC)


def data_curta(ts):
    try:
        return GLib.DateTime.new_from_unix_local(int(ts)).format("%x")
    except (TypeError, ValueError):
        return ""


def msg_erro(e):
    if isinstance(e, fontes.SemInternet):
        return _t("Sem conexão com a internet.")
    if isinstance(e, fontes.ErroFonte) and str(e) == "sha256":
        return _t("O arquivo baixado não confere com o do repositório. Por segurança, ele foi apagado.")
    if isinstance(e, fontes.ErroFonte) and str(e) == "404":
        return _t("Este app não foi encontrado.")
    return _t("Algo deu errado. Tente de novo em instantes.")


def selo(app):
    if app["tipo"] == "linux":
        return _t("Linux · Flathub"), "loja-selo-linux"
    if app["origem"] == "play":
        return _t("Android · Google Play"), "loja-selo-play"
    if app["origem"] == "fdroid":
        return _t("Android · %1", app.get("repo_nome") or "F-Droid"), "loja-selo-android"
    return _t("Android"), "loja-selo-android"


def rotulo_selo(app):
    texto, cls = selo(app)
    return Gtk.Label(label=texto, css_classes=["loja-selo", cls], halign=Gtk.Align.START, valign=Gtk.Align.CENTER)


MSG_BLOQUEIA = _t("Este app fecha sozinho fora de um celular certificado (proteção do próprio banco), por isso não abre no Android do Simba.")
MSG_PAGO = _t("A Aurora Store instala da Google Play sem conta Google, por isso só apps grátis.")
MSG_SEM_AURORA = _t("A Aurora Store ainda não está no Android. Use “Preparar o Android” no menu da Loja.")


def notificar_sem_janela(op, ok, detalhe):
    """Resultado de uma operação que terminou com a Loja já fechada: notificação do sistema
    (com "Abrir" no sucesso). "pago": a Aurora sem conta só instala grátis; "aurora-visivel"
    explica a janela da Aurora que apareceu."""
    app, nome = op.app, op.app.get("nome") or op.app["id"]
    if op.cancelar or detalhe == "cancelado":
        return
    if ok:
        txt = {"instalar": _t("%1 foi instalado", nome), "remover": _t("%1 foi removido", nome),
               "atualizar": _t("%1 foi atualizado", nome)}[op.acao]
        if op.acao == "remover":
            soltar(["notify-send", "-a", _t("Loja"), "-i", "simba-loja", txt])
            return
        abrir = ["simba-android-abrir", app["id"]] if app["tipo"] == "android" else ["flatpak", "run", app["id"]]
        # notify-send -w espera o clique; "Abrir" abre o app (sh separado: a Loja já vai sair)
        soltar(["sh", "-c", 'r=$(notify-send -a "$1" -i simba-loja -w -A "abrir=$2" "$3"); '
                '[ "$r" = abrir ] && shift 3 && exec "$@"', "sh", _t("Loja"), _t("Abrir"), txt, *abrir])
        return
    if app.get("origem") == "play" and detalhe == "pago":
        soltar(["notify-send", "-a", _t("Loja"), "-i", "simba-loja", _t("%1 é pago", nome), MSG_PAGO])
        return
    corpo = {"aurora-visivel": _t("A Aurora Store precisa da sua atenção na janela que abriu. Resolva por lá e tente de novo."),
             "android": _t("O Android não respondeu. Tente de novo."),
             "interrompido": _t("A instalação parou porque um app Android foi aberto. Tente de novo."),
             "sem-aurora": MSG_SEM_AURORA,
             "tempo esgotado": _t("A Aurora Store demorou demais para instalar. Tente de novo.")}.get(detalhe) \
        or _t("Abra a Loja para ver os detalhes e tentar de novo.")
    titulo = {"instalar": _t("Não foi possível instalar %1", nome), "remover": _t("Não foi possível remover %1", nome),
              "atualizar": _t("Não foi possível atualizar %1", nome)}[op.acao]
    soltar(["notify-send", "-a", _t("Loja"), "-i", "simba-loja", "-u", "critical", titulo, corpo])


def soltar(argv):
    try:
        subprocess.Popen(argv, start_new_session=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        return True
    except OSError:
        return False


# ================================================================= imagens

class Imagens:
    """Ícones e capturas por URL: cache em memória + disco, download em threads."""

    def __init__(self):
        self.pool = ThreadPoolExecutor(max_workers=6)
        self.mem = {}

    def carregar(self, url, ao_carregar):
        if not url:
            return
        if url in self.mem:
            ao_carregar(self.mem[url])
            return
        def tarefa():
            try:
                if url.startswith("/"):
                    tex = Gdk.Texture.new_from_filename(url)
                else:
                    tex = Gdk.Texture.new_from_bytes(GLib.Bytes.new(fontes.baixar_imagem(url)))
            except Exception:  # noqa: BLE001
                return
            GLib.idle_add(entregar, tex)

        def entregar(tex):
            self.mem[url] = tex
            ao_carregar(tex)
            return False
        self.pool.submit(tarefa)


IMAGENS = Imagens()


class Capturas:
    """Primeira captura de tela de cada app, para o fundo do herói e das miniaturas.

    Os apps do F-Droid já vêm com as capturas; os do Flathub só as trazem no detalhe,
    então busca uma vez por app (em segundo plano) e guarda o resultado."""

    def __init__(self):
        self.cache = {}      # id -> url ("" = o app não tem captura)
        self.pedidos = set()
        self.espera = {}     # id -> [função a chamar quando a url chegar]

    def pegar(self, app, achou):
        caps = app.get("capturas") or []
        if caps:
            achou(caps[0])
            return
        chave = app.get("id")
        if not chave or app.get("tipo") != "linux":
            return
        if chave in self.cache:
            if self.cache[chave]:
                achou(self.cache[chave])
            return
        self.espera.setdefault(chave, []).append(achou)
        if chave not in self.pedidos:
            self.pedidos.add(chave)
            em_fundo(lambda: fontes.flathub_detalhes(chave), lambda d, e: self._chegou(chave, d, e))

    def _chegou(self, chave, d, e):
        self.pedidos.discard(chave)
        caps = (d or {}).get("capturas") or []
        self.cache[chave] = caps[0] if caps else ""
        for achou in self.espera.pop(chave, []):
            if caps:
                achou(caps[0])


CAPTURAS = Capturas()


def icone(app, tamanho=64):
    img = Gtk.Image(pixel_size=tamanho, valign=Gtk.Align.CENTER)
    padrao = "simba-android" if app.get("tipo") == "android" else "application-x-executable"
    if app.get("origem") == "play":
        padrao = "simba-android"
        # ícones da Play são quadrados (o Android recorta): arredonda como um ícone adaptativo
        img.set_overflow(Gtk.Overflow.HIDDEN)
        img.add_css_class("loja-icone-play")
    tema = Gtk.IconTheme.get_for_display(Gdk.Display.get_default())
    if app.get("icone_nome") and tema.has_icon(app["icone_nome"]):
        img.set_from_icon_name(app["icone_nome"])
        return img
    img.set_from_icon_name(padrao if tema.has_icon(padrao) else "application-x-executable")
    url = app.get("icone_arq") or app.get("icone")
    if not url and app.get("tipo") == "linux" and tema.has_icon(app["id"]):
        img.set_from_icon_name(app["id"])
        return img
    if url:
        IMAGENS.carregar(url, img.set_from_paintable)
    return img


# ================================================================= estado: instalados e operações

class Operacao:
    def __init__(self, loja, app, acao):
        self.loja, self.app, self.acao = loja, app, acao
        self.fracao = None          # None = barra pulsando
        self.texto = ""
        self.cancelar = False
        self.proc = None
        self.pode_cancelar = True
        self.etapa = 0              # 0 preparar, 1 baixar, 2 instalar (andamento.Etapas)

    @property
    def chave(self):
        return (self.app["tipo"], self.app["id"])

    def progresso(self, fracao, texto=None, etapa=None):
        self.fracao = fracao
        if etapa is not None:
            self.etapa = etapa
        if texto is not None:
            self.texto = texto
        GLib.idle_add(self.loja.notificar)


LOJA = []   # a Loja desta janela (os cartões seguem as instalações por ela)


class Loja(GObject.Object):
    """Estado compartilhado: o que está instalado, atualizações e operações em andamento."""

    def __init__(self):
        super().__init__()
        self.linux = {}            # flatpak: id → info
        self.android = {}          # pacote → info (atalhos do menu)
        self.versoes_android = None
        self.updates_linux = []
        self.updates_android = []
        self.ops = {}
        self.falhas = set()        # (tipo, id) cuja última operação não deu certo
        self.ouvintes = weakref.WeakSet()
        self.icones = set()        # andamento.IconeVivo à vista
        LOJA[:] = [self]
        self.indice = fontes.IndiceFdroid()
        self.indice_pronto = False
        self.indice_erro = None
        self._esperando_indice = []
        self.android_ok = None     # Android preparado?
        self.ao_terminar = None    # janela: toasts/erros
        self.app = None            # App(): hold() enquanto há operação (a Loja não sai no meio)

    # ---- avisos para a interface
    def notificar(self):
        for o in [*self.ouvintes, *self.icones]:
            o.atualizar()
        return False

    # ---- índice do F-Droid
    def com_indice(self, cb):
        """cb(erro) quando o índice estiver carregado (baixa em segundo plano na 1ª vez do dia)."""
        if self.indice_pronto:
            cb(None)
            return
        self._esperando_indice.append(cb)
        if len(self._esperando_indice) > 1:
            return

        def fim(_r, e):
            self.indice_pronto = e is None or bool(self.indice.apps)
            self.indice_erro = e
            cbs, self._esperando_indice = self._esperando_indice, []
            for c in cbs:
                c(None if self.indice_pronto else e)
        em_fundo(lambda: self.indice.carregar(guardado=True), fim)

    # ---- instalados
    def recarregar(self, fim=None):
        def ler():
            return fontes.flatpak_instalados(), fontes.android_instalados(), (
                apkmod.android_pronto() if apkmod else False)

        def pronto(r, _e):
            try:
                if r:
                    self.linux, self.android, self.android_ok = r
                self.notificar()
            finally:
                if fim:
                    fim()   # contém o release() da operação: não pode ficar sem rodar
        em_fundo(ler, pronto)

    def instalado(self, app):
        return app["id"] in (self.linux if app["tipo"] == "linux" else self.android)

    def tem_atualizacao(self, app):
        lista = self.updates_linux if app["tipo"] == "linux" else self.updates_android
        return any(u["id"] == app["id"] for u in lista)

    def op(self, app):
        return self.ops.get((app["tipo"], app["id"]))

    def falhou(self, app):
        return (app["tipo"], app["id"]) in self.falhas

    # ---- ações
    def iniciar(self, app, acao):
        if self.op(app):
            return
        op = Operacao(self, app, acao)
        self.ops[op.chave] = op
        self.notificar()
        # segura a aplicação: fechar a janela no meio de uma instalação/login não pode matar o
        # processo (os `finally` do play.py não rodariam e o Android ficaria preso)
        if self.app:
            self.app.hold()

        def terminou(r, e):
            try:
                ok = e is None and bool(r and r[0])
                (self.falhas.discard if ok else self.falhas.add)(op.chave)
                op.progresso(1 if ok else op.fracao, _t("Concluindo…") if ok else None)
                detalhe = (r[1] if r else "") or (str(e) if e else "")
                if acao in ("instalar", "atualizar") and app["tipo"] == "android" and ok:
                    self.updates_android = [u for u in self.updates_android if u["id"] != app["id"]]
                if acao == "atualizar" and app["tipo"] == "linux" and ok:
                    self.updates_linux = [u for u in self.updates_linux if u["id"] != app["id"]]

                def depois():
                    try:
                        self.ops.pop(op.chave, None)
                        self.notificar()
                        if self.ao_terminar:
                            self.ao_terminar(op, ok, e, detalhe)
                        else:   # Loja fechada no meio: o resultado não pode se perder
                            notificar_sem_janela(op, ok, detalhe)
                    finally:
                        if self.app:
                            self.app.release()   # só agora: antes disso a Loja poderia sair
                self.recarregar(depois)
            except Exception:  # noqa: BLE001
                self.ops.pop(op.chave, None)
                if self.app:
                    self.app.release()
                raise
        func = {"linux": self._linux, "android": self._android}[app["tipo"]]
        em_fundo(func, terminou, op)

    def _linux(self, op):
        info = self.linux.get(op.app["id"]) or {}
        onde = info.get("instalacao", "system")
        op.progresso(None, {"instalar": _t("Preparando…"), "remover": _t("Removendo…"),
                            "atualizar": _t("Preparando…")}[op.acao])
        if op.acao != "remover":
            r = self._flatpak(op, [sys.executable, str(Path(__file__).with_name("flatpak_op.py")),
                                   op.acao, op.app["id"], onde])
            if r is not None:
                return r
        return self._flatpak(op, fontes.flatpak_argv(op.acao, op.app["id"], onde))

    def _flatpak(self, op, argv):
        """Roda e acompanha: (ok, texto), ou None se flatpak_op.py não funciona aqui (saída 3)."""
        try:
            op.proc = subprocess.Popen(argv, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True,
                                       errors="replace", env={**os.environ, "LC_ALL": "C.UTF-8"})
        except OSError as e:
            return False, str(e)
        if op.cancelar:   # cancelado antes de haver processo para encerrar
            op.proc.terminate()
        log, ritmo = [], fontes.Ritmo()
        for l in op.proc.stdout:
            l = l.strip()
            if not l:
                continue
            if not l.startswith("{"):
                log.append(l)
                continue
            try:
                d = json.loads(l)
                n, total = d["n"], d["total"]
            except (ValueError, KeyError):
                log.append(l)
                continue
            vel = ritmo.texto(n, total, _DEC)
            if d.get("etapa") == 2:
                op.progresso(n / total, _t("Instalando…") if op.acao == "instalar" else _t("Atualizando…"), etapa=2)
            else:
                op.progresso(n / total, _t("%1 de %2", tam(n) or "0 MB", tam(total)) + (f" · {vel}" if vel else ""), etapa=1)
        st = op.proc.wait()
        if op.cancelar:
            return False, "cancelado"
        if st == 3:
            return None
        return st == 0, "\n".join(log[-60:])

    def _play(self, op):
        """Instala um app da Google Play pela Aurora Store (conta anônima, sem conta Google),
        escondida; o progresso aparece aqui na Loja."""
        app = op.app
        if not playmod:
            return False, "play.py ausente"
        op.progresso(None, _t("Ligando o Android…"))
        if apkmod and not apkmod.garantir_sessao(lambda: op.cancelar, lambda s: op.progresso(None, s)):
            return False, _t("O Android não iniciou.")
        textos = {"Abrindo a Aurora Store…": _t("Preparando…"), "Baixando pela Aurora Store…": _t("Baixando…"),
                  "Instalando…": _t("Instalando…"), "Instalado": _t("Instalado"),
                  "Aguardando outra instalação…": _t("Aguardando outra instalação…"),
                  "Feche o app Android aberto para instalar…": _t("Feche o app Android aberto para instalar…"),
                  "Feche o app Android minimizado para instalar…": _t("Feche o app Android minimizado para instalar…")}

        def prog(f, t):
            op.progresso(f, textos.get(t) or _t(t), {"Baixando pela Aurora Store…": 1, "Instalando…": 2, "Instalado": 2}.get(t))
        try:
            return playmod.instalar(app["id"], prog, lambda: op.cancelar)
        except playmod.ErroPlay as e:
            return False, str(e)   # "pago", "sem-aurora", "android"…: _terminou explica

    def _android(self, op):
        app = op.app
        if app.get("origem") == "play" and op.acao in ("instalar", "atualizar"):
            return self._play(op)
        if op.acao == "remover":
            op.pode_cancelar = False
            op.progresso(None, _t("Removendo do Android…"))
            r = subprocess.run(["simba-apk", "remover", app["id"], app.get("nome") or app["id"]],
                               capture_output=True, text=True, timeout=600)
            return r.returncode == 0, (r.stdout + r.stderr).strip()
        if not apkmod or not hasattr(apkmod, "instalar_apk"):
            return False, "simba-apk ausente ou antigo (sem instalar_apk)"
        if not app.get("apk") or not app.get("sha256"):
            return False, _t("Este app não tem um arquivo verificado no repositório.")
        pasta = fontes.CACHE / "apk"
        pasta.mkdir(parents=True, exist_ok=True)
        destino = pasta / f"{app['id']}_{app.get('version_code') or 0}.apk"
        total_txt = tam(app.get("tam_baixar"))
        op.progresso(0, _t("Baixando…"), etapa=1)
        # o Android liga enquanto o app baixa: no fim do download ele já está pronto
        if apkmod:
            threading.Thread(target=lambda: apkmod.garantir_sessao(lambda: op.cancelar), daemon=True).start()

        ritmo = fontes.Ritmo()

        def prog(n, t):
            t = t or app.get("tam_baixar") or 0
            vel = ritmo.texto(n, t, _DEC)
            op.progresso(min(n / t, 1) * 0.6 if t else None,
                         _t("%1 de %2", tam(n) or "0 MB", tam(t) or total_txt) + (f" · {vel}" if vel else ""))
        try:
            fontes.baixar_arquivo(app["apk"], destino, app["sha256"], prog, lambda: op.cancelar)
        except InterruptedError:
            return False, "cancelado"
        try:
            op.pode_cancelar = False
            op.progresso(0.62, _t("Ligando o Android…"), etapa=2)
            if not apkmod.garantir_sessao(lambda: op.cancelar, lambda s: op.progresso(0.62, s)):
                return False, _t("O Android não iniciou.")
            op.progresso(0.7, _t("Instalando no Android…"))
            ok, saida = apkmod.instalar_apk(str(destino), app["id"], progresso=lambda s: op.progresso(0.8, s),
                                            nome=app.get("nome"))
            op.progresso(1, "")
            return ok, saida
        finally:
            destino.unlink(missing_ok=True)

    def cancelar(self, app):
        op = self.op(app)
        if not op or not op.pode_cancelar:
            return
        op.cancelar = True
        if op.proc and op.proc.poll() is None:
            op.proc.terminate()

    def abrir(self, app):
        if app["tipo"] == "linux":
            return soltar(["flatpak", "run", app["id"]])
        # direto pelo lançador do Simba (só a janela do app): o atalho do menu pode estar com o Exec
        # do Waydroid (`waydroid app launch`) logo depois da instalação, até o simba-android-janelas
        # reescrevê-lo
        return soltar(["simba-android-abrir", app["id"]])


# ================================================================= botão de ação (estado vivo)

class BotaoAcao(Gtk.Box):
    """Instalar → progresso → Abrir/Remover/Atualizar. Reage ao estado da Loja."""

    def __init__(self, janela, app, grande=True):
        super().__init__(spacing=8, valign=Gtk.Align.CENTER)
        self.janela, self.loja, self.app, self.grande = janela, janela.loja, app, grande
        self.pilha = Gtk.Stack(transition_type=TRANSICAO, hhomogeneous=False, vhomogeneous=False, interpolate_size=True)
        if grande:
            self.pilha.set_size_request(-1, 62)   # a altura das etapas: o topo da página não pula
        self.append(self.pilha)
        pill = ["pill"] if grande else []

        # não instalado
        self.b_instalar = Gtk.Button(css_classes=["suggested-action", *pill], valign=Gtk.Align.CENTER)
        self.b_instalar.connect("clicked", lambda *_: self._instalar())
        self.pilha.add_named(self.b_instalar, "nao")

        # ocupado
        caixa = Gtk.Box(spacing=8, valign=Gtk.Align.CENTER)
        col = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=4, valign=Gtk.Align.CENTER)
        self.etapas = andamento.Etapas()
        self.etapas.set_visible(grande)
        self.barra = andamento.Barra(230 if grande else 130)
        self.l_prog = Gtk.Label(xalign=0, css_classes=["loja-progresso-texto"], ellipsize=Pango.EllipsizeMode.END,
                                max_width_chars=44 if grande else 28)
        col.set_spacing(7 if grande else 4)
        col.append(self.etapas)
        col.append(self.barra)
        col.append(self.l_prog)
        caixa.append(col)
        self.b_cancelar = Gtk.Button(icon_name="process-stop-symbolic", tooltip_text=_t("Cancelar"),
                                     css_classes=["circular", "flat"], valign=Gtk.Align.CENTER)
        self.b_cancelar.connect("clicked", lambda *_: self.loja.cancelar(self.app))
        caixa.append(self.b_cancelar)
        self.pilha.add_named(caixa, "ocupado")

        # instalado
        inst = Gtk.Box(spacing=8)
        self.b_atualizar = Gtk.Button(label=_t("Atualizar"), css_classes=["suggested-action", *pill],
                                      valign=Gtk.Align.CENTER)
        self.b_atualizar.connect("clicked", lambda *_: self.loja.iniciar(self.app, "atualizar" if
                                                                         self.app["tipo"] == "linux" else "instalar"))
        self.b_abrir = Gtk.Button(label=_t("Abrir"), css_classes=pill, valign=Gtk.Align.CENTER)
        self.b_abrir.connect("clicked", lambda *_: self.loja.abrir(self.app))
        self.b_remover = Gtk.Button(icon_name="user-trash-symbolic", tooltip_text=_t("Remover"),
                                    css_classes=["circular" if grande else "flat", "destructive-action" if grande else "flat"],
                                    valign=Gtk.Align.CENTER)
        self.b_remover.update_property([Gtk.AccessibleProperty.LABEL], [_t("Remover")])
        self.b_remover.connect("clicked", lambda *_: self.janela.confirmar_remocao(self.app))
        for b in (self.b_atualizar, self.b_abrir, self.b_remover):
            inst.append(b)
        self.pilha.add_named(inst, "sim")
        self.loja.ouvintes.add(self)
        self.atualizar()

    def _instalar(self):
        app = self.app
        bloqueia, site = fontes.bloqueia_android_pc(app)
        if bloqueia:
            if site:
                Gtk.UriLauncher(uri=site).launch(self.get_root(), None, None)
            return
        if app["origem"] == "play" and not app.get("gratis", True):
            self.janela.abrir_play(app.get("id_play") or None, app.get("termo"))   # pago: só a página
            return
        if app["tipo"] == "android" and not self.loja.android_ok:
            self.janela.preparar_android()
            return
        self.loja.iniciar(app, "instalar")

    def atualizar(self):
        app, loja = self.app, self.loja
        op = loja.op(app)
        if op:
            self.pilha.set_visible_child_name("ocupado")
            self.l_prog.set_label(op.texto)
            self.b_cancelar.set_visible(op.pode_cancelar)
            self.etapas.set_visible(self.grande and op.acao != "remover")
            self.etapas.ir(op.etapa)
            self.barra.estado(op.fracao)
            return
        self.barra.parar()
        bloqueia, site = fontes.bloqueia_android_pc(app)
        if bloqueia and not loja.instalado(app):
            self.b_instalar.set_label(_t("Usar no navegador") if site else _t("Não abre no Simba"))
            self.b_instalar.set_sensitive(bool(site))
            self.b_instalar.set_tooltip_text(MSG_BLOQUEIA)
            self.pilha.set_visible_child_name("nao")
            return
        self.b_instalar.set_sensitive(True)
        if app["origem"] == "play" and not loja.instalado(app) and not app.get("gratis", True):
            self.b_instalar.set_label(_t("Ver na Aurora Store"))
            self.b_instalar.set_tooltip_text(MSG_PAGO)
            self.pilha.set_visible_child_name("nao")
            return
        if loja.instalado(app):
            pode_abrir = app["tipo"] == "android" and fontes.APPS_DESKTOP.joinpath(f"waydroid.{app['id']}.desktop").exists() \
                or app["tipo"] == "linux"
            self.b_abrir.set_visible(pode_abrir)
            self.b_atualizar.set_visible(loja.tem_atualizacao(app))
            self.b_abrir.set_css_classes((["pill"] if self.grande else []) +
                                         ([] if loja.tem_atualizacao(app) else ["suggested-action"]))
            self.pilha.set_visible_child_name("sim")
            return
        if app["tipo"] == "android" and loja.android_ok is False:
            self.b_instalar.set_label(_t("Preparar o Android"))
            self.b_instalar.set_tooltip_text(_t("Na primeira vez o Simba prepara o Android (cerca de 1 GB)"))
        elif app["tipo"] == "android" and app["origem"] == "fdroid" and not app.get("apk"):
            self.b_instalar.set_label(_t("Instalar"))
            self.b_instalar.set_sensitive(False)
        else:
            self.b_instalar.set_label(_t("Instalar"))
            self.b_instalar.set_tooltip_text(_t("Instalar %1", app.get("nome") or ""))
        self.pilha.set_visible_child_name("nao")


# ================================================================= ladrilhos e seções

# ---- categorias legíveis nos cartões
_CAT_FLATHUB = {"game": "Jogos", "network": "Internet e conversas", "audiovideo": "Música e vídeo",
                "graphics": "Fotos e desenho", "office": "Produtividade", "education": "Educação",
                "development": "Desenvolvimento", "utility": "Utilitários", "science": "Ciência", "system": "Sistema"}


def categoria_de(app):
    c = app.get("categoria")
    if not c:
        cats = app.get("categorias") or []
        c = cats[0] if cats else ""
    if not c:
        return ""
    if c.lower() in _CAT_FLATHUB:
        return _t(_CAT_FLATHUB[c.lower()])
    for _cid, nome, _ic, fh, fd in fontes.CATEGORIAS:
        if c in fd or c.lower() == fh:
            return _t(nome)
    return c


def animacoes():
    return Gtk.Settings.get_default().get_property("gtk-enable-animations")


def cor_predominante(pb):
    """Cor "da marca" de um ícone: média dos pixels opacos, pesando os mais saturados."""
    import colorsys
    px, n, rs = pb.get_pixels(), pb.get_n_channels(), pb.get_rowstride()
    tot = r_ = g_ = b_ = 0.0
    for y in range(pb.get_height()):
        for x in range(pb.get_width()):
            i = y * rs + x * n
            r, g, b = px[i], px[i + 1], px[i + 2]
            a = px[i + 3] / 255 if n == 4 else 1
            if a < .5:
                continue
            _h, s, v = colorsys.rgb_to_hsv(r / 255, g / 255, b / 255)
            peso = a * (0.08 + s * s) * (0.3 + v)
            tot += peso
            r_ += r * peso
            g_ += g * peso
            b_ += b * peso
    if not tot:
        return (60, 64, 80)
    h, s, v = colorsys.rgb_to_hsv(r_ / tot / 255, g_ / tot / 255, b_ / tot / 255)
    if s > .12:
        s = max(s, .45)
    v = min(max(v, .38), .66)   # escuro o bastante para texto branco, claro o bastante para ter cor
    return tuple(int(c * 255) for c in colorsys.hsv_to_rgb(h, s, v))


class Cores:
    """Cor predominante dos ícones → classes CSS com gradiente (um provider que cresce)."""

    def __init__(self):
        self.prov = None
        self.regras, self.cache = {}, {}

    def aplicar(self, widget, url):
        """Põe no widget a classe com o gradiente da cor do ícone (quando ficar pronta)."""
        if not url:
            return
        if url in self.cache:
            widget.add_css_class(self.cache[url])
            return

        def tarefa():
            try:
                from gi.repository import GdkPixbuf
                dados = open(url, "rb").read() if url.startswith("/") else fontes.baixar_imagem(url)
                ld = GdkPixbuf.PixbufLoader()
                ld.write(dados)
                ld.close()
                pb = ld.get_pixbuf().scale_simple(24, 24, GdkPixbuf.InterpType.BILINEAR)
                cor = cor_predominante(pb)
            except Exception:  # noqa: BLE001
                return
            GLib.idle_add(entregar, cor)

        def entregar(cor):
            nome = "cor-%02x%02x%02x" % cor
            if nome not in self.regras:
                r, g, b = cor
                c = f"rgb({r},{g},{b})"
                self.regras[nome] = (f".{nome} {{ background-color: {c}; "
                                     f"background-image: linear-gradient(125deg, shade({c}, 1.25) 0%, {c} 40%, shade({c}, .45) 100%); }}")
                if not self.prov:
                    self.prov = Gtk.CssProvider()
                    Gtk.StyleContext.add_provider_for_display(Gdk.Display.get_default(), self.prov,
                                                              Gtk.STYLE_PROVIDER_PRIORITY_APPLICATION + 1)
                self.prov.load_from_string("\n".join(self.regras.values()))
            self.cache[url] = nome
            widget.add_css_class(nome)
            return False
        IMAGENS.pool.submit(tarefa)


CORES = Cores()


def meta_app(app):
    """Linha curta de confiança: nota da Play, verificado no Flathub ou app livre."""
    nota = app.get("nota")
    if nota:
        return f"<span foreground='#f5b301'>★</span> {GLib.markup_escape_text(str(nota))}"
    if app.get("verificado"):
        return "✓ " + GLib.markup_escape_text(_t("Verificado"))
    if app.get("livre") or app.get("origem") == "fdroid":
        return GLib.markup_escape_text(_t("Livre e aberto"))
    return ""


def cartao(app, ao_ativar, entrada=True, ordem=0):
    """Cartão vertical: faixa com a cor da marca e o ícone sobre ela, nome, categoria, nota e
    selo de origem."""
    classes = ["loja-cartao", "loja-cartao-novo"]
    if entrada:
        classes += ["loja-entrada", f"loja-atraso-{min(ordem, 8)}"] if ordem else ["loja-entrada"]
    b = Gtk.Button(css_classes=classes, width_request=184, valign=Gtk.Align.START)
    b.set_overflow(Gtk.Overflow.HIDDEN)
    b.set_cursor(Gdk.Cursor.new_from_name("pointer"))
    b.set_tooltip_text(app.get("resumo") or app.get("nome"))
    v = Gtk.Box(orientation=Gtk.Orientation.VERTICAL)
    banda = Gtk.Overlay()
    base = Gtk.Box(css_classes=["loja-cartao-banda"], height_request=96)
    CORES.aplicar(base, app.get("icone_arq") or app.get("icone"))
    banda.set_child(base)
    banda.add_overlay(Gtk.Box(css_classes=["loja-cartao-veu"]))
    ic = icone(app, 72)
    ic.add_css_class("loja-icone")
    banda.add_overlay(andamento.IconeVivo(LOJA[0], app, ic, 68) if LOJA else ic)
    v.append(banda)
    corpo = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=3, css_classes=["loja-cartao-corpo"])
    corpo.append(Gtk.Label(label=app.get("nome") or app["id"], xalign=0, css_classes=["loja-cartao-nome"],
                           ellipsize=Pango.EllipsizeMode.END, max_width_chars=16, width_chars=14))
    cat = categoria_de(app)
    corpo.append(Gtk.Label(label=cat or " ", xalign=0, css_classes=["loja-cartao-cat"],
                           ellipsize=Pango.EllipsizeMode.END, max_width_chars=18))
    rod = Gtk.Box(spacing=6, margin_top=6)
    s = rotulo_selo(app)
    s.set_hexpand(True)
    rod.append(s)
    if m := meta_app(app):
        rod.append(Gtk.Label(label=m, use_markup=True, css_classes=["loja-cartao-meta"], valign=Gtk.Align.CENTER))
    corpo.append(rod)
    v.append(corpo)
    b.set_child(v)
    b.update_property([Gtk.AccessibleProperty.LABEL], [f"{app.get('nome') or app['id']} — {selo(app)[0]}"])
    b.connect("clicked", lambda *_: ao_ativar(app))
    return b


ladrilho = cartao


def grade():
    return Gtk.FlowBox(selection_mode=Gtk.SelectionMode.NONE, homogeneous=True, min_children_per_line=1,
                       max_children_per_line=12, column_spacing=14, row_spacing=14, valign=Gtk.Align.START)


def encher_grade(fb, apps, ao_ativar):
    while (c := fb.get_first_child()):
        fb.remove(c)
    for i, a in enumerate(apps):
        filho = Gtk.FlowBoxChild(focusable=False)
        filho.set_child(cartao(a, ao_ativar, ordem=i))
        fb.append(filho)


def esqueleto():
    return Gtk.Box(css_classes=["loja-esqueleto"], width_request=184, height_request=212)


def esqueletos(fb, n=8):
    while (c := fb.get_first_child()):
        fb.remove(c)
    for _ in range(n):
        filho = Gtk.FlowBoxChild(focusable=False)
        filho.set_child(esqueleto())
        fb.append(filho)


def cabecalho_secao(titulo, sub=None, ver_tudo=None, extra=()):
    topo = Gtk.Box(spacing=6)
    tx = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, hexpand=True, valign=Gtk.Align.END)
    topo.l_titulo = Gtk.Label(label=titulo, xalign=0, css_classes=["loja-secao"], wrap=True)
    tx.append(topo.l_titulo)
    topo.l_sub = Gtk.Label(label=sub or "", xalign=0, css_classes=["loja-secao-sub"], wrap=True, visible=bool(sub))
    tx.append(topo.l_sub)
    topo.append(tx)
    for w in extra:
        topo.append(w)
    if ver_tudo:
        b = Gtk.Button(label=_t("Ver tudo"), css_classes=["flat", "loja-ver-tudo"], valign=Gtk.Align.CENTER)
        b.connect("clicked", lambda *_: ver_tudo())
        topo.append(b)
    return topo


class Secao(Gtk.Box):
    """Título + grade de cartões com estados carregando / erro (Tentar de novo) / vazio."""

    def __init__(self, titulo, sub=None, carregar=None, ao_ativar=None, ver_tudo=None, n=12):
        super().__init__(orientation=Gtk.Orientation.VERTICAL, spacing=12, margin_top=22)
        self.carregar, self.ao_ativar, self.n = carregar, ao_ativar, n
        self.append(cabecalho_secao(titulo, sub, ver_tudo))
        self.pilha = Gtk.Stack(transition_type=TRANSICAO, vhomogeneous=False, interpolate_size=True)
        self.fb = grade()
        self.pilha.add_named(self.fb, "lista")
        self.pilha.add_named(caixa_erro(self.recarregar, self), "erro")
        self.pilha.add_named(Gtk.Label(label=_t("Nada por aqui."), xalign=0, css_classes=["dim-label"]), "vazio")
        self.append(self.pilha)

    def recarregar(self):
        esqueletos(self.fb, min(self.n, 8))
        self.pilha.set_visible_child_name("lista")
        self.carregar(self.mostrar)

    def mostrar(self, apps, erro=None):
        if erro is not None:
            self.l_erro.set_label(msg_erro(erro))
            self.pilha.set_visible_child_name("erro")
        elif not apps:
            self.pilha.set_visible_child_name("vazio")
        else:
            encher_grade(self.fb, apps[: self.n], self.ao_ativar)
            self.pilha.set_visible_child_name("lista")


def caixa_erro(tentar, dono):
    erro = Gtk.Box(spacing=10, css_classes=["loja-erro-fonte"])
    erro.append(Gtk.Image(icon_name="network-offline-symbolic"))
    dono.l_erro = Gtk.Label(xalign=0, hexpand=True, wrap=True)
    erro.append(dono.l_erro)
    b = Gtk.Button(label=_t("Tentar de novo"), css_classes=["flat"])
    b.connect("clicked", lambda *_: tentar())
    erro.append(b)
    return erro


class Fileira(Gtk.Box):
    """Seção com uma fileira horizontal de cartões, setas e "Ver tudo" (como na Microsoft Store)."""

    def __init__(self, titulo, sub=None, carregar=None, ao_ativar=None, ver_tudo=None, n=16):
        super().__init__(orientation=Gtk.Orientation.VERTICAL, spacing=10, margin_top=26)
        self.carregar, self.ao_ativar, self.n = carregar, ao_ativar, n
        self.b_ant = Gtk.Button(icon_name="go-previous-symbolic", css_classes=["circular", "flat", "loja-seta"],
                                tooltip_text=_t("Anterior"), valign=Gtk.Align.CENTER)
        self.b_prox = Gtk.Button(icon_name="go-next-symbolic", css_classes=["circular", "flat", "loja-seta"],
                                 tooltip_text=_t("Próximo"), valign=Gtk.Align.CENTER)
        self.b_ant.connect("clicked", lambda *_: self._rolar(-1))
        self.b_prox.connect("clicked", lambda *_: self._rolar(1))
        self.cab = cabecalho_secao(titulo, sub, ver_tudo, (self.b_ant, self.b_prox))
        self.append(self.cab)
        self.linha = Gtk.Box(spacing=14, margin_top=6, margin_bottom=10, margin_start=4, margin_end=4)
        self.sw = Gtk.ScrolledWindow(child=self.linha, vscrollbar_policy=Gtk.PolicyType.NEVER,
                                     hscrollbar_policy=Gtk.PolicyType.EXTERNAL, propagate_natural_height=True)
        self.pilha = Gtk.Stack(transition_type=TRANSICAO, vhomogeneous=False, interpolate_size=True)
        self.pilha.add_named(self.sw, "lista")
        self.pilha.add_named(caixa_erro(self.recarregar, self), "erro")
        self.pilha.add_named(Gtk.Label(label=_t("Nada por aqui."), xalign=0, css_classes=["dim-label"]), "vazio")
        self.append(self.pilha)
        self.anim = None
        adj = self.sw.get_hadjustment()
        adj.connect("changed", lambda *_: self._setas())
        adj.connect("value-changed", lambda *_: self._setas())

    def _setas(self):
        adj = self.sw.get_hadjustment()
        self.b_ant.set_sensitive(adj.get_value() > 1)
        self.b_prox.set_sensitive(adj.get_value() < adj.get_upper() - adj.get_page_size() - 1)

    def _rolar(self, d):
        adj = self.sw.get_hadjustment()
        alvo = min(max(adj.get_value() + d * adj.get_page_size() * .85, 0), adj.get_upper() - adj.get_page_size())
        if self.anim:
            self.anim.skip()
        self.anim = Adw.TimedAnimation.new(self.sw, adj.get_value(), alvo, 420,
                                           Adw.PropertyAnimationTarget.new(adj, "value"))
        self.anim.set_easing(Adw.Easing.EASE_OUT_CUBIC)
        self.anim.play()

    def _limpar(self):
        while (c := self.linha.get_first_child()):
            self.linha.remove(c)

    def recarregar(self):
        self._limpar()
        for _ in range(7):
            self.linha.append(esqueleto())
        self.pilha.set_visible_child_name("lista")
        self.carregar(self.mostrar)

    def mostrar(self, apps, erro=None):
        if erro is not None:
            self.l_erro.set_label(msg_erro(erro))
            self.pilha.set_visible_child_name("erro")
            return
        if not apps:
            self.pilha.set_visible_child_name("vazio")
            return
        self._limpar()
        for i, a in enumerate(apps[: self.n]):
            self.linha.append(cartao(a, self.ao_ativar, ordem=i))
        self.sw.get_hadjustment().set_value(0)
        self.pilha.set_visible_child_name("lista")


class FileiraVitrines(Fileira):
    """Coleções editoriais (fontes.COLECOES) em cartões grandes: foto do 1º app, cor da marca,
    título, subtítulo e os ícones dos apps. Clicar abre a coleção inteira."""

    def __init__(self, janela, colecoes):
        self.janela, self.colecoes = janela, colecoes
        super().__init__(_t("Coleções"), _t("Escolhidas a dedo: o melhor do Android e do Linux juntos"),
                         None, None, None)

    def recarregar(self):
        self._limpar()
        self.pilha.set_visible_child_name("lista")
        for i, col in enumerate(self.colecoes):
            lugar = Gtk.Box(width_request=400, height_request=228, css_classes=["loja-vitrine-esqueleto"])
            self.linha.append(lugar)
            em_fundo(lambda c=col: fontes.colecao_mista(f"colecao-{c[0]}", c[4]),
                     lambda r, e, c=col, l=lugar, k=i: self._pronta(c, r, l, k))

    def _pronta(self, col, apps, lugar, ordem):
        if lugar.get_parent() is not self.linha:
            return   # recarregou no meio
        if not apps:
            self.linha.remove(lugar)
            return
        v = self.janela.vitrine(col, apps, ordem)
        self.linha.insert_child_after(v, lugar)
        self.linha.remove(lugar)


class Ranking(Gtk.Box):
    """Top no Brasil: posições numeradas (1–3 em ouro, prata e bronze), ícone, nome, categoria e
    nota, em colunas (como os rankings da Play)."""

    def __init__(self, titulo, sub, carregar, ao_ativar, n=12):
        super().__init__(orientation=Gtk.Orientation.VERTICAL, spacing=12, margin_top=30)
        self.carregar, self.ao_ativar, self.n = carregar, ao_ativar, n
        self.append(cabecalho_secao(titulo, sub))
        self.fb = Gtk.FlowBox(selection_mode=Gtk.SelectionMode.NONE, homogeneous=True, min_children_per_line=1,
                              max_children_per_line=3, column_spacing=12, row_spacing=10, valign=Gtk.Align.START)
        self.pilha = Gtk.Stack(transition_type=TRANSICAO, vhomogeneous=False, interpolate_size=True)
        self.pilha.add_named(self.fb, "lista")
        self.pilha.add_named(caixa_erro(self.recarregar, self), "erro")
        self.append(self.pilha)

    def recarregar(self):
        while (c := self.fb.get_first_child()):
            self.fb.remove(c)
        for _ in range(6):
            self.fb.append(Gtk.Box(css_classes=["loja-esqueleto"], height_request=76))
        self.pilha.set_visible_child_name("lista")
        self.carregar(self.mostrar)

    def mostrar(self, apps, erro=None):
        if erro is not None or not apps:
            self.l_erro.set_label(msg_erro(erro) if erro else _t("Nada por aqui."))
            self.pilha.set_visible_child_name("erro")
            return
        while (c := self.fb.get_first_child()):
            self.fb.remove(c)
        for i, a in enumerate(apps[: self.n]):
            filho = Gtk.FlowBoxChild(focusable=False)
            filho.set_child(self._item(i + 1, a))
            self.fb.append(filho)

    def _item(self, pos, app):
        cls = ["loja-rank", "loja-entrada", f"loja-atraso-{min(pos, 8)}"]
        cls += [{1: "loja-rank-ouro", 2: "loja-rank-prata", 3: "loja-rank-bronze"}.get(pos, "")]
        b = Gtk.Button(css_classes=[c for c in cls if c])
        b.set_cursor(Gdk.Cursor.new_from_name("pointer"))
        h = Gtk.Box(spacing=14)
        h.append(Gtk.Label(label=str(pos), css_classes=["loja-rank-num"], xalign=0.5))
        h.append(icone(app, 56))
        tx = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=2, hexpand=True, valign=Gtk.Align.CENTER)
        tx.append(Gtk.Label(label=app.get("nome") or app["id"], xalign=0, css_classes=["loja-rank-nome"],
                            ellipsize=Pango.EllipsizeMode.END, max_width_chars=24))
        partes = [GLib.markup_escape_text(categoria_de(app) or "")]
        if m := meta_app(app):
            partes.append(m)
        tx.append(Gtk.Label(label="  ·  ".join(p for p in partes if p), use_markup=True, xalign=0,
                            css_classes=["loja-rank-meta"], ellipsize=Pango.EllipsizeMode.END))
        h.append(tx)
        h.append(Gtk.Image(icon_name="go-next-symbolic", css_classes=["loja-rank-seta"]))
        b.set_child(h)
        b.update_property([Gtk.AccessibleProperty.LABEL], [f"{pos}. {app.get('nome') or app['id']}"])
        b.connect("clicked", lambda *_: self.ao_ativar(app))
        return b


def rolagem(filho, max_largura=1240):
    clamp = Adw.Clamp(maximum_size=max_largura, tightening_threshold=max_largura, child=filho,
                      unit=Adw.LengthUnit.PX)
    return Gtk.ScrolledWindow(child=clamp, hscrollbar_policy=Gtk.PolicyType.NEVER, vexpand=True)


def caixa_pagina():
    return Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=6, margin_start=28, margin_end=28,
                   margin_top=18, margin_bottom=36)



class Janela(Adw.ApplicationWindow):
    SECOES = (("inicio", "go-home-symbolic", "Início"), ("linux", "computer-symbolic", "Linux"),
              ("android", "phone-symbolic", "Android"))
    RODAPE = (("biblioteca", "view-grid-symbolic", "Biblioteca"), ("ajuda", "help-about-symbolic", "Ajuda"))

    def __init__(self, app):
        super().__init__(application=app, title=_t("Loja"))
        self.set_default_size(1180, 760)
        self.set_size_request(360, 480)
        self.loja = app.loja
        self.app = app
        self.loja.ao_terminar = self._terminou
        self.connect("close-request", self._ao_fechar)
        self.geracao_busca = 0
        self.resultados = {"linux": [], "android": []}
        self.linhas_filtraveis = []
        self.adaptaveis = []   # caixas que ficam em coluna na tela estreita
        self.estreito = False
        self.itens_nav = {}    # seção → [botões do rail e da barra inferior]
        self.badges = []

        tema_teste = os.environ.get("LOJA_TEMA")   # testes: claro | escuro
        if tema_teste:
            Adw.StyleManager.get_default().set_color_scheme(
                Adw.ColorScheme.FORCE_LIGHT if tema_teste == "claro" else Adw.ColorScheme.FORCE_DARK)
        prov = Gtk.CssProvider()
        prov.connect("parsing-error", lambda _p, sec, e: print("CSS:", sec.get_start_location().lines + 1, e.message,
                                                               file=sys.stderr))
        prov.load_from_string(CSS)
        Gtk.StyleContext.add_provider_for_display(Gdk.Display.get_default(), prov,
                                                  Gtk.STYLE_PROVIDER_PRIORITY_APPLICATION)
        tema = Gtk.IconTheme.get_for_display(Gdk.Display.get_default())
        for p in ("/var/lib/flatpak/exports/share/icons",
                  str(fontes.DADOS / "flatpak/exports/share/icons")):
            if os.path.isdir(p):
                tema.add_search_path(p)

        self.toasts = Adw.ToastOverlay()
        self.nav = Adw.NavigationView()
        self.toasts.set_child(self.nav)
        self.set_content(self.toasts)
        self.nav.add(self._pagina_principal())

        # atalhos de teclado
        ctl = Gtk.ShortcutController(scope=Gtk.ShortcutScope.GLOBAL)
        for gatilho, func in (("<Control>f", self._focar_busca), ("<Control>w", lambda: self.close()),
                              ("<Control>q", lambda: self.close()), ("F5", self._recarregar_tudo),
                              ("<Alt>1", lambda: self.ir("inicio")), ("<Alt>2", lambda: self.ir("linux")),
                              ("<Alt>3", lambda: self.ir("android")), ("<Alt>4", lambda: self.ir("biblioteca"))):
            ctl.add_shortcut(Gtk.Shortcut(trigger=Gtk.ShortcutTrigger.parse_string(gatilho),
                                          action=Gtk.CallbackAction.new(lambda *_a, f=func: (f(), True)[1])))
        self.add_controller(ctl)

        # janela estreita: o rail vira barra embaixo
        bp = Adw.Breakpoint.new(Adw.BreakpointCondition.parse("max-width: 700px"))
        bp.add_setter(self.rail, "visible", False)
        bp.add_setter(self.barra_inferior, "visible", True)
        bp.add_setter(self.marca, "visible", False)
        self.add_breakpoint(bp)
        bp.connect("apply", lambda *_: self._adaptar(True))
        bp.connect("unapply", lambda *_: self._adaptar(False))

        self.loja.recarregar()
        self._carregar_inicio()
        # instalou/removeu por fora (terminal, Menu Iniciar, simba-apk): relê ao voltar para a janela
        self._ultimo_foco = time.time()
        self.connect("notify::is-active", self._ao_focar)
        GLib.timeout_add_seconds(2, self._procurar_atualizacoes_auto)

    # ------------------------------------------------ montagem
    def _pagina_principal(self):
        tv = Adw.ToolbarView(top_bar_style=Adw.ToolbarStyle.FLAT)
        cab = Adw.HeaderBar()
        self.marca = Gtk.Box(spacing=8, margin_start=6)
        self.marca.append(Gtk.Image(icon_name="simba-loja", pixel_size=22))
        self.marca.append(Gtk.Label(label=_t("Loja"), css_classes=["loja-marca"]))
        cab.pack_start(self.marca)
        # busca larga e arredondada no centro (busca na seção atual; no Início, nas duas fontes)
        self.busca = Gtk.SearchEntry(hexpand=True, search_delay=350, css_classes=["loja-busca"])
        self.busca.set_placeholder_text(_t("Buscar apps, jogos e mais…"))
        self.busca.update_property([Gtk.AccessibleProperty.LABEL], [_t("Buscar apps, jogos e mais…")])
        self.busca.connect("search-changed", lambda *_: self._buscar())
        self.busca.connect("stop-search", lambda *_: self.busca.set_text(""))
        self.busca.connect("activate", lambda *_: self._ativar_primeiro())
        cab.set_title_widget(Adw.Clamp(maximum_size=620, child=self.busca, unit=Adw.LengthUnit.PX, hexpand=True,
                                       margin_start=12, margin_end=12))
        menu = Gio.Menu()
        menu.append(_t("Instalar arquivo APK…"), "win.apk")
        menu.append(_t("Preparar o Android"), "win.preparar")
        menu.append(_t("Recarregar"), "win.recarregar")
        menu.append(_t("Sobre a Loja"), "win.sobre")
        cab.pack_end(Gtk.MenuButton(icon_name="open-menu-symbolic", menu_model=menu, tooltip_text=_t("Menu"),
                                    primary=True))
        for nome, f in (("apk", self.escolher_apk), ("preparar", self.preparar_android),
                        ("recarregar", self._recarregar_tudo), ("sobre", self.sobre)):
            a = Gio.SimpleAction.new(nome, None)
            a.connect("activate", lambda *_a, f=f: f())
            self.add_action(a)
        nome_pessoa = GLib.get_real_name() or GLib.get_user_name()
        av = Adw.Avatar(size=28, text=nome_pessoa, show_initials=True)
        face = Path.home() / ".face"
        if face.exists():
            try:
                av.set_custom_image(Gdk.Texture.new_from_filename(str(face)))
            except GLib.Error:
                pass
        b_av = Gtk.Button(child=av, css_classes=["flat", "circular"], tooltip_text=_t("Seus apps"))
        b_av.connect("clicked", lambda *_: self.ir("biblioteca"))
        cab.pack_end(b_av)
        tv.add_top_bar(cab)

        # seções
        self.abas = Gtk.Stack(transition_type=Gtk.StackTransitionType.CROSSFADE, transition_duration=220)
        self.abas.add_named(self._aba_inicio(), "inicio")
        self.abas.add_named(self._aba_linux(), "linux")
        self.abas.add_named(self._aba_android(), "android")
        self.abas.add_named(self._aba_biblioteca(), "biblioteca")
        self.abas.connect("notify::visible-child-name", self._trocou_aba)
        self.conteudo = Gtk.Stack(transition_type=Gtk.StackTransitionType.CROSSFADE, transition_duration=200)
        self.conteudo.add_named(self.abas, "abas")
        self.conteudo.add_named(self._aba_busca(), "busca")
        self.area = Gtk.Box(css_classes=["loja-conteudo"], hexpand=True, vexpand=True)
        self.area.set_overflow(Gtk.Overflow.HIDDEN)
        self.area.append(self.conteudo)

        corpo = Gtk.Box()
        self.rail = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=4, css_classes=["loja-rail"])
        for sec in self.SECOES:
            self.rail.append(self._item_nav(*sec))
        self.rail.append(Gtk.Box(vexpand=True))
        for sec in self.RODAPE:
            self.rail.append(self._item_nav(*sec))
        corpo.append(self.rail)
        corpo.append(self.area)
        tv.set_content(corpo)
        self.barra_inferior = Gtk.Box(homogeneous=True, css_classes=["loja-barra-inferior"], visible=False)
        for sec in self.SECOES + self.RODAPE[:1]:
            self.barra_inferior.append(self._item_nav(*sec))
        tv.add_bottom_bar(self.barra_inferior)
        self.busca.set_key_capture_widget(tv)
        self._marcar("inicio")
        self._trocou_aba()
        return Adw.NavigationPage(child=tv, title=_t("Loja"), tag="principal")

    def _item_nav(self, nome, icone_nome, rotulo):
        b = Gtk.Button(css_classes=["loja-rail-item"], tooltip_text=_t(rotulo))
        b.set_cursor(Gdk.Cursor.new_from_name("pointer"))
        v = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=3, halign=Gtk.Align.CENTER)
        ov = Gtk.Overlay(halign=Gtk.Align.CENTER)
        ov.set_child(Gtk.Image(icon_name=icone_nome, pixel_size=20, margin_start=6, margin_end=6, margin_top=2))
        if nome == "biblioteca":
            badge = Gtk.Label(css_classes=["loja-badge"], halign=Gtk.Align.END, valign=Gtk.Align.START, visible=False)
            ov.add_overlay(badge)
            self.badges.append(badge)
        v.append(ov)
        v.append(Gtk.Label(label=_t(rotulo), css_classes=["loja-rail-rotulo"]))
        b.set_child(v)
        b.update_property([Gtk.AccessibleProperty.LABEL], [_t(rotulo)])
        b.connect("clicked", lambda *_: self.ir(nome))
        self.itens_nav.setdefault(nome, []).append(b)
        return b

    def _marcar(self, nome):
        for n, bs in self.itens_nav.items():
            for b in bs:
                (b.add_css_class if n == nome else b.remove_css_class)("ativo")

    def ir(self, nome):
        if nome == "ajuda":
            self.sobre()
            return
        if self.nav.get_visible_page().get_tag() != "principal":
            self.nav.pop_to_tag("principal")
        if self.busca.get_text():
            self.busca.set_text("")
        self.conteudo.set_visible_child_name("abas")
        self.abas.set_visible_child_name(nome)

    def sobre(self):
        d = Adw.AboutDialog(application_name=_t("Loja"), application_icon="simba-loja", developer_name="Simba OS",
                            comments=_t("Apps para Linux (Flathub) e Android (F-Droid, Google Play e arquivos .apk) num só lugar."),
                            license_type=Gtk.License.MIT_X11)
        d.add_credit_section(_t("Catálogos"), ["Flathub https://flathub.org", "F-Droid https://f-droid.org",
                                                "IzzyOnDroid https://apt.izzysoft.de/fdroid",
                                                "Guardian Project https://guardianproject.info",
                                                "Google Play https://play.google.com"])
        d.present(self)

    def _badge(self, n):
        for b in self.badges:
            b.set_label(str(n))
            b.set_visible(n > 0)
        for b in self.itens_nav.get("biblioteca", []):
            b.set_tooltip_text(_t("Biblioteca") + (" — " + (_t("1 atualização disponível") if n == 1 else
                                                         _t("%1 atualizações disponíveis", n)) if n else ""))

    def _trocou_aba(self, *_):
        aba = self.abas.get_visible_child_name()
        self._marcar(aba)
        self.busca.set_placeholder_text({
            "linux": _t("Buscar apps para Linux"), "android": _t("Buscar apps Android"),
            "biblioteca": _t("Filtrar seus apps"),
        }.get(aba, _t("Buscar apps, jogos e mais…")))
        if self.busca.get_text().strip():
            self._buscar()

    # ------------------------------------------------ janela estreita
    def _adaptar(self, estreito):
        self.estreito = estreito
        (self.area.add_css_class if estreito else self.area.remove_css_class)("estreito")
        self.adaptaveis = [c for c in self.adaptaveis if c.get_parent()]
        for c in self.adaptaveis:
            self._adaptar_caixa(c)
        if getattr(self, "heroi_pilha", None):
            self.heroi_pilha.set_size_request(-1, 340)

    def _adaptar_caixa(self, c):
        c.set_orientation(Gtk.Orientation.VERTICAL if self.estreito else Gtk.Orientation.HORIZONTAL)
        if getattr(c, "icone_grande", None):
            c.icone_grande.set_visible(not self.estreito)

    def _adaptavel(self, c):
        self.adaptaveis.append(c)
        self._adaptar_caixa(c)
        return c

    # ------------------------------------------------ Início
    def _aba_inicio(self):
        c = caixa_pagina()
        c.append(self._heroi())
        self.f_linux = Fileira(_t("Em alta no Linux"), _t("Ganhando fãs nos últimos dias"),
                               lambda cb: self._colecao("trending", cb), self.abrir_app,
                               lambda: self.abrir_lista(_t("Em alta no Linux"), "trending"))
        self.f_android = Fileira(_t("Populares no Android"), _t("Os apps que todo mundo usa, pela Google Play"),
                                 lambda cb: self._play("populares", cb), self.abrir_app,
                                 lambda: self.abrir_lista(_t("Populares no Android"), "play-populares"))
        self.f_jogos = Fileira(_t("Jogos em alta"), _t("Os mais jogados no celular e no Linux"), self._jogos,
                               self.abrir_app, lambda: self.abrir_lista(_t("Jogos em alta no Android"), "play-jogos"))
        self.f_pop = Fileira(_t("Populares para Linux"), _t("Os mais instalados do Flathub este mês"),
                             lambda cb: self._colecao("popular", cb), self.abrir_app, lambda: self.ir("linux"))
        self.f_livres = Fileira(_t("Apps Android livres"), _t("Do F-Droid: sem anúncios e sem rastreadores"),
                                self._destaques_android, self.abrir_app,
                                lambda: self.abrir_lista(_t("Apps Android livres"), "fdroid-destaques"))
        self.f_colecoes = FileiraVitrines(self, fontes.COLECOES)
        self.f_top = Ranking(_t("Top no Brasil"), _t("Os apps mais usados por aqui"),
                             lambda cb: self._play("populares", cb, recomendar=False), self.abrir_app)
        self.f_porque = Fileira(" ", None, self._porque, self.abrir_app, None)
        self.f_porque.set_visible(False)
        for f in (self.f_android, self.f_colecoes, self.f_top, self.f_porque, self.f_jogos, self.f_linux,
                  self.f_pop, self.f_livres):
            c.append(f)
        c.append(self._banner_play())
        return rolagem(c)

    def _jogos(self, cb):
        """Os jogos de celular mais jogados (Play) intercalados com os do Linux (Flathub)."""
        res = {}

        def junta():
            if len(res) == 2:
                lst = fontes.mesclar(res["a"][0] or [], res["l"][0] or [])
                cb(lst, None if lst else (res["a"][1] or res["l"][1]))

        def lin(r, e):
            res["l"] = (r, e)
            junta()
        em_fundo(lambda: fontes.flathub_colecao("category/game", 12), lin)

        def andr(r, e):
            res["a"] = (r, e)
            junta()
        self._play("jogos", andr)

    # ---- herói (destaque grande + faixa de miniaturas sobreposta)
    def _heroi(self):
        self.heroi_apps, self.heroi_i, self.heroi_mouse = [], -1, False
        self.heroi_pilha = Gtk.Stack(transition_type=Gtk.StackTransitionType.CROSSFADE, transition_duration=450,
                                     css_classes=["loja-heroi"], height_request=340)
        self.heroi_pilha.set_overflow(Gtk.Overflow.HIDDEN)
        self.heroi_pilha.add_named(Gtk.Box(css_classes=["loja-esqueleto"]), "carregando")
        base = Gtk.Box(orientation=Gtk.Orientation.VERTICAL)
        base.append(self.heroi_pilha)
        base.append(Gtk.Box(height_request=78))
        ov = Gtk.Overlay(child=base)
        self.mini_linha = Gtk.Box(spacing=14, margin_start=28, margin_end=28, margin_top=10, margin_bottom=8)
        self.mini_sw = Gtk.ScrolledWindow(child=self.mini_linha, vscrollbar_policy=Gtk.PolicyType.NEVER,
                                          hscrollbar_policy=Gtk.PolicyType.EXTERNAL, valign=Gtk.Align.END,
                                          propagate_natural_height=True)
        ov.add_overlay(self.mini_sw)
        mov = Gtk.EventControllerMotion()
        mov.connect("enter", lambda *_: setattr(self, "heroi_mouse", True))
        mov.connect("leave", lambda *_: setattr(self, "heroi_mouse", False))
        ov.add_controller(mov)
        GLib.timeout_add_seconds(6, self._heroi_auto)
        return ov

    def _carregar_heroi(self):
        import random
        res = {}

        def junta():
            if len(res) < 2:
                return
            lin = [a for a in (res["linux"] or []) if a.get("icone")][:16]
            andr = [a for a in (res["android"] or []) if a.get("icone")][:16]
            lin = random.sample([a for a in lin if not self.loja.instalado(a)] or lin, min(4, len(lin)))
            andr = random.sample([a for a in andr if not self.loja.instalado(a)] or andr, min(3, len(andr)))
            self._montar_heroi(fontes.mesclar(lin, andr))

        def lin(r, _e):
            res["linux"] = r
            junta()
        em_fundo(lambda: fontes.flathub_colecao("popular", 24), lin)   # os conhecidos (no destaque)

        def andr(r, _e):   # destaques do Android: os populares da Play (fotos e cara de loja)
            res["android"] = r or (self.loja.indice.destaques() if self.loja.indice_pronto else [])
            junta()
        self._play("populares", andr)

    def _montar_heroi(self, apps):
        for nome in [n for n in ("0", "1", "2", "3", "4", "5", "6", "7", "8") if self.heroi_pilha.get_child_by_name(n)]:
            self.heroi_pilha.remove(self.heroi_pilha.get_child_by_name(nome))
        while (c := self.mini_linha.get_first_child()):
            self.mini_linha.remove(c)
        self.heroi_apps = apps
        self.miniaturas = []
        for i, a in enumerate(apps):
            self.heroi_pilha.add_named(self._slide(a), str(i))
            m = self._miniatura(a, i)
            self.miniaturas.append(m)
            self.mini_linha.append(m)
        self.heroi_i = -1
        if apps:
            self._heroi_ir(0)

    def _fundo_app(self, app, classe):
        """Gradiente da cor do ícone com a captura do app por cima, desfocada de leve.

        O desfoque é só para virar textura de fundo: dá a cor e o clima do app sem
        esconder o que ele é (antes era blur(14px), que virava um borrão estranho)."""
        ov = Gtk.Overlay()
        fundo = Gtk.Box(css_classes=[classe, "loja-heroi-fundo"], hexpand=True, vexpand=True)
        CORES.aplicar(fundo, app.get("icone"))
        ov.set_child(fundo)
        mini = "miniatura" in classe
        classe_pic = ["loja-fundo-captura-mini"] if mini else ["loja-fundo-captura"]
        # camada reservada para a captura: já entra na ordem certa (abaixo do véu e do
        # texto, que quem chamou adiciona depois), mesmo que a imagem chegue atrasada
        camada = Gtk.Box(hexpand=True, vexpand=True)
        ov.add_overlay(camada)

        def achou(url):
            pic = Gtk.Picture(content_fit=Gtk.ContentFit.COVER, hexpand=True, vexpand=True,
                              can_shrink=True, css_classes=classe_pic)
            IMAGENS.carregar(url, pic.set_paintable)
            camada.append(pic)

        CAPTURAS.pegar(app, achou)
        return ov

    def _slide(self, app):
        ov = self._fundo_app(app, "loja-heroi-slide")
        ov.add_overlay(Gtk.Box(css_classes=["loja-heroi-veu"]))
        ov.add_overlay(Gtk.Box(css_classes=["loja-heroi-base"]))
        linha = Gtk.Box(spacing=32, margin_start=44, margin_end=44, margin_top=28, margin_bottom=96)
        tx = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=8, valign=Gtk.Align.CENTER, hexpand=True,
                     css_classes=["loja-heroi-texto"])
        cab = Gtk.Box(spacing=12)
        pequeno = icone(app, 56)
        pequeno.add_css_class("loja-heroi-icone")
        cab.append(pequeno)
        cab.append(Gtk.Label(label=_t("Linux") if app["tipo"] == "linux" else _t("Android"),
                             css_classes=["loja-selo"], valign=Gtk.Align.CENTER))
        tx.append(Gtk.Label(label=_t("Em destaque").upper(), xalign=0, css_classes=["loja-heroi-rotulo"]))
        tx.append(cab)
        tx.append(Gtk.Label(label=app.get("nome") or app["id"], xalign=0, wrap=True, lines=2,
                            ellipsize=Pango.EllipsizeMode.END, css_classes=["loja-heroi-nome"]))
        if app.get("resumo"):
            tx.append(Gtk.Label(label=app["resumo"], xalign=0, wrap=True, lines=2, ellipsize=Pango.EllipsizeMode.END,
                                max_width_chars=60, css_classes=["loja-heroi-resumo"]))
        bts = Gtk.Box(spacing=10, margin_top=10)
        bts.append(BotaoAcao(self, app, grande=True))
        det = Gtk.Button(label=_t("Ver detalhes"), css_classes=["loja-botao-vidro"], valign=Gtk.Align.CENTER)
        det.set_cursor(Gdk.Cursor.new_from_name("pointer"))
        det.connect("clicked", lambda *_: self.abrir_app(app))
        bts.append(det)
        tx.append(bts)
        linha.append(tx)
        grande = icone(app, 176)
        grande.add_css_class("loja-heroi-icone")
        grande.set_valign(Gtk.Align.CENTER)
        linha.append(grande)
        linha.icone_grande = grande
        ov.add_overlay(self._adaptavel_heroi(linha))
        ov.conteudo = tx
        return ov

    def _adaptavel_heroi(self, linha):
        # no estreito o ícone grande some (o texto ocupa a largura toda)
        self.adaptaveis.append(linha)
        linha.icone_grande.set_visible(not self.estreito)
        linha.set_orientation(Gtk.Orientation.HORIZONTAL)
        return linha

    def _miniatura(self, app, i):
        b = Gtk.Button(css_classes=["loja-miniatura"], tooltip_text=app.get("nome"))
        b.set_cursor(Gdk.Cursor.new_from_name("pointer"))
        b.set_size_request(190, 110)
        ov = self._fundo_app(app, "loja-miniatura-fundo")
        ov.set_overflow(Gtk.Overflow.HIDDEN)
        ov.add_css_class("loja-miniatura-fundo")
        ov.add_overlay(Gtk.Box(css_classes=["loja-miniatura-veu"]))
        ic = icone(app, 40)
        ic.set_halign(Gtk.Align.START)
        ic.set_valign(Gtk.Align.START)
        ic.set_margin_start(12)
        ic.set_margin_top(10)
        ic.add_css_class("loja-miniatura-icone")
        ov.add_overlay(ic)
        tit = Gtk.Label(label=app.get("nome") or app["id"], xalign=0, ellipsize=Pango.EllipsizeMode.END,
                        css_classes=["loja-miniatura-titulo"], valign=Gtk.Align.END, halign=Gtk.Align.FILL,
                        margin_start=12, margin_end=12, margin_bottom=10, max_width_chars=20)
        ov.add_overlay(tit)
        b.set_child(ov)
        b.update_property([Gtk.AccessibleProperty.LABEL], [_t("Destaque: %1", app.get("nome") or app["id"])])
        b.connect("clicked", lambda *_: self._heroi_ir(i))
        return b

    def _heroi_ir(self, i):
        if not self.heroi_apps or i == self.heroi_i:
            return
        self.heroi_i = i % len(self.heroi_apps)
        self.heroi_pilha.set_visible_child_name(str(self.heroi_i))
        for k, m in enumerate(self.miniaturas):
            (m.add_css_class if k == self.heroi_i else m.remove_css_class)("atual")
        # leve deslize do texto entrando
        s = self.heroi_pilha.get_child_by_name(str(self.heroi_i))
        if s and animacoes():
            tx = s.conteudo
            Adw.TimedAnimation.new(tx, 0, 1, 520, Adw.PropertyAnimationTarget.new(tx, "opacity")).play()
            a = Adw.TimedAnimation.new(tx, 36, 0, 520, Adw.PropertyAnimationTarget.new(tx, "margin-start"))
            a.set_easing(Adw.Easing.EASE_OUT_CUBIC)
            a.play()
        # mantém a miniatura atual à vista
        m = self.miniaturas[self.heroi_i] if self.miniaturas else None
        if m:
            adj = self.mini_sw.get_hadjustment()
            ok, pt = m.compute_point(self.mini_linha, Graphene.Point())
            if ok:
                x, w = pt.x, m.get_width()
                if x < adj.get_value() or x + w > adj.get_value() + adj.get_page_size():
                    alvo = max(0, min(x - 28, adj.get_upper() - adj.get_page_size()))
                    Adw.TimedAnimation.new(self.mini_sw, adj.get_value(), alvo, 350,
                                           Adw.PropertyAnimationTarget.new(adj, "value")).play()

    def _heroi_auto(self):
        if (self.heroi_apps and not self.heroi_mouse and self.heroi_pilha.get_mapped() and self.is_active()
                and self.conteudo.get_visible_child_name() == "abas"):
            self._heroi_ir((self.heroi_i + 1) % len(self.heroi_apps))
        return True

    def _banner_play(self):
        ban = Gtk.Box(spacing=18, css_classes=["loja-banner"], margin_top=30)
        ban.append(Gtk.Image(icon_name="simba-android", pixel_size=64))
        tx = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=4, hexpand=True, valign=Gtk.Align.CENTER)
        tx.append(Gtk.Label(label=_t("Não achou o que procurava?"), xalign=0, wrap=True,
                            css_classes=["loja-banner-titulo"]))
        tx.append(Gtk.Label(label=_t("Busque qualquer app da Google Play: ele instala direto no Android do Simba."),
                            xalign=0, wrap=True, css_classes=["loja-sub"]))
        ban.append(tx)
        b = Gtk.Button(label=_t("Abrir a Aurora Store"), css_classes=["pill", "suggested-action"], valign=Gtk.Align.CENTER)
        b.connect("clicked", lambda *_: self.abrir_play())
        ban.append(b)
        return self._adaptavel(ban)

    def _pilulas_categorias(self, tipo):
        cats = Adw.WrapBox(child_spacing=8, line_spacing=8, margin_top=8)
        for cid, nome, ic, _fh, _fd in fontes.CATEGORIAS:
            if tipo == "android" and cid == "desenvolvimento":
                continue
            b = Gtk.Button(css_classes=["loja-categoria"])
            b.set_cursor(Gdk.Cursor.new_from_name("pointer"))
            cx = Gtk.Box(spacing=8)
            cx.append(Gtk.Image(icon_name=ic))
            cx.append(Gtk.Label(label=_t(nome)))
            b.set_child(cx)
            b.connect("clicked", lambda *_a, cid=cid: self.abrir_categoria(cid, tipo))
            cats.append(b)
        return cats

    # ------------------------------------------------ Linux
    def _aba_linux(self):
        c = caixa_pagina()
        c.append(Gtk.Label(label=_t("Apps para Linux"), xalign=0, css_classes=["title-1"], margin_top=6))
        c.append(self._pilulas_categorias("linux"))
        self.s_lin = [
            Fileira(_t("Populares"), _t("Os mais instalados do Flathub este mês"),
                    lambda cb: self._colecao("popular", cb), self.abrir_app,
                    lambda: self.abrir_lista(_t("Populares para Linux"), "popular")),
            Fileira(_t("Em alta"), _t("Ganhando fãs nos últimos dias"),
                    lambda cb: self._colecao("trending", cb), self.abrir_app,
                    lambda: self.abrir_lista(_t("Em alta no Linux"), "trending")),
            Fileira(_t("Atualizados recentemente"), None,
                    lambda cb: self._colecao("recently-updated", cb), self.abrir_app,
                    lambda: self.abrir_lista(_t("Atualizados recentemente no Linux"), "recently-updated")),
            Fileira(_t("Novos no Flathub"), None,
                    lambda cb: self._colecao("recently-added", cb), self.abrir_app,
                    lambda: self.abrir_lista(_t("Novos no Flathub"), "recently-added")),
        ]
        for s in self.s_lin:
            c.append(s)
        return rolagem(c)

    # ------------------------------------------------ Android
    def _aba_android(self):
        c = caixa_pagina()
        c.append(Gtk.Label(label=_t("Apps Android"), xalign=0, css_classes=["title-1"], margin_top=6))
        # preparar o Android (só aparece se ainda não estiver pronto)
        self.and_preparar = Gtk.Box(spacing=14, css_classes=["loja-aviso"], margin_top=10, visible=False)
        self.and_preparar.append(Gtk.Image(icon_name="simba-android", pixel_size=48))
        tx = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=2, hexpand=True, valign=Gtk.Align.CENTER)
        tx.append(Gtk.Label(label=_t("O Android ainda não foi preparado"), xalign=0, css_classes=["heading"]))
        tx.append(Gtk.Label(label=_t("Na primeira vez o Simba baixa o Android com a Aurora Store (cerca de 1 GB)."),
                            xalign=0, wrap=True))
        self.and_preparar.append(tx)
        b = Gtk.Button(label=_t("Preparar o Android"), css_classes=["pill", "suggested-action"], valign=Gtk.Align.CENTER)
        b.connect("clicked", lambda *_: self.preparar_android())
        self.and_preparar.append(b)
        c.append(self._adaptavel(self.and_preparar))
        # Android já ligado quando a pessoa abrir um app
        self.and_pronto = Gtk.Box(spacing=14, css_classes=["loja-aviso"], margin_top=10, visible=False)
        self.and_pronto.append(Gtk.Image(icon_name="media-playback-start-symbolic", pixel_size=22, margin_start=6))
        tx = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=2, hexpand=True, valign=Gtk.Align.CENTER)
        tx.append(Gtk.Label(label=_t("Deixar o Android pronto"), xalign=0, css_classes=["heading"]))
        tx.append(Gtk.Label(label=_t("Ele liga sozinho em segundo plano e os apps abrem depressa. Ocupa memória enquanto está ligado."),
                            xalign=0, wrap=True))
        self.and_pronto.append(tx)
        opcoes = ("auto", "sempre", "nunca")
        esc = Gtk.DropDown.new_from_strings([_t("Automático"), _t("Sempre"), _t("Nunca")])
        esc.set_valign(Gtk.Align.CENTER)
        esc.set_tooltip_text(_t("Automático: só se você usou apps Android nesta semana e há memória livre"))
        if playmod and hasattr(playmod, "preferencia_pronto"):
            esc.set_selected(opcoes.index(playmod.preferencia_pronto()))
            esc.connect("notify::selected", lambda d, _p: playmod.gravar_preferencia_pronto(opcoes[d.get_selected()]))
        self.and_pronto.append(esc)
        # Google Play + APK
        ban = Gtk.Box(spacing=18, css_classes=["loja-banner"], margin_top=12)
        ban.append(Gtk.Image(icon_name="simba-android", pixel_size=64))
        tx = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=4, hexpand=True, valign=Gtk.Align.CENTER)
        tx.append(Gtk.Label(label=_t("Apps Android no seu computador"), xalign=0, wrap=True, css_classes=["loja-banner-titulo"]))
        tx.append(Gtk.Label(label=_t("Busque aqui: apps livres do F-Droid e do IzzyOnDroid instalam direto, e os da Google Play aparecem junto e instalam pela Aurora Store, sem conta Google."),
                            xalign=0, wrap=True, css_classes=["loja-sub"]))
        ban.append(tx)
        bts = Gtk.Box(spacing=8, valign=Gtk.Align.CENTER)
        b_apk = Gtk.Button(label=_t("Instalar arquivo APK…"), css_classes=["pill"],
                           tooltip_text=_t("Instalar um app Android a partir de um arquivo .apk"))
        b_apk.connect("clicked", lambda *_: self.escolher_apk())
        b_play = Gtk.Button(label=_t("Abrir a Aurora Store"), css_classes=["pill", "suggested-action"])
        b_play.connect("clicked", lambda *_: self.abrir_play())
        bts.append(b_apk)
        bts.append(b_play)
        ban.append(self._adaptavel(bts))
        c.append(self._adaptavel(ban))
        c.append(self._pilulas_categorias("android"))
        self.s_andr = [
            Fileira(_t("Populares"), _t("Os apps que todo mundo usa, pela Google Play"),
                    lambda cb: self._play("populares", cb), self.abrir_app,
                    lambda: self.abrir_lista(_t("Populares no Android"), "play-populares")),
            Fileira(_t("Jogos em alta"), _t("Os mais jogados no celular, pela Google Play"),
                    lambda cb: self._play("jogos", cb), self.abrir_app,
                    lambda: self.abrir_lista(_t("Jogos em alta no Android"), "play-jogos")),
            Secao(_t("Apps Android livres"), _t("Do F-Droid: sem anúncios e sem rastreadores"),
                  self._destaques_android, self.abrir_app, None, n=24),
            Fileira(_t("Atualizados recentemente"), None, self._recentes_android, self.abrir_app,
                    lambda: self.abrir_lista(_t("Atualizados recentemente no Android"), "fdroid-recentes")),
        ]
        for i, s in enumerate(self.s_andr):
            c.append(s)
            if i == 1:   # depois das vitrines principais
                c.append(self._adaptavel(self.and_pronto))
        return rolagem(c)

    # ------------------------------------------------ Biblioteca (instalados + atualizações)
    def _aba_biblioteca(self):
        c = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=10)
        c.append(Gtk.Label(label=_t("Biblioteca"), xalign=0, css_classes=["title-1"], margin_top=24,
                           margin_start=28, margin_end=28))
        c.append(self._aba_atualizacoes())
        c.append(self._aba_instalados())
        return rolagem(c, 960)

    def _carregar_inicio(self):
        self._carregar_heroi()
        for s in (self.f_linux, self.f_android, self.f_jogos, self.f_pop, self.f_livres, self.f_colecoes, self.f_top,
                  self.f_porque, *self.s_lin, *self.s_andr):
            s.recarregar()

    def _colecao(self, nome, cb, n=24):
        em_fundo(lambda: fontes.flathub_colecao(nome, n), lambda r, e: cb(r, e))

    def _play(self, nome, cb, recomendar=True):
        """Vitrine da Google Play (fontes.PLAY_POPULARES / PLAY_JOGOS), guardada por um dia.
        recomendar: o que a pessoa já tem vai para o fim (a vitrine sugere o que falta)."""
        lista = {"populares": fontes.PLAY_POPULARES, "jogos": fontes.PLAY_JOGOS}[nome]
        em_fundo(lambda: fontes.play_colecao(nome, lista),
                 lambda r, e: cb(self._sugerir(r) if recomendar else r, e))

    def _sugerir(self, apps):
        return sorted(apps or [], key=lambda a: self.loja.instalado(a)) if apps else apps

    def _porque(self, cb):
        """"Porque você usa X": a coleção que tem um app que a pessoa já usa e mais apps que ela
        ainda não tem. Sem nenhuma, a fileira fica escondida."""
        def escolher():
            instalados = set(fontes.android_instalados()) | set(fontes.flatpak_instalados())
            melhor = None
            for col in fontes.COLECOES:
                ids = [i.partition(":")[2] for i in col[4]]
                tem = [i for i in ids if i in instalados]
                falta = [i for i in ids if i not in instalados]
                if tem and len(falta) >= 3 and (not melhor or len(falta) > melhor[2]):
                    melhor = (col, tem[0], len(falta))
            if not melhor:
                return None
            col, usado, _n = melhor
            apps = fontes.colecao_mista(f"colecao-{col[0]}", col[4])
            nome = next((a.get("nome") for a in apps if a["id"] == usado), usado)
            return col, nome, [a for a in apps if a["id"] not in instalados]

        def pronto(r, e):
            if not r:
                self.f_porque.set_visible(False)
                return cb([], None)
            col, nome, apps = r
            self.f_porque.cab.l_titulo.set_label(_t("Porque você usa %1", nome.split(":")[0].split(" -")[0].strip()))
            self.f_porque.cab.l_sub.set_label(_t("Da coleção “%1”", _t(col[1])))
            self.f_porque.cab.l_sub.set_visible(True)
            self.f_porque.set_visible(True)
            cb(apps, None)
        em_fundo(escolher, pronto)

    def vitrine(self, col, apps, ordem=0):
        """Cartão grande de uma coleção editorial (ver FileiraVitrines)."""
        cid, titulo, sub, rotulo, _itens = col
        capa = next((a for a in apps if a.get("capturas")), apps[0])
        b = Gtk.Button(css_classes=["loja-vitrine", "loja-entrada", f"loja-atraso-{min(ordem, 8)}"],
                       tooltip_text=_t(sub))
        b.set_size_request(400, 228)
        b.set_overflow(Gtk.Overflow.HIDDEN)
        b.set_cursor(Gdk.Cursor.new_from_name("pointer"))
        ov = self._fundo_app(capa, "loja-vitrine-fundo")
        ov.set_overflow(Gtk.Overflow.HIDDEN)
        ov.add_overlay(Gtk.Box(css_classes=["loja-vitrine-veu"]))
        tx = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=4, valign=Gtk.Align.END,
                     margin_start=22, margin_end=22, margin_bottom=18)
        tx.append(Gtk.Label(label=_t(rotulo).upper(), xalign=0, css_classes=["loja-vitrine-rotulo"]))
        tx.append(Gtk.Label(label=_t(titulo), xalign=0, css_classes=["loja-vitrine-titulo"], wrap=True))
        tx.append(Gtk.Label(label=_t(sub), xalign=0, css_classes=["loja-vitrine-sub"], wrap=True))
        ics = Gtk.Box(spacing=8, margin_top=10)
        for a in apps[:5]:
            ic = icone(a, 40)
            ic.set_overflow(Gtk.Overflow.HIDDEN)
            ic.add_css_class("loja-vitrine-icone")
            ics.append(ic)
        if len(apps) > 5:
            ics.append(Gtk.Label(label=f"+{len(apps) - 5}", css_classes=["loja-vitrine-mais"], valign=Gtk.Align.CENTER))
        tx.append(ics)
        ov.add_overlay(tx)
        b.set_child(ov)
        b.update_property([Gtk.AccessibleProperty.LABEL], [_t("Coleção: %1", _t(titulo))])
        b.connect("clicked", lambda *_: self.abrir_lista(_t(titulo), f"colecao-{cid}"))
        return b

    def _destaques_android(self, cb):
        self.loja.com_indice(lambda e: cb(self.loja.indice.destaques() if e is None else None, e))

    def _recentes_android(self, cb):
        self.loja.com_indice(lambda e: cb(self.loja.indice.recentes() if e is None else None, e))

    # ------------------------------------------------ busca
    def _aba_busca(self):
        c = caixa_pagina()
        self.b_titulo = Gtk.Label(xalign=0, css_classes=["loja-secao"], margin_top=10, wrap=True)
        c.append(self.b_titulo)
        self.b_status = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=6)
        c.append(self.b_status)
        self.b_pilha = Gtk.Stack(transition_type=TRANSICAO, vhomogeneous=False)
        self.b_fb = grade()
        self.b_fb.set_margin_top(8)
        self.b_pilha.add_named(self.b_fb, "lista")
        self.b_vazio = Adw.StatusPage(icon_name="system-search-symbolic", title=_t("Nada encontrado"),
                                      description=_t("Tente outra palavra ou busque em outra aba."))
        self.b_pilha.add_named(self.b_vazio, "vazio")
        c.append(self.b_pilha)
        # Google Play: sempre como última opção nas buscas com Android
        self.b_play = Gtk.Button(css_classes=["card", "loja-tile"], margin_top=14)
        cx = Gtk.Box(spacing=14)
        cx.append(Gtk.Image(icon_name="simba-android", pixel_size=48))
        tx = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=3, hexpand=True, valign=Gtk.Align.CENTER)
        self.b_play_titulo = Gtk.Label(xalign=0, css_classes=["loja-tile-nome"], wrap=True)
        tx.append(self.b_play_titulo)
        tx.append(Gtk.Label(label=_t("Não achou? Muitos apps famosos estão só na Google Play."), xalign=0,
                            css_classes=["loja-tile-resumo"], wrap=True))
        tx.append(rotulo_selo({"tipo": "android", "origem": "play"}))
        cx.append(tx)
        cx.append(Gtk.Image(icon_name="go-next-symbolic"))
        self.b_play.set_child(cx)
        self.b_play.connect("clicked", lambda *_: self.abrir_play(termo=self.busca.get_text().strip()))
        c.append(self.b_play)
        return rolagem(c)

    def _focar_busca(self):
        if self.nav.get_visible_page().get_tag() != "principal":
            self.nav.pop_to_tag("principal")
        self.busca.grab_focus()

    def _escopo(self):
        aba = self.abas.get_visible_child_name()
        return {"linux": ("linux",), "android": ("android",)}.get(aba, ("linux", "android"))

    def _buscar(self):
        termo = self.busca.get_text().strip()
        self.geracao_busca += 1
        g = self.geracao_busca
        aba = self.abas.get_visible_child_name()
        if aba == "biblioteca":
            self.conteudo.set_visible_child_name("abas")
            self._filtrar_listas(termo)
            return
        self._filtrar_listas("")
        if len(termo) < 2:
            self.conteudo.set_visible_child_name("abas")
            return
        escopo = self._escopo()
        self.conteudo.set_visible_child_name("busca")
        self.b_titulo.set_label({("linux",): _t("Resultados para “%1” em apps Linux", termo),
                                 ("android",): _t("Resultados para “%1” em apps Android", termo)}.get(
                                     escopo, _t("Resultados para “%1”", termo)))
        self.b_play_titulo.set_label(_t("Buscar “%1” na Aurora Store", termo))
        self.b_play.set_visible("android" in escopo)
        self.resultados = {t: None for t in escopo}
        if "android" in escopo:
            self.resultados["play"] = None
        self.erros = {}
        esqueletos(self.b_fb, 8)
        self.b_pilha.set_visible_child_name("lista")
        self._status_busca()

        def chegou(tipo):
            def fim(r, e):
                if g != self.geracao_busca:
                    return
                self.resultados[tipo] = r or []
                if e is not None:
                    self.erros[tipo] = e
                self._mostrar_resultados()
            return fim
        if "linux" in escopo:
            em_fundo(lambda: fontes.flathub_buscar(termo), chegou("linux"))
        if "android" in escopo:
            # com o índice (versão, sha256, compatibilidade) se já estiver pronto; senão, só o site
            ind = self.loja.indice if self.loja.indice_pronto else None
            em_fundo(lambda: fontes.fdroid_buscar(termo, ind), chegou("android"))
            em_fundo(lambda: fontes.play_buscar(termo, 20, *self._locale_play()), chegou("play"))
            if not self.loja.indice_pronto:
                self.loja.com_indice(lambda _e: None)

    @staticmethod
    def _locale_play():
        """Idioma e país da Play pelo locale do sistema (pt_BR → pt_BR, BR)."""
        loc = (os.environ.get("LC_ALL") or os.environ.get("LC_MESSAGES") or os.environ.get("LANG") or "pt_BR").split(".")[0]
        if "_" not in loc:
            loc = "pt_BR"
        return loc, loc.split("_", 1)[1]

    def _status_busca(self):
        while (c := self.b_status.get_first_child()):
            self.b_status.remove(c)
        for tipo, nome in (("linux", "Flathub"), ("android", "F-Droid"), ("play", "Google Play")):
            e = getattr(self, "erros", {}).get(tipo)
            if e is None:
                continue
            caixa = Gtk.Box(spacing=10, css_classes=["loja-erro-fonte"])
            caixa.append(Gtk.Image(icon_name="network-offline-symbolic"))
            caixa.append(Gtk.Label(label=_t("%1 não respondeu: %2", nome, msg_erro(e)), xalign=0, hexpand=True, wrap=True))
            b = Gtk.Button(label=_t("Tentar de novo"), css_classes=["flat"])
            b.connect("clicked", lambda *_: self._buscar())
            caixa.append(b)
            self.b_status.append(caixa)

    def _mostrar_resultados(self):
        if self.conteudo.get_visible_child_name() != "busca":
            return
        res = self.resultados
        livres = res.get("android") or []
        ids_livres = {a["id"] for a in livres}
        play = [a for a in res.get("play") or [] if a["id"] not in ids_livres]  # instalar direto ganha da Play
        # o app famoso que a pessoa procurou (ex.: "whatsapp") costuma estar só na Play, como 1º
        # resultado: se o nome dele começa com o termo, ele abre a lista
        t = fontes.normalizar(self.busca.get_text().strip())
        topo = [play.pop(0)] if play and fontes.normalizar(play[0]["nome"]).startswith(t) else []
        listas = [topo] + [(play if k == "play" else res.get(k) or []) for k in ("linux", "android", "play") if k in res]
        carregando = any(v is None for v in self.resultados.values())
        apps = fontes.mesclar(*listas)
        self._status_busca()
        if apps:
            encher_grade(self.b_fb, apps, self.abrir_app)
            if carregando:
                for _ in range(2):
                    filho = Gtk.FlowBoxChild(focusable=False)
                    filho.set_child(Gtk.Box(css_classes=["loja-esqueleto"], width_request=240))
                    self.b_fb.append(filho)
            self.b_pilha.set_visible_child_name("lista")
        elif not carregando:
            self.b_pilha.set_visible_child_name("vazio")

    def _filtrar_listas(self, termo):
        """Filtro local das abas Instalados/Atualizações (por nome ou identificador)."""
        t = fontes.normalizar(termo)
        vistos = {}
        for linha in getattr(self, "linhas_filtraveis", []):
            v = not t or t in linha.chave_busca
            linha.set_visible(v)
            for lista in (self.inst_lista, self.upd_lista):
                if linha.is_ancestor(lista):
                    vistos[lista] = vistos.get(lista, False) or v
        for lista, lbl in ((self.inst_lista, self.inst_nada), (self.upd_lista, self.upd_nada)):
            lbl.set_visible(bool(t) and lista in vistos and not vistos[lista])

    def _ativar_primeiro(self):
        c = self.b_fb.get_child_at_index(0)
        if c and isinstance(c.get_child(), Gtk.Button):
            c.get_child().activate()

    # ------------------------------------------------ Instalados
    def _aba_instalados(self):
        self.inst_box = caixa_pagina()
        topo = Gtk.Box(spacing=8, margin_top=10)
        topo.append(Gtk.Label(label=_t("Seus apps"), xalign=0, css_classes=["loja-secao"], hexpand=True))
        b = Gtk.Button(css_classes=["pill"], tooltip_text=_t("Instalar um app Android a partir de um arquivo .apk"))
        cx = Gtk.Box(spacing=6)
        cx.append(Gtk.Image(icon_name="document-open-symbolic"))
        cx.append(Gtk.Label(label=_t("Instalar arquivo APK…")))
        b.set_child(cx)
        b.connect("clicked", lambda *_: self.escolher_apk())
        topo.append(b)
        self.inst_box.append(topo)
        self.inst_lista = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=18, margin_top=8)
        self.inst_box.append(self.inst_lista)
        self.inst_nada = Gtk.Label(label=_t("Nenhum app com esse nome."), css_classes=["dim-label"], visible=False)
        self.inst_box.append(self.inst_nada)
        self.inst_spinner = Adw.Spinner(height_request=48, margin_top=40)
        self.inst_box.append(self.inst_spinner)
        return self.inst_box

    def _grupo(self, titulo, sub=None):
        g = Adw.PreferencesGroup(title=titulo, description=sub)
        return g

    def _linha_app(self, app, extra=None, botao_atualizar=False):
        r = Adw.ActionRow(title=GLib.markup_escape_text(app["nome"]), activatable=True, css_classes=["loja-linha"])
        if extra:
            r.set_subtitle(GLib.markup_escape_text(extra))
        ic = icone(app, 40)
        ic.add_css_class("loja-linha-icone")
        r.add_prefix(ic)
        r.add_suffix(rotulo_selo(app))
        r.add_suffix(BotaoAcao(self, app, grande=False))
        r.chave_busca = fontes.normalizar(f"{app['nome']} {app['id']}")
        self.linhas_filtraveis.append(r)
        r.connect("activated", lambda *_: self.abrir_app(app))
        return r

    def _preencher_instalados(self):
        while (c := self.inst_lista.get_first_child()):
            self.inst_lista.remove(c)
        # o spinner inicial some depois da 1ª leitura
        if getattr(self, "inst_spinner", None):
            self.inst_box.remove(self.inst_spinner)
            self.inst_spinner = None
        self.linhas_filtraveis = [l for l in getattr(self, "linhas_filtraveis", []) if l.get_root()
                                  and not l.is_ancestor(self.inst_lista)]
        loja = self.loja
        if not loja.linux and not loja.android:
            self.inst_lista.append(Adw.StatusPage(icon_name="simba-loja", title=_t("Nenhum app instalado pela Loja"),
                                                  description=_t("Os apps que você instalar aparecem aqui.")))
            return
        itens = []
        for aid, inf in loja.linux.items():
            app = {"tipo": "linux", "origem": "flathub", "id": aid, "nome": inf["nome"], "icone_nome": aid}
            partes = [x for x in (inf.get("versao") and _t("Versão %1", inf["versao"]),
                                  (inf.get("tamanho") or "").replace("\xa0", " ").replace(".", _DEC)) if x]
            itens.append((app, " · ".join(partes)))
        for pkg, inf in loja.android.items():
            app = self._app_android_instalado(pkg, inf)
            itens.append((app, _t("Versão %1", app["versao"]) if app.get("versao") and app["origem"] == "fdroid" else pkg))
        itens.sort(key=lambda x: (x[0]["nome"] or "").lower())
        n_l, n_a = len(loja.linux), len(loja.android)
        g = self._grupo(_t("%1 apps", len(itens)) if len(itens) != 1 else _t("1 app"),
                        _t("%1 para Linux e %2 para Android (os do próprio sistema Android não aparecem)", n_l, n_a))
        for app, extra in itens:
            g.add(self._linha_app(app, extra))
        self.inst_lista.append(g)
        self._filtrar_listas(self.busca.get_text().strip() if self.abas.get_visible_child_name() == "biblioteca" else "")

    def _app_android_instalado(self, pkg, inf):
        base = self.loja.indice.app(pkg) if self.loja.indice_pronto else None
        app = dict(base) if base else {"tipo": "android", "origem": "android", "id": pkg}
        app["nome"] = inf.get("nome") or app.get("nome") or pkg
        if inf.get("icone_arq") and os.path.exists(inf["icone_arq"]):
            app["icone_arq"] = inf["icone_arq"]
        return app

    # ------------------------------------------------ Atualizações
    def _aba_atualizacoes(self):
        c = caixa_pagina()
        topo = Gtk.Box(spacing=8, margin_top=10)
        tx = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, hexpand=True)
        tx.append(Gtk.Label(label=_t("Atualizações"), xalign=0, css_classes=["loja-secao"]))
        self.upd_sub = Gtk.Label(xalign=0, css_classes=["loja-secao-sub"], wrap=True)
        tx.append(self.upd_sub)
        topo.append(tx)
        self.b_procurar = Gtk.Button(icon_name="view-refresh-symbolic", tooltip_text=_t("Procurar atualizações"),
                                     css_classes=["circular"], valign=Gtk.Align.CENTER)
        self.b_procurar.connect("clicked", lambda *_: self.procurar_atualizacoes(ligar_android=False))
        topo.append(self.b_procurar)
        self.b_tudo = Gtk.Button(label=_t("Atualizar tudo"), css_classes=["pill", "suggested-action"],
                                 valign=Gtk.Align.CENTER, visible=False)
        self.b_tudo.connect("clicked", lambda *_: self._atualizar_tudo())
        topo.append(self.b_tudo)
        c.append(topo)
        self.upd_pilha = Gtk.Stack(transition_type=TRANSICAO, vhomogeneous=False)
        self.upd_lista = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=18, margin_top=8)
        self.upd_nada = Gtk.Label(label=_t("Nenhum app com esse nome."), css_classes=["dim-label"], visible=False)
        caixa_upd = Gtk.Box(orientation=Gtk.Orientation.VERTICAL)
        caixa_upd.append(self.upd_lista)
        caixa_upd.append(self.upd_nada)
        self.upd_pilha.add_named(caixa_upd, "lista")
        carregando = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=12, margin_top=60)
        carregando.append(Adw.Spinner(height_request=40))
        carregando.append(Gtk.Label(label=_t("Procurando atualizações…"), css_classes=["dim-label"]))
        self.upd_pilha.add_named(carregando, "carregando")
        c.append(self.upd_pilha)
        return c

    def _procurar_atualizacoes_auto(self):
        self.procurar_atualizacoes(ligar_android=False)
        return False

    def procurar_atualizacoes(self, ligar_android=False):
        self.upd_pilha.set_visible_child_name("carregando")
        self.b_procurar.set_sensitive(False)
        self.upd_sub.set_label("")

        def ler():
            lin = fontes.flatpak_atualizacoes()
            if ligar_android and apkmod and self.loja.android_ok:
                apkmod.garantir_sessao()
            vers = fontes.android_versoes()
            return lin, vers

        def fim(r, _e):
            lin, vers = r or (None, None)
            self.loja.updates_linux = lin or []
            self.loja.versoes_android = vers
            self.linux_falhou = lin is None

            def com_indice(_e2):
                ups = []
                if vers and self.loja.indice_pronto:
                    for pkg, vc in vers.items():
                        a = self.loja.indice.app(pkg)
                        if a and a.get("version_code") and a["version_code"] > vc:
                            a["versao_instalada"] = vc
                            ups.append(a)
                self.loja.updates_android = ups
                self.b_procurar.set_sensitive(True)
                self._preencher_atualizacoes()
                self.loja.notificar()
            self.loja.com_indice(com_indice)
        em_fundo(ler, fim)

    def _preencher_atualizacoes(self):
        while (c := self.upd_lista.get_first_child()):
            self.upd_lista.remove(c)
        loja = self.loja
        n = len(loja.updates_linux) + len(loja.updates_android)
        self._badge(n)
        self.b_tudo.set_visible(n > 1)
        self.upd_sub.set_label(_t("Tudo em dia.") if n == 0 else
                               _t("1 atualização disponível") if n == 1 else _t("%1 atualizações disponíveis", n))
        self.linhas_filtraveis = [l for l in getattr(self, "linhas_filtraveis", []) if l.get_root()
                                  and not l.is_ancestor(self.upd_lista)]
        itens = []
        for u in loja.updates_linux:
            inf = loja.linux.get(u["id"]) or {}
            app = {"tipo": "linux", "origem": "flathub", "id": u["id"], "nome": inf.get("nome") or u["id"],
                   "icone_nome": u["id"]}
            itens.append((app, _t("%1 → %2", inf.get("versao") or "?", u["versao"]) if u.get("versao") else ""))
        for a in loja.updates_android:
            itens.append((a, _t("Nova versão %1", a.get("versao") or "")))
        if itens:
            itens.sort(key=lambda x: (x[0].get("nome") or "").lower())
            g = self._grupo(_t("Disponíveis"))
            for app, txt in itens:
                g.add(self._linha_app(app, txt))
            self.upd_lista.append(g)
        if getattr(self, "linux_falhou", False):
            r = Adw.ActionRow(title=_t("Não foi possível procurar atualizações do Linux"),
                              subtitle=_t("Verifique a conexão e tente de novo."))
            r.add_prefix(Gtk.Image(icon_name="network-offline-symbolic"))
            self.upd_lista.append(self._embrulhar(r))
        if loja.android_ok and loja.versoes_android is None:
            r = Adw.ActionRow(title=_t("O Android está desligado"),
                              subtitle=_t("Ligue o Android para ver se os apps do F-Droid têm versão nova."))
            r.add_prefix(Gtk.Image(icon_name="simba-android", pixel_size=32))
            b = Gtk.Button(label=_t("Verificar"), valign=Gtk.Align.CENTER)
            b.connect("clicked", lambda *_: self.procurar_atualizacoes(ligar_android=True))
            r.add_suffix(b)
            self.upd_lista.append(self._embrulhar(r))
        nota = Gtk.Label(label=_t("Apps da Google Play são atualizados pela Aurora Store."), xalign=0,
                         css_classes=["dim-label", "caption"], wrap=True)
        self.upd_lista.append(nota)
        self._filtrar_listas(self.busca.get_text().strip() if self.abas.get_visible_child_name() == "biblioteca" else "")
        if n == 0 and not getattr(self, "linux_falhou", False):
            self.upd_lista.prepend(Adw.StatusPage(icon_name="emblem-ok-symbolic", title=_t("Tudo em dia"),
                                                  description=_t("Os apps do Linux também se atualizam sozinhos todos os dias.")))
        self.upd_pilha.set_visible_child_name("lista")

    def _embrulhar(self, linha):
        lb = Gtk.ListBox(css_classes=["boxed-list"], selection_mode=Gtk.SelectionMode.NONE)
        lb.append(linha)
        return lb

    def _atualizar_tudo(self):
        for u in list(self.loja.updates_linux):
            inf = self.loja.linux.get(u["id"]) or {}
            self.loja.iniciar({"tipo": "linux", "origem": "flathub", "id": u["id"], "nome": inf.get("nome") or u["id"]},
                              "atualizar")
        for a in list(self.loja.updates_android):
            self.loja.iniciar(a, "instalar")

    # ------------------------------------------------ listas e categorias
    def abrir_lista(self, titulo, fonte):
        c = caixa_pagina()
        sec = Secao(titulo, None, None, self.abrir_app, n=60)
        sec.get_first_child().set_visible(False)
        if fonte in ("play-populares", "play-jogos"):
            sec.carregar = lambda cb: self._play(fonte[5:], cb)
        elif fonte.startswith("colecao-"):
            col = next(c for c in fontes.COLECOES if c[0] == fonte[8:])
            sec.carregar = lambda cb: em_fundo(lambda: fontes.colecao_mista(fonte, col[4]),
                                               lambda r, e: cb(self._sugerir(r), e))
        elif fonte == "fdroid-destaques":
            sec.carregar = self._destaques_android
        elif fonte == "fdroid-recentes":
            sec.carregar = lambda cb: self.loja.com_indice(lambda e: cb(self.loja.indice.recentes(60) if e is None else None, e))
        else:
            sec.carregar = lambda cb: self._colecao(fonte, cb, 60)
        c.append(sec)
        self._empurrar(titulo, rolagem(c))
        sec.recarregar()

    def abrir_categoria(self, cid, tipo="linux"):
        _cid, nome, _ic, fh, fd = next(x for x in fontes.CATEGORIAS if x[0] == cid)
        c = caixa_pagina()
        c.append(Gtk.Label(label=_t(nome), xalign=0, css_classes=["title-1"], margin_top=6))
        secoes = []
        if tipo in ("linux", "todos"):
            secoes.append(Secao(_t("%1 para Linux", _t(nome)), _t("Do Flathub"),
                                lambda cb: self._colecao(f"category/{fh}", cb, 60), self.abrir_app, n=60))
        if tipo in ("android", "todos"):
            secoes.append(Secao(_t("%1 para Android", _t(nome)), _t("Do F-Droid"),
                                lambda cb: self.loja.com_indice(lambda e: cb(self.loja.indice.categoria(fd, 60) if e is None else None, e)),
                                self.abrir_app, n=60))
        for sc in secoes:
            c.append(sc)
        self._empurrar(_t(nome), rolagem(c))
        for sc in secoes:
            sc.recarregar()

    def _empurrar(self, titulo, conteudo, tag=None):
        tv = Adw.ToolbarView()
        tv.add_top_bar(Adw.HeaderBar())
        tv.set_content(conteudo)
        pg = Adw.NavigationPage(child=tv, title=titulo, tag=tag)
        self.nav.push(pg)
        return pg

    # ------------------------------------------------ página do app
    def abrir_app(self, app):
        if app.get("origem") == "play" and not app.get("id_play"):
            self.abrir_play(None, app.get("termo"))
            return
        pg = PaginaApp(self, app)
        self.nav.push(pg)

    # ------------------------------------------------ Android
    def abrir_play(self, pkg=None, termo=None):
        if not apkmod:
            return
        if not self.loja.android_ok:
            self.preparar_android()
            return
        self.toast(_t("Abrindo a Aurora Store…"))

        def corre():
            if not apkmod.garantir_sessao():
                return False
            return fontes.play_abrir(pkg, termo)

        def fim(ok, _e):
            if ok:
                return
            if playmod and isinstance(_e, playmod.ErroPlay):
                msg = {"android": _t("O Android não respondeu. Tente de novo."),
                       "ocupado": _t("O Android está ocupado. Tente de novo em instantes."),
                       "interrompido": _t("Um app Android foi aberto. Tente de novo."),
                       "sem-aurora": MSG_SEM_AURORA}.get(
                    str(_e), _t("O Android não iniciou. Tente de novo."))
            else:
                msg = _t("O Android não iniciou. Tente de novo.")
            self.toast(msg)
        em_fundo(corre, fim)

    def preparar_android(self):
        try:
            p = subprocess.Popen(["simba-apk", "preparar"], start_new_session=True,
                                 stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        except OSError:
            self.toast(_t("O instalador de apps Android não está disponível."))
            return
        GLib.child_watch_add(GLib.PRIORITY_DEFAULT, p.pid, lambda *_: self.loja.recarregar())

    def escolher_apk(self):
        dlg = Gtk.FileDialog(title=_t("Escolha um arquivo .apk"), modal=True)
        filtro = Gtk.FileFilter(name=_t("Apps Android (.apk)"))
        filtro.add_pattern("*.apk")
        filtro.add_pattern("*.APK")
        filtro.add_mime_type("application/vnd.android.package-archive")
        filtros = Gio.ListStore.new(Gtk.FileFilter)
        filtros.append(filtro)
        dlg.set_filters(filtros)
        dlg.set_default_filter(filtro)
        downloads = GLib.get_user_special_dir(GLib.UserDirectory.DIRECTORY_DOWNLOAD)
        if downloads and os.path.isdir(downloads):
            dlg.set_initial_folder(Gio.File.new_for_path(downloads))

        def escolheu(d, res):
            try:
                f = d.open_finish(res)
            except GLib.Error:
                return
            if not f or not f.get_path():
                return
            p = subprocess.Popen(["simba-apk", f.get_path()], start_new_session=True,
                                 stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            GLib.child_watch_add(GLib.PRIORITY_DEFAULT, p.pid, lambda *_: self.loja.recarregar())
        dlg.open(self, None, escolheu)

    # ------------------------------------------------ remoção e avisos
    def confirmar_remocao(self, app):
        nome = app.get("nome") or app["id"]
        d = Adw.AlertDialog(heading=_t("Remover %1?", nome),
                            body=_t("O app e os dados dele neste computador serão apagados.") if app["tipo"] == "android"
                            else _t("O app será removido. Suas configurações dele ficam guardadas na sua pasta pessoal."))
        d.add_response("cancelar", _t("Cancelar"))
        d.add_response("remover", _t("Remover"))
        d.set_response_appearance("remover", Adw.ResponseAppearance.DESTRUCTIVE)
        d.set_default_response("cancelar")
        d.set_close_response("cancelar")
        d.connect("response", lambda _d, r: r == "remover" and self.loja.iniciar(app, "remover"))
        d.present(self)

    def _ao_fechar(self, *_):
        """Janela fechada: a aplicação pode continuar viva (hold) até a operação Android
        terminar; solta as referências para uma nova janela poder ser criada depois."""
        if self.loja.ao_terminar == self._terminou:
            self.loja.ao_terminar = None
        if self.app.janela is self:
            self.app.janela = None
        return False

    def _terminou(self, op, ok, erro, detalhe):
        nome = op.app.get("nome") or op.app["id"]
        if op.cancelar or (not ok and detalhe == "cancelado"):
            self.toast(_t("Cancelado."))
            return
        if not ok and op.app.get("origem") == "play" and detalhe == "pago":
            self.toast(_t("%1 é pago", nome) + " — " + MSG_PAGO)
            return
        if ok:
            txt = {"instalar": _t("%1 foi instalado", nome), "remover": _t("%1 foi removido", nome),
                   "atualizar": _t("%1 foi atualizado", nome)}[op.acao]
            t = Adw.Toast(title=txt, timeout=5)
            if op.acao != "remover" and self.loja.instalado(op.app):
                t.set_button_label(_t("Abrir"))
                t.connect("button-clicked", lambda *_: self.loja.abrir(op.app))
            self.toasts.add_toast(t)
            if not self.is_active():
                soltar(["notify-send", "-a", _t("Loja"), "-i", "simba-loja", txt])
            if op.acao == "atualizar" or op.acao == "instalar":
                self._preencher_atualizacoes()
            return
        titulo = {"instalar": _t("Não foi possível instalar %1", nome), "remover": _t("Não foi possível remover %1", nome),
                  "atualizar": _t("Não foi possível atualizar %1", nome)}[op.acao]
        if erro is not None:
            corpo = msg_erro(erro)
        elif op.app.get("origem") == "play" and op.acao != "remover":
            corpo = {"tempo esgotado": _t("A Aurora Store demorou demais para instalar. Tente de novo."),
                     "android": _t("O Android não respondeu. Tente de novo."),
                     "interrompido": _t("A instalação parou porque um app Android foi aberto. Tente de novo."),
                     "aurora-visivel": _t("A Aurora Store precisa da sua atenção na janela que abriu. Resolva por lá e tente de novo."),
                     "sem-aurora": MSG_SEM_AURORA,
                     "ocupado": _t("O Android está ocupado. Tente de novo em instantes."),
                     "pacote": _t("Este app não tem um nome de pacote Android válido."),
                     "pago": MSG_PAGO}.get(
                detalhe, detalhe or _t("A Aurora Store não conseguiu instalar o app. Tente de novo."))
        elif op.app["tipo"] == "android" and op.acao != "remover":
            corpo = _t("O Android recusou o app. Se ele já estava instalado de outra fonte (Google Play, outro .apk), remova-o antes e tente de novo.")
        else:
            corpo = _t("Verifique a conexão e tente de novo.")
        d = Adw.AlertDialog(heading=titulo, body=corpo)
        if detalhe:
            ex = Gtk.Expander(label=_t("Detalhes"))
            lbl = Gtk.Label(label=detalhe[-3000:], wrap=True, xalign=0, selectable=True, css_classes=["monospace", "caption"])
            ex.set_child(Gtk.ScrolledWindow(child=lbl, min_content_height=120, max_content_height=240,
                                            propagate_natural_height=True))
            d.set_extra_child(ex)
        d.add_response("ok", _t("Fechar"))
        d.add_response("tentar", _t("Tentar de novo"))
        d.set_response_appearance("tentar", Adw.ResponseAppearance.SUGGESTED)
        d.connect("response", lambda _d, r: r == "tentar" and self.loja.iniciar(op.app, op.acao))
        d.present(self)

    def _ao_focar(self, *_):
        if self.is_active() and time.time() - self._ultimo_foco > 5 and not self.loja.ops:
            self._ultimo_foco = time.time()
            self.loja.recarregar()

    def toast(self, texto):
        self.toasts.add_toast(Adw.Toast(title=texto, timeout=4))

    def _ao_recarregar(self):
        self._preencher_instalados()

    def _recarregar_tudo(self):
        self.loja.recarregar()
        self._carregar_inicio()
        # instalou/removeu por fora (terminal, Menu Iniciar, simba-apk): relê ao voltar para a janela
        self._ultimo_foco = time.time()
        self.connect("notify::is-active", self._ao_focar)
        self.procurar_atualizacoes()

    # chamado pela Loja quando algo muda
    def atualizar(self):
        pass


class OuvinteInstalados(GObject.Object):
    """Refaz a aba Instalados quando a lista muda (sem recriar a cada progresso)."""

    def __init__(self, janela):
        super().__init__()
        self.janela = janela
        self.antes = None

    def atualizar(self):
        loja = self.janela.loja
        agora = (tuple(sorted(loja.linux)), tuple(sorted(loja.android)))
        self.janela.and_preparar.set_visible(loja.android_ok is False)
        self.janela.and_pronto.set_visible(bool(loja.android_ok))
        if agora != self.antes:
            self.antes = agora
            self.janela._preencher_instalados()


# ================================================================= página do app

class PaginaApp(Adw.NavigationPage):
    def __init__(self, janela, app):
        super().__init__(title=app.get("nome") or app["id"], tag=f"app:{app['tipo']}:{app['id']}")
        self.janela, self.app = janela, app
        tv = Adw.ToolbarView()
        tv.add_top_bar(Adw.HeaderBar())
        self.pilha = Gtk.Stack(transition_type=TRANSICAO)
        tv.set_content(self.pilha)
        self.set_child(tv)
        carregando = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=12, valign=Gtk.Align.CENTER)
        carregando.append(Adw.Spinner(height_request=48))
        carregando.append(Gtk.Label(label=_t("Carregando…"), css_classes=["dim-label"]))
        if app.get("nome") and app["nome"] != app["id"]:
            carregando = self._montar(app, previa=True)   # veio de um cartão: ícone e nome já na hora
        self.pilha.add_named(carregando, "carregando")
        self.erro = Adw.StatusPage(icon_name="network-offline-symbolic", title=_t("Não foi possível carregar"))
        b = Gtk.Button(label=_t("Tentar de novo"), css_classes=["pill", "suggested-action"], halign=Gtk.Align.CENTER)
        b.connect("clicked", lambda *_: self.carregar())
        self.erro.set_child(b)
        self.pilha.add_named(self.erro, "erro")
        self.carregar()
        if app["tipo"] == "android" and janela.loja.android_ok and playmod and hasattr(playmod, "aquecer"):
            # enquanto a pessoa lê a página, o Android liga em segundo plano (se há memória)
            threading.Thread(target=lambda: playmod.aquecer(forcar=True), daemon=True).start()

    def carregar(self):
        self.pilha.set_visible_child_name("carregando")
        app = self.app
        if app["tipo"] == "linux":
            em_fundo(lambda: fontes.flathub_detalhes(app["id"]), self._chegou)
        elif app.get("origem") == "play":
            GLib.idle_add(lambda: (self._chegou(dict(app), None), False)[1])
        else:
            def com_indice(e):
                completo = self.janela.loja.indice.app(app["id"]) if e is None else None
                if completo:
                    self._chegou(completo, None)
                elif app.get("origem") in ("android",) or self.janela.loja.instalado(app):
                    self._chegou(dict(app, descricao=""), None)  # instalado de outra fonte
                else:
                    self._chegou(None, e or fontes.ErroFonte("404"))
            self.janela.loja.com_indice(com_indice)

    def _chegou(self, d, e):
        if d is None:
            if self.app["tipo"] == "linux" and self.janela.loja.instalado(self.app) and isinstance(e, fontes.ErroFonte):
                d = dict(self.app, descricao="")  # instalado de outro repositório
            else:
                self.erro.set_description(msg_erro(e))
                self.pilha.set_visible_child_name("erro")
                return
        for k in ("icone_arq", "icone_nome"):
            if self.app.get(k) and not d.get("icone"):
                d[k] = self.app[k]
        self.app = d
        self.set_title(d.get("nome") or d["id"])
        old = self.pilha.get_child_by_name("pronto")
        if old:
            self.pilha.remove(old)
        self.pilha.add_named(self._montar(d), "pronto")
        self.pilha.set_visible_child_name("pronto")

    def _montar(self, d, previa=False):
        """A página do app. `previa`: só o topo, com blocos pulsando no lugar do que falta chegar."""
        c = caixa_pagina()
        c.set_spacing(16)
        # herói do app: gradiente da cor do ícone + captura desfocada, como no Início
        ov = self.janela._fundo_app(d, "loja-app-heroi-fundo")
        ov.add_overlay(Gtk.Box(css_classes=["loja-heroi-veu"]))
        caixa_heroi = Gtk.Box(css_classes=["loja-heroi"], margin_top=6)
        caixa_heroi.set_overflow(Gtk.Overflow.HIDDEN)
        ov.set_hexpand(True)
        topo = Gtk.Box(spacing=26, css_classes=["loja-heroi-texto"], margin_start=36, margin_end=36,
                       margin_top=30, margin_bottom=30, hexpand=True)
        # fundo e texto na mesma célula de uma grade (desenhados nessa ordem): a altura vem do
        # texto medido na largura real. Com o texto como camada de um Gtk.Overlay, nome longo +
        # avaliação + selo deixavam o fundo mais baixo e o botão Instalar saía cortado.
        grade = Gtk.Grid(hexpand=True)
        grade.attach(ov, 0, 0, 1, 1)
        grade.attach(topo, 0, 0, 1, 1)
        caixa_heroi.append(grade)
        ic = icone(d, 128)
        ic.add_css_class("loja-heroi-icone")
        topo.append(andamento.IconeVivo(self.janela.loja, d, ic, 128))
        tx = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=6, valign=Gtk.Align.CENTER, hexpand=True)
        tx.append(Gtk.Label(label=d.get("nome") or d["id"], xalign=0, wrap=True, css_classes=["loja-heroi-nome"],
                            selectable=False))
        if d.get("resumo"):
            tx.append(Gtk.Label(label=d["resumo"], xalign=0, wrap=True, css_classes=["loja-heroi-resumo"]))
        linha = Gtk.Box(spacing=8)
        linha.append(rotulo_selo(d))
        if d.get("dev"):
            dev = Gtk.Box(spacing=4)
            if d.get("verificado"):
                v = Gtk.Image(icon_name="emblem-ok-symbolic",
                              tooltip_text=_t("Desenvolvedor verificado pelo Flathub"))
                dev.append(v)
            dev.append(Gtk.Label(label=d["dev"], css_classes=["loja-heroi-resumo"], ellipsize=Pango.EllipsizeMode.END))
            linha.append(dev)
        tx.append(linha)
        def bloco(w, h, **k):
            return Gtk.Box(width_request=w, height_request=h, css_classes=["loja-osso"], **k)
        if previa:
            tx.append(bloco(150, 42, halign=Gtk.Align.START, margin_top=8))
        else:
            acao = BotaoAcao(self.janela, d, grande=True)
            acao.set_halign(Gtk.Align.START)
            acao.set_margin_top(8)
            tx.append(acao)
        topo.append(tx)
        janela = self.janela
        # lado a lado, o GTK mede a altura do texto na menor largura dele: sem este mínimo o topo
        # crescia e encolhia conforme o botão (Instalar, progresso, Abrir)
        topo.connect("notify::orientation", lambda t, _p: tx.set_size_request(
            430 if t.get_orientation() == Gtk.Orientation.HORIZONTAL else -1, -1))
        topo.set_orientation(Gtk.Orientation.VERTICAL)
        topo.set_orientation(Gtk.Orientation.VERTICAL if janela.estreito else Gtk.Orientation.HORIZONTAL)
        janela.adaptaveis.append(topo)
        c.append(caixa_heroi)
        if previa:
            caps = Gtk.Box(spacing=14, homogeneous=True)
            for _i in range(3):
                caps.append(bloco(90, 190))
            c.append(caps)
            for w in (420, 340, 380):
                c.append(bloco(min(w, 300) if janela.estreito else w, 14, halign=Gtk.Align.START))
            return rolagem(c)

        # avisos
        avisos = []
        if fontes.bloqueia_android_pc(d)[0]:
            avisos.append(MSG_BLOQUEIA + " " + _t("Use pelo site do banco ou no seu celular."))
        if d["tipo"] == "android" and d.get("abis") and not any(a in fontes.ABI_PREFERIDAS for a in d["abis"]):
            avisos.append(_t("Feito para celulares ARM: roda pela camada de compatibilidade e pode ficar mais lento."))
        af = {"Ads": _t("anúncios"), "Tracking": _t("rastreamento"), "NonFreeNet": _t("serviços de rede não livres"),
              "NonFreeAdd": _t("propaganda de apps pagos"), "NonFreeDep": _t("dependências não livres"),
              "KnownVuln": _t("falha de segurança conhecida"), "NSFW": _t("conteúdo adulto"),
              "UpstreamNonFree": _t("partes não livres no código original")}
        afs = [af.get(x, x) for x in d.get("antifeatures") or []]
        if afs:
            avisos.append(_t("Atenção, este app tem: %1.", ", ".join(afs)))
        if d.get("livre") is False and d["tipo"] == "linux":
            avisos.append(_t("App proprietário: o código não é aberto."))
        if d["tipo"] == "android" and not self.janela.loja.android_ok:
            avisos.append(_t("Na primeira vez, o Simba prepara o Android com a Aurora Store (cerca de 1 GB, alguns minutos)."))
        for a in avisos:
            av = Gtk.Box(spacing=10, css_classes=["loja-aviso"])
            av.append(Gtk.Image(icon_name="dialog-information-symbolic"))
            av.append(Gtk.Label(label=a, wrap=True, xalign=0, hexpand=True))
            c.append(av)

        # capturas
        if d.get("capturas"):
            c.append(self._capturas(d))

        # novidades
        if d.get("novidades"):
            c.append(Gtk.Label(label=_t("Novidades da versão %1", d.get("versao") or ""), xalign=0, css_classes=["title-4"]))
            c.append(Gtk.Label(label=d["novidades"].strip(), xalign=0, wrap=True, selectable=True, css_classes=["loja-sub"]))

        # descrição
        if d.get("descricao"):
            c.append(Gtk.Label(label=_t("Sobre"), xalign=0, css_classes=["title-4"]))
            desc = Gtk.Label(xalign=0, wrap=True, selectable=True, use_markup=True, wrap_mode=Pango.WrapMode.WORD_CHAR)
            try:
                desc.set_markup(d["descricao"])
            except Exception:  # noqa: BLE001
                desc.set_text(d["descricao"])
            if len(d["descricao"]) > 700:
                rev = Gtk.Revealer(transition_type=Gtk.RevealerTransitionType.SLIDE_DOWN)
                curto = Gtk.Label(xalign=0, wrap=True, label=re.sub(r"<[^>]+>", "", d["descricao"])[:500].rsplit(" ", 1)[0] + "…")
                rev.set_child(desc)
                c.append(curto)
                c.append(rev)
                b = Gtk.Button(label=_t("Mostrar mais"), css_classes=["flat"], halign=Gtk.Align.START)

                def alterna(btn):
                    aberto = not rev.get_reveal_child()
                    rev.set_reveal_child(aberto)
                    curto.set_visible(not aberto)
                    btn.set_label(_t("Mostrar menos") if aberto else _t("Mostrar mais"))
                b.connect("clicked", alterna)
                c.append(b)
            else:
                c.append(desc)

        # informações
        g = Adw.PreferencesGroup(title=_t("Informações"))
        lin = []
        _texto, _cls = selo(d)
        lin.append(("emblem-system-symbolic", _t("Origem"), _texto))
        if d.get("versao"):
            lin.append(("tag-symbolic", _t("Versão"), d["versao"]))
        if d.get("data"):
            lin.append(("x-office-calendar-symbolic", _t("Atualizado em"), data_curta(d["data"])))
        if d.get("tam_baixar"):
            lin.append(("folder-download-symbolic", _t("Download"), tam(d["tam_baixar"])))
        if d.get("tam_instalado"):
            lin.append(("drive-harddisk-symbolic", _t("Espaço no disco"), tam(d["tam_instalado"])))
        if d.get("licenca"):
            lic = _t("proprietária") if d["licenca"] == "proprietária" else d["licenca"]
            lin.append(("text-x-generic-symbolic", _t("Licença"), lic))
        if d.get("dev"):
            lin.append(("system-users-symbolic", _t("Desenvolvedor"), d["dev"]))
        if d.get("nota"):
            lin.append(("starred-symbolic", _t("Nota na Google Play"), f"★ {d['nota']}"))
        if d.get("instalacoes"):
            lin.append(("folder-download-symbolic", _t("Downloads"), d["instalacoes"]))
        if d.get("origem") == "play":
            lin.append(("emblem-documents-symbolic", _t("Preço"), _t("Grátis") if d.get("gratis") else _t("Pago")))
        lin.append(("dialog-information-symbolic", _t("Identificador"), d["id"]))
        for ic, tit, val in lin:
            r = Adw.ActionRow(title=tit, subtitle=GLib.markup_escape_text(str(val)), subtitle_selectable=True)
            r.add_css_class("property")
            r.add_prefix(Gtk.Image(icon_name=ic))
            g.add(r)
        if d.get("site"):
            r = Adw.ActionRow(title=_t("Site"), subtitle=GLib.markup_escape_text(d["site"]), activatable=True)
            r.add_css_class("property")
            r.add_prefix(Gtk.Image(icon_name="web-browser-symbolic"))
            r.add_suffix(Gtk.Image(icon_name="adw-external-link-symbolic"))
            r.connect("activated", lambda *_: Gtk.UriLauncher(uri=d["site"]).launch(self.janela, None, None))
            g.add(r)
        if d["tipo"] == "android" and d.get("origem") != "play":
            r = Adw.ActionRow(title=_t("Ver na Aurora Store"), subtitle=_t("Abre a página deste app da Google Play na Aurora Store do Android"),
                              activatable=True)
            r.add_prefix(Gtk.Image(icon_name="simba-android"))
            r.add_suffix(Gtk.Image(icon_name="go-next-symbolic"))
            r.connect("activated", lambda *_: self.janela.abrir_play(d["id"]))
            g.add(r)
        c.append(g)
        return rolagem(c, 1000)

    def _capturas(self, d):
        if d["tipo"] == "android":
            # capturas de celular (em pé): faixa horizontal com várias lado a lado
            faixa = Gtk.Box(spacing=12)
            for url in d["capturas"]:
                pic = Gtk.Picture(content_fit=Gtk.ContentFit.CONTAIN, can_shrink=True,
                                  css_classes=["loja-captura"])
                pic.set_size_request(200, 420)
                faixa.append(pic)
                IMAGENS.carregar(url, pic.set_paintable)
            sw = Gtk.ScrolledWindow(child=faixa, vscrollbar_policy=Gtk.PolicyType.NEVER,
                                    hscrollbar_policy=Gtk.PolicyType.AUTOMATIC, propagate_natural_height=True)
            return sw
        caixa = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=6)
        sobre = Gtk.Overlay()
        car = Adw.Carousel(spacing=12, allow_scroll_wheel=False, height_request=380)
        for url in d["capturas"]:
            pic = Gtk.Picture(content_fit=Gtk.ContentFit.CONTAIN, can_shrink=True, hexpand=True,
                              css_classes=["loja-captura"])
            pic.set_size_request(-1, 380)
            car.append(pic)
            IMAGENS.carregar(url, pic.set_paintable)
        sobre.set_child(car)
        if len(d["capturas"]) > 1:
            for direcao, ic, al in ((-1, "go-previous-symbolic", Gtk.Align.START), (1, "go-next-symbolic", Gtk.Align.END)):
                b = Gtk.Button(icon_name=ic, css_classes=["circular", "osd"], halign=al, valign=Gtk.Align.CENTER,
                               margin_start=10, margin_end=10,
                               tooltip_text=_t("Anterior") if direcao < 0 else _t("Próxima"))

                def ir(_b, dd=direcao):
                    n = car.get_n_pages()
                    i = (round(car.get_position()) + dd) % n
                    car.scroll_to(car.get_nth_page(i), True)
                b.connect("clicked", ir)
                sobre.add_overlay(b)
        caixa.append(sobre)
        if len(d["capturas"]) > 1:
            caixa.append(Adw.CarouselIndicatorDots(carousel=car))
        return caixa


# ================================================================= aplicação

class App(Adw.Application):
    def __init__(self):
        super().__init__(application_id=APP_ID, flags=Gio.ApplicationFlags.HANDLES_COMMAND_LINE)
        self.loja = Loja()
        self.loja.app = self
        self.janela = None

    def _garantir_janela(self):
        if not self.janela:
            self.janela = Janela(self)
            self._ouvinte = OuvinteInstalados(self.janela)
            self.loja.ouvintes.add(self._ouvinte)
        return self.janela

    def do_command_line(self, cl):
        args = cl.get_arguments()[1:]
        j = self._garantir_janela()
        j.present()
        if args:
            GLib.idle_add(lambda: (self._tratar(j, args), False)[1])
        return 0

    def _tratar(self, j, args):
        a = args[0]
        if a.startswith("appstream://") or a.startswith("appstream:"):
            aid = a.split(":", 1)[1].lstrip("/")
            aid = re.sub(r"\.desktop$", "", aid)
            j.abrir_app({"tipo": "linux", "origem": "flathub", "id": aid, "nome": aid})
        elif a.startswith("android://"):
            pkg = a[len("android://"):].strip("/")
            j.abrir_app({"tipo": "android", "origem": "fdroid", "id": pkg, "nome": pkg})
        elif a in ("buscar", "--buscar") and len(args) > 1:
            j.busca.set_text(" ".join(args[1:]))
        elif a == "categoria" and len(args) > 1:
            j.abrir_categoria(args[1], args[2] if len(args) > 2 else "linux")
        elif a in ("instalados", "atualizacoes", "biblioteca", "inicio", "linux", "android"):
            j.ir("biblioteca" if a in ("instalados", "atualizacoes") else a)


def main():
    return App().run(sys.argv)


if __name__ == "__main__":
    sys.exit(main())
