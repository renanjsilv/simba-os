import QtQuick
import QtQuick.Layouts
import Quickshell
import qs.Comum
import qs.Janela

// Saúde do sistema: disco, o que dá para limpar, memória dos apps abertos, serviços com
// falha, tempo de inicialização, atualizações e temperatura — com o botão que resolve
// ao lado de cada coisa. Dados: bin/saude (sem senha); ações de administrador: simba-sistema.
Pagina {
  id: pg
  titulo: I18n.t("Saúde do sistema")
  subtitulo: I18n.t("Como o computador está agora e o que dá para melhorar com um clique.")

  readonly property string bin: Sistema.bin + "/saude"
  property var s: null
  property string ocupado: ""

  function atualizar() { Sistema.json([bin, "estado"], function(v) { if (v) pg.s = v }) }
  function bytes(b) {
    if (b === undefined || b === null) return "—"
    var u = ["B", "KB", "MB", "GB", "TB"], i = 0
    while (b >= 1024 && i < u.length - 1) { b /= 1024; i++ }
    return (i >= 3 ? b.toFixed(1) : Math.round(b)).toString().replace(".", ",") + " " + u[i]
  }
  function seg(x) { return x === undefined ? "—" : String(x.toFixed(1)).replace(".", ",") + " s" }
  function tempoLigado(t) {
    var d = Math.floor(t / 86400), h = Math.floor(t % 86400 / 3600), m = Math.floor(t % 3600 / 60)
    return d > 0 ? I18n.t("%1 d %2 h").replace("%1", d).replace("%2", h) : I18n.t("%1 h %2 min").replace("%1", h).replace("%2", m)
  }
  // executa e mostra o resultado; "admin" passa pelo simba-sistema (pede a senha)
  function acao(nome, argv, ok, falha) {
    pg.ocupado = nome
    Sistema.rodar(argv, function(o, code) {
      pg.ocupado = ""; pg.atualizar()
      Navegacao.confirmar(code === 0 ? ok : falha, code === 0 ? Icones.checkCircle : Icones.alert)
    })
  }

  Component.onCompleted: atualizar()
  Timer { interval: 15000; running: pg.visible; repeat: true; onTriggered: pg.atualizar() }
  onVisibleChanged: if (visible) pg.atualizar()

  // barra de uso (disco/memória): verde até 75%, amarela até 90%, vermelha acima
  component Barra: Rectangle {
    property real pct: 0
    Layout.fillWidth: true
    implicitHeight: 6; radius: 3
    color: Tema.superficieAlta
    Rectangle {
      width: parent.width * Math.max(0.01, Math.min(1, parent.pct / 100)); height: parent.height; radius: 3
      color: parent.pct >= 90 ? Tema.perigo : (parent.pct >= 75 ? Tema.aviso : Tema.realce)
      Behavior on width { NumberAnimation { duration: Tema.medio } }
    }
  }

  Aviso {
    visible: !!(pg.s && pg.s.servicos.length)
    tipo: "aviso"
    texto: pg.s && pg.s.servicos.length === 1 ? I18n.t("Um serviço do sistema falhou. Veja abaixo em “Serviços”.")
                                                : I18n.t("Alguns serviços do sistema falharam. Veja abaixo em “Serviços”.")
  }

  // ── resumo ──────────────────────────────────────────────────────────
  Cartao {
    Linha {
      chave: "saudeResumo"; glifo: Icones.speedometer
      titulo: pg.s ? I18n.t("Ligado há %1").replace("%1", pg.tempoLigado(pg.s.ligado)) : I18n.t("Lendo…")
      descricao: pg.s ? [
        pg.s.temperatura ? I18n.t("Processador a %1 °C").replace("%1", pg.s.temperatura) : "",
        pg.s.atualizacoes ? I18n.t("%1 atualizações disponíveis").replace("%1", pg.s.atualizacoes) : I18n.t("Sistema em dia")
      ].filter(function(x) { return x }).join(" · ") : ""
      Botao {
        visible: !!(pg.s && pg.s.atualizacoes)
        texto: I18n.t("Atualizar tudo"); tipo: "primario"
        onClicado: Sistema.solto(["simba-atualizar", "aplicar"])
      }
    }
  }

  // ── disco ───────────────────────────────────────────────────────────
  Secao { titulo: I18n.t("Armazenamento") }
  Cartao {
    Repeater {
      model: pg.s ? pg.s.disco : []
      delegate: Linha {
        id: ld
        required property var modelData
        chave: "saudeDisco"; glifo: Icones.harddisk
        titulo: ld.modelData.nome
        descricao: I18n.t("%1 livres de %2").replace("%1", pg.bytes(ld.modelData.livre)).replace("%2", pg.bytes(ld.modelData.total))
        extra: Barra { pct: ld.modelData.pct }
        Texto { text: ld.modelData.pct + "%" }
      }
    }
  }

  Secao { titulo: I18n.t("Liberar espaço"); detalhe: I18n.t("Seguro: nada disso apaga seus documentos.") }
  Cartao {
    Linha {
      chave: "saudeCache"; glifo: Icones.zipBox
      titulo: I18n.t("Cópias de pacotes baixados")
      descricao: pg.s ? I18n.t("%1 · guarda só a versão instalada de cada programa (para voltar atrás, use a Restauração)").replace("%1", pg.bytes(pg.s.limpeza.cachePacotes)) : ""
      Botao {
        texto: I18n.t("Limpar"); ocupado: pg.ocupado === "cache"
        onClicado: pg.acao("cache", ["/usr/bin/simba-sistema", "limpar-cache"], I18n.t("Cópias antigas apagadas"), I18n.t("Não foi possível limpar"))
      }
    }
    Linha {
      chave: "saudeRegistros"; glifo: Icones.fileDocumentOutline
      titulo: I18n.t("Registros do sistema")
      descricao: pg.s ? I18n.t("%1 · guarda os registros das últimas semanas (até 200 MB)").replace("%1", pg.bytes(pg.s.limpeza.registros)) : ""
      Botao {
        texto: I18n.t("Reduzir"); ocupado: pg.ocupado === "registros"
        habilitado: !!(pg.s && pg.s.limpeza.registros > 220 * 1048576)
        onClicado: pg.acao("registros", ["/usr/bin/simba-sistema", "limpar-registros"], I18n.t("Registros reduzidos"), I18n.t("Não foi possível reduzir"))
      }
    }
    Linha {
      chave: "saudeLixeira"; glifo: Icones.deleteOutline
      titulo: I18n.t("Lixeira")
      descricao: pg.s ? (pg.s.limpeza.lixeira ? pg.bytes(pg.s.limpeza.lixeira) : I18n.t("Vazia")) : ""
      Botao {
        texto: I18n.t("Esvaziar"); tipo: "perigo"; ocupado: pg.ocupado === "lixeira"
        habilitado: !!(pg.s && pg.s.limpeza.lixeira)
        onClicado: pg.acao("lixeira", [pg.bin, "esvaziar-lixeira"], I18n.t("Lixeira esvaziada"), I18n.t("Não foi possível esvaziar"))
      }
    }
    Linha {
      chave: "saudeMiniaturas"; glifo: Icones.imageMultiple
      titulo: I18n.t("Miniaturas de imagens e vídeos")
      descricao: pg.s ? I18n.t("%1 · são refeitas quando você abrir a pasta de novo").replace("%1", pg.bytes(pg.s.limpeza.miniaturas)) : ""
      Botao {
        texto: I18n.t("Limpar"); ocupado: pg.ocupado === "miniaturas"
        habilitado: !!(pg.s && pg.s.limpeza.miniaturas > 1048576)
        onClicado: pg.acao("miniaturas", [pg.bin, "limpar-miniaturas"], I18n.t("Miniaturas apagadas"), I18n.t("Não foi possível limpar"))
      }
    }
    Linha {
      chave: "saudePontos"; glifo: Icones.backupRestore; navegavel: true
      titulo: I18n.t("Pontos de restauração")
      descricao: pg.s ? I18n.t("%1 guardados · cada um ocupa só o que mudou desde o anterior").replace("%1", pg.s.limpeza.pontos) : ""
      onClicado: Navegacao.ir("restauracao")
    }
  }

  // ── memória ─────────────────────────────────────────────────────────
  Secao {
    titulo: I18n.t("Memória")
    detalhe: pg.s ? I18n.t("%1 em uso de %2 · %3 livres").replace("%1", pg.bytes(pg.s.memoria.usada)).replace("%2", pg.bytes(pg.s.memoria.total)).replace("%3", pg.bytes(pg.s.memoria.disponivel)) : ""
  }
  Cartao {
    Linha {
      chave: "saudeMemoria"; glifo: Icones.memory
      titulo: I18n.t("Uso da memória")
      descricao: pg.s && pg.s.memoria.swapUsada > 0 ? I18n.t("%1 guardados na memória de troca (zram)").replace("%1", pg.bytes(pg.s.memoria.swapUsada)) : I18n.t("Sem uso da memória de troca")
      extra: Barra { pct: pg.s ? pg.s.memoria.pct : 0 }
      Botao { texto: I18n.t("Gerenciador de Tarefas"); tipo: "fantasma"; onClicado: Sistema.solto(["gerenciador-tarefas"]) }
    }
    Repeater {
      model: pg.s ? pg.s.apps : []
      delegate: Linha {
        id: la
        required property var modelData
        glifo: Icones.application
        titulo: la.modelData.nome
        descricao: la.modelData.processos > 1 ? I18n.t("%1 processos").replace("%1", la.modelData.processos) : ""
        Texto { text: pg.bytes(la.modelData.memoria) }
      }
    }
  }

  // ── serviços ────────────────────────────────────────────────────────
  Secao { titulo: I18n.t("Serviços") }
  Cartao {
    Linha {
      visible: !!(pg.s && pg.s.servicos.length === 0)
      chave: "saudeServicos"; glifo: Icones.checkCircle
      titulo: I18n.t("Todos os serviços funcionando")
      descricao: I18n.t("Nenhum serviço do sistema ou da sua sessão falhou")
    }
    Repeater {
      model: pg.s ? pg.s.servicos : []
      delegate: Linha {
        id: ls
        required property var modelData
        glifo: Icones.alert
        titulo: ls.modelData.descricao || ls.modelData.unit
        descricao: ls.modelData.unit + " · " + (ls.modelData.escopo === "usuario" ? I18n.t("da sua sessão") : I18n.t("do sistema"))
        Botao {
          compacto: true; tipo: "fantasma"; texto: I18n.t("Ver detalhes")
          onClicado: Sistema.solto(["simba-launch-floating-terminal-with-presentation",
            "journalctl " + (ls.modelData.escopo === "usuario" ? "--user " : "") + "-u " + ls.modelData.unit + " -n 60 --no-pager; read -rp '(Enter fecha)'"])
        }
        Botao {
          compacto: true; texto: I18n.t("Reiniciar"); ocupado: pg.ocupado === ls.modelData.unit
          onClicado: pg.acao(ls.modelData.unit,
            ls.modelData.escopo === "usuario" ? [pg.bin, "reiniciar-usuario", ls.modelData.unit] : ["/usr/bin/simba-sistema", "reiniciar-servico", ls.modelData.unit],
            I18n.t("Serviço reiniciado"), I18n.t("O serviço falhou de novo: veja os detalhes"))
        }
      }
    }
  }

  // ── inicialização ───────────────────────────────────────────────────
  Secao {
    titulo: I18n.t("Inicialização")
    detalhe: pg.s ? I18n.t("O último boot levou %1 do botão de ligar até a área de trabalho (sem contar a senha do disco).").replace("%1", pg.seg(pg.s.boot.total)) : ""
  }
  Cartao {
    Repeater {
      model: pg.s ? [
        { n: I18n.t("Firmware do computador"), k: "firmware", d: I18n.t("Antes do Simba: depende da placa-mãe") },
        { n: I18n.t("Carregador de inicialização"), k: "carregador", d: I18n.t("Lê o sistema do disco") },
        { n: I18n.t("Kernel"), k: "kernel", d: "" },
        { n: I18n.t("Preparação (initramfs)"), k: "initrd", d: I18n.t("Destrava o disco e monta o sistema") },
        { n: I18n.t("Serviços e área de trabalho"), k: "sistema", d: "" }
      ].filter(function(x) { return pg.s.boot.partes[x.k] !== undefined }) : []
      delegate: Linha {
        id: lb
        required property var modelData
        glifo: Icones.timer
        titulo: lb.modelData.n
        descricao: lb.modelData.d
        Texto { text: pg.seg(pg.s.boot.partes[lb.modelData.k]) }
      }
    }
    Linha {
      visible: !!(pg.s && pg.s.boot.lentos.length)
      glifo: Icones.speedometerSlow
      titulo: I18n.t("Serviços mais lentos para iniciar")
      descricao: pg.s ? pg.s.boot.lentos.map(function(x) { return x.unit.replace(".service", "") + " (" + pg.seg(x.tempo) + ")" }).join(" · ") : ""
    }
  }
}
