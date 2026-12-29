"""Serviço de arquivos no Simba OS (`simba-remoto --arquivos`, simba-remoto-arquivos.service).

Fica sem interface nenhuma, para gastar pouco. A janela do pedido é outro processo
(`--arquivos-pedido`: recebe o pedido em JSON na entrada e devolve a resposta na saída)."""
import json
import logging
import os
import signal
import subprocess
import sys
import threading
import time

log = logging.getLogger("simba-remoto.rede")
TITULO = "Simba Remoto - pedido de arquivos"


def _perguntar(info):
    if os.environ.get("SIMBA_REMOTO_TESTE_ARQUIVOS"):        # testes: "sim", "sempre", "ver" ou "nao"
        r = os.environ["SIMBA_REMOTO_TESTE_ARQUIVOS"]
        return {"aceito": r != "nao", "gravar": r != "ver", "sempre": r == "sempre"}
    from .rede import PRAZO_PEDIDO
    try:
        r = subprocess.run([sys.executable, "-m", "simba_remoto", "--arquivos-pedido"], input=json.dumps(info),
                           capture_output=True, text=True, timeout=PRAZO_PEDIDO + 5)
        return json.loads(r.stdout.strip().splitlines()[-1])
    except (OSError, ValueError, IndexError, subprocess.SubprocessError) as e:
        log.warning("janela do pedido: %s", e)
        return {"aceito": False, "respondeu": False}


def _notificar(titulo, texto, arquivo=None):
    def rodar():
        try:
            cmd = ["notify-send", "-a", "Simba Remoto", "-i", "com.simba.Remoto", titulo, texto]
            if arquivo:
                cmd += ["-A", "pasta=Mostrar na pasta", "-t", "12000"]
            r = subprocess.run(cmd, capture_output=True, text=True, timeout=120)
            if arquivo and r.stdout.strip() == "pasta":
                from pathlib import Path
                subprocess.run(["gdbus", "call", "--session", "--dest", "org.freedesktop.FileManager1", "--object-path",
                                "/org/freedesktop/FileManager1", "--method", "org.freedesktop.FileManager1.ShowItems",
                                json.dumps([Path(arquivo).as_uri()]), ""], capture_output=True, timeout=20)
        except (OSError, subprocess.SubprocessError):
            pass
    threading.Thread(target=rodar, daemon=True).start()


def main():
    from . import atualizar
    from .__main__ import configurar_log
    from .rede import MontagemRclone, Rede, _ficha_local, publicar_aparelhos, publicar_local
    from .versao import VERSAO
    configurar_log()

    def avisar(tipo, d):
        if tipo == "aparelhos":
            publicar_aparelhos(rede)
        elif tipo == "chegou":
            _notificar(f"{d['nome']} enviou para você", os.path.basename(d["arquivo"]), d["arquivo"])
        elif tipo == "transferencia" and d["estado"] in ("pronto", "erro"):
            n = "1 arquivo" if d["n"] == 1 else f"{d['n']} arquivos"
            if d["estado"] == "pronto":
                _notificar(f"Enviado para {d['nome']}", n)
            else:
                _notificar(f"Não foi possível enviar para {d['nome']}", d["motivo"].capitalize())

    mont = MontagemRclone()
    rede = Rede(_perguntar, avisar, mont)
    mont.rede = rede
    rede.iniciar()
    publicar_local(rede)
    publicar_aparelhos(rede)
    atualizar.abriu_bem()
    fim = threading.Event()
    for s in (signal.SIGTERM, signal.SIGINT):
        signal.signal(s, lambda *_: fim.set())
    while not fim.wait(300):
        # a atualização automática baixou outra versão: o systemd reabre já nela (nunca no meio de um envio)
        try:
            nova = atualizar.numeros((atualizar.PASTA / "atual").read_text())
        except OSError:
            continue
        ocupado = mont.ativas or any(t["estado"] in ("preparando", "esperando", "enviando") for t in rede.transf.values())
        if nova and nova > atualizar.numeros(VERSAO) and not ocupado:
            log.info("versão nova instalada: reabrindo")
            break
    rede.parar()
    for n in ("arquivos.json", "aparelhos.json"):
        _ficha_local().with_name(n).unlink(missing_ok=True)
    time.sleep(0.1)


def pedido():
    import gi
    gi.require_version("Gtk", "4.0")
    gi.require_version("Adw", "1")
    from gi.repository import Adw, Gio
    info = json.loads(sys.stdin.read())
    app = Adw.Application(application_id="com.simba.Remoto.Arquivos", flags=Gio.ApplicationFlags.NON_UNIQUE)
    resposta = {"aceito": False, "respondeu": False}

    def abrir(_):
        Adw.StyleManager.get_default().set_color_scheme(Adw.ColorScheme.FORCE_DARK)
        from .perfil import ler_foto
        from .telas_gtk import DialogoArquivos
        DialogoArquivos(app, {**info, "foto": ler_foto(info)}, resposta.update).present()
    app.connect("activate", abrir)
    app.run([])
    print(json.dumps(resposta), flush=True)
