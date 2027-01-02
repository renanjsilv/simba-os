"""Central de agentes: uma tela inteira do app (menu à esquerda, conteúdo à direita).

O chat e a Central são duas telas da mesma janela (`self.pilha`): abrir a Central não interrompe
a resposta em andamento. Os dados vêm de `agentes estado` (JSON); cada tela é remontada só quando
o que ela mostra muda (`_central_assinatura`).
"""
import json
from pathlib import Path
import subprocess
import sys
import threading

import gi
gi.require_version("Gtk", "4.0")
gi.require_version("Adw", "1")
from gi.repository import Adw, Gdk, Gio, GLib, GObject, Gtk, Pango  # noqa: E402

sys.path.insert(0, "/usr/share/simba-apps/idiomas")
from simba_i18n import t as _t  # noqa: E402

sys.path.insert(0, str(Path(__file__).resolve().parent))
import motor as M  # noqa: E402
import marcas  # noqa: E402
import painel  # noqa: E402
import skills_ui  # noqa: E402

# Para quem não conhece os agentes: o que é cada um e o que precisa para usar.
SOBRE = {
    "claude": ("Agente de programação da Anthropic, bom em tarefas longas.", "Assinatura ou chave de API"),
    "codex": ("Agente de programação da OpenAI.", "Conta ChatGPT"),
    "agy": ("Agente do Google, com os modelos Gemini.", "Conta Google"),
    "opencode": ("Funciona sem conta, com modelos grátis. Também aceita vários provedores.", "Grátis para começar"),
    "grok": ("Agente da xAI, com os modelos Grok.", "Conta do Grok"),
}
INFORMA_LIMITE = ("claude", "codex")


def _rotulo(texto, *classes, quebra=False, **props):
    w = Gtk.Label(label=texto, xalign=0, **props)
    for c in classes:
        w.add_css_class(c)
    if quebra:
        w.set_wrap(True)
        w.set_wrap_mode(Pango.WrapMode.WORD_CHAR)
    return w


def _pilula(texto, classe):
    w = Gtk.Label(label=texto, valign=Gtk.Align.CENTER, halign=Gtk.Align.START)
    w.add_css_class("central-pilula")
    w.add_css_class(classe)
    return w


def _botao(texto, acao, *classes, icone=None, dica=None):
    b = Gtk.Button(icon_name=icone) if icone else Gtk.Button(label=texto)
    b.set_valign(Gtk.Align.CENTER)
    for c in classes:
        b.add_css_class(c)
    if dica:
        b.set_tooltip_text(dica)
    b.connect("clicked", lambda _b: acao())
    return b


DRACO_CONFIG = Path("/usr/share/draco/lib/config.py")


class CentralMixin:
    # ── abrir, fechar e navegar ──────────────────────────────────────────────
    def _abrir_central(self, pagina=None):
        if self.central_pagina is None:
            self._montar_central()
        self.central_aberta = True
        self.pilha.set_visible_child_name("central")
        # Mostra na hora o último estado conhecido, depois o rápido (sem rodar as CLIs) e só
        # então o completo (login e versões).
        if self.central_estado is None:
            try:
                self.central_estado = json.loads((M.ESTADO / "estado.json").read_text())
            except (OSError, ValueError):
                pass
        self._preencher_central()
        self._central_ir(pagina or "geral")
        self.central_lista.grab_focus()
        self._carregar_estado_central(rapido=True, depois_completo=True)
        threading.Thread(target=self._ler_atividade, daemon=True).start()

    def _fechar_central(self):
        if not self.central_aberta:
            return
        self.central_aberta = False
        for attr in ("central_poll_id", "central_refresh_id", "central_espera_id"):
            ident = getattr(self, attr, 0)
            if ident:
                GLib.source_remove(ident)
                setattr(self, attr, 0)
        self.pilha.set_visible_child_name("chat")
        GLib.timeout_add(250, self._central_limpar)   # depois do esmaecer
        self.text_input.grab_focus()

    # ── telas que guardam estado enquanto a Central está aberta ──────────────
    def _central_fixas(self):
        """nome → (título, montar, ao entrar, ao descartar)"""
        nada = lambda: None  # noqa: E731
        return {"uso": (_t("Uso e custo"), self._uso_montar, self._uso_ler, nada),
                "ia": (_t("IA local"), self._ia_montar, nada, self._ia_fechou),
                "nuvem": (_t("Sem censura na nuvem"), self._nuvem_montar, self._nuvem_pagina_mudou, self._nuvem_fechou),
                "plugins": (_t("Plugins"), self._plugins_montar, lambda: self.tela_plugins.abrir(), self._plugins_fechou),
                "skills": (_t("Skills"), self._skills_montar, lambda: self.tela_skills.abrir(), nada)}

    def _central_descartar(self, nome):
        filho = self.central_corpo.get_child_by_name(nome) if self.central_pagina else None
        if filho is None:
            return
        self.central_corpo.remove(filho)
        self._central_fixas()[nome][3]()
        if self.central_atual == nome:
            self.central_atual = None
            if self.central_aberta:
                self._central_mostrar(nome)

    def _central_voltar_passo(self):
        """Esc no meio de um passo a passo volta um passo, em vez de fechar a Central."""
        if self.central_atual == "plugins" and self.tela_plugins is not None:
            return self.tela_plugins.voltar()
        nav = {"nuvem": self.nuvem_aberta and self.nuvem_nav, "ia": self.ia_aberta and self.ia_nav}.get(self.central_atual)
        return bool(nav and nav.pop())

    def _central_limpar(self):
        if not self.central_aberta:
            for nome in self._central_fixas():
                self._central_descartar(nome)
        return False

    def _skills_montar(self):
        self.tela_skills = skills_ui.TelaSkills(
            usar=lambda nome, desc="": (self._fechar_central(), self._usar_skill(nome, desc)))
        clamp = Adw.Clamp(maximum_size=860, tightening_threshold=760)
        clamp.set_child(self.tela_skills)
        return clamp

    def _ler_atividade(self):
        """Respostas dos últimos 30 dias por agente (lê as conversas salvas: fora da interface)."""
        try:
            dados = painel.coletar()[1]
        except Exception:  # noqa: BLE001 — é só um número a mais na tela
            return

        def pronto():
            self.central_atividade = dados
            self._render_central()
            return False
        GLib.idle_add(pronto)

    def _montar_central(self):
        # menu
        lado = Adw.ToolbarView()
        topo = Adw.HeaderBar()
        topo.set_title_widget(Gtk.Label())
        voltar = Gtk.Button()
        voltar.set_child(Adw.ButtonContent(icon_name="go-previous-symbolic", label=_t("Voltar ao chat")))
        voltar.add_css_class("flat")
        voltar.set_tooltip_text("Esc")
        voltar.connect("clicked", lambda _b: self._fechar_central())
        topo.pack_start(voltar)
        lado.add_top_bar(topo)
        caixa = Gtk.Box(orientation=Gtk.Orientation.VERTICAL)
        self.central_busca = Gtk.SearchEntry(placeholder_text=_t("Buscar"))
        for m, v in (("start", 12), ("end", 12), ("top", 4), ("bottom", 8)):
            getattr(self.central_busca, f"set_margin_{m}")(v)
        self.central_busca.connect("search-changed", lambda _e: self.central_lista.invalidate_filter())
        self.central_busca.connect("activate", self._central_busca_enter)
        caixa.append(self.central_busca)
        self.central_lista = Gtk.ListBox()
        self.central_lista.add_css_class("navigation-sidebar")
        self.central_lista.set_filter_func(self._central_filtro)
        self.central_lista.set_header_func(self._central_secao)
        self.central_lista.connect("row-selected", self._central_selecionou)
        self.central_lista.connect("row-activated", self._central_ativou)
        rol = Gtk.ScrolledWindow(vexpand=True, hscrollbar_policy=Gtk.PolicyType.NEVER)
        rol.set_child(self.central_lista)
        caixa.append(rol)
        lado.set_content(caixa)

        # conteúdo
        corpo = Adw.ToolbarView()
        cab = Adw.HeaderBar()
        cab.set_decoration_layout(":minimize,maximize,close")
        self.central_btn_atualizar = _botao("", lambda: self._carregar_estado_central(forcar=True), "flat",
                                            icone="view-refresh-symbolic", dica=_t("Atualizar status"))
        cab.pack_end(self.central_btn_atualizar)
        self.central_titulo = Adw.WindowTitle(title=_t("Central de agentes"))
        cab.set_title_widget(self.central_titulo)
        corpo.add_top_bar(cab)
        self.central_rolagem = Gtk.ScrolledWindow(vexpand=True, hscrollbar_policy=Gtk.PolicyType.NEVER)
        self.central_toast = Adw.ToastOverlay()
        # as telas próprias ("telas", remontadas a cada mudança) e as que guardam estado (uma por nome)
        self.central_corpo = Gtk.Stack(transition_type=Gtk.StackTransitionType.CROSSFADE, transition_duration=120)
        self.central_corpo.add_named(self.central_rolagem, "telas")
        self.central_toast.set_child(self.central_corpo)
        corpo.set_content(self.central_toast)

        self.central_split = Adw.NavigationSplitView()
        self.central_split.set_min_sidebar_width(230)
        self.central_split.set_max_sidebar_width(300)
        self.central_split.set_sidebar_width_unit(Adw.LengthUnit.PX)
        self.central_split.set_sidebar(Adw.NavigationPage(child=lado, title=_t("Central de agentes")))
        self.central_split.set_content(Adw.NavigationPage(child=corpo, title=_t("Central de agentes")))
        # janela estreita: o menu vira uma tela própria, com botão de voltar
        moldura = Adw.BreakpointBin()
        moldura.set_size_request(360, 300)
        bp = Adw.Breakpoint.new(Adw.BreakpointCondition.parse("max-width: 720px"))
        bp.add_setter(self.central_split, "collapsed", True)
        moldura.add_breakpoint(bp)
        moldura.set_child(self.central_split)
        moldura.add_css_class("chat-bg")
        self.central_pagina = moldura
        self.pilha.add_named(moldura, "central")

    def _central_filtro(self, linha):
        termo = self.central_busca.get_text().strip().lower()
        return not termo or all(p in linha.busca for p in termo.split())

    def _central_busca_enter(self, _e):
        i = 0
        while (linha := self.central_lista.get_row_at_index(i)) is not None:
            if self._central_filtro(linha):
                linha.activate()
                return
            i += 1

    def _central_secao(self, linha, antes):
        if linha.secao and (antes is None or antes.secao != linha.secao):
            linha.set_header(_rotulo(linha.secao, "central-secao"))
        else:
            linha.set_header(None)

    def _central_selecionou(self, _l, linha):
        if linha is not None and linha.pagina and linha.pagina != self.central_atual:
            self._central_mostrar(linha.pagina)

    def _central_ativou(self, _l, linha):
        self._central_mostrar(linha.pagina)
        self.central_split.set_show_content(True)

    def _central_ir(self, pagina):
        """Abre uma tela pelo nome: geral, prefs, uma de _central_fixas ou ag:<id do agente>."""
        if pagina.startswith("ag:") and not self._central_agente(pagina[3:]):
            pagina = "geral"
        i = 0
        while (linha := self.central_lista.get_row_at_index(i)) is not None:
            if linha.pagina == pagina:
                self.central_lista.select_row(linha)
                break
            i += 1
        self._central_mostrar(pagina)
        self.central_split.set_show_content(True)

    def _central_mostrar(self, pagina):
        fixa = self._central_fixas().get(pagina)
        if self.central_atual == "nuvem" and pagina != "nuvem":
            self._nuvem_parar_vigia()
        if fixa:
            if pagina == self.central_atual:
                return
            titulo, montar, entrar, _sair = fixa
            self.central_atual = pagina
            if self.central_corpo.get_child_by_name(pagina) is None:
                self.central_corpo.add_named(montar(), pagina)
            self.central_corpo.set_visible_child_name(pagina)
            self.central_titulo.set_title(titulo)
            self.central_btn_atualizar.set_visible(False)
            entrar()
            return
        self.central_corpo.set_visible_child_name("telas")
        self.central_btn_atualizar.set_visible(pagina != "prefs")
        if pagina != self.central_atual:
            self.central_atual = pagina
            self.central_assin = None
            self.central_rolagem.get_vadjustment().set_value(0)
        self._render_central()

    # ── dados ────────────────────────────────────────────────────────────────
    def _toast_central(self, texto):
        if self.central_aberta and texto:
            self.central_toast.dismiss_all()   # só o último importa: não enfileira
            self.central_toast.add_toast(Adw.Toast(title=GLib.markup_escape_text(texto), timeout=3))

    def _carregar_estado_central(self, forcar=False, rapido=False, depois_completo=False):
        if not self.central_aberta:
            return
        if self.central_carregando:
            if forcar or depois_completo:
                self.central_pendente = True
            return
        self.central_carregando = True
        mudancas = self.central_mudancas

        def worker():
            dados = None
            try:
                r = subprocess.run(
                    ["/usr/bin/agentes", "estado"] + (["--rapido"] if rapido else []),
                    stdin=subprocess.DEVNULL,
                    capture_output=True,
                    text=True,
                    timeout=90,
                )
                if r.returncode == 0 and r.stdout.strip():
                    dados = json.loads(r.stdout)
            except Exception:
                dados = None
            GLib.idle_add(self._central_recebeu, dados, depois_completo, mudancas)

        threading.Thread(target=worker, daemon=True).start()

    def _central_recebeu(self, dados, depois_completo=False, mudancas=None):
        self.central_carregando = False
        if not self.central_aberta:
            return False
        if mudancas is not None and mudancas != self.central_mudancas:
            pass   # lido antes da última mudança: desfaria na tela o que a pessoa acabou de escolher
        elif dados is None:
            self._toast_central(_t("Não foi possível ler o estado dos agentes"))
        else:
            self.central_estado = dados
            self._preencher_central()
        if depois_completo or self.central_pendente:
            self.central_pendente = False
            self._carregar_estado_central(forcar=True)
        return False

    def _central_lista_agentes(self, instalados=True):
        """Agentes do último estado; os que estão neste computador ou os que dá para instalar."""
        todos = (self.central_estado or {}).get("agentes") or []
        # conta removida agora há pouco pode ainda estar no estado guardado
        todos = [a for a in todos if a.get("id") in M.AGENTES]
        if instalados:
            return [a for a in todos if a.get("instalado")]
        return [a for a in todos if not a.get("instalado") and a.get("instalavel")]

    def _central_agente(self, aid):
        return next((a for a in self._central_lista_agentes() if a["id"] == aid), None)

    def _sem_conta_serve(self, a):
        """Funciona mesmo sem entrar numa conta (OpenCode, com os modelos grátis)."""
        return bool(M.AGENTES.get(a["id"], {}).get("gratis")) and a.get("conectado") is not True

    def _situacao(self, a):
        """(texto, classe da cor) do agente, na ordem do que mais importa para a pessoa."""
        login = a.get("loginStatus") or {}
        if a.get("atualizando"):
            return _t("Atualizando…"), "neutro"
        if login.get("expirado"):
            return _t("Login expirado"), "erro"
        if a.get("conectado") is False and not self._sem_conta_serve(a):
            return _t("Falta entrar na conta"), "aviso"
        if not a.get("ativo"):
            return _t("Desligado"), "neutro"
        ate = M.esgotado_ate(a["id"])
        if ate:
            return _t("Sem limite até %1", M.hora(ate)), "aviso"
        if self._sem_conta_serve(a):
            return _t("Pronto · grátis"), "ok"
        if a.get("conectado") is None:
            return _t("Conta não verificada"), "neutro"
        return _t("Pronto"), "ok"

    def _central_pronto(self, a):
        return self._situacao(a)[1] == "ok"

    def _pendencias(self):
        """O que pede ação: [(agente, título, detalhe, botão, ação)]. Botão None: já está na fila."""
        out = []
        for a in self._central_lista_agentes():
            aid, nome, login = a["id"], a["nome"], a.get("loginStatus") or {}
            up = a.get("atualizacao") or {}
            if login.get("expirando"):
                out.append((a, _t("%1: entre de novo na conta", nome), login.get("texto", ""), _t("Entrar de novo"),
                            lambda x=aid: self._entrar_agente(x)))
            elif a.get("ativo") and a.get("conectado") is False and not self._sem_conta_serve(a):
                out.append((a, _t("%1: falta entrar na conta", nome), _t("Está ligado, mas ainda não pode responder"),
                            _t("Entrar"), lambda x=aid: self._entrar_agente(x)))
            if up.get("pendente") and not a.get("contaExtra") and not a.get("atualizando"):
                lote = self.central_lote or {"fila": [], "feitos": []}
                if aid in lote["feitos"] + lote["fila"][:1]:   # já foi, ou é a da vez (linha própria)
                    continue
                na_fila = aid in lote["fila"]
                out.append((a, _t("%1: tem versão nova", nome),
                            f"{up.get('versao_atual', '')} → {up.get('versao_nova', '')}",
                            None if na_fila else _t("Atualizar"),
                            lambda x=aid, n=nome: self._atualizar_agente(x, n)))
        return out

    # ── o Draco, o assistente de voz, usa estes mesmos agentes ───────────────
    def _agente_do_draco(self):
        """Com qual agente o Draco responde ("" = o Draco não está neste computador)."""
        if not DRACO_CONFIG.exists():
            return ""
        aid = "opencode"
        try:
            for linha in (Path.home() / ".config/draco/config.env").read_text().splitlines():
                if linha.startswith("CEREBRO="):
                    aid = linha[8:].strip().strip("'\"") or aid
        except OSError:
            pass
        aid = {"gratis": "opencode", "assinatura": "claude"}.get(aid, aid)
        if aid in M.LOCAIS:      # a mesma "IA local" para a pessoa
            aid = next((x for x in M.LOCAIS if self._central_agente(x)), aid)
        return aid

    def _usar_no_draco(self, aid):
        def fazer():
            r = subprocess.run([sys.executable, str(DRACO_CONFIG), "usar", "local" if aid in M.LOCAIS else aid],
                               capture_output=True)
            GLib.idle_add(pronto, r.returncode == 0)

        def pronto(ok):
            self._toast_central(_t("O Draco agora responde com este agente") if ok else _t("Não deu para mudar o Draco"))
            self._render_central()
            return False
        threading.Thread(target=fazer, daemon=True).start()

    def _sugestao_draco(self):
        """O que a pessoa escolheu no Draco e ainda não está ligado aqui."""
        a = self._central_agente(self._agente_do_draco())
        if not a or a.get("ativo") or not self._central_pronto({**a, "ativo": True}) or self._pref("dracoDispensado") == a["id"]:
            return None
        g = Adw.PreferencesGroup(title=_t("Sugestão"))
        linha = Adw.ActionRow(title=GLib.markup_escape_text(_t("O Draco já usa o %1", a["nome"])),
                              subtitle=_t("Ligue aqui também para usar no chat."))
        linha.add_prefix(marcas.imagem(marcas.icone_agente(a["id"], ""), 24))

        def dispensar():
            self._gravar_pref("dracoDispensado", a["id"])
            self._render_central()
        linha.add_suffix(_botao(_t("Agora não"), dispensar, "flat"))
        linha.add_suffix(_botao(_t("Ligar"), lambda: self._ativar_agente(a["id"], True), "suggested-action"))
        g.add(linha)
        return g

    # ── menu lateral ─────────────────────────────────────────────────────────
    def _preencher_central(self):
        agentes = (self.central_estado or {}).get("agentes") or []
        self._central_menu()
        if (self.central_atual or "").startswith("ag:") and not self._central_agente(self.central_atual[3:]):
            self._central_ir("geral")
        else:
            self._render_central()
        # Enquanto houver instalação ou atualização em andamento, acompanha o progresso.
        if any(a.get("instalando") or a.get("atualizando") for a in agentes):
            if not self.central_poll_id:
                self.central_poll_id = GLib.timeout_add(1200, self._poll_instalacao)
        elif self.central_poll_id:
            GLib.source_remove(self.central_poll_id)
            self.central_poll_id = 0

    def _poll_instalacao(self):
        self.central_poll_id = 0
        if not self.central_aberta:
            return False
        self._carregar_estado_central(rapido=True)
        # terminou: uma leitura completa para versão/login novos
        agentes = (self.central_estado or {}).get("agentes") or []
        if not any(a.get("instalando") or a.get("atualizando") for a in agentes):
            self._agendar_refresh_central(1500)
        return False

    def _central_ordenados(self):
        """Verdes primeiro, depois os que pedem algo e por último os cinza. Dentro de cada grupo vale a
        ordem escolhida, com as contas a mais logo abaixo do agente delas."""
        peso = {"ok": 0, "aviso": 1, "erro": 1}
        grupos = ([], [], [])
        # as contas a mais entram depois, quando o agente delas já está no lugar
        for a in sorted(self._central_lista_agentes(), key=lambda a: M.contas.eh_extra(a["id"])):
            g = grupos[peso.get(self._situacao(a)[1], 2)]
            irmas = [i for i, x in enumerate(g) if M.base(x["id"]) == M.base(a["id"])]
            g.insert(irmas[-1] + 1 if irmas else len(g), a)
        return grupos[0] + grupos[1] + grupos[2]

    def _central_menu(self):
        ordem = self._central_ordenados()
        assin = json.dumps([[a["id"], a["nome"], self._situacao(a)] for a in ordem]
                           + [len(self._central_lista_agentes(False))])
        if assin == self.central_menu_assin:
            return
        self.central_menu_assin = assin
        self.central_lista.remove_all()
        secao = _t("Seus agentes")
        self._linha_menu("geral", _t("Visão geral"), "view-grid-symbolic",
                         busca="resumo pendencias atualizar ordem cascata troca automatica prioridade esperar limite instalar")
        for i, a in enumerate(ordem):
            # abaixo do próprio agente basta o nome da conta; longe dele, o nome inteiro
            recuo = bool(a.get("contaExtra") and i and M.base(ordem[i - 1]["id"]) == M.base(a["id"]))
            self._linha_menu(f"ag:{a['id']}", a["contaExtra"] if recuo else a["nome"],
                             None if recuo else marcas.icone_agente(a["id"], ""),
                             secao=secao, situacao=self._situacao(a), recuo=recuo,
                             busca=f"{a['nome']} {a.get('sobre') or ''} {a.get('contaEmail') or ''} modelo conta limite")
        secao = _t("Modelos próprios")
        self._linha_menu("ia", _t("IA local"), "simba-ia-ollama-symbolic", secao=secao,
                         busca="modelos offline hugging face ollama sem censura")
        self._linha_menu("nuvem", _t("Sem censura na nuvem"), "weather-overcast-symbolic", secao=secao,
                         busca="kaggle gpu gratis")
        secao = _t("Mais")
        self._linha_menu("plugins", _t("Plugins"), "application-x-addon-symbolic", secao=secao,
                         busca="higgsfield video vídeo criar gerar foto integracao servico conectar")
        self._linha_menu("skills", _t("Skills"), "starred-symbolic", secao=secao, busca="habilidades github instalar")
        self._linha_menu("uso", _t("Uso e custo"), "simba-ia-uso-symbolic", secao=secao, busca="tokens gasto dinheiro limite")
        self._linha_menu("prefs", _t("Preferências"), "preferences-system-symbolic", secao=secao,
                         busca="configuracoes ajustes somente leitura pasta notificacao aviso titulos atalhos teclado")

    def _linha_menu(self, pagina, titulo, icone, secao=None, situacao=None, recuo=False, busca=""):
        linha = Gtk.ListBoxRow()
        linha.pagina, linha.secao = pagina, secao
        linha.busca = f"{titulo} {busca}".lower()
        cx = Gtk.Box(spacing=11)
        cx.add_css_class("central-item")
        if icone:
            cx.append(marcas.imagem(icone, 18))
        if recuo:
            cx.set_margin_start(29)
        cx.append(_rotulo(titulo, hexpand=True, ellipsize=Pango.EllipsizeMode.END))
        if situacao:
            ponto = Gtk.Box(valign=Gtk.Align.CENTER)
            ponto.add_css_class("central-ponto")
            ponto.add_css_class(situacao[1])
            ponto.set_tooltip_text(situacao[0])
            linha.update_property([Gtk.AccessibleProperty.DESCRIPTION], [situacao[0]])
            cx.append(ponto)
        linha.set_child(cx)
        self.central_lista.append(linha)
        if pagina and pagina == self.central_atual:
            self.central_lista.select_row(linha)

    # ── telas ────────────────────────────────────────────────────────────────
    def _central_assinatura(self, p):
        """Tudo o que a tela `p` mostra e pode mudar (o progresso é atualizado à parte)."""
        def limpo(a):
            return {k: v for k, v in a.items() if k not in ("progresso", "modelos")}
        inst = [limpo(a) for a in self._central_lista_agentes()]
        base = [p, bool(self.central_estado), self._agente_do_draco(), self._pref("dracoDispensado")]
        if p == "prefs":
            return base + [self.btn_seguro.get_active(), self._pref("pastaInicial")]
        if p == "geral":
            e = self.central_estado or {}
            base += [e.get("trocaAutomatica"), self.central_lote,
                     [(a["id"], a.get("instalando")) for a in self._central_lista_agentes(False)]]
        if p.startswith("ag:"):
            inst = [a for a in inst if M.base(a["id"]) == M.base(p[3:])]
        return base + [inst, [(self._uso_de(a["id"]), self._situacao(a)) for a in inst],
                       {a["id"]: self.central_atividade.get(a["id"]) for a in inst}]

    def _render_central(self):
        p = self.central_atual
        if not self.central_aberta or not p or p in self._central_fixas():
            return False
        assin = json.dumps(self._central_assinatura(p), default=str)
        if assin != self.central_assin:
            # não arranca o campo de baixo de quem está digitando (nome da conta)
            if self.central_assin is not None and isinstance(self.get_focus(), Gtk.Text) \
                    and self.get_focus().is_ancestor(self.central_rolagem):
                return False
            self.central_assin = assin
            adj = self.central_rolagem.get_vadjustment()
            onde = adj.get_value()
            self.central_widgets = {}
            aid = p[3:] if p.startswith("ag:") else None
            if not self.central_estado:
                filho, titulo = Adw.Spinner(halign=Gtk.Align.CENTER, valign=Gtk.Align.CENTER,
                                            width_request=36, height_request=36), _t("Central de agentes")
            elif aid:
                a = self._central_agente(aid)
                filho, titulo = self._tela_agente(a), a["nome"]
            else:
                filho, titulo = {"geral": (self._tela_geral, _t("Visão geral")),
                                 "prefs": (self._tela_prefs, _t("Preferências"))}[p]
                filho = filho()
            self.central_titulo.set_title(titulo)
            self.central_rolagem.set_child(filho)
            if onde:
                GLib.idle_add(lambda: (adj.set_value(onde), False)[1])
        self._central_progresso()
        return False

    def _render_logo(self):
        """Depois de um interruptor: espera a animação dele antes de remontar a tela."""
        GLib.timeout_add(260, lambda: (self._central_menu(), self._render_central(), False)[2])

    def _pagina_central(self, largura, *partes):
        cx = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=26)
        for m, v in (("top", 26), ("bottom", 40), ("start", 24), ("end", 24)):
            getattr(cx, f"set_margin_{m}")(v)
        for w in partes:
            if w is not None:
                cx.append(w)
        clamp = Adw.Clamp(maximum_size=largura, tightening_threshold=largura - 100)
        clamp.set_child(cx)
        return clamp

    def _abertura(self, titulo, texto):
        cx = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=4)
        cx.append(_rotulo(titulo, "central-titulo", quebra=True))
        cx.append(_rotulo(texto, "central-sub", quebra=True))
        return cx

    def _grade(self, itens):
        grade = Gtk.FlowBox(selection_mode=Gtk.SelectionMode.NONE, homogeneous=True, min_children_per_line=1,
                            max_children_per_line=3, row_spacing=14, column_spacing=14)
        for w in itens:
            grade.append(w)
            w.get_parent().set_focusable(False)   # o foco é do cartão, não da célula
        return grade

    # visão geral
    def _tela_geral(self):
        agentes = self._central_lista_agentes()
        prontos = [a for a in agentes if self._central_pronto(a)]
        texto = (_t("1 agente pronto para usar.") if len(prontos) == 1 else
                 _t("%1 agentes prontos para usar.", len(prontos)) if prontos else
                 _t("Nenhum agente pronto ainda. Entre numa conta ou comece pelo OpenCode, que é grátis."))
        pend = self._pendencias()
        grupo = None
        if pend or self.central_lote:
            grupo = Adw.PreferencesGroup(title=_t("Precisa da sua atenção"))
            novas = self._com_versao_nova()
            if self.central_lote:
                grupo.add(self._linha_lote())
            elif len(novas) > 1:
                tudo = _botao(_t("Atualizar tudo (%1)", len(novas)), self._atualizar_tudo, "suggested-action")
                tudo.set_tooltip_text(", ".join(a["nome"] for a in novas))
                self.central_widgets["tudo"] = tudo
                grupo.set_header_suffix(tudo)
            for a, titulo, detalhe, rotulo, acao in pend:
                linha = Adw.ActionRow(title=GLib.markup_escape_text(titulo), subtitle=GLib.markup_escape_text(detalhe))
                linha.add_prefix(marcas.imagem(marcas.icone_agente(a["id"], ""), 24))
                linha.add_suffix(_botao(rotulo, acao) if rotulo else _pilula(_t("Na fila"), "neutro"))
                grupo.add(linha)
        cartoes = [self._cartao_agente(a) for a in self._central_ordenados()]
        return self._pagina_central(1180, self._abertura(_t("Seus agentes de IA"), texto), grupo, self._sugestao_draco(),
                                    self._cartao_ordem() if agentes else None, self._grade(cartoes),
                                    self._grupo_instalar())

    def _grupo_instalar(self):
        """Só aparece quando falta algum agente neste computador (ex.: um que foi removido)."""
        faltam = self._central_lista_agentes(False)
        if not faltam:
            return None
        g = Adw.PreferencesGroup(title=_t("Dá para instalar"))
        for a in faltam:
            aid, nome = a["id"], a["nome"]
            sobre, precisa = SOBRE.get(aid, (a.get("sobre") or "", ""))
            linha = Adw.ActionRow(title=GLib.markup_escape_text(nome),
                                  subtitle=GLib.markup_escape_text(" ".join(x for x in (_t(sobre), _t(precisa)) if x)))
            linha.add_prefix(marcas.imagem(marcas.icone_agente(aid, ""), 24))
            if a.get("instalando"):
                barra = Gtk.ProgressBar(show_text=True, ellipsize=Pango.EllipsizeMode.END, valign=Gtk.Align.CENTER,
                                        width_request=180)
                self.central_widgets[f"barra:{aid}"] = barra
                linha.add_suffix(barra)
            else:
                linha.add_suffix(_botao(_t("Instalar"), lambda x=aid, n=nome: self._instalar_agente(x, n)))
            g.add(linha)
        return g

    def _cartao_agente(self, a):
        aid = a["id"]
        b = Gtk.Button()
        b.add_css_class("central-cartao")
        cx = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=12)
        topo = Gtk.Box(spacing=12)
        topo.append(marcas.imagem(marcas.icone_agente(aid, a.get("modelo")), 34))
        nomes = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=1, valign=Gtk.Align.CENTER, hexpand=True)
        nomes.append(_rotulo(a["nome"], "central-nome", ellipsize=Pango.EllipsizeMode.END))
        sub = (a.get("contaEmail") if a.get("conectado") else "") or _t(SOBRE.get(M.base(aid), ("", ""))[1])
        nomes.append(_rotulo(sub, "central-sub", ellipsize=Pango.EllipsizeMode.END))
        topo.append(nomes)
        cx.append(topo)
        linha = Gtk.Box(spacing=8)
        linha.append(_pilula(*self._situacao(a)))
        linha.append(_rotulo(M.rotulo_modelo(aid, a["modelo"]) if a.get("modelo") else _t("Modelo padrão"),
                             "central-sub", ellipsize=Pango.EllipsizeMode.END))
        cx.append(linha)
        janelas, _voltas = self._uso_de(aid)
        for k, rotulo in (("5h", _t("Sessão")), ("7d", _t("Semana"))):
            if k in janelas:
                medida = Gtk.Box(spacing=10)
                medida.append(_rotulo(rotulo, "central-sub", width_chars=7))
                barra = self._medidor_uso(janelas[k])
                barra.set_hexpand(True)
                barra.set_valign(Gtk.Align.CENTER)
                medida.append(barra)
                medida.append(_rotulo(f"{round(janelas[k] * 100)}%", "central-sub", "uso-numero"))
                cx.append(medida)
        b.set_child(cx)
        b.connect("clicked", lambda _b: self._central_ir(f"ag:{aid}"))
        return b

    # um agente
    def _tela_agente(self, a):
        aid, base = a["id"], M.base(a["id"])
        extra = a.get("contaExtra")
        # cabeçalho
        topo = Gtk.Box(spacing=18)
        quadro = Gtk.Box(valign=Gtk.Align.CENTER, hexpand=False)
        quadro.add_css_class("central-icone")
        logo = marcas.imagem(marcas.icone_agente(aid, a.get("modelo")), 38)
        logo.set_hexpand(True)
        quadro.append(logo)
        topo.append(quadro)
        nomes = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=5, hexpand=True, valign=Gtk.Align.CENTER)
        nomes.append(_rotulo(a["nome"], "central-titulo", quebra=True))
        nomes.append(_rotulo(_t(SOBRE.get(base, ("", ""))[0]), "central-sub", quebra=True))
        nomes.append(_pilula(*self._situacao(a)))
        topo.append(nomes)
        acoes = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=8, valign=Gtk.Align.CENTER)
        falta = a.get("conectado") is False and not self._sem_conta_serve(a)
        if falta:
            acoes.append(_botao(_t("Entrar na conta"), lambda: self._entrar_agente(aid), "suggested-action", "pill"))
        else:
            acoes.append(_botao(_t("Conversar"), lambda: self._central_conversar(aid), "suggested-action", "pill"))
            teste = _botao(_t("Testar"), lambda: self._testar_agente(aid), "pill",
                           dica=_t("Manda um pedido curto e confere se ele responde. Gasta um pouco do limite."))
            teste.set_sensitive(aid not in self.central_testando)
            self.central_widgets["teste"] = teste
            acoes.append(teste)
        topo.append(acoes)

        partes = [topo]
        if base in INFORMA_LIMITE or self._uso_de(aid)[0]:
            partes.append(self._grupo_limite(aid))
        partes.append(self._grupo_funcionamento(a))
        if base in M.contas.SUPORTA and not extra:
            partes.append(self._grupo_contas(a))
        elif M.AGENTES[aid].get("login"):
            partes.append(self._grupo_conta(a))
        partes.append(self._grupo_programa(a))
        return self._pagina_central(860, *partes)

    def _grupo_limite(self, aid):
        g = Adw.PreferencesGroup(title=_t("Limite de uso"))
        janelas, voltas = self._uso_de(aid)
        if not janelas:
            g.add(Adw.ActionRow(title=_t("Ainda sem informação"),
                                subtitle=_t("Aparece depois da próxima resposta deste agente no chat.")))
            return g
        for k, titulo in (("5h", _t("Sessão atual (5 h)")), ("7d", _t("Semana (7 dias)"))):
            if k not in janelas:
                continue
            linha = Adw.PreferencesRow(activatable=False)
            cx = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=8)
            cx.add_css_class("central-medida")
            cab = Gtk.Box(spacing=8)
            cab.append(_rotulo(titulo, hexpand=True))
            cab.append(_rotulo(f"{round(janelas[k] * 100)}% {_t('usado')}", "uso-numero"))
            cx.append(cab)
            cx.append(self._medidor_uso(janelas[k]))
            if voltas.get(k):
                cx.append(_rotulo(self._texto_volta(voltas[k]), "central-sub"))
            linha.set_child(cx)
            g.add(linha)
        return g

    def _grupo_funcionamento(self, a):
        aid = a["id"]
        g = Adw.PreferencesGroup(title=_t("Funcionamento"))
        usar = Adw.SwitchRow(
            title=_t("Usar este agente"),
            subtitle=_t("Aparece no seletor do chat."))
        usar.set_active(bool(a.get("ativo")))
        usar.connect("notify::active", lambda s, _p: self._ativar_agente(aid, s.get_active()))
        self.central_widgets["usar"] = usar
        g.add(usar)
        if not M.AGENTES[aid].get("manual"):
            fila = Adw.SwitchRow(title=_t("Usar no Automático"),
                                 subtitle=_t("Entra na fila de quem assume quando o limite de outro acaba."))
            fila.set_active(bool(a.get("cascata") and a.get("ativo")))
            fila.connect("notify::active", lambda s, _p: self._cascata_agente(aid, s.get_active()))
            self.central_widgets["cascata"] = fila
            g.add(fila)
        opcoes = self._opcoes_modelo(aid, a.get("modelo", ""))
        combo = Adw.ComboRow(title=_t("Modelo"), subtitle=_t("Também dá para trocar no rodapé do chat."))
        combo.set_model(Gtk.StringList(strings=[o["rotulo"] for o in opcoes]))
        combo.set_selected(next((i for i, o in enumerate(opcoes) if o["valor"] == (a.get("modelo") or "")), 0))
        combo.set_enable_search(len(opcoes) > 12)
        if len(opcoes) > 12:
            combo.set_expression(Gtk.PropertyExpression.new(Gtk.StringObject, None, "string"))
        combo.connect("notify::selected", lambda c, _p: self._modelo_linha(aid, opcoes, c.get_selected()))
        g.add(combo)
        draco = self._agente_do_draco()
        if draco:
            linha = Adw.ActionRow(title=_t("Draco, o assistente de voz"),
                                  subtitle=_t("Responde com este agente quando você segura F10.") if draco == aid else
                                  _t("Segure F10 e fale: este agente pode responder."))
            linha.add_suffix(_pilula(_t("Em uso"), "ok") if draco == aid else
                             _botao(_t("Usar no Draco"), lambda: self._usar_no_draco(aid)))
            g.add(linha)
        return g

    def _botao_conta(self, a):
        """Entrar, Renovar ou Entrar de novo, conforme o estado do login."""
        aid = a["id"]
        if a.get("conectado") is True and not (a.get("loginStatus") or {}).get("expirando"):
            return _botao(_t("Entrar de novo"), lambda: self._entrar_agente(aid), "flat")
        return _botao(_t("Entrar"), lambda: self._entrar_agente(aid), "suggested-action")

    def _grupo_conta(self, a):
        aid = a["id"]
        g = Adw.PreferencesGroup(title=_t("Conta"))
        conta = Adw.ActionRow(title=GLib.markup_escape_text(a.get("contaEmail") or _t("Conta")),
                              subtitle=GLib.markup_escape_text(self._texto_conta(a)))
        conta.add_suffix(self._botao_conta(a))
        self.central_widgets["conta"] = conta
        g.add(conta)
        if a.get("contaExtra"):
            nome = Adw.EntryRow(title=_t("Nome da conta"))
            nome.set_text(a["contaExtra"])
            nome.set_show_apply_button(True)
            nome.connect("apply", lambda r: self._renomear_conta(aid, r.get_text()))
            self.central_widgets["nome"] = nome
            g.add(nome)
            tirar = Adw.ActionRow(title=_t("Remover esta conta"),
                                  subtitle=_t("Sai da conta neste computador. A conta principal não muda."))
            tirar.add_suffix(_botao(_t("Remover"), lambda: self._confirmar_remover_conta(aid), "flat", "error"))
            g.add(tirar)
        return g

    def _grupo_contas(self, a):
        aid = a["id"]
        g = Adw.PreferencesGroup(title=_t("Contas"),
                                 description=_t("Cada conta tem login e limite próprios e aparece separada no chat."))
        g.set_header_suffix(_botao(_t("Adicionar conta"), lambda: self._pedir_conta(aid, a["nome"]), "flat"))
        for x in [a] + [x for x in self._central_lista_agentes() if x["id"] != aid and M.base(x["id"]) == aid]:
            linha = Adw.ActionRow(
                title=GLib.markup_escape_text(x.get("contaExtra") or _t("Conta principal")),
                subtitle=GLib.markup_escape_text(" · ".join(
                    t for t in (x.get("contaEmail") if x.get("conectado") else "", self._texto_conta(x)) if t)))
            linha.add_suffix(self._botao_conta(x))
            if x is a:
                self.central_widgets["conta"] = linha
            else:
                linha.add_suffix(Gtk.Image.new_from_icon_name("go-next-symbolic"))
                linha.set_activatable(True)
                linha.connect("activated", lambda _r, y=x["id"]: self._central_ir(f"ag:{y}"))
            g.add(linha)
        return g

    def _grupo_programa(self, a):
        aid, nome = a["id"], a["nome"]
        g = Adw.PreferencesGroup(title=_t("Sobre"))
        at = self.central_atividade.get(aid)
        g.add(Adw.ActionRow(
            title=_t("Últimos 30 dias"),
            subtitle=_t("%1 respostas · %2 tokens", at["respostas"], painel.compacto(at["tokens"])) if at
            else _t("Nenhuma resposta neste período")))
        if a.get("contaExtra"):
            return g
        versao = Adw.ActionRow(title=_t("Versão"), subtitle=self._texto_versao(a))
        self.central_widgets["versao"] = versao
        if a.get("atualizando"):
            versao.add_suffix(Adw.Spinner())
        elif (a.get("atualizacao") or {}).get("pendente"):
            versao.add_suffix(_botao(_t("Atualizar"), lambda: self._atualizar_agente(aid, nome), "suggested-action"))
        g.add(versao)
        if a.get("removivel"):
            tirar = Adw.ActionRow(title=_t("Remover agente"),
                                  subtitle=_t("Desinstala o agente deste computador (fica disponível para instalar de novo)"))
            tirar.add_suffix(_botao(_t("Remover"), lambda: self._confirmar_remocao(aid, nome), "flat", "error"))
            g.add(tirar)
        return g

    # ordem e troca automática (cartão da visão geral)
    def _na_troca(self):
        """Quem pode entrar na fila do Automático, contas a mais inclusive (IA local e nuvem, só à mão)."""
        return [a for a in self._central_lista_agentes() if not M.AGENTES[a["id"]].get("manual")]

    def _na_fila(self):
        """Os que o Automático usa de verdade: na fila, ligados e com conta (ou que não precisam dela)."""
        return [a for a in self._na_troca() if a.get("cascata", not a.get("contaExtra")) and a.get("ativo") and (a.get("conectado") is not False or self._sem_conta_serve(a))]

    def _frase_ordem(self):
        nomes = [a["nome"] for a in self._na_fila()]
        if not nomes:
            return _t("A fila está vazia. Toque num agente abaixo para colocar.")
        if len(nomes) == 1:
            return _t("No Automático, quem responde é o %1.", nomes[0])
        if not (self.central_estado or {}).get("trocaAutomatica", True):
            return _t("No Automático, só o %1 responde. Ligue a troca para os outros assumirem quando o limite dele acabar.",
                      nomes[0])
        return _t("No Automático, o %1 responde. Se o limite dele acabar, o próximo continua do ponto em que parou.",
                  nomes[0])

    def _cartao_ordem(self):
        e = self.central_estado or {}
        fila, ligada = self._na_fila(), bool(e.get("trocaAutomatica", True))
        cx = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=14)
        cx.add_css_class("central-cartao")
        topo = Gtk.Box(spacing=12)
        textos = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=2, hexpand=True, valign=Gtk.Align.CENTER)
        textos.append(_rotulo(_t("Quem responde primeiro"), "central-nome", quebra=True))
        textos.append(_rotulo(self._frase_ordem(), "central-sub", quebra=True))
        topo.append(textos)

        chave = Gtk.Box(spacing=8, valign=Gtk.Align.START)
        rot = _rotulo(_t("Trocar sozinho"), "central-sub")
        troca = Gtk.Switch(valign=Gtk.Align.CENTER, active=ligada)
        troca.set_tooltip_text(_t("Quando o limite de um acabar, o próximo da fila continua o trabalho"))
        troca.update_property([Gtk.AccessibleProperty.LABEL], [_t("Trocar de agente quando o limite acabar")])
        troca.connect("notify::active", self._central_troca_alterada)
        self.central_widgets["troca"] = troca
        chave.append(rot)
        chave.append(troca)
        ajustes = Gtk.MenuButton(icon_name="emblem-system-symbolic", valign=Gtk.Align.CENTER,
                                 tooltip_text=_t("Tempo antes de trocar"))
        ajustes.add_css_class("flat")
        ajustes.add_css_class("circular")
        espera = Adw.SpinRow.new_with_range(0, 30, 1)
        espera.set_title(_t("Segundos antes de trocar"))
        espera.set_subtitle(_t("Vale para os agentes no terminal: tempo para cancelar com Esc. 0 troca na hora."))
        espera.set_subtitle_lines(4)
        try:
            espera.set_value(float(e.get("esperar", 8)))
        except (TypeError, ValueError):
            espera.set_value(8)
        espera.connect("notify::value", self._central_espera_alterada)
        lista = Gtk.ListBox(selection_mode=Gtk.SelectionMode.NONE, width_request=320)
        lista.add_css_class("boxed-list")
        lista.append(espera)
        ajustes.set_popover(Gtk.Popover(child=lista))
        chave.append(ajustes)
        topo.append(chave)
        cx.append(topo)

        if fila:
            trilha = Adw.WrapBox(child_spacing=8, line_spacing=10)
            for i, a in enumerate(fila):
                par = Gtk.Box(spacing=8)
                if i:
                    seta = Gtk.Image.new_from_icon_name("go-next-symbolic")
                    seta.add_css_class("dim-label")
                    par.append(seta)
                par.append(self._ficha_ordem(a, i, len(fila), ligada))
                trilha.append(par)
            cx.append(trilha)
            if len(fila) > 1:
                cx.append(_rotulo(_t("Arraste para mudar a ordem, ou use as setas. O × tira da fila."), "central-sub", quebra=True))
        ids = [a["id"] for a in fila]
        fora = [a for a in self._na_troca() if a["id"] not in ids]
        if fora:
            cx.append(_rotulo(_t("Fora da fila. Toque para colocar:"), "central-sub", quebra=True))
            linha = Adw.WrapBox(child_spacing=8, line_spacing=8)
            for a in fora:
                linha.append(self._ficha_fora(a))
            cx.append(linha)
        return cx

    def _ficha_fora(self, a):
        """Agente ou conta fora da fila: um toque coloca no fim dela (ou abre o login, se faltar)."""
        aid = a["id"]
        falta = a.get("conectado") is False and not self._sem_conta_serve(a)
        b = Gtk.Button(tooltip_text=_t("Entrar na conta e colocar na fila") if falta else _t("Colocar na fila"))
        b.add_css_class("flat")
        b.add_css_class("central-fora")
        c = Gtk.Box(spacing=8)
        c.append(marcas.imagem(marcas.icone_agente(aid, ""), 18))
        c.append(_rotulo(a["nome"] + (f" · {_t('entrar na conta')}" if falta else "")))
        c.append(Gtk.Image.new_from_icon_name("list-add-symbolic"))
        b.set_child(c)
        b.connect("clicked", lambda _b: self._cascata_agente(aid, True))
        self.central_widgets[f"fora:{aid}"] = b
        return b

    def _cascata_agente(self, aid, entra):
        """Põe ou tira da fila do Automático; fora dela o agente continua no seletor do chat."""
        a = self._central_agente(aid)
        if not a:
            return
        a["cascata"] = entra
        if entra:
            a["ativo"] = True
        falta = entra and a.get("conectado") is False and not self._sem_conta_serve(a)
        # fora do clique: remontar a tela ali destruiria o botão em uso
        GLib.idle_add(lambda: (self._central_menu(), self._render_central(), False)[2])
        self._rodar_agentes(["cascata", aid, "1" if entra else "0"],
                            None if falta else _t("%1 entrou na fila", a["nome"]) if entra
                            else _t("%1 saiu da fila. Continua no seletor do chat.", a["nome"]))
        if falta:
            self._entrar_agente(aid)

    def _ficha_ordem(self, a, i, total, ligada):
        """Um agente na fila: número, logo, nome e o papel dele; arrasta ou anda pelas setas."""
        aid = a["id"]
        ficha = Gtk.Box(spacing=8)
        ficha.add_css_class("central-ficha")
        if i and not ligada:
            ficha.add_css_class("reserva")
        ficha.set_cursor(Gdk.Cursor.new_from_name("grab", None))
        if a.get("contaEmail"):
            ficha.set_tooltip_text(a["contaEmail"])
        num = Gtk.Label(label=str(i + 1), valign=Gtk.Align.CENTER)
        num.add_css_class("central-num")
        if not i:
            num.add_css_class("primeiro")
        ficha.append(num)
        ficha.append(marcas.imagem(marcas.icone_agente(aid, ""), 22))
        nomes = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, valign=Gtk.Align.CENTER)
        nomes.append(_rotulo(a["nome"], "central-ficha-nome"))
        ate = M.esgotado_ate(aid)
        nomes.append(_rotulo(_t("Sem limite até %1", M.hora(ate)) if ate else _t("Responde primeiro") if not i
                             else _t("Troca desligada") if not ligada else _t("Assume em seguida") if i == 1
                             else _t("Depois dele"), "central-sub"))
        ficha.append(nomes)
        if total > 1:
            setas = Gtk.Box(valign=Gtk.Align.CENTER)
            for icone, delta, dica in (("go-previous-symbolic", -1, _t("Responder antes")),
                                       ("go-next-symbolic", 1, _t("Responder depois"))):
                b = _botao("", lambda d=delta: self._mover_agente(aid, d), "flat", "circular", icone=icone, dica=dica)
                b.set_sensitive(0 <= i + delta < total)
                setas.append(b)
            tira = _botao("", lambda: self._cascata_agente(aid, False), "flat", "circular", icone="window-close-symbolic",
                          dica=_t("Tirar da fila (continua no seletor do chat)"))
            self.central_widgets[f"tirar:{aid}"] = tira
            setas.append(tira)
            ficha.append(setas)

        fonte = Gtk.DragSource(actions=Gdk.DragAction.MOVE)
        fonte.connect("prepare", lambda *_a: Gdk.ContentProvider.new_for_value(aid))
        fonte.connect("drag-begin", lambda f, _d: f.set_icon(Gtk.WidgetPaintable.new(ficha), 20, 20))
        ficha.add_controller(fonte)
        alvo = Gtk.DropTarget.new(GObject.TYPE_STRING, Gdk.DragAction.MOVE)
        alvo.connect("drop", lambda _t_, v, x, _y: self._soltar_agente(v, aid, x > ficha.get_width() / 2))
        ficha.add_controller(alvo)
        return ficha

    # preferências
    def _tela_prefs(self):
        def chave(titulo, sub, valor, ao_mudar):
            r = Adw.SwitchRow(title=titulo, subtitle=sub, active=valor)
            r.connect("notify::active", lambda s, _p: ao_mudar(s.get_active()))
            return r

        trabalho = Adw.PreferencesGroup(title=_t("Trabalho"))
        trabalho.add(chave(_t("Somente leitura"),
                           _t("Os agentes leem e respondem, mas não editam arquivos nem executam comandos."),
                           self.btn_seguro.get_active(), self.btn_seguro.set_active))
        inicial = self._pref("pastaInicial")
        pasta = Adw.ActionRow(title=_t("Pasta inicial"),
                              subtitle=GLib.markup_escape_text(inicial or _t("Automática: Work, se existir, ou a pasta pessoal")))
        if inicial:
            pasta.add_suffix(_botao(_t("Automática"), lambda: self._pasta_inicial(None), "flat"))
        pasta.add_suffix(_botao(_t("Escolher…"), self._escolher_pasta_inicial))
        trabalho.add(pasta)

        conversas = Adw.PreferencesGroup(title=_t("Conversas"))
        conversas.add(chave(_t("Avisar quando a resposta terminar"),
                            _t("Só quando a janela não está em primeiro plano ou você está em outra conversa."),
                            self._pref("avisarFim", True), lambda v: self._gravar_pref("avisarFim", v)))
        conversas.add(chave(_t("Resumir títulos com IA"),
                            _t("Dá um nome curto a cada conversa. Usa um pedido pequeno por conversa."),
                            self._pref("titulosIA", True), lambda v: self._gravar_pref("titulosIA", v)))

        atalhos = Adw.PreferencesGroup(title=_t("Atalhos do teclado"))
        for tecla, faz in (("Ctrl+L", _t("Nova conversa")), ("Ctrl+F", _t("Buscar na conversa")),
                           ("Ctrl+Shift+A", _t("Abrir ou fechar a Central de agentes")),
                           ("Ctrl+Shift+B", _t("Mostrar o navegador")), ("Ctrl+Shift+S", _t("Capturar a tela")),
                           ("Esc", _t("Interromper a resposta"))):
            r = Adw.ActionRow(title=faz)
            r.add_suffix(_pilula(tecla, "neutro"))
            atalhos.add(r)
        ajuda = Adw.PreferencesGroup(title=_t("Apresentação"))
        ver = Adw.ActionRow(title=_t("Ver as boas-vindas de novo"), activatable=True,
                            subtitle=_t("O passeio pelos principais recursos do app."))
        ver.add_suffix(Gtk.Image.new_from_icon_name("go-next-symbolic"))
        ver.connect("activated", lambda _r: self._abrir_boas_vindas())
        self.central_widgets["boasvindas"] = ver
        ajuda.add(ver)
        return self._pagina_central(860, trabalho, conversas, atalhos, ajuda)

    def _escolher_pasta_inicial(self):
        d = Gtk.FileDialog(title=_t("Pasta inicial"))
        d.set_initial_folder(Gio.File.new_for_path(str(self.work_dir)))

        def pronto(dialogo, res):
            try:
                self._pasta_inicial(dialogo.select_folder_finish(res).get_path())
            except GLib.Error:
                pass   # cancelou
        d.select_folder(self, None, pronto)

    def _pasta_inicial(self, caminho):
        self._gravar_pref("pastaInicial", caminho)
        self._render_central()

    def _central_progresso(self):
        """Só o que muda sem parar durante uma instalação, sem remontar a tela."""
        for a in (self.central_estado or {}).get("agentes") or []:
            prog = a.get("progresso") or {}
            barra = self.central_widgets.get(f"barra:{a['id']}")
            if barra is not None and a.get("instalando"):
                barra.set_text(prog.get("texto") or _t("Preparando a instalação…"))
                if prog.get("pct") is not None:
                    barra.set_fraction(prog["pct"] / 100)
                else:
                    barra.pulse()
            versao = self.central_widgets.get("versao")
            if versao is not None and a.get("atualizando") and self.central_atual == f"ag:{a['id']}" and prog.get("texto"):
                pct = f" {prog['pct']:.0f}%" if prog.get("pct") is not None else ""
                versao.set_subtitle(f"{self._texto_versao(a)} · {prog['texto']}{pct}")

    # ── textos ───────────────────────────────────────────────────────────────
    def _opcoes_modelo(self, aid, atual):
        opcoes = [{"valor": "", "rotulo": _t("Padrão do agente")}]
        vistos = {""}
        try:
            modelos = M.modelos(aid)
        except Exception:
            modelos = []
        for o in modelos:
            valor = str((o or {}).get("valor", "")).strip()
            if valor and valor not in vistos:
                vistos.add(valor)
                opcoes.append({"valor": valor, "rotulo": o.get("rotulo") or valor})
        if atual and atual not in vistos:
            opcoes.append({"valor": atual, "rotulo": atual})
        return opcoes

    def _texto_conta(self, a):
        login_st = a.get("loginStatus") or {}
        if login_st.get("texto"):
            return login_st["texto"]
        conectado = a.get("conectado")
        if conectado is True:
            return _t("Conta conectada")
        if conectado is False:
            return _t("Sem conta conectada")
        return _t("Login não verificável — entre só se já usou este agente")

    def _texto_versao(self, a):
        atualizacao = a.get("atualizacao") or {}
        v_atual = a.get("versao") or atualizacao.get("versao_atual") or ""
        v_nova = atualizacao.get("versao_nova") or ""
        if a.get("atualizando"):
            return _t("Versão %1 · atualizando…", v_atual) if v_atual else _t("Atualizando…")
        if atualizacao.get("pendente") and v_nova and v_atual:
            return _t("Versão %1 · atualização disponível (%2)", v_atual, v_nova)
        if v_atual:
            return _t("Versão %1 (em dia)", v_atual)
        return _t("Não detectada")

    # ── ações ────────────────────────────────────────────────────────────────
    def _central_conversar(self, aid):
        """Volta ao chat com este agente escolhido (liga o agente, se estava desligado)."""
        a = self._central_agente(aid)
        if a and not a.get("ativo"):
            M.ativar_agente(aid)
            a["ativo"] = True
        self._carregar_agentes()
        if self.dropdown.selecionar_id(aid):
            self._on_agente_selecionado(None, self.dropdown.atual())
        self._fechar_central()

    def _testar_agente(self, aid):
        if aid in self.central_testando:
            return
        self.central_testando.add(aid)
        nome = M.AGENTES[aid]["nome"]
        if self.central_widgets.get("teste"):
            self.central_widgets["teste"].set_sensitive(False)
        self._toast_central(_t("Testando o %1…", nome))

        def worker():
            try:
                r = M.testar(aid)
            except Exception as e:  # noqa: BLE001
                r = {"ok": False, "texto": str(e)}

            def pronto():
                self.central_testando.discard(aid)
                if self.central_atual == f"ag:{aid}" and self.central_widgets.get("teste"):
                    self.central_widgets["teste"].set_sensitive(True)
                if not self.central_aberta:
                    return False
                if r["ok"]:
                    self._toast_central(_t("%1 respondeu em %2 s", nome, str(r["seg"]).replace(".", ",")))
                else:
                    d = Adw.AlertDialog.new(_t("%1 não respondeu", nome), r["texto"])
                    d.add_response("ok", _t("Fechar"))
                    d.present(self)
                return False
            GLib.idle_add(pronto)
        threading.Thread(target=worker, daemon=True).start()

    def _modelo_linha(self, aid, opcoes, indice):
        if 0 <= indice < len(opcoes):
            a = self._central_agente(aid)
            if a:
                a["modelo"] = opcoes[indice]["valor"]
            GLib.idle_add(self._definir_modelo, aid, opcoes[indice]["valor"])
            self._toast_central(_t("Modelo atualizado"))

    def _central_troca_alterada(self, row, _param):
        if self.central_estado:
            self.central_estado["trocaAutomatica"] = row.get_active()
        self._render_logo()
        self._rodar_agentes(
            ["opcao", "trocaAutomatica", "true" if row.get_active() else "false"],
            _t("Troca automática atualizada"),
        )

    def _central_espera_alterada(self, row, _param):
        try:
            valor = int(round(row.get_value()))
        except (TypeError, ValueError):
            return
        if self.central_estado:
            self.central_estado["esperar"] = valor
        # O SpinRow emite notify::value a cada passo: espera o usuário parar.
        if self.central_espera_id:
            GLib.source_remove(self.central_espera_id)
        self.central_espera_id = GLib.timeout_add(
            700, lambda: self._aplicar_espera(valor)
        )

    def _aplicar_espera(self, valor):
        self.central_espera_id = 0
        self._rodar_agentes(
            ["opcao", "esperar", str(valor)], _t("Tempo de espera atualizado")
        )
        return False

    def _agendar_refresh_central(self, atraso=900):
        if not self.central_aberta:
            return
        if self.central_refresh_id:
            GLib.source_remove(self.central_refresh_id)
        self.central_refresh_id = GLib.timeout_add(
            atraso, self._refresh_central_agendado
        )

    def _refresh_central_agendado(self):
        self.central_refresh_id = 0
        self._carregar_estado_central(forcar=True)
        return False

    def _rodar_agentes(self, args, aviso=None, timeout=120):
        self.central_mudancas += 1

        def worker():
            try:
                subprocess.run(
                    ["/usr/bin/agentes"] + list(args),
                    stdin=subprocess.DEVNULL,
                    capture_output=True,
                    text=True,
                    timeout=timeout,
                )
            except Exception:
                pass

            def done():
                self.central_mudancas += 1
                if aviso:
                    self._toast_central(aviso)
                self._carregar_agentes()
                self._agendar_refresh_central()
                return False

            GLib.idle_add(done)

        if args[0] in ("instalar", "atualizar", "remover"):   # demoram: não seguram os ajustes
            threading.Thread(target=worker, daemon=True).start()
        else:
            self.central_fila.submit(worker)   # um de cada vez: grava na ordem dos cliques

    def _ativar_agente(self, aid, ativo):
        a = self._central_agente(aid)
        if a:
            a["ativo"] = ativo
        self._render_logo()
        self._rodar_agentes(["ativar", aid, "1" if ativo else "0"],
                            _t("Agente ligado") if ativo else _t("Agente desligado"))

    def _mover_agente(self, aid, delta):
        """Uma casa para a frente ou para trás na fila que a pessoa vê (pula os que estão fora dela)."""
        ids = [a["id"] for a in self._na_fila()]
        i = ids.index(aid) if aid in ids else -1
        if i >= 0 and 0 <= i + delta < len(ids):
            self._soltar_agente(aid, ids[i + delta], delta > 0)

    def _soltar_agente(self, aid, alvo, depois):
        """Arrastou `aid` e soltou sobre `alvo` (na metade da direita: depois dele)."""
        ids = [a["id"] for a in self._na_troca()]
        if aid == alvo or aid not in ids or alvo not in ids:
            return False
        ids.remove(aid)
        ids.insert(ids.index(alvo) + bool(depois), aid)
        self._gravar_ordem(ids)
        return True

    def _gravar_ordem(self, ids):
        # as contas a mais acompanham o agente delas
        por_id = {a["id"]: a for a in self._central_lista_agentes()}
        ordem = [y for x in ids for y in [x] + [k for k in por_id if k != x and k not in ids and M.base(k) == x]]
        ordem += [k for k in por_id if k not in ordem]
        restantes = [a for a in self.central_estado["agentes"] if a["id"] not in por_id]
        self.central_estado["agentes"] = [por_id[k] for k in ordem] + restantes
        self._central_menu()
        # fora do evento de arrastar: remontar a lista ali destruiria a linha em uso
        GLib.idle_add(self._render_central)
        self._rodar_agentes(["ordem"] + ordem, _t("Ordem atualizada"))

    def _com_versao_nova(self):
        return [a for a in self._central_lista_agentes() if (a.get("atualizacao") or {}).get("pendente")
                and not a.get("contaExtra") and not a.get("atualizando")]

    def _atualizar_tudo(self):
        """Todas as versões novas, uma de cada vez: em paralelo elas disputariam a mesma configuração do mise."""
        fila = [(a["id"], a["nome"]) for a in self._com_versao_nova()]
        if not fila or self.central_lote:
            return
        self.central_lote = {"fila": [x for x, _n in fila], "feitos": [], "total": len(fila), "agora": 1, "nome": fila[0][1]}
        self._render_central()

        def comecar(i):
            self.central_lote.update(fila=[x for x, _n in fila[i:]], feitos=[x for x, _n in fila[:i]], agora=i + 1, nome=fila[i][1])
            self._render_central()
            return False

        def fim(falhas):
            self.central_lote = None
            self.central_mudancas += 1
            for aid, nome in fila:     # some do aviso já, sem esperar a releitura das versões
                a = self._central_agente(aid)
                if a and nome not in falhas:
                    a["atualizacao"] = {}
            self._toast_central(_t("Não deu para atualizar: %1", ", ".join(falhas)) if falhas
                                else _t("Tudo atualizado"))
            self._carregar_agentes()
            self._carregar_estado_central(forcar=True)
            self._render_central()
            return False

        def trabalho():
            falhas = []
            for i, (aid, nome) in enumerate(fila):
                GLib.idle_add(comecar, i)
                try:
                    r = subprocess.run(["/usr/bin/agentes", "atualizar", aid], stdin=subprocess.DEVNULL,
                                       capture_output=True, text=True, timeout=600)
                    if r.returncode:
                        falhas.append(nome)
                except (OSError, subprocess.SubprocessError):
                    falhas.append(nome)
            GLib.idle_add(fim, falhas)
        threading.Thread(target=trabalho, daemon=True).start()

    def _linha_lote(self):
        lote = self.central_lote
        linha = Adw.ActionRow(title=GLib.markup_escape_text(_t("Atualizando %1", lote["nome"])),
                              subtitle=_t("%1 de %2. Pode continuar usando o computador.", lote["agora"], lote["total"]))
        linha.add_prefix(Adw.Spinner(width_request=22, height_request=22))
        barra = Gtk.ProgressBar(valign=Gtk.Align.CENTER, width_request=160,
                                fraction=(lote["agora"] - 0.5) / lote["total"])
        linha.add_suffix(barra)
        return linha

    def _atualizar_agente(self, aid, nome):
        if self.central_lote:
            self._toast_central(_t("Espere terminar as atualizações em andamento."))
            return
        a = self._central_agente(aid)
        if a:
            a["atualizando"] = True
        self._render_central()
        self._rodar_agentes(["atualizar", aid], _t("%1: atualização concluída", nome), timeout=600)
        if not self.central_poll_id:
            self.central_poll_id = GLib.timeout_add(1500, self._poll_instalacao)

    def _instalar_agente(self, aid, nome):
        for a in (self.central_estado or {}).get("agentes") or []:
            if a["id"] == aid:
                a["instalando"] = True
        self._render_central()
        self._rodar_agentes(["instalar", aid], _t("%1 instalado. Falta só entrar na conta.", nome), timeout=3600)
        if not self.central_poll_id:
            self.central_poll_id = GLib.timeout_add(1500, self._poll_instalacao)

    def _confirmar_remocao(self, aid, nome):
        alerta = Adw.AlertDialog.new(
            _t("Remover agente?"),
            f"{nome} {_t('será desinstalado deste computador.')}",
        )
        alerta.add_response("cancelar", _t("Cancelar"))
        alerta.add_response("remover", _t("Remover"))
        alerta.set_response_appearance("remover", Adw.ResponseAppearance.DESTRUCTIVE)
        alerta.set_close_response("cancelar")

        def resposta(_d, r):
            if r == "remover":
                self._toast_central(_t("Removendo %1…", nome))
                self._rodar_agentes(["remover", aid], _t("%1 removido. Para instalar de novo, veja o fim da Visão geral.", nome),
                                    timeout=180)

        alerta.connect("response", resposta)
        alerta.present(self)

    # ── contas a mais do mesmo agente ────────────────────────────────────────
    def _renomear_conta(self, aid, nome):
        M.contas.renomear(aid, nome)
        self.central_lista.grab_focus()   # tira o foco do campo: a tela pode ser remontada
        self._carregar_agentes()
        self._carregar_estado_central(rapido=True, depois_completo=True)

    def _pedir_conta(self, aid, nome):
        alerta = Adw.AlertDialog.new(
            _t("Outra conta do %1", nome),
            _t("Dê um nome para reconhecer a conta. Depois é só entrar nela."),
        )
        campo = Gtk.Entry(placeholder_text=_t("Ex.: Trabalho"), activates_default=True)
        alerta.set_extra_child(campo)
        alerta.add_response("cancelar", _t("Cancelar"))
        alerta.add_response("entrar", _t("Entrar na conta"))
        alerta.set_response_appearance("entrar", Adw.ResponseAppearance.SUGGESTED)
        alerta.set_default_response("entrar")
        alerta.set_close_response("cancelar")
        alerta.connect("response",
                       lambda _d, r: self._adicionar_conta(aid, campo.get_text()) if r == "entrar" else None)
        alerta.present(self)
        campo.grab_focus()

    def _confirmar_remover_conta(self, aid):
        if any(i.get("agente") == aid for i in self.execucoes.values()):
            self._toast_central(_t("Esta conta está respondendo agora. Espere terminar para remover."))
            return
        alerta = Adw.AlertDialog.new(
            _t("Remover esta conta?"),
            _t("%1 sai da lista e o login é apagado deste computador. As conversas ficam.",
               M.AGENTES.get(aid, {}).get("nome", aid)),
        )
        alerta.add_response("cancelar", _t("Cancelar"))
        alerta.add_response("remover", _t("Remover"))
        alerta.set_response_appearance("remover", Adw.ResponseAppearance.DESTRUCTIVE)
        alerta.set_close_response("cancelar")

        def resposta(_d, r):
            if r == "remover" and not any(i.get("agente") == aid for i in self.execucoes.values()):
                M.remover_conta(aid)
                self._carregar_agentes()
                self._carregar_estado_central(rapido=True, depois_completo=True)

        alerta.connect("response", resposta)
        alerta.present(self)
