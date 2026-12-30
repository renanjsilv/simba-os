"""Tela "IA local" da Central: modelos do Hugging Face rodando neste computador.

- um cartão guia do zero à 1ª conversa: escolher → baixar (com o motor junto) → conversar;
- recomenda (ao vivo, do Hugging Face) os melhores modelos sem censura e gerais para o hardware;
- busca qualquer repositório GGUF, mostra cada quantização com nota (Rápido/Bom/Lento/Não cabe)
  e já indica a melhor;
- baixa pelo Ollama em segundo plano (continua com a janela fechada), lista e apaga modelos;
- abre a "Sessão sem censura" (agente "livre": IA local com instrução sem filtros).
"""
import shutil
import subprocess
import sys
import threading
import time

import gi
gi.require_version("Gtk", "4.0")
gi.require_version("Adw", "1")
from gi.repository import Adw, GLib, Gtk, Pango  # noqa: E402

sys.path.insert(0, "/usr/share/simba-apps/idiomas")
from simba_i18n import t as _t  # noqa: E402

import guia  # noqa: E402
import ia_local as L  # noqa: E402
import motor as M  # noqa: E402


def _gb(b):
    return f"{b / 1e9:.1f} GB".replace(".", ",")


def _mil(n):
    if n >= 1_000_000:
        return f"{n / 1e6:.1f} mi".replace(".", ",")
    if n >= 1000:
        return f"{n // 1000} mil"
    return str(n)


def _curto(rid):
    return L.rotulo(rid.split("/", 1)[-1])


def _nome(modelo):
    """'hf.co/x/Qwen3-4B-GGUF:Q4_K_M' → 'Qwen3-4B' (a versão compactada só interessa na busca)."""
    return L.rotulo(modelo).split(" · ")[0]


def _amigavel(d, a):
    """O que muda para a pessoa: quanto baixa e com que rapidez responde."""
    palavras = max(1, round(a["tps"] * 0.75))
    partes = [_t("Download de %1", _gb(a["tamanho"])),
              _t("escreve ~1 palavra por segundo") if palavras == 1 else _t("escreve ~%1 palavras por segundo", palavras)]
    if d.get("visao"):
        partes.append(_t("vê imagens"))
    return " · ".join(partes)


def _falta(segundos):
    return _t("falta menos de 1 min") if segundos < 60 else _t("faltam ~%1 min", round(segundos / 60))


def _selo(texto, classe):
    lbl = Gtk.Label(label=texto)
    lbl.add_css_class("ia-selo")
    lbl.add_css_class(classe)
    lbl.set_valign(Gtk.Align.CENTER)
    return lbl


class IALocalMixin:
    ia_aberta = False   # a tela existe (Central › IA local)

    # ── atalhos do chat ──────────────────────────────────────────────────────
    def _atualizar_modo_livre(self):
        """Estado vazio e moldura da sessão sem censura / IA local, conforme o agente escolhido."""
        if not hasattr(self, "vazio_titulo"):
            return
        aid = self.dropdown.atual().get("id") if getattr(self, "dropdown", None) else None
        livre, local = aid in ("livre", "nuvem"), aid in ("local", "livre", "nuvem")
        if aid == "nuvem":
            self.vazio_titulo.set_label(_t("Sem censura na nuvem"))
            self.vazio_desc.set_label(_t("Modelo sem filtros numa GPU grátis do Kaggle (cerca de 30 h por semana). "
                                         "A 1ª mensagem liga a GPU e leva alguns minutos; ela se desliga sozinha "
                                         "depois de 30 min parada. Comandos e arquivos continuam neste computador. "
                                         "Você é responsável pelo que pede."))
            self.vazio_icone.set_from_icon_name("weather-overcast-symbolic")
        elif livre:
            self.vazio_titulo.set_label(_t("IA local sem censura"))
            self.vazio_desc.set_label(_t("IA rodando neste computador, sem filtros. Executa comandos e edita "
                                         "arquivos como os outros agentes, e nada do que você escreve sai da "
                                         "máquina. Você é responsável pelo que pede."))
            self.vazio_icone.set_from_icon_name("security-low-symbolic")
        elif local:
            self.vazio_titulo.set_label(_t("IA local"))
            self.vazio_desc.set_label(_t("Roda neste computador, sem conta e sem limite de uso. Executa comandos "
                                         "e edita arquivos; modelos pequenos são mais lentos e erram mais que os "
                                         "da nuvem."))
            self.vazio_icone.set_from_icon_name("computer-symbolic")
        else:
            self.vazio_titulo.set_label(_t("Como posso ajudar?"))
            self.vazio_desc.set_label(_t("Converse com seus agentes em um só lugar. Quando o limite de um acaba, "
                                         "o próximo continua automaticamente."))
            self.vazio_icone.set_from_icon_name("simba-agente")
        if hasattr(self, "sugestoes_vazio") and getattr(self, "candidatos", None):
            self.sugestoes_vazio.set_visible(not local)
        self.btn_vazio_local.set_visible(aid not in M.LOCAIS)
        if hasattr(self, "btn_vazio_nuvem"):
            self.btn_vazio_nuvem.set_visible(aid != "nuvem")
        for w in (self, getattr(self, "composer_shell", None)):
            if w is not None:
                (w.add_css_class if livre else w.remove_css_class)("modo-livre")

    def _conversar_com(self, nome):
        """Botão "Conversar" de um modelo instalado: conversa nova com ele."""
        self._fechar_central()
        M.ativar_ia_local(nome)
        if self._rodando():
            self._carregar_agentes()
            self._adicionar_sistema(_t("Espere a resposta atual terminar para conversar com a IA local."), registro=False)
            return
        self._limpar_chat()
        self._carregar_agentes()
        if self._selecionar_agente("local"):
            self._on_agente_selecionado(None, self.dropdown.atual())
        self.text_input.grab_focus()

    # ── janela ──────────────────────────────────────────────────────────────
    def _toast_ia(self, texto):
        if self.ia_aberta and texto:
            self.ia_toast.add_toast(Adw.Toast.new(texto))

    def _ia_avisar(self, texto):
        """Só fora da tela principal: nela o cartão já conta o que aconteceu."""
        if self.ia_aberta and self.ia_nav.get_visible_page().get_tag() != "casa":
            self._toast_ia(texto)

    def _abrir_ia_local(self):
        self._abrir_central("ia")

    def _ia_montar(self):
        self.ia_tipo = "livre"          # o que a pessoa procura: "livre" (sem censura) ou "geral"
        self.ia_info = None             # hardware, motor e modelos instalados (None = lendo)
        self.ia_rec = None              # recomendações (None = consultando)
        self.ia_novo = ""               # modelo que acabou de baixar
        self.ia_erro = ("", "")         # (modelo, o que deu errado)
        self.ia_instalando = False
        self.ia_fase = None
        self.ia_ritmo = None            # (modelo, início, bytes no início): para estimar o que falta
        self.ia_botoes = {}             # nome do modelo → [(botão, barra, destaque)]
        self.ia_poll = 0
        self.ia_ja_inst = set()

        self.ia_cartao = guia.coluna(espaco=16, classe="guia-cartao")
        self.ia_g_inst = Adw.PreferencesGroup(title=_t("Seus modelos"), visible=False)
        self.ia_linhas_inst = []
        self.ia_g_rec = Adw.PreferencesGroup(visible=False)
        self.ia_linhas_rec = []
        self.ia_tg = None

        mais = Adw.PreferencesGroup(title=_t("Mais"))
        self.ia_row_nuvem = self._ia_atalho("weather-overcast-symbolic", _t("Quer modelos maiores e mais rápidos?"),
                                            _t("Use de graça um computador potente na nuvem"), self._abrir_nuvem)
        mais.add(self.ia_row_nuvem)
        mais.add(self._ia_atalho("system-search-symbolic", _t("Procurar outro modelo"),
                                 _t("Qualquer modelo do Hugging Face que rode neste computador"),
                                 lambda: self.ia_nav.push_by_tag("buscar")))
        mais.add(self._ia_atalho("emblem-system-symbolic", _t("Ajustes da IA local"),
                                 _t("Raciocínio, memória da conversa e personalidade"),
                                 lambda: self.ia_nav.push_by_tag("ajustes")))
        self.ia_row_hw = Adw.ActionRow(title=_t("Este computador"), subtitle=_t("Lendo o hardware…"))
        self.ia_row_hw.add_prefix(Gtk.Image.new_from_icon_name("computer-symbolic"))
        self.ia_row_hw.set_subtitle_lines(4)
        mais.add(self.ia_row_hw)

        casa = guia.pagina("casa", _t("IA local"), guia.rolavel(self._pagina_central(
            760, self._abertura(_t("IA neste computador"),
                                _t("Roda aqui mesmo: sem conta, sem limite de uso, e nada do que você escreve sai da "
                                   "máquina. Depois de baixar, funciona até sem internet.")),
            self.ia_cartao, self.ia_g_inst, self.ia_g_rec, mais)), ao_estreitar=self._ia_estreitar, limite=560)
        casa.barra.set_reveal_top_bars(False)      # o título da Central já basta
        self.ia_estreita = False
        self.ia_trilha = None
        self.ia_nav = Adw.NavigationView()
        self.ia_nav.add(casa)
        self.ia_nav.add(guia.pagina("buscar", _t("Procurar outro modelo"), self._ia_pg_buscar()))
        self.ia_nav.add(guia.pagina("ajustes", _t("Ajustes da IA local"), self._ia_pg_ajustes()))
        self.ia_toast = Adw.ToastOverlay()
        self.ia_toast.set_child(self.ia_nav)
        self.ia_aberta = True
        self._ia_atualizar_botoes()
        self._ia_recarregar()
        return self.ia_toast

    def _ia_estreitar(self, sim):
        self.ia_estreita = sim
        if self.ia_trilha is not None:
            self.ia_trilha.estreita(sim)

    def _ia_atalho(self, icone, titulo, sub, acao):
        r = Adw.ActionRow(title=titulo, subtitle=sub, activatable=True)
        r.add_prefix(Gtk.Image.new_from_icon_name(icone))
        r.add_suffix(Gtk.Image.new_from_icon_name("go-next-symbolic"))
        r.connect("activated", lambda _r: acao())
        return r

    def _ia_pg_buscar(self):
        page = Adw.PreferencesPage()
        self.ia_page = page
        self.ia_g_busca = Adw.PreferencesGroup(description=_t(
            "Escreva um nome ou assunto e abra um resultado para ver os tamanhos. A etiqueta colorida diz como "
            "cada um roda neste computador."))
        self.ia_entry = Adw.EntryRow(title=_t("Nome ou assunto (ex.: llama, mistral, roleplay, código)"))
        self.ia_entry.set_show_apply_button(True)
        self.ia_entry.connect("apply", lambda _e: self._ia_buscar())
        self.ia_entry.connect("entry-activated", lambda _e: self._ia_buscar())
        self.ia_g_busca.add(self.ia_entry)
        self.ia_sw_livre = Adw.SwitchRow(title=_t("Só sem censura"))
        self.ia_sw_livre.connect("notify::active", lambda *_a: self.ia_entry.get_text().strip() and self._ia_buscar())
        self.ia_g_busca.add(self.ia_sw_livre)
        page.add(self.ia_g_busca)
        self.ia_linhas_busca = []
        return page

    def _ia_pg_ajustes(self):
        page = Adw.PreferencesPage()
        g = Adw.PreferencesGroup()
        cfg = L.config()
        self.ia_sw_rac = Adw.SwitchRow(title=_t("Pensar antes de responder"),
                                       subtitle=_t("Respostas melhores nos modelos que raciocinam, mas bem mais lentas "
                                                   "no processador"))
        self.ia_sw_rac.set_active(bool(cfg.get("raciocinio")))
        self.ia_sw_rac.connect("notify::active", lambda r, _p: self._ia_opcao("raciocinio", r.get_active()))
        g.add(self.ia_sw_rac)
        ctx = Adw.SpinRow.new_with_range(2048, 65536, 2048)
        ctx.set_title(_t("Memória da conversa (tokens)"))
        ctx.set_subtitle(_t("Mais memória lembra conversas longas, mas usa mais RAM"))
        ctx.set_value(int(cfg.get("contexto") or 16384))
        ctx.connect("notify::value", lambda r, _p: self._ia_opcao("contexto", int(r.get_value())))
        g.add(ctx)
        extra = Adw.EntryRow(title=_t("Instrução extra da sessão sem censura (personagem, estilo…)"))
        extra.set_text(cfg.get("sistemaLivre", ""))
        extra.set_show_apply_button(True)
        extra.connect("apply", lambda e: (self._ia_opcao("sistemaLivre", e.get_text()),
                                          self._toast_ia(_t("Vale nas próximas conversas"))))
        g.add(extra)
        page.add(g)
        return page

    # ── cartão guia ──────────────────────────────────────────────────────────
    def _ia_recomendado(self):
        """(detalhes, arquivo) do melhor modelo do tipo escolhido, ou None."""
        for d in (self.ia_rec or {}).get(self.ia_tipo) or []:
            a = next((x for x in d["arquivos"] if x["quant"] == d["indicado"]), None)
            if a:
                return d, a
        return None

    def _ia_mostrar_cartao(self, dls):
        """Remonta o cartão só quando a fase muda; durante o download, só a barra anda."""
        ativo = next(((n, d) for n, d in dls.items() if not d.get("fim")), None)
        inst = (self.ia_info or {}).get("inst") or []
        if self.ia_instalando:
            fase = ("motor",)
        elif ativo:
            fase = ("baixando", ativo[0])
        elif self.ia_info is None or (self.ia_novo and self.ia_novo not in self.ia_ja_inst):
            fase = ("lendo",)
        elif self.ia_novo:
            fase = ("novo", self.ia_novo)
        elif inst:
            fase = ("erro", *self.ia_erro) if self.ia_erro[1] else ("pronto", inst[0]["nome"])
        else:
            rec = self._ia_recomendado()
            fase = ("escolher", self.ia_tipo, rec and rec[1]["nome"], self.ia_rec is None, self.ia_erro,
                    self.ia_info["motor"])
        if fase != self.ia_fase:
            self.ia_fase = fase
            while (f := self.ia_cartao.get_first_child()) is not None:
                self.ia_cartao.remove(f)
            self.ia_trilha = None
            for w in getattr(self, "_ia_cartao_" + fase[0])(*fase[1:]):
                self.ia_cartao.append(w)
        if fase[0] == "baixando":
            self._ia_andar_barra(*ativo)

    def _ia_passos(self, atual):
        self.ia_trilha = guia.Trilha([_t("Escolher"), _t("Baixar"), _t("Conversar")], atual)
        self.ia_trilha.estreita(self.ia_estreita)
        return self.ia_trilha

    def _ia_cartao_lendo(self):
        return [guia.Situacao(_t("Vendo o que roda bem neste computador…"))]

    def _ia_cartao_erro(self, nome, erro):
        b = guia.botao(_t("Tentar de novo"), lambda: self._ia_clicou_baixar(nome), True)
        b.set_halign(Gtk.Align.START)
        return [guia.texto(_t("O download de %1 não terminou", _nome(nome)), "central-nome"),
                guia.Situacao(_t(erro), "erro"), b]

    def _ia_cartao_escolher(self, tipo, nome, consultando, erro, motor):
        partes = [self._ia_passos(0)]
        if erro[1]:
            partes.append(guia.Situacao(_t(erro[1]), "erro"))
        partes.append(guia.coluna(guia.texto(_t("Que tipo de IA você quer?"), "central-nome"),
                                  guia.texto(_t("A sem censura não recusa assuntos. A geral é a mais equilibrada."),
                                             "central-sub"), espaco=4))
        # o botão tem de continuar vivo depois do próprio clique: o cartão é refeito logo em seguida
        tg = guia.escolha([("livre", _t("Sem censura")), ("geral", _t("Geral"))], tipo,
                          lambda v: GLib.idle_add(self._ia_mudar_tipo, v))
        tg.set_halign(Gtk.Align.START)
        partes.append(tg)
        if consultando:
            return partes + [guia.Situacao(_t("Procurando o melhor modelo para este computador…"))]
        rec = self._ia_recomendado()
        if rec is None:
            tentar = guia.botao(_t("Tentar de novo"), self._ia_tentar_de_novo)
            tentar.set_halign(Gtk.Align.START)
            return partes + [guia.Situacao(_t("Não deu para buscar as recomendações. Verifique a internet."), "erro"), tentar]
        d, a = rec
        titulo = Gtk.Box(spacing=10)
        n = Gtk.Label(label=_nome(a["nome"]), xalign=0, ellipsize=Pango.EllipsizeMode.END)
        n.add_css_class("central-nome")
        titulo.append(n)
        titulo.append(_selo("★ " + _t("Melhor para você"), "ia-selo-melhor"))
        modelo = guia.coluna(titulo, guia.texto(_amigavel(d, a), "central-sub"), espaco=4)
        modelo.set_tooltip_text(self._ia_tecnico(d, a))
        b = guia.botao(_t("Tentar de novo") if erro[0] == nome else _t("Baixar") if motor else _t("Instalar e baixar"),
                       lambda: self._ia_clicou_baixar(nome), True)
        b.set_halign(Gtk.Align.START)
        partes += [modelo, b]
        if not motor:
            partes.append(guia.texto(_t("Na primeira vez também instalamos o motor que roda os modelos. O computador "
                                        "vai pedir a sua senha."), "central-sub"))
        return partes

    def _ia_cartao_motor(self):
        return [self._ia_passos(1), guia.texto(_t("Instalando o motor"), "central-titulo"),
                guia.Situacao(_t("Confirme a sua senha na janela que abriu. Depois o modelo começa a baixar sozinho."))]

    def _ia_cartao_baixando(self, nome):
        self.ia_barra = Gtk.ProgressBar()
        self.ia_barra.add_css_class("guia-barra")
        self.ia_lbl_barra = guia.texto("", "central-sub", "uso-numero")
        cancelar = guia.botao(_t("Cancelar"), lambda: self._ia_clicou_baixar(nome))
        cancelar.set_halign(Gtk.Align.START)
        return [self._ia_passos(1), guia.coluna(guia.texto(_t("Baixando %1", _nome(nome)), "central-titulo"),
                                                guia.texto(_t("Pode fechar esta janela: o download continua."),
                                                           "central-sub"), espaco=4),
                guia.coluna(self.ia_barra, self.ia_lbl_barra, espaco=8), cancelar]

    def _ia_andar_barra(self, nome, d):
        total, feito = d.get("total") or 0, d.get("feito") or 0
        if not total:
            self.ia_barra.pulse()
            self.ia_lbl_barra.set_label(_t(d.get("status") or "Começando…"))
            return
        agora = time.time()
        if self.ia_ritmo is None or self.ia_ritmo[0] != nome:
            self.ia_ritmo = (nome, agora, feito)
        passou, baixou = agora - self.ia_ritmo[1], feito - self.ia_ritmo[2]
        self.ia_barra.set_fraction(min(1.0, feito / total))
        if feito >= total:
            self.ia_lbl_barra.set_label(_t("Conferindo o arquivo…"))
            return
        partes = [f"{feito * 100 // total}%", _t("%1 de %2", _gb(feito), _gb(total))]
        if passou > 5 and baixou > 0:
            partes.append(_falta((total - feito) * passou / baixou))
        self.ia_lbl_barra.set_label(" · ".join(partes))

    def _ia_cartao_novo(self, nome):
        return self._ia_cartao_fim(nome, _t("Pronto para conversar!"), self._ia_passos(2))

    def _ia_cartao_pronto(self, nome):
        return self._ia_cartao_fim(nome, _t("Tudo pronto"))

    def _ia_cartao_fim(self, nome, titulo, trilha=None):
        icone = Gtk.Image(icon_name="object-select-symbolic", pixel_size=28, valign=Gtk.Align.CENTER)
        icone.add_css_class("guia-icone")
        icone.add_css_class("ok")
        textos = guia.coluna(guia.texto(titulo, "central-titulo"), guia.texto(_nome(nome), "central-sub"), espaco=2)
        textos.set_hexpand(True)
        textos.set_valign(Gtk.Align.CENTER)
        linha = Gtk.Box(spacing=16)
        b = guia.botao(_t("Conversar"), lambda: self._conversar_com(nome), True)
        b.set_valign(Gtk.Align.CENTER)
        for w in (icone, textos, b):
            linha.append(w)
        return [w for w in (trilha, linha) if w is not None]

    def _ia_mudar_tipo(self, tipo):
        if self.ia_aberta and tipo and tipo != self.ia_tipo:
            self.ia_tipo = tipo
            self._ia_mostrar_rec()
        return False

    def _ia_tentar_de_novo(self):
        self.ia_rec = None
        self._ia_mostrar_rec()
        self._ia_recarregar()

    def _ia_fechou(self, *_a):
        if self.ia_poll:
            GLib.source_remove(self.ia_poll)
            self.ia_poll = 0
        self.ia_aberta = False
        self.ia_botoes = {}

    def _ia_opcao(self, chave, valor):
        c = L.config()
        c[chave] = valor
        L.gravar_config(c)

    # ── dados (em thread) ────────────────────────────────────────────────────
    def _ia_recarregar(self, recomendar=True):
        def worker():
            hw = L.hardware()
            info = {"hw": hw, "resumo": L.resumo_hardware(hw), "faixa": L.faixa_recomendada(hw),
                    "motor": L.ollama_instalado(), "inst": L.instalados() if L.ollama_instalado() else []}
            GLib.idle_add(self._ia_preencher, info)
            if recomendar:
                try:
                    rec = L.recomendados(hw=hw)
                except Exception:  # noqa: BLE001
                    rec = {}
                GLib.idle_add(self._ia_recebeu_rec, rec)

        threading.Thread(target=worker, daemon=True).start()

    def _ia_preencher(self, info):
        if not self.ia_aberta:
            return False
        self.ia_info = info
        self.ia_hw = info["hw"]
        f = info["faixa"]
        self.ia_row_hw.set_subtitle(GLib.markup_escape_text(info["resumo"]) + "\n" + _t(
            "Roda bem modelos de até ~%1 bilhões de parâmetros (cerca de %2 GB).",
            f"{f:g}".replace(".", ","), f"{f * 0.6:.1f}".replace(".", ",")))
        if f <= 4:
            self.ia_row_nuvem.set_title(_t("Este computador roda só modelos pequenos. Quer um mais esperto?"))
        # instalados
        for r in self.ia_linhas_inst:
            self.ia_g_inst.remove(r)
        self.ia_linhas_inst = []
        self.ia_ja_inst = {m["nome"] for m in info["inst"]}
        if self.ia_novo not in self.ia_ja_inst:
            self.ia_novo = ""
        self.ia_g_inst.set_visible(bool(info["inst"]))
        for m in info["inst"]:
            r = Adw.ActionRow(title=GLib.markup_escape_text(_nome(m["nome"])),
                              subtitle=_t("Ocupa %1 no disco", _gb(m["tamanho"])))
            r.set_title_lines(1)
            r.set_tooltip_text(m["nome"])
            if m["livre"]:
                r.add_suffix(_selo(_t("Sem censura"), "ia-selo-livre"))
            b = Gtk.Button(label=_t("Conversar"), valign=Gtk.Align.CENTER)
            b.connect("clicked", lambda _b, n=m["nome"]: self._conversar_com(n))
            r.add_suffix(b)
            lixo = Gtk.Button(icon_name="user-trash-symbolic", valign=Gtk.Align.CENTER,
                              tooltip_text=_t("Apagar do computador"))
            lixo.add_css_class("flat")
            lixo.connect("clicked", lambda _b, n=m["nome"], ro=m["rotulo"]: self._ia_confirmar_apagar(n, ro))
            r.add_suffix(lixo)
            self.ia_g_inst.add(r)
            self.ia_linhas_inst.append(r)
        self._ia_mostrar_rec()
        return False

    def _ia_recebeu_rec(self, rec):
        if not self.ia_aberta:
            return False
        self.ia_rec = rec
        self._ia_mostrar_rec()
        return False

    def _ia_mostrar_rec(self):
        """Lista de recomendados. Sem modelo nenhum, o melhor já está no cartão: aqui ficam os outros."""
        for r in self.ia_linhas_rec:
            self.ia_g_rec.remove(r)
        self.ia_linhas_rec = []
        tem = bool(self.ia_ja_inst)
        self.ia_g_rec.set_title(_t("Baixar outro modelo") if tem else _t("Outras opções para este computador"))
        if tem and self.ia_tg is None:       # sem modelo, a escolha do tipo fica no cartão
            self.ia_tg = guia.escolha([("livre", _t("Sem censura")), ("geral", _t("Geral"))], self.ia_tipo,
                                      self._ia_mudar_tipo)
            self.ia_g_rec.set_header_suffix(self.ia_tg)
        elif not tem and self.ia_tg is not None:
            self.ia_g_rec.set_header_suffix(None)
            self.ia_tg = None
        melhor = self._ia_recomendado()
        novas = []
        for d in (self.ia_rec or {}).get(self.ia_tipo) or []:
            a = next((x for x in d["arquivos"] if x["quant"] == d["indicado"]), None)
            if a and (tem or a is not melhor[1]):
                novas.append(self._ia_linha_modelo(d, a, melhor=a is melhor[1]))
        if tem and not novas:
            novas = [Adw.ActionRow(title=_t("Procurando o melhor modelo para este computador…"))
                     if self.ia_rec is None else
                     Adw.ActionRow(title=_t("Sem recomendações agora"),
                                   subtitle=_t("Sem internet? Tente de novo mais tarde ou use a busca."))]
        for r in novas:
            self.ia_g_rec.add(r)
            self.ia_linhas_rec.append(r)
        self.ia_g_rec.set_visible(bool(novas) and self.ia_info is not None)
        self._ia_atualizar_botoes()

    def _ia_tecnico(self, d, a):
        partes = [d["id"], a["quant"], _t("%1 downloads", _mil(d.get("downloads", 0)))]
        if d.get("params"):
            partes.insert(1, f"{d['params']:g} bi".replace(".", ","))
        return " · ".join(partes)

    def _ia_linha_modelo(self, d, a, melhor=False):
        """Linha de um repositório com a quantização indicada e o botão Baixar."""
        r = Adw.ActionRow(title=GLib.markup_escape_text(_nome(a["nome"])), subtitle=_amigavel(d, a))
        r.set_title_lines(1)
        r.set_tooltip_text(self._ia_tecnico(d, a))
        if melhor:
            r.add_suffix(_selo("★ " + _t("Melhor para você"), "ia-selo-melhor"))
        else:
            r.add_suffix(_selo(_t(L.NOTAS.get(a["nota"], a["nota"])), "ia-nota-" + a["nota"]))
        r.add_suffix(self._ia_botao_baixar(a["nome"], destaque=False))
        return r

    # ── busca ───────────────────────────────────────────────────────────────
    def _ia_buscar(self):
        termo = self.ia_entry.get_text().strip()
        livre = self.ia_sw_livre.get_active()
        for r in self.ia_linhas_busca:
            self.ia_g_busca.remove(r)
        self.ia_linhas_busca = []
        if not termo and not livre:
            return
        r = Adw.ActionRow(title=_t("Procurando…"))
        r.add_suffix(Adw.Spinner())
        self.ia_g_busca.add(r)
        self.ia_linhas_busca.append(r)

        def worker():
            res = L.buscar(termo, livre=livre, limite=30)
            GLib.idle_add(self._ia_resultados, termo, res)

        threading.Thread(target=worker, daemon=True).start()

    def _ia_resultados(self, termo, res):
        if not self.ia_aberta or termo != self.ia_entry.get_text().strip():
            return False
        for r in self.ia_linhas_busca:
            self.ia_g_busca.remove(r)
        self.ia_linhas_busca = []
        if res is None:
            linhas = [Adw.ActionRow(title=_t("Não deu para falar com o Hugging Face"),
                                    subtitle=_t("Verifique a internet e tente de novo."))]
        elif not res:
            linhas = [Adw.ActionRow(title=_t("Nada encontrado em GGUF"),
                                    subtitle=_t("Tente outro nome (em inglês costuma achar mais)."))]
        else:
            linhas = []
            for m in res[:25]:
                ex = Adw.ExpanderRow(title=_curto(m["id"]),
                                     subtitle=f"{m['id']} · {_t('%1 downloads', _mil(m['downloads']))} · "
                                              f"♥ {_mil(m['likes'])}" + (f" · {m['data']}" if m["data"] else ""))
                ex.set_title_lines(1)
                ex.set_subtitle_lines(1)
                if m["livre"]:
                    ex.add_prefix(_selo(_t("Sem censura"), "ia-selo-livre"))
                ex._carregado = False
                ex.connect("notify::expanded", lambda e, _p, rid=m["id"]: self._ia_expandir(e, rid))
                linhas.append(ex)
        for r in linhas:
            self.ia_g_busca.add(r)
            self.ia_linhas_busca.append(r)
        return False

    def _ia_expandir(self, ex, rid):
        if not ex.get_expanded() or ex._carregado:
            return
        ex._carregado = True
        carregando = Adw.ActionRow(title=_t("Lendo os arquivos…"))
        ex.add_row(carregando)

        def worker():
            try:
                d = L.detalhes(rid, getattr(self, "ia_hw", None))
            except Exception as e:  # noqa: BLE001
                d = {"erro": str(e), "arquivos": []}
            GLib.idle_add(self._ia_detalhes, ex, carregando, d)

        threading.Thread(target=worker, daemon=True).start()

    def _ia_detalhes(self, ex, carregando, d):
        if not self.ia_aberta:
            return False
        ex.remove(carregando)
        if d.get("erro") or not d.get("arquivos"):
            ex.add_row(Adw.ActionRow(title=d.get("erro") or _t("Sem arquivos GGUF de conversa neste repositório")))
            return False
        info = []
        if d.get("params"):
            info.append(_t("%1 bilhões de parâmetros", f"{d['params']:g}".replace(".", ",")))
        if d.get("arquitetura"):
            info.append(d["arquitetura"])
        if d.get("visao"):
            info.append(_t("vê imagens"))
        if d.get("indicado"):
            info.append(_t("indicado para você: %1", d["indicado"]))
        else:
            info.append(_t("nenhum tamanho roda bem aqui"))
        ex.set_subtitle(" · ".join(info))
        for a in d["arquivos"]:
            r = Adw.ActionRow(title=a["quant"],
                              subtitle=f"{_gb(a['tamanho'])} · " + _t("~%1 palavras/s", f"{a['tps'] * 0.75:.0f}"))
            if a["quant"] == d["indicado"]:
                r.add_prefix(_selo("★ " + _t("Indicado"), "ia-selo-melhor"))
            r.add_suffix(_selo(_t(L.NOTAS.get(a["nota"], a["nota"])), "ia-nota-" + a["nota"]))
            if a["nota"] not in ("nao_cabe", "dividido"):
                r.add_suffix(self._ia_botao_baixar(a["nome"], destaque=a["quant"] == d["indicado"]))
            else:
                r.add_css_class("dim-label")
            ex.add_row(r)
        return False

    # ── downloads ────────────────────────────────────────────────────────────
    def _ia_botao_baixar(self, nome, destaque=True):
        caixa = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=3)
        caixa.set_valign(Gtk.Align.CENTER)
        b = Gtk.Button(label=_t("Baixar"))
        if destaque:
            b.add_css_class("suggested-action")
        b.add_css_class("ia-baixar")
        b.connect("clicked", lambda _b: self._ia_clicou_baixar(nome))
        barra = Gtk.ProgressBar()
        barra.set_visible(False)
        barra.add_css_class("osd")
        caixa.append(b)
        caixa.append(barra)
        self.ia_botoes.setdefault(nome, []).append((b, barra, destaque))
        return caixa

    def _ia_clicou_baixar(self, nome):
        if nome in self.ia_ja_inst:
            self._conversar_com(nome)
            return
        atual = L.downloads().get(nome)
        if atual and not atual.get("fim"):
            L.cancelar_download(nome)
            self._toast_ia(_t("Download cancelado"))
            self._ia_atualizar_botoes()
            return
        self.ia_erro = ("", "")
        self.ia_novo = ""
        self.ia_ritmo = None
        if not L.ollama_instalado():
            self._ia_instalar_motor(depois=nome)
            return
        self._ia_baixar(nome)

    def _ia_baixar(self, nome):
        a = next((a for t in (self.ia_rec or {}).values() if isinstance(t, list) for d in t for a in d["arquivos"]
                  if a["nome"] == nome), None)
        livre = shutil.disk_usage(L.HOME).free
        if a and livre < a["tamanho"] + 2e9:
            self.ia_erro = (nome, _t("Falta espaço no disco: o modelo ocupa %1 e há %2 livres.",
                                     _gb(a["tamanho"]), _gb(livre)))
            self._ia_avisar(self.ia_erro[1])
        else:
            L.iniciar_download(nome)
            self._ia_avisar(_t("Baixando… pode fechar esta janela, o download continua."))
        self._ia_atualizar_botoes()

    def _ia_atualizar_botoes(self):
        if not self.ia_aberta:
            return False
        dls = L.downloads()
        terminou = False
        for nome, d in list(dls.items()):
            if not d.get("fim"):
                continue
            L.cancelar_download(nome)      # já lido: esquece o registro
            del dls[nome]
            if d.get("erro"):
                self.ia_erro = (nome, d["erro"])
                self._ia_avisar(f"{_nome(nome)}: {_t(d['erro'])}")
            else:
                terminou = True
                self.ia_erro, self.ia_novo = ("", ""), nome
                self._ia_avisar(_t("%1 pronto para conversar", _nome(nome)))
        ativo = any(not d.get("fim") for d in dls.values())
        for nome, lista in list(self.ia_botoes.items()):
            d = dls.get(nome)
            lista[:] = [x for x in lista if x[0].get_root() is not None or x[0].get_parent() is not None]
            for b, barra, destaque in lista:
                if nome in self.ia_ja_inst:
                    b.set_label(_t("Conversar"))
                    b.remove_css_class("suggested-action")
                    barra.set_visible(False)
                elif d:
                    pct = d["feito"] / d["total"] if d.get("total") else 0
                    b.set_label(_t("Cancelar") + (f" · {pct * 100:.0f}%" if d.get("total") else ""))
                    b.remove_css_class("suggested-action")
                    barra.set_visible(True)
                    if d.get("total"):
                        barra.set_fraction(pct)
                    else:
                        barra.pulse()
                else:
                    b.set_label(_t("Baixar"))
                    (b.add_css_class if destaque else b.remove_css_class)("suggested-action")
                    barra.set_visible(False)
        self._ia_mostrar_cartao(dls)
        if terminou:
            M.ativar_ia_local()
            self._carregar_agentes()
            self._ia_recarregar(recomendar=False)
        if ativo and not self.ia_poll:
            self.ia_poll = GLib.timeout_add(800, self._ia_tique)
        return False

    def _ia_tique(self):
        self.ia_poll = 0
        self._ia_atualizar_botoes()
        return False

    def _ia_confirmar_apagar(self, nome, rotulo):
        alerta = Adw.AlertDialog.new(_t("Apagar modelo?"), _t("%1 será apagado deste computador.", rotulo))
        alerta.add_response("cancelar", _t("Cancelar"))
        alerta.add_response("apagar", _t("Apagar"))
        alerta.set_response_appearance("apagar", Adw.ResponseAppearance.DESTRUCTIVE)
        alerta.set_close_response("cancelar")

        def resposta(_d, r):
            if r != "apagar":
                return

            def worker():
                L.iniciar_servidor()
                ok = L.remover(nome)
                GLib.idle_add(lambda: (self._toast_ia(_t("Modelo apagado") if ok else _t("Não deu para apagar")),
                                       self._carregar_agentes(), self._ia_recarregar(recomendar=False), False)[-1])

            threading.Thread(target=worker, daemon=True).start()

        alerta.connect("response", resposta)
        alerta.present(self)

    # ── motor ────────────────────────────────────────────────────────────────
    def _ia_instalar_motor(self, depois=None):
        if self.ia_instalando:
            return
        self.ia_instalando = True
        self._ia_atualizar_botoes()
        hw = getattr(self, "ia_hw", None) or L.hardware()
        pacotes = ["ollama"]
        if hw.get("gpu"):
            pacotes.append("ollama-cuda" if hw["gpu"]["marca"] == "nvidia" else "ollama-vulkan")

        def worker():
            r = subprocess.run(["pkexec", "pacman", "-S", "--needed", "--noconfirm"] + pacotes,
                               capture_output=True, text=True)
            ok = r.returncode == 0 and L.ollama_instalado()
            if ok:
                subprocess.run(["systemctl", "--user", "daemon-reload"], capture_output=True)
                L.iniciar_servidor()
            GLib.idle_add(self._ia_motor_pronto, ok, depois)

        threading.Thread(target=worker, daemon=True).start()

    def _ia_motor_pronto(self, ok, depois):
        if not self.ia_aberta:
            return False
        self.ia_instalando = False
        if not ok:
            self.ia_erro = (depois or "", _t("O motor não foi instalado: a senha foi cancelada ou faltou internet."))
            self._ia_avisar(self.ia_erro[1])
            self._ia_atualizar_botoes()
            return False
        if self.ia_info:
            self.ia_info["motor"] = True
        if depois:
            self._ia_baixar(depois)
        self._ia_recarregar(recomendar=False)
        return False


CSS = """
.ia-selo {
  font-size: 11px;
  font-weight: 700;
  padding: 2px 8px;
  border-radius: 999px;
  background-color: alpha(@window_fg_color, 0.08);
}
.ia-selo-livre { background-color: alpha(@error_bg_color, 0.16); color: @error_color; }
.ia-selo-melhor { background-color: alpha(@accent_bg_color, 0.18); color: @simba_destaque; }
.ia-nota-otimo { background-color: alpha(@success_bg_color, 0.18); color: @success_color; }
.ia-nota-bom { background-color: alpha(@success_bg_color, 0.10); color: @success_color; }
.ia-nota-lento { background-color: alpha(@warning_bg_color, 0.18); color: @warning_color; }
.ia-nota-pesado, .ia-nota-nao_cabe, .ia-nota-dividido {
  background-color: alpha(@error_bg_color, 0.14); color: @error_color;
}
.ia-baixar { min-width: 92px; min-height: 30px; padding: 2px 12px; border-radius: 999px; }
.composer-shell.modo-livre { border-color: alpha(@error_color, 0.55); }
.composer-shell.modo-livre.focado { border-color: @error_color; }
"""
