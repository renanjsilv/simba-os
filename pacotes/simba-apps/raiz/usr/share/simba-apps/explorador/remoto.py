"""Simba Remoto no Explorador: os aparelhos da rede viram pastas (como a do OneDrive).

Quem faz o trabalho é o serviço simba-remoto-arquivos (pacote simba-remoto). Ele deixa em
$XDG_RUNTIME_DIR/simba-remoto a lista de aparelhos (aparelhos.json, para ler na hora e vigiar) e o
endereço da API local (arquivos.json). As pastas dos aparelhos são só de leitura: colar e soltar lá
vira um envio pelo serviço.
"""
import base64
import http.client
import json
import os
import subprocess
import threading
import time
from pathlib import Path

from gi.repository import Adw, GLib, Gtk, Pango

import utilidades as u
from operacoes import Cancelado
from paginas import rolagem, titulo
from simba_i18n import t as _t

BASE = Path(os.environ.get("XDG_RUNTIME_DIR") or f"/run/user/{os.getuid()}") / "simba-remoto"
RAIZ = BASE / "rede"
LISTA = BASE / "aparelhos.json"
ICONE = "com.simba.Remoto"
SO = {"android": "Android", "windows": "Windows", "simba": "Simba OS", "linux": "Linux"}


class Falha(Exception):
    def __init__(self, motivo, codigo=0):
        super().__init__(motivo)
        self.codigo = codigo


def instalado():
    return os.path.exists("/usr/lib/systemd/user/simba-remoto-arquivos.service")


def aparelhos():
    try:
        return json.loads(LISTA.read_text())
    except (OSError, ValueError):
        return []


def icone(so):
    return "phone" if so in ("android", "ios") else "computer"


def dentro(caminho):
    return bool(caminho) and str(caminho).startswith(f"{RAIZ}/")


def aparelho_de(caminho):
    """(aparelho, pasta dentro dele) de um caminho em RAIZ ou de "remoto:<id>"; (None, "") se não for."""
    caminho = str(caminho or "")
    for a in aparelhos():
        if caminho == f"remoto:{a['id']}":
            return a, ""
        if a["pasta"] and (caminho == a["pasta"] or caminho.startswith(a["pasta"] + "/")):
            return a, caminho[len(a["pasta"]):]
    return None, ""


def api(acao, dados=None, prazo=100):
    try:
        f = json.loads((BASE / "arquivos.json").read_text())
        con = http.client.HTTPConnection("127.0.0.1", f["porta"], timeout=prazo)
        cab = {"Authorization": "Basic " + base64.b64encode(f"simba:{f['senha']}".encode()).decode()}
        con.request("GET" if dados is None else "POST", f"/api/{acao}", None if dados is None else json.dumps(dados), cab)
        r = con.getresponse()
        d = json.loads(r.read())
        con.close()
    except (OSError, ValueError, KeyError, http.client.HTTPException):
        raise Falha(_t("O Simba Remoto não está respondendo"))
    if r.status >= 400:
        raise Falha(d.get("motivo") or "", r.status)
    return d


def em_segundo_plano(fn, pronto):
    """fn() numa thread; pronto(resultado, falha) de volta no GTK."""
    def corpo():
        r = f = None
        try:
            r = fn()
        except Falha as e:
            f = e
        GLib.idle_add(lambda: (pronto(r, f), False)[1])
    threading.Thread(target=corpo, daemon=True).start()


def enviar(ops, aid, caminhos, destino=""):
    """Envia mostrando o andamento na barra de operações da janela (com Cancelar)."""
    def corpo():
        try:
            tid = api("enviar", {"id": aid, "arquivos": list(caminhos), "destino": destino})["tid"]
            while True:
                if ops.cancelar.is_set():
                    api("cancelar", {"tid": tid})
                    raise Cancelado()
                t = next((x for x in api("estado")["transferencias"] if x["tid"] == tid), None)
                if t is None:
                    return ""
                if t["estado"] == "pronto":
                    return _t("Enviado para %1", t["nome"])
                if t["estado"] == "erro":
                    raise RuntimeError(t["motivo"])
                if t["estado"] == "esperando":
                    ops._prog(_t("Esperando a permissão de %1", t["nome"]), -1)
                elif t["estado"] == "enviando":
                    ops._prog(_t("Enviando para %1 · %2 de %3", t["nome"], GLib.format_size(t["feito"]), GLib.format_size(t["tam"])),
                              t["feito"] / t["tam"] if t["tam"] else -1)
                time.sleep(0.3)
        except Falha as e:
            raise RuntimeError(str(e)) from e
    ops._rodar(_t("Enviando…"), corpo)


class PaginaRemoto(Gtk.Box):
    def __init__(self, janela):
        super().__init__(orientation=Gtk.Orientation.VERTICAL)
        self.janela = janela
        self.esperando = None                  # id do aparelho cuja permissão se espera
        self.corpo = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, margin_bottom=24)
        self.append(rolagem(self.corpo))
        self.montar()

    def _limpar(self):
        while (c := self.corpo.get_first_child()) is not None:
            self.corpo.remove(c)

    def montar(self):
        if self.esperando:
            return
        if not (BASE / "arquivos.json").exists():
            self._aviso(ICONE, _t("O Simba Remoto está desligado"), _t("Ligue para ver os aparelhos da rede e trocar arquivos com eles."),
                        _t("Ligar"), self._ligar)
            return
        em_segundo_plano(lambda: api("estado"), self._mostrar)

    def _ligar(self, *_):
        subprocess.Popen(["systemctl", "--user", "enable", "--now", "simba-remoto-arquivos.service"])
        GLib.timeout_add(1800, lambda: (self.montar(), False)[1])

    def _aviso(self, ic, tit, texto, botao, acao):
        self._limpar()
        c = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=12, valign=Gtk.Align.CENTER, halign=Gtk.Align.CENTER,
                    vexpand=True, margin_top=90)
        c.append(Gtk.Image(icon_name=ic, pixel_size=96))
        c.append(Gtk.Label(label=tit, css_classes=["title-3"], wrap=True, justify=Gtk.Justification.CENTER))
        c.append(Gtk.Label(label=texto, css_classes=["secundario"], wrap=True, max_width_chars=48, justify=Gtk.Justification.CENTER))
        b = Gtk.Button(label=botao, halign=Gtk.Align.CENTER)
        b.connect("clicked", acao)
        c.append(b)
        self.corpo.append(c)

    # ── abrir um aparelho (pede permissão se precisar)
    def abrir(self, a):
        if not a["perto"]:
            self.janela.aviso(_t("%1 não está na rede agora", a["nome"]))
            return
        aid = self.esperando = a["id"]
        if not a["liberado"]:
            self._aviso(icone(a["so"]), _t("Esperando a permissão de %1", a["nome"]),
                        _t("Apareceu um pedido na tela dele. Assim que alguém tocar em Permitir, os arquivos abrem aqui."),
                        _t("Cancelar"), lambda *_: self._parar())

        def pronto(r, falha):
            if self.esperando != aid or self.get_root() is None:
                return                             # cancelou ou já está em outro lugar
            self.esperando = None
            if falha:
                self.janela.aviso(_t("%1: %2", a["nome"], str(falha)), 5)
                self.montar()
            else:
                self.janela.ir_pasta(r["pasta"])
        em_segundo_plano(lambda: api("abrir", {"id": aid}), pronto)

    def _parar(self):
        self.esperando = None
        self.montar()

    # ── a página
    def _mostrar(self, d, falha):
        if self.esperando:
            return
        if falha:
            self._aviso(ICONE, str(falha), _t("Tente ligar de novo."), _t("Ligar"), self._ligar)
            return
        self._limpar()
        self.corpo.append(titulo(_t("Aparelhos nesta rede")))
        if d["aparelhos"]:
            f = Gtk.FlowBox(selection_mode=Gtk.SelectionMode.NONE, max_children_per_line=3, row_spacing=10, column_spacing=10,
                            margin_start=24, margin_end=24, homogeneous=True)
            for a in d["aparelhos"]:
                f.append(self._cartao(a))
            self.corpo.append(f)
        else:
            self.corpo.append(Gtk.Label(label=_t("Nenhum aparelho por enquanto. Abra o Simba Remoto no celular (aba Arquivos) ou em outro "
                                                 "computador ligado nesta mesma rede: ele aparece aqui sozinho."),
                                        xalign=0, wrap=True, margin_start=24, margin_end=24, css_classes=["legenda"]))
        self.corpo.append(titulo(_t("Este computador")))
        g = Adw.PreferencesGroup(margin_start=24, margin_end=24)
        v = Adw.SwitchRow(title=_t("Aparecer para os outros aparelhos"), active=d["visivel"],
                          subtitle=_t("Eles veem o nome deste computador e precisam da sua permissão para entrar"))
        v.add_prefix(Gtk.Image(icon_name="network-wireless-symbolic"))
        v.connect("notify::active", lambda r, _: self._ajustar(visivel=r.get_active()))
        g.add(v)
        nomes = ", ".join(d["pastas"]) or _t("Nenhuma")
        g.add(self._linha("folder-open-symbolic", _t("Pastas que os outros podem ver"), nomes, _t("Escolher"), lambda: self._pastas(d)))
        n = len(d["liberados"])
        g.add(self._linha("security-high-symbolic", _t("Aparelhos com acesso liberado"),
                          _t("Nenhum entra sem perguntar") if n == 0 else _t("1 aparelho entra sem perguntar") if n == 1 else
                          _t("%1 aparelhos entram sem perguntar", n), _t("Gerenciar"), lambda: self._liberados(d)))
        self.corpo.append(g)

    def _linha(self, ic, tit, sub, botao, acao):
        r = Adw.ActionRow(title=tit, subtitle=GLib.markup_escape_text(sub))
        r.add_prefix(Gtk.Image(icon_name=ic))
        b = Gtk.Button(label=botao, valign=Gtk.Align.CENTER)
        b.connect("clicked", lambda *_: acao())
        r.add_suffix(b)
        return r

    def _cartao(self, a):
        b = Gtk.Box(spacing=14, css_classes=["nuvem-cartao"], sensitive=a["perto"])
        b.append(Gtk.Image(icon_name=icone(a["so"]), pixel_size=48))
        t = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=4, hexpand=True, valign=Gtk.Align.CENTER)
        t.append(Gtk.Label(label=a["nome"], xalign=0, ellipsize=Pango.EllipsizeMode.END, css_classes=["heading"]))
        estado = _t("fora da rede") if not a["perto"] else _t("acesso liberado") if a["liberado"] else _t("pede permissão")
        t.append(Gtk.Label(label=f"{SO.get(a['so'], a['so'])} · {estado}", xalign=0, css_classes=["legenda"],
                           ellipsize=Pango.EllipsizeMode.END))
        b.append(t)
        if a["perto"]:
            bt = Gtk.Button(label=_t("Abrir") if a["liberado"] else _t("Pedir acesso"), valign=Gtk.Align.CENTER,
                            css_classes=["suggested-action"] if a["liberado"] else [])
            bt.connect("clicked", lambda *_: self.abrir(a))
            b.append(bt)
        return b

    def _ajustar(self, **d):
        em_segundo_plano(lambda: api("ajustes", d), lambda r, f: self.janela.aviso(str(f)) if f else None)

    def _pastas(self, d):
        """Escolher o que os outros veem: as pastas pessoais e outras que a pessoa acrescentar."""
        dlg = Adw.Dialog(title=_t("Pastas que os outros podem ver"), content_width=460)
        tv = Adw.ToolbarView()
        tv.add_top_bar(Adw.HeaderBar())
        pag = Adw.PreferencesPage()
        g = Adw.PreferencesGroup(description=_t("Só quem você permitir vê estas pastas. Ninguém apaga, renomeia ou substitui nada nelas."))
        pag.add(g)
        escolhidas = dict(d["pastas"])
        pessoais = {u.NOME_PASTA.get(str(p), p.name): str(p) for i, _, _, p in u.PASTAS
                    if i in ("documentos", "downloads", "imagens", "musicas", "videos") and p.is_dir()}

        def linha(nome, caminho):
            r = Adw.SwitchRow(title=GLib.markup_escape_text(nome), subtitle=GLib.markup_escape_text(caminho),
                              active=caminho in escolhidas.values())

            def mudou(r, _):
                if r.get_active():
                    escolhidas[nome] = caminho
                else:
                    for k in [k for k, c in escolhidas.items() if c == caminho]:
                        del escolhidas[k]
                self._ajustar(pastas=escolhidas)
            r.connect("notify::active", mudou)
            g.add(r)
        for n, c in {**pessoais, **{n: c for n, c in escolhidas.items() if c not in pessoais.values()}}.items():
            linha(n, c)

        def outra(*_):
            def ok(fd, res):
                try:
                    p = fd.select_folder_finish(res).get_path()
                except GLib.Error:
                    return
                if p and p not in escolhidas.values():
                    nome, n = os.path.basename(p) or "Disco", 2
                    base = nome
                    while nome in escolhidas:
                        nome, n = f"{base} ({n})", n + 1
                    escolhidas[nome] = p
                    linha(nome, p)
                    self._ajustar(pastas=escolhidas)
            Gtk.FileDialog(title=_t("Escolher outra pasta")).select_folder(self.janela, None, ok)
        g2 = Adw.PreferencesGroup()
        b = Adw.ButtonRow(title=_t("Escolher outra pasta"), start_icon_name="list-add-symbolic")
        b.connect("activated", outra)
        g2.add(b)
        pag.add(g2)
        tv.set_content(pag)
        dlg.set_child(tv)
        dlg.connect("closed", lambda *_: self.montar())
        dlg.present(self.janela)

    def _liberados(self, d):
        dlg = Adw.Dialog(title=_t("Aparelhos com acesso liberado"), content_width=460)
        tv = Adw.ToolbarView()
        tv.add_top_bar(Adw.HeaderBar())
        pag = Adw.PreferencesPage()
        g = Adw.PreferencesGroup(title=_t("Entram aqui sem perguntar"),
                                 description="" if d["liberados"] else _t("Nenhum. Marque “Nunca mais perguntar” ao permitir um aparelho."))
        for a in d["liberados"]:
            r = Adw.ActionRow(title=GLib.markup_escape_text(a["nome"]), subtitle=GLib.markup_escape_text(
                f"{SO.get(a['so'], a['so'])} · " + (_t("vê e envia arquivos") if a["gravar"] else _t("só vê e copia"))))
            r.add_prefix(Gtk.Image(icon_name=icone(a["so"]), pixel_size=32))
            b = Gtk.Button(label=_t("Tirar acesso"), valign=Gtk.Align.CENTER, css_classes=["destructive-action"])
            b.connect("clicked", lambda _, a=a, r=r: (self._ajustar(tirar=a["id"]), g.remove(r)))
            r.add_suffix(b)
            g.add(r)
        pag.add(g)
        tv.set_content(pag)
        dlg.set_child(tv)
        dlg.connect("closed", lambda *_: self.montar())
        dlg.present(self.janela)
