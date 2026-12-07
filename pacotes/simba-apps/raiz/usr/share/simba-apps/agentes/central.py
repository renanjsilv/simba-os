"""Central de agentes: as Configurações dos Agentes de IA dentro do chat."""
import json
from pathlib import Path
import subprocess
import sys
import threading

import gi
gi.require_version("Gtk", "4.0")
gi.require_version("Adw", "1")
from gi.repository import Adw, GLib, Gtk  # noqa: E402

sys.path.insert(0, "/usr/share/simba-apps/idiomas")
from simba_i18n import t as _t  # noqa: E402

sys.path.insert(0, str(Path(__file__).resolve().parent))
import motor as M  # noqa: E402
import marcas  # noqa: E402


class CentralMixin:
    # ── Central de agentes: Configurações dentro do chat ─────────────────────
    def _abrir_central(self):
        if self.central_dialog:
            self.central_dialog.present(self)
            self._carregar_estado_central(forcar=True)
            return

        dialog = Adw.Dialog()
        dialog.set_title(_t("Central de agentes"))
        dialog.set_content_width(760)
        dialog.set_content_height(620)
        dialog.connect("closed", self._central_fechou)

        toolbar = Adw.ToolbarView()
        header = Adw.HeaderBar()
        header.set_title_widget(
            Adw.WindowTitle(
                title=_t("Central de agentes"),
                subtitle=_t("Modelos, ordem, contas e instalação — sem sair do chat"),
            )
        )
        btn_atualizar = Gtk.Button(icon_name="view-refresh-symbolic")
        btn_atualizar.add_css_class("flat")
        btn_atualizar.set_tooltip_text(_t("Atualizar status"))
        btn_atualizar.connect("clicked", lambda _b: self._carregar_estado_central(forcar=True))
        header.pack_start(btn_atualizar)
        toolbar.add_top_bar(header)

        page = Adw.PreferencesPage()

        grupo_geral = Adw.PreferencesGroup(title=_t("Comportamento"))
        self.central_switch = Adw.SwitchRow(
            title=_t("Trocar de agente quando o limite acabar"),
            subtitle=_t("Leva o contexto: pedido, conversa, comandos e estado do Git"),
        )
        self.central_switch_handler = self.central_switch.connect(
            "notify::active", self._central_troca_alterada
        )
        grupo_geral.add(self.central_switch)

        self.central_spin = Adw.SpinRow.new_with_range(0, 30, 1)
        self.central_spin.set_title(_t("Esperar antes de trocar"))
        self.central_spin.set_subtitle(_t("Tempo para cancelar com Esc · 0 troca na hora"))
        self.central_spin_handler = self.central_spin.connect(
            "notify::value", self._central_espera_alterada
        )
        grupo_geral.add(self.central_spin)
        page.add(grupo_geral)

        self.central_grupo_ordem = Adw.PreferencesGroup(
            title=_t("Agentes e modelos"),
            description=_t(
                "A ordem define quem assume quando o limite acaba. Desligue um agente para tirá-lo da cascata."
            ),
        )
        page.add(self.central_grupo_ordem)

        self.central_grupo_add = Adw.PreferencesGroup(
            title=_t("Adicionar agentes"),
            description=_t("Baixe com um clique e conecte a conta depois."),
        )
        self.central_grupo_add.set_visible(False)
        page.add(self.central_grupo_add)

        grupo_local = Adw.PreferencesGroup(
            title=_t("IA local e sem censura"),
            description=_t("Modelos do Hugging Face neste computador (offline) ou numa GPU grátis da nuvem."),
        )
        row_local = Adw.ActionRow(title=_t("Modelos locais"),
                                  subtitle=_t("Recomendados para o seu hardware, busca no Hugging Face e downloads"))
        row_local.add_prefix(Gtk.Image.new_from_icon_name("simba-ia-ollama-symbolic"))
        row_local.add_suffix(Gtk.Image.new_from_icon_name("go-next-symbolic"))
        row_local.set_activatable(True)
        row_local.connect("activated", lambda _r: (self.central_dialog.close(), self._abrir_ia_local()))
        grupo_local.add(row_local)
        row_nuvem = Adw.ActionRow(title=_t("Sem censura na nuvem"),
                                  subtitle=_t("GPU grátis do Kaggle: assistente de configuração, cota e pausa"))
        row_nuvem.add_prefix(Gtk.Image.new_from_icon_name("weather-overcast-symbolic"))
        row_nuvem.add_suffix(Gtk.Image.new_from_icon_name("go-next-symbolic"))
        row_nuvem.set_activatable(True)
        row_nuvem.connect("activated", lambda _r: (self.central_dialog.close(), self._abrir_nuvem()))
        grupo_local.add(row_nuvem)
        page.add(grupo_local)

        dica = Adw.PreferencesGroup()
        dica_row = Adw.ActionRow(
            title=_t("Dica"),
            subtitle=_t(
                "O modelo do agente selecionado também pode ser trocado direto no rodapé do chat."
            ),
        )
        dica_row.set_activatable(False)
        dica.add(dica_row)
        page.add(dica)

        self.central_toast = Adw.ToastOverlay()
        self.central_toast.set_child(page)
        toolbar.set_content(self.central_toast)
        dialog.set_child(toolbar)

        self.central_dialog = dialog
        self.central_linhas_ordem = []
        self.central_linhas_add = []
        self.central_widgets = {}
        self.central_add_widgets = {}
        self.central_ids_inst = ()
        self.central_ids_disp = ()
        dialog.present(self)
        # Mostra na hora o último estado conhecido (agentes instalados de cara), depois o
        # estado rápido (sem rodar as CLIs) e só então o completo (login/versões).
        try:
            cache = json.loads((M.ESTADO / "estado.json").read_text())
            self.central_estado = cache
            self._preencher_central(cache)
        except (OSError, ValueError):
            pass
        self._carregar_estado_central(rapido=True, depois_completo=True)

    def _central_fechou(self, *_args):
        for attr in ("central_poll_id", "central_refresh_id", "central_espera_id"):
            ident = getattr(self, attr, 0)
            if ident:
                GLib.source_remove(ident)
                setattr(self, attr, 0)
        self.central_dialog = None
        self.central_toast = None
        self.central_estado = None
        self.central_widgets = {}
        self.central_add_widgets = {}
        self.central_ids_inst = ()
        self.central_ids_disp = ()

    def _toast_central(self, texto):
        if self.central_toast and texto:
            self.central_toast.add_toast(Adw.Toast.new(texto))

    def _carregar_estado_central(self, forcar=False, rapido=False, depois_completo=False):
        if not self.central_dialog:
            return
        if self.central_carregando:
            if forcar or depois_completo:
                self.central_pendente = True
            return
        self.central_carregando = True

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
            GLib.idle_add(self._central_recebeu, dados, depois_completo)

        threading.Thread(target=worker, daemon=True).start()

    def _central_recebeu(self, dados, depois_completo=False):
        self.central_carregando = False
        if not self.central_dialog:
            return False
        if dados is None:
            self._toast_central(_t("Não foi possível ler o estado dos agentes"))
        else:
            self.central_estado = dados
            self._preencher_central(dados)
        if depois_completo or self.central_pendente:
            self.central_pendente = False
            self._carregar_estado_central(forcar=True)
        return False

    def _preencher_central(self, dados):
        agentes = dados.get("agentes") or []
        instalados = [a for a in agentes if a.get("instalado")]
        disponiveis = [a for a in agentes if not a.get("instalado") and a.get("instalavel")]

        self.central_switch.handler_block(self.central_switch_handler)
        self.central_switch.set_active(bool(dados.get("trocaAutomatica", True)))
        self.central_switch.handler_unblock(self.central_switch_handler)

        self.central_spin.handler_block(self.central_spin_handler)
        try:
            self.central_spin.set_value(float(dados.get("esperar", 8)))
        except (TypeError, ValueError):
            self.central_spin.set_value(8)
        self.central_spin.handler_unblock(self.central_spin_handler)

        ids_inst = tuple(a["id"] for a in instalados)
        ids_disp = tuple(a["id"] for a in disponiveis)
        if ids_inst != self.central_ids_inst or ids_disp != self.central_ids_disp:
            self._reconstruir_central(instalados, disponiveis)
        else:
            self._atualizar_linhas_central(instalados)
            for a in disponiveis:
                self._atualizar_linha_disponivel(a)

        # Enquanto houver instalação ou atualização em andamento, acompanha o progresso.
        if any(a.get("instalando") or a.get("atualizando") for a in agentes):
            if not self.central_poll_id:
                self.central_poll_id = GLib.timeout_add(1200, self._poll_instalacao)
        elif self.central_poll_id:
            GLib.source_remove(self.central_poll_id)
            self.central_poll_id = 0

    def _poll_instalacao(self):
        self.central_poll_id = 0
        if not self.central_dialog:
            return False
        self._carregar_estado_central(rapido=True)
        # terminou: uma leitura completa para versão/login novos
        agentes = (self.central_estado or {}).get("agentes") or []
        if not any(a.get("instalando") or a.get("atualizando") for a in agentes):
            self._agendar_refresh_central(1500)
        return False

    def _reconstruir_central(self, instalados, disponiveis):
        for grupo, linhas in (
            (self.central_grupo_ordem, self.central_linhas_ordem),
            (self.central_grupo_add, self.central_linhas_add),
        ):
            for linha in linhas:
                try:
                    grupo.remove(linha)
                except Exception:
                    pass
        self.central_linhas_ordem = []
        self.central_linhas_add = []
        self.central_widgets = {}
        self.central_add_widgets = {}

        for i, a in enumerate(instalados):
            self._criar_linha_agente(a, i, len(instalados))
        if not instalados:
            vazio = Adw.ActionRow(
                title=_t("Nenhum agente instalado"),
                subtitle=_t("Use “Adicionar agentes” abaixo para começar."),
            )
            vazio.set_activatable(False)
            self.central_grupo_ordem.add(vazio)
            self.central_linhas_ordem.append(vazio)

        for a in disponiveis:
            self._criar_linha_disponivel(a)

        self.central_grupo_add.set_visible(bool(disponiveis))
        self.central_ids_inst = tuple(a["id"] for a in instalados)
        self.central_ids_disp = tuple(a["id"] for a in disponiveis)
        self._atualizar_linhas_central(instalados)

    def _icone_agente(self, aid):
        # Mesmo logo da empresa usado no chat (marcas.py)
        return marcas.imagem(marcas.icone_agente(aid, M.modelo_escolhido(aid, M.ler_config(verificar=False))), 24)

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

    def _criar_linha_agente(self, a, indice, total):
        exp = Adw.ExpanderRow()
        exp.set_title(f"{indice + 1}. {a['nome']}")
        icone = self._icone_agente(a["id"])
        if icone:
            exp.add_prefix(icone)

        subir = Gtk.Button(icon_name="go-up-symbolic")
        subir.add_css_class("flat")
        subir.add_css_class("circular")
        subir.set_tooltip_text(_t("Subir na ordem"))
        subir.set_sensitive(indice > 0)
        subir.connect("clicked", lambda _b, aid=a["id"]: self._mover_agente(aid, -1))
        exp.add_suffix(subir)

        descer = Gtk.Button(icon_name="go-down-symbolic")
        descer.add_css_class("flat")
        descer.add_css_class("circular")
        descer.set_tooltip_text(_t("Descer na ordem"))
        descer.set_sensitive(indice < total - 1)
        descer.connect("clicked", lambda _b, aid=a["id"]: self._mover_agente(aid, 1))
        exp.add_suffix(descer)

        interruptor = Gtk.Switch()
        interruptor.set_valign(Gtk.Align.CENTER)
        interruptor.set_active(bool(a.get("ativo")))
        interruptor.set_tooltip_text(_t("Ligar ou desligar na cascata"))
        switch_handler = interruptor.connect(
            "notify::active", lambda s, _p, aid=a["id"]: self._ativar_agente(aid, s.get_active())
        )
        exp.add_suffix(interruptor)

        opcoes = self._opcoes_modelo(a["id"], a.get("modelo", ""))
        combo = Adw.ComboRow(title=_t("Modelo"))
        combo.set_model(Gtk.StringList(strings=[o["rotulo"] for o in opcoes]))
        combo.set_selected(self._indice_modelo(opcoes, a.get("modelo", "")))
        combo.connect(
            "notify::selected",
            lambda c, _p, aid=a["id"], ops=opcoes: self._modelo_linha(aid, ops, c.get_selected()),
        )
        exp.add_row(combo)

        versao_row = Adw.ActionRow(title=_t("Versão"), subtitle=self._texto_versao(a))
        btn_atualizar = Gtk.Button(label=_t("Atualizar"))
        btn_atualizar.set_valign(Gtk.Align.CENTER)
        btn_atualizar.connect(
            "clicked",
            lambda _b, aid=a["id"], nome=a["nome"]: self._atualizar_agente(aid, nome),
        )
        spinner_up = Gtk.Spinner()
        spinner_up.set_valign(Gtk.Align.CENTER)
        versao_row.add_suffix(btn_atualizar)
        versao_row.add_suffix(spinner_up)
        exp.add_row(versao_row)

        conta = Adw.ActionRow(title=_t("Conta"), subtitle=self._texto_conta(a))
        btn_login = Gtk.Button(label=_t("Entrar"))
        btn_login.set_valign(Gtk.Align.CENTER)
        btn_login.connect("clicked", lambda _b, aid=a["id"]: self._entrar_agente(aid))
        conta.add_suffix(btn_login)
        exp.add_row(conta)

        remover = None
        if a.get("instalavel"):
            remover = Adw.ActionRow(
                title=_t("Remover"),
                subtitle=_t("Desinstala o agente deste computador (fica disponível para instalar de novo)"),
            )
            btn_remover = Gtk.Button(icon_name="user-trash-symbolic")
            btn_remover.add_css_class("flat")
            btn_remover.set_valign(Gtk.Align.CENTER)
            btn_remover.set_tooltip_text(_t("Remover agente"))
            btn_remover.connect(
                "clicked",
                lambda _b, aid=a["id"], nome=a["nome"]: self._confirmar_remocao(aid, nome),
            )
            remover.add_suffix(btn_remover)
            exp.add_row(remover)

        self.central_grupo_ordem.add(exp)
        self.central_linhas_ordem.append(exp)
        self.central_widgets[a["id"]] = {
            "exp": exp,
            "subir": subir,
            "descer": descer,
            "switch": interruptor,
            "switch_handler": switch_handler,
            "combo": combo,
            "combo_opcoes": opcoes,
            "versao": versao_row,
            "btn_atualizar": btn_atualizar,
            "spinner_up": spinner_up,
            "conta": conta,
            "btn_login": btn_login,
            "remover": remover,
        }
        self._atualizar_widget_versao(self.central_widgets[a["id"]], a)
        self._atualizar_widget_conta(self.central_widgets[a["id"]], a)

        if self.agente_atual == a["id"] or (not self.agente_atual and indice == 0):
            exp.set_expanded(True)

    def _criar_linha_disponivel(self, a):
        linha = Adw.ActionRow(title=a["nome"], subtitle=a.get("sobre") or _t("Disponível para instalar"))
        icone = self._icone_agente(a["id"])
        if icone:
            linha.add_prefix(icone)
        caixa = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=4)
        caixa.set_valign(Gtk.Align.CENTER)
        btn = Gtk.Button(label=_t("Instalar"))
        btn.add_css_class("suggested-action")
        btn.connect("clicked", lambda _b, aid=a["id"], nome=a["nome"]: self._instalar_agente(aid, nome))
        barra = Gtk.ProgressBar()
        barra.add_css_class("osd")
        barra.set_visible(False)
        caixa.append(btn)
        caixa.append(barra)
        linha.add_suffix(caixa)
        self.central_grupo_add.add(linha)
        self.central_linhas_add.append(linha)
        self.central_add_widgets[a["id"]] = {"linha": linha, "btn": btn, "barra": barra}
        self._atualizar_linha_disponivel(a)

    def _atualizar_linha_disponivel(self, a):
        w = self.central_add_widgets.get(a["id"])
        if not w:
            return
        instalando = bool(a.get("instalando")) or w.get("pedido")
        prog = a.get("progresso") or {}
        w["btn"].set_sensitive(not instalando)
        w["btn"].set_label(_t("Instalando…") if instalando else _t("Instalar"))
        (w["btn"].remove_css_class if instalando else w["btn"].add_css_class)("suggested-action")
        w["barra"].set_visible(bool(instalando))
        if instalando:
            if prog.get("pct") is not None:
                w["barra"].set_fraction(prog["pct"] / 100)
            else:
                w["barra"].pulse()
            w["linha"].set_subtitle(prog.get("texto") or _t("Preparando a instalação…"))
        else:
            w["linha"].set_subtitle(a.get("sobre") or _t("Disponível para instalar"))
        if a.get("instalando"):
            w["pedido"] = False

    def _indice_modelo(self, opcoes, atual):
        for i, o in enumerate(opcoes):
            if o["valor"] == (atual or ""):
                return i
        return 0

    def _modelo_linha(self, aid, opcoes, indice):
        if 0 <= indice < len(opcoes):
            GLib.idle_add(self._definir_modelo, aid, opcoes[indice]["valor"])
            self._toast_central(_t("Modelo atualizado"))

    def _atualizar_widget_versao(self, w, a):
        if not w or not w.get("versao"):
            return
        w["versao"].set_subtitle(self._texto_versao(a))
        btn_up = w.get("btn_atualizar")
        sp_up = w.get("spinner_up")
        atualizacao = a.get("atualizacao") or {}
        pendente = bool(atualizacao.get("pendente"))
        atualizando = bool(a.get("atualizando"))

        if btn_up:
            btn_up.set_visible(pendente and not atualizando)
            btn_up.set_sensitive(not atualizando)
            btn_up.remove_css_class("flat")
            btn_up.add_css_class("suggested-action")
            btn_up.set_label(_t("Atualizar"))
        if sp_up:
            sp_up.set_visible(atualizando)
            if atualizando:
                sp_up.start()
            else:
                sp_up.stop()
        prog = a.get("progresso") or {}
        if atualizando and prog.get("texto"):
            pct = f" {prog['pct']:.0f}%" if prog.get("pct") is not None else ""
            w["versao"].set_subtitle(f"{self._texto_versao(a)} · {prog['texto']}{pct}")

    def _atualizar_widget_conta(self, w, a):
        if not w or not w.get("conta"):
            return
        w["conta"].set_subtitle(self._texto_conta(a))
        btn_login = w.get("btn_login")
        if not btn_login:
            return
        btn_login.remove_css_class("suggested-action")
        btn_login.remove_css_class("flat")
        login_st = a.get("loginStatus") or {}
        if login_st.get("expirando"):
            btn_login.set_label(_t("Renovar"))
            btn_login.add_css_class("suggested-action")
        elif a.get("conectado") is True:
            btn_login.set_label(_t("Reconectar"))
            btn_login.add_css_class("flat")
        else:
            btn_login.set_label(_t("Entrar"))
            btn_login.add_css_class("suggested-action")

    def _atualizar_linhas_central(self, instalados):
        for i, a in enumerate(instalados):
            w = self.central_widgets.get(a["id"])
            if not w:
                continue
            w["exp"].set_title(f"{i + 1}. {a['nome']}")
            w["exp"].set_subtitle(self._descrever_agente(a))
            w["subir"].set_sensitive(i > 0)
            w["descer"].set_sensitive(i < len(instalados) - 1)
            w["switch"].handler_block(w["switch_handler"])
            w["switch"].set_active(bool(a.get("ativo")))
            w["switch"].handler_unblock(w["switch_handler"])
            self._atualizar_widget_versao(w, a)
            self._atualizar_widget_conta(w, a)
            if w.get("remover") is not None:
                w["remover"].set_visible(bool(a.get("removivel", a.get("instalavel"))))

    def _descrever_agente(self, a):
        partes = []
        if not a.get("ativo"):
            partes.append(_t("Desligado na cascata"))
        login_st = a.get("loginStatus") or {}
        if login_st.get("expirando"):
            partes.append(login_st.get("texto", _t("Login expirando")))
        elif a.get("conectado") is False:
            return _t("Sem conta conectada — use Entrar abaixo")
        if a.get("atualizacao", {}).get("pendente"):
            partes.append(_t("Atualização disponível"))
        if a.get("esgotadoTexto"):
            partes.append(f"{_t('Sem limite até')} {a['esgotadoTexto']}")
        uso = a.get("uso") or {}
        if uso.get("sessao") is not None:
            partes.append(f"{_t('Sessão')} {round(uso['sessao'] * 100)}%")
        if uso.get("semana") is not None:
            partes.append(f"{_t('Semana')} {round(uso['semana'] * 100)}%")
        if a.get("conectado") is None:
            partes.append(_t("Login não verificável"))
        return " · ".join(partes) or _t("Conectado")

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
        pendente = bool(atualizacao.get("pendente"))
        atualizando = bool(a.get("atualizando"))

        if atualizando:
            return _t("Versão %1 · atualizando…", v_atual) if v_atual else _t("Atualizando…")
        if pendente and v_nova and v_atual:
            return _t("Versão %1 · atualização disponível (%2)", v_atual, v_nova)
        if v_atual:
            return _t("Versão %1 (em dia)", v_atual)
        return _t("Não detectada")

    def _central_troca_alterada(self, row, _param):
        self._rodar_agentes(
            ["opcao", "trocaAutomatica", "true" if row.get_active() else "false"],
            _t("Troca automática atualizada"),
        )

    def _central_espera_alterada(self, row, _param):
        try:
            valor = int(round(row.get_value()))
        except (TypeError, ValueError):
            return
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
        if not self.central_dialog:
            return
        if self.central_refresh_id:
            GLib.source_remove(self.central_refresh_id)
        self.central_refresh_id = GLib.timeout_add(
            atraso, self._refresh_central_agendado
        )

    def _refresh_central_agendado(self):
        self.central_refresh_id = 0
        if self.central_dialog:
            self._carregar_estado_central(forcar=True)
        return False

    def _rodar_agentes(self, args, aviso=None, timeout=120):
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
                if aviso:
                    self._toast_central(aviso)
                self._carregar_agentes()
                self._agendar_refresh_central()
                return False

            GLib.idle_add(done)

        threading.Thread(target=worker, daemon=True).start()

    def _ativar_agente(self, aid, ativo):
        self._rodar_agentes(
            ["ativar", aid, "1" if ativo else "0"],
            _t("Agente ligado na cascata") if ativo else _t("Agente desligado da cascata"),
        )

    def _mover_agente(self, aid, delta):
        if not self.central_estado:
            return
        agentes = self.central_estado.get("agentes", [])
        instalados = [a for a in agentes if a.get("instalado")]
        ordem = [a["id"] for a in instalados]
        if aid not in ordem:
            return
        i = ordem.index(aid)
        j = i + delta
        if not (0 <= j < len(ordem)):
            return
        instalados[i], instalados[j] = instalados[j], instalados[i]
        ordem[i], ordem[j] = ordem[j], ordem[i]

        # Reordena na hora: a leitura completa do estado pode demorar.
        disponiveis = [a for a in agentes if not a.get("instalado") and a.get("instalavel")]
        restantes = [a for a in agentes if not a.get("instalado")]
        self.central_estado["agentes"] = instalados + restantes
        self._reconstruir_central(instalados, disponiveis)
        w = self.central_widgets.get(aid)
        if w:
            w["exp"].set_expanded(True)
        self._rodar_agentes(["ordem"] + ordem, _t("Ordem atualizada"))

    def _atualizar_agente(self, aid, nome):
        self._toast_central(f"{_t('Atualizando')} {nome}…")
        w = self.central_widgets.get(aid)
        if w and w.get("btn_atualizar"):
            w["btn_atualizar"].set_sensitive(False)
            w["btn_atualizar"].set_label(_t("Atualizando…"))
        if w and w.get("spinner_up"):
            w["spinner_up"].set_visible(True)
            w["spinner_up"].start()
        self._rodar_agentes(["atualizar", aid], f"{nome} {_t('atualizado com sucesso')}", timeout=600)
        if not self.central_poll_id:
            self.central_poll_id = GLib.timeout_add(1500, self._poll_instalacao)

    def _instalar_agente(self, aid, nome):
        self._toast_central(f"{_t('Instalando')} {nome}…")
        w = self.central_add_widgets.get(aid)
        if w:
            w["pedido"] = True
            self._atualizar_linha_disponivel({"id": aid, "instalando": True})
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
                self._rodar_agentes(["remover", aid], _t("%1 removido. Ele continua em “Adicionar agentes”.", nome),
                                    timeout=180)

        alerta.connect("response", resposta)
        alerta.present(self.central_dialog)
