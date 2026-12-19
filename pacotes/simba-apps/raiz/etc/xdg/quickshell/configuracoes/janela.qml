//@ pragma AppId com.simba.Configuracoes
// Configurações — só a janela, num processo próprio e sob demanda:
//
//   qs -p /etc/xdg/quickshell/configuracoes/janela.qml -n -d    (quem sobe é /usr/bin/configuracoes)
//
// O processo principal (shell.qml: área de trabalho, menu Iniciar, Super+P, Draco) fica
// sempre ligado; a janela custava ~170 MB enquanto aberta e deixava ~100 MB presos no
// processo depois de fechada. Aqui ela some de verdade: o processo encerra alguns
// minutos depois que a janela fecha (reabrir nesse meio-tempo continua instantâneo).
// Preferências e tema são arquivos vigiados, então os dois processos ficam em dia.
//
// Comandos: $XDG_RUNTIME_DIR/configuracoes/cmd-janela (uma linha JSON por comando) ou
// IPC: qs -p …/janela.qml ipc call janela <função>
import QtQuick
import Quickshell
import Quickshell.Io
import qs.Comum
import qs.Projetar
import qs.Janela

ShellRoot {
  id: raiz

  // minutos que o processo espera com a janela fechada antes de encerrar
  readonly property int minutosFechada: Number(Quickshell.env("CONFIGURACOES_JANELA_MINUTOS") || 3)

  function executar(c, a) {
    switch (c) {
    case "abrir": Navegacao.abrir(a[0] || "", a[1] || ""); break
    case "buscar": Navegacao.abrir(janela.paginaDaChave(a[0] || ""), a[0] || ""); break
    case "fechar": janela.fechar(); break
    case "alternar": if (janela.aberta) janela.fechar(); else Navegacao.abrir(a[0] || ""); break
    case "tema": Tema.recarregar(); break
    }
  }

  property string ultimoSeq: ""
  property bool cmdPronto: false
  function lerComandos(t) {
    var linhas = t.split("\n")
    for (var i = 0; i < linhas.length; i++) {
      if (!linhas[i]) continue
      var m
      try { m = JSON.parse(linhas[i]) } catch (e) { continue }
      var seq = String(m.s)
      if (seq.length < ultimoSeq.length || (seq.length === ultimoSeq.length && seq <= ultimoSeq)) continue
      ultimoSeq = seq
      // Comandos escritos antes de subir (o próprio "abrir" que nos chamou) valem se forem
      // recentes; os velhos de uma sessão anterior, não.
      if (cmdPronto || Date.now() * 1e6 - Number(seq) < 15e9) executar(m.c, m.a || [])
    }
    cmdPronto = true
  }

  FileView {
    id: arquivoCmd
    path: Sistema.runtime + "/cmd-janela"
    watchChanges: true
    printErrors: false
    onFileChanged: reload()
    onLoaded: raiz.lerComandos(text())
    onLoadFailed: raiz.cmdPronto = true
  }
  FileView { id: pidArquivo; path: Sistema.runtime + "/pid-janela"; printErrors: false }

  IpcHandler {
    target: "janela"
    function abrir(pagina: string): void { Navegacao.abrir(pagina) }
    function buscar(chave: string): void { Navegacao.abrir(janela.paginaDaChave(chave), chave) }
    function fechar(): void { janela.fechar() }
    function estado(): string {
      return JSON.stringify({ janela: janela.aberta, pagina: Navegacao.pagina, tema: Tema.nome, escuro: Tema.escuro })
    }
    function rolagem(): string {
      var p = Navegacao.paginaAtual
      return p ? JSON.stringify({ y: p.contentY, altura: p.contentHeight, vista: p.height }) : "{}"
    }
    function rolar(y: int): void { if (Navegacao.paginaAtual) Navegacao.paginaAtual.contentY = y }
    function preferencia(chave: string, json: string): void { Preferencias.definir(chave, json === "" ? undefined : JSON.parse(json)) }
  }

  // Janela fechada por alguns minutos: encerra o processo (devolve toda a memória).
  Timer {
    interval: raiz.minutosFechada * 60000
    running: !janela.aberta && raiz.minutosFechada > 0
    onTriggered: Qt.quit()
  }

  Component.onCompleted: {
    pidArquivo.setText(String(Quickshell.processId) + "\n")
    Navegacao.confirmacao = confirmacao
    Navegacao.identificar = identificar
  }

  Confirmacao { id: confirmacao }
  Identificar { id: identificar }
  Janela { id: janela; confirmacao: confirmacao }
}
