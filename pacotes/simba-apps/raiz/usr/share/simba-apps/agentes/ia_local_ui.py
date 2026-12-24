"""Janela "IA local" do chat dos Agentes: modelos do Hugging Face rodando neste computador.

- mostra o hardware e o tamanho de modelo que roda bem aqui;
- recomenda (ao vivo, do Hugging Face) os melhores modelos sem censura e gerais para ele;
- busca qualquer repositório GGUF, mostra cada quantização com nota (Rápido/Bom/Lento/Não cabe)
  e já indica a melhor;
- baixa pelo Ollama em segundo plano (continua com a janela fechada), lista e apaga modelos;
- abre a "Sessão sem censura" (agente "livre": IA local com instrução sem filtros).
"""
import subprocess
import sys
import threading

import gi
gi.require_version("Gtk", "4.0")
gi.require_version("Adw", "1")
from gi.repository import Adw, GLib, Gtk, Pango  # noqa: E402

sys.path.insert(0, "/usr/share/simba-apps/idiomas")
from simba_i18n import t as _t  # noqa: E402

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


def _selo(texto, classe):
    lbl = Gtk.Label(label=texto)
    lbl.add_css_class("ia-selo")
    lbl.add_css_class(classe)
    lbl.set_valign(Gtk.Align.CENTER)
    return lbl


class IALocalMixin:
    ia_dialog = None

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
            self.vazio_titulo.set_label(_t("Sessão sem censura"))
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
        self.btn_vazio_livre.set_visible(not livre)
        if hasattr(self, "btn_vazio_nuvem"):
            self.btn_vazio_nuvem.set_visible(aid != "nuvem")
        for w in (self, getattr(self, "composer_shell", None)):
            if w is not None:
                (w.add_css_class if livre else w.remove_css_class)("modo-livre")

    def _abrir_sessao_livre(self, modelo=None):
        cfg = M.ler_config(verificar=False)
        if not M._achar("livre"):
            self._abrir_ia_local()
            self._toast_ia(_t("Baixe um modelo primeiro (os sem censura estão no topo)."))
            return
        if modelo:
            cfg.setdefault("modelos", {})["livre"] = modelo
            M.gravar_config(cfg)
        if "livre" not in cfg["ordem"] or "livre" in cfg["inativos"]:
            M.ativar_ia_local()
        if self._rodando():
            self._adicionar_sistema(_t("Espere a resposta atual terminar para abrir a sessão sem censura."))
            return
        self._limpar_chat()
        self._carregar_agentes()
        if self.dropdown.selecionar_id("livre"):
            self._on_agente_selecionado(None, self.dropdown.atual())
        self.text_input.grab_focus()

    def _conversar_com(self, nome):
        """Botão "Conversar" de um modelo instalado."""
        livre = L.eh_livre(nome)
        if self.ia_dialog:
            self.ia_dialog.close()
        if livre:
            self._abrir_sessao_livre(nome)
            return
        cfg = M.ler_config(verificar=False)
        cfg.setdefault("modelos", {})["local"] = nome
        M.gravar_config(cfg)
        M.ativar_ia_local()
        if not self._rodando():
            self._limpar_chat()
        self._carregar_agentes()
        if self.dropdown.selecionar_id("local"):
            self._on_agente_selecionado(None, self.dropdown.atual())
        self.text_input.grab_focus()

    # ── janela ──────────────────────────────────────────────────────────────
    def _toast_ia(self, texto):
        if self.ia_dialog and texto:
            self.ia_toast.add_toast(Adw.Toast.new(texto))

    def _abrir_ia_local(self):
        if self.ia_dialog:
            self.ia_dialog.present(self)
            return
        d = Adw.Dialog()
        d.set_title(_t("IA local"))
        d.set_content_width(780)
        d.set_content_height(720)
        d.connect("closed", self._ia_fechou)

        tv = Adw.ToolbarView()
        header = Adw.HeaderBar()
        header.set_title_widget(Adw.WindowTitle(title=_t("IA local"),
                                                subtitle=_t("Modelos do Hugging Face rodando neste computador")))
        tv.add_top_bar(header)

        page = Adw.PreferencesPage()
        self.ia_page = page

        # Este computador
        g = Adw.PreferencesGroup(title=_t("Este computador"))
        self.ia_row_hw = Adw.ActionRow(title=_t("Lendo o hardware…"))
        self.ia_row_hw.add_prefix(Gtk.Image.new_from_icon_name("computer-symbolic"))
        self.ia_row_hw.set_subtitle_lines(3)
        g.add(self.ia_row_hw)
        self.ia_row_motor = Adw.ActionRow(title=_t("Motor (Ollama)"))
        self.ia_row_motor.add_prefix(Gtk.Image.new_from_icon_name("simba-ia-ollama-symbolic"))
        self.ia_btn_motor = Gtk.Button(label=_t("Instalar"))
        self.ia_btn_motor.add_css_class("suggested-action")
        self.ia_btn_motor.set_valign(Gtk.Align.CENTER)
        self.ia_btn_motor.connect("clicked", lambda _b: self._ia_instalar_motor())
        self.ia_row_motor.add_suffix(self.ia_btn_motor)
        g.add(self.ia_row_motor)
        nuvem = Adw.ActionRow(title=_t("Computador fraco? Use a GPU grátis da nuvem"),
                              subtitle=_t("Modelos sem censura bem maiores e rápidos, cerca de 30 h por semana"))
        nuvem.add_prefix(Gtk.Image.new_from_icon_name("weather-overcast-symbolic"))
        nuvem.add_suffix(Gtk.Image.new_from_icon_name("go-next-symbolic"))
        nuvem.set_activatable(True)
        nuvem.connect("activated", lambda _r: (self.ia_dialog.close(), self._abrir_nuvem()))
        g.add(nuvem)
        page.add(g)

        # Instalados
        self.ia_g_inst = Adw.PreferencesGroup(title=_t("Seus modelos"))
        btn_livre = Gtk.Button(label=_t("Sessão sem censura"))
        btn_livre.add_css_class("livre-atalho")
        btn_livre.add_css_class("suggestion")
        btn_livre.set_valign(Gtk.Align.CENTER)
        btn_livre.connect("clicked", lambda _b: (self.ia_dialog.close(), self._abrir_sessao_livre()))
        self.ia_g_inst.set_header_suffix(btn_livre)
        self.ia_btn_livre = btn_livre
        page.add(self.ia_g_inst)
        self.ia_linhas_inst = []

        # Recomendados
        self.ia_g_rec = Adw.PreferencesGroup(title=_t("Recomendados para este computador"),
                                             description=_t("Escolhidos agora no Hugging Face pelo tamanho que roda "
                                                            "bem no seu hardware e pela popularidade."))
        tg = Adw.ToggleGroup()
        tg.add(Adw.Toggle(name="livre", label=_t("Sem censura")))
        tg.add(Adw.Toggle(name="geral", label=_t("Geral")))
        tg.set_active_name("livre")
        tg.set_valign(Gtk.Align.CENTER)
        tg.set_size_request(230, -1)
        tg.connect("notify::active-name", lambda *_a: self._ia_mostrar_rec())
        self.ia_tg = tg
        self.ia_g_rec.set_header_suffix(tg)
        page.add(self.ia_g_rec)
        self.ia_linhas_rec = []
        self.ia_rec = None

        # Busca
        self.ia_g_busca = Adw.PreferencesGroup(title=_t("Buscar no Hugging Face"),
                                               description=_t("Só repositórios GGUF (o formato que roda local). Abra "
                                                              "um resultado para ver os tamanhos e a nota de cada um."))
        self.ia_entry = Adw.EntryRow(title=_t("Nome ou assunto (ex.: llama, mistral, roleplay, código)"))
        self.ia_entry.set_show_apply_button(True)
        self.ia_entry.connect("apply", lambda _e: self._ia_buscar())
        self.ia_entry.connect("entry-activated", lambda _e: self._ia_buscar())
        self.ia_g_busca.add(self.ia_entry)
        self.ia_sw_livre = Adw.SwitchRow(title=_t("Só sem censura"),
                                         subtitle=_t("abliterated, uncensored, heretic…"))
        self.ia_sw_livre.connect("notify::active", lambda *_a: self.ia_entry.get_text().strip() and self._ia_buscar())
        self.ia_g_busca.add(self.ia_sw_livre)
        page.add(self.ia_g_busca)
        self.ia_linhas_busca = []

        # Opções
        g = Adw.PreferencesGroup(title=_t("Opções"))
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

        self.ia_toast = Adw.ToastOverlay()
        self.ia_toast.set_child(page)
        tv.set_content(self.ia_toast)
        d.set_child(tv)
        self.ia_dialog = d
        self.ia_botoes = {}     # nome do modelo → [(botão, barra, rótulo original)]
        self.ia_poll = 0
        self.ia_ja_inst = set()
        d.present(self)
        self._ia_mostrar_rec()
        self._ia_recarregar()

    def _ia_fechou(self, *_a):
        if self.ia_poll:
            GLib.source_remove(self.ia_poll)
            self.ia_poll = 0
        self.ia_dialog = None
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
                    rec = None
                GLib.idle_add(self._ia_recebeu_rec, rec)

        threading.Thread(target=worker, daemon=True).start()

    def _ia_preencher(self, info):
        if not self.ia_dialog:
            return False
        self.ia_hw = info["hw"]
        self.ia_row_hw.set_title(info["resumo"])
        f = info["faixa"]
        self.ia_row_hw.set_subtitle(
            _t("Roda bem: modelos de até ~%1 bilhões de parâmetros (cerca de %2 GB). Maiores funcionam, só que "
               "mais devagar. Até %3 GB cabem na memória.", f"{f:g}", f"{f * 0.6:.1f}".replace(".", ","),
               f"{info['hw']['cabe']:.0f}"))
        if info["motor"]:
            self.ia_row_motor.set_subtitle(_t("Instalado · liga sozinho quando você conversa"))
            self.ia_btn_motor.set_visible(False)
        else:
            self.ia_row_motor.set_subtitle(_t("Necessário para rodar os modelos (cerca de 20 MB)"))
            self.ia_btn_motor.set_visible(True)
        # instalados
        for r in self.ia_linhas_inst:
            self.ia_g_inst.remove(r)
        self.ia_linhas_inst = []
        self.ia_ja_inst = {m["nome"] for m in info["inst"]}
        self.ia_btn_livre.set_visible(bool(info["inst"]))
        if not info["inst"]:
            r = Adw.ActionRow(title=_t("Nenhum modelo baixado ainda"),
                              subtitle=_t("Baixe um dos recomendados abaixo: o primeiro é o melhor para você."))
            self.ia_g_inst.add(r)
            self.ia_linhas_inst.append(r)
        for m in info["inst"]:
            r = Adw.ActionRow(title=m["rotulo"], subtitle=_gb(m["tamanho"]))
            r.set_title_lines(1)
            if m["livre"]:
                r.add_prefix(_selo(_t("Sem censura"), "ia-selo-livre"))
            b = Gtk.Button(label=_t("Conversar"))
            b.add_css_class("flat")
            b.set_valign(Gtk.Align.CENTER)
            b.connect("clicked", lambda _b, n=m["nome"]: self._conversar_com(n))
            r.add_suffix(b)
            lixo = Gtk.Button(icon_name="user-trash-symbolic")
            lixo.add_css_class("flat")
            lixo.set_tooltip_text(_t("Apagar do computador"))
            lixo.set_valign(Gtk.Align.CENTER)
            lixo.connect("clicked", lambda _b, n=m["nome"], ro=m["rotulo"]: self._ia_confirmar_apagar(n, ro))
            r.add_suffix(lixo)
            self.ia_g_inst.add(r)
            self.ia_linhas_inst.append(r)
        self._ia_atualizar_botoes()
        return False

    def _ia_recebeu_rec(self, rec):
        if not self.ia_dialog:
            return False
        self.ia_rec = rec
        self._ia_mostrar_rec()
        return False

    def _ia_mostrar_rec(self):
        for r in self.ia_linhas_rec:
            self.ia_g_rec.remove(r)
        self.ia_linhas_rec = []
        tipo = self.ia_tg.get_active_name() or "livre"
        if self.ia_rec is None:
            r = Adw.ActionRow(title=_t("Consultando o Hugging Face…"))
            r.add_suffix(Adw.Spinner())
            self.ia_g_rec.add(r)
            self.ia_linhas_rec.append(r)
            return
        lista = self.ia_rec.get(tipo) or []
        if not lista:
            r = Adw.ActionRow(title=_t("Sem recomendações agora"),
                              subtitle=_t("Sem internet? Tente de novo mais tarde ou use a busca."))
            self.ia_g_rec.add(r)
            self.ia_linhas_rec.append(r)
            return
        for i, d in enumerate(lista):
            a = next((x for x in d["arquivos"] if x["quant"] == d["indicado"]), None)
            if not a:
                continue
            r = self._ia_linha_modelo(d, a, melhor=(i == 0))
            self.ia_g_rec.add(r)
            self.ia_linhas_rec.append(r)
        self._ia_atualizar_botoes()

    def _ia_linha_modelo(self, d, a, melhor=False):
        """Linha de um repositório com a quantização indicada e o botão Baixar."""
        partes = []
        if d.get("params"):
            partes.append(f"{d['params']:g} bi".replace(".", ","))
        partes += [a["quant"], _gb(a["tamanho"]), _t("~%1 palavras/s", f"{a['tps'] * 0.75:.0f}"),
                   _t("%1 downloads", _mil(d.get("downloads", 0)))]
        if d.get("visao"):
            partes.append(_t("vê imagens"))
        r = Adw.ActionRow(title=_curto(d["id"]), subtitle=" · ".join(partes))
        r.set_title_lines(1)
        r.set_tooltip_text(d["id"])
        if melhor:
            r.add_prefix(_selo("★ " + _t("Melhor para você"), "ia-selo-melhor"))
        r.add_suffix(_selo(_t(L.NOTAS.get(a["nota"], a["nota"])), "ia-nota-" + a["nota"]))
        r.add_suffix(self._ia_botao_baixar(a["nome"]))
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
        if not self.ia_dialog or termo != self.ia_entry.get_text().strip():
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
        if not self.ia_dialog:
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
        if not L.ollama_instalado():
            self._ia_instalar_motor(depois=nome)
            return
        L.iniciar_download(nome)
        self._toast_ia(_t("Baixando… pode fechar esta janela, o download continua."))
        self._ia_atualizar_botoes()

    def _ia_atualizar_botoes(self):
        if not self.ia_dialog:
            return False
        dls = L.downloads()
        ativo = False
        terminou = False
        for nome, lista in list(self.ia_botoes.items()):
            d = dls.get(nome)
            for b, barra, destaque in lista:
                if b.get_root() is None:
                    continue
                if nome in self.ia_ja_inst:
                    b.set_label(_t("Conversar"))
                    b.remove_css_class("suggested-action")
                    barra.set_visible(False)
                elif d and not d.get("fim"):
                    ativo = True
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
            if d and d.get("fim"):
                if d.get("erro") and not d.get("_avisado"):
                    self._toast_ia(f"{_curto(nome.split('/', 1)[-1])}: {d['erro']}")
                    L.cancelar_download(nome)
                elif not d.get("erro") and nome not in self.ia_ja_inst:
                    terminou = True
                    self._toast_ia(_t("%1 pronto para conversar", L.rotulo(nome)))
                    L.cancelar_download(nome)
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
        alerta.present(self.ia_dialog)

    # ── motor ────────────────────────────────────────────────────────────────
    def _ia_instalar_motor(self, depois=None):
        self.ia_btn_motor.set_sensitive(False)
        self.ia_btn_motor.set_label(_t("Instalando…"))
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
        if not self.ia_dialog:
            return False
        self.ia_btn_motor.set_sensitive(True)
        self.ia_btn_motor.set_label(_t("Instalar"))
        if not ok:
            self._toast_ia(_t("Não deu para instalar o Ollama (senha cancelada ou sem internet)."))
            return False
        self._toast_ia(_t("Motor instalado"))
        self._ia_recarregar(recomendar=False)
        if depois:
            L.iniciar_download(depois)
            self._ia_atualizar_botoes()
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
.ia-selo-melhor { background-color: alpha(@accent_bg_color, 0.18); color: @accent_color; }
.ia-nota-otimo { background-color: alpha(@success_bg_color, 0.18); color: @success_color; }
.ia-nota-bom { background-color: alpha(@success_bg_color, 0.10); color: @success_color; }
.ia-nota-lento { background-color: alpha(@warning_bg_color, 0.18); color: @warning_color; }
.ia-nota-pesado, .ia-nota-nao_cabe, .ia-nota-dividido {
  background-color: alpha(@error_bg_color, 0.14); color: @error_color;
}
.ia-baixar { min-width: 92px; min-height: 30px; padding: 2px 12px; border-radius: 999px; }
.livre-atalho { border-color: alpha(@error_color, 0.45); color: @error_color; }
.livre-atalho:hover { background-color: alpha(@error_bg_color, 0.10); border-color: @error_color; }
.composer-shell.modo-livre { border-color: alpha(@error_color, 0.55); }
.composer-shell.modo-livre.focado { border-color: @error_color; }
"""
