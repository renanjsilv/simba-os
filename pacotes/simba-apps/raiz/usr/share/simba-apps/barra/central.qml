import "idiomas"
import QtQuick 6.11
import Quickshell
import Quickshell.Io
import Quickshell.Hyprland
import Quickshell.Services.Mpris
import Quickshell.Networking
import Quickshell.Bluetooth
import qs.Commons

// Central de controle do Simba OS (como a do Windows 11 / macOS).
// Na barra: ícones de rede, som e bateria num botão só.
//   clique   abre a central (Wi-Fi, Bluetooth, Não perturbe, Modo escuro,
//            Luz noturna, Economia de energia, volume, brilho, bateria)
//   rolar    muda o volume
// Em cima, como no Windows 11: o que está tocando (MPRIS: capa, nome, anterior/tocar/próxima)
// e, numa chamada pelo navegador (Meet, Teams…), o aviso com o mudo do microfone dela.
// Estado e ações: /usr/bin/simba-central.
Item {
  id: root
  property var bar
  property string moduleName
  property var settings: ({})

  readonly property bool vertical: bar ? bar.vertical : false
  readonly property int barSize: bar ? bar.barSize : 26
  readonly property color fg: bar ? bar.barForeground : Color.foreground
  readonly property string fonte: bar ? bar.fontFamily : "monospace"
  readonly property string ajudante: "/usr/bin/simba-central"

  property var st: ({ wifi: true, ssid: "", conectando: "", bluetooth: false, naoperturbe: false, claro: false, luznoturna: false,
                      economia: false, volume: 50, mudo: false, brilho: 100, bateria: null, carregando: false,
                      saidas_audio: [], entradas_audio: [] })
  property bool mostrarSaidas: false
  property bool mostrarRedes: false
  property bool mostrarBt: false
  // página aberta pela seta (fica a última enquanto a animação de volta acontece)
  property string pagina: "wifi"
  onMostrarRedesChanged: if (mostrarRedes) { pagina = "wifi"; mostrarBt = false }
  onMostrarBtChanged: if (mostrarBt) { pagina = "bt"; mostrarRedes = false }
  // 0 = central, 1 = página do Wi-Fi/Bluetooth; anima a troca (desliza + esmaece, como no Windows 11)
  property real fase: (mostrarRedes || mostrarBt) ? 1 : 0
  Behavior on fase { NumberAnimation { duration: 220; easing.type: Easing.OutCubic } }

  // ── redes Wi-Fi dentro da central (seta no botão do Wi-Fi, como no Windows 11) ──
  readonly property var wifiDev: {
    var ds = Networking.devices ? Networking.devices.values : []
    for (var i = 0; i < ds.length; i++) if (ds[i].type === DeviceType.Wifi) return ds[i]
    return null
  }
  readonly property var redes: {
    if (!wifiDev || !wifiDev.networks) return []
    var v = wifiDev.networks.values.filter(function(n) { return n.name })
    v.sort(function(a, b) { return (b.connected - a.connected) || (b.known - a.known) || (b.signalStrength - a.signalStrength) })
    return v.slice(0, 20)
  }
  Binding { target: root.wifiDev; property: "scannerEnabled"; value: true; when: root.wifiDev !== null && root.mostrarRedes && painel.visible }
  // ── dispositivos Bluetooth dentro da central (seta no botão do Bluetooth) ──
  readonly property var btAd: Bluetooth.defaultAdapter
  readonly property bool btLigado: !!(btAd && btAd.enabled)
  readonly property var btDisps: {
    if (!btAd || !btAd.devices) return []
    // sem nome de verdade (o BlueZ usa o endereço, às vezes com "-"): só aparece se já foi pareado
    var v = btAd.devices.values.filter(function(d) { return d.paired || (d.name && d.name.replace(/-/g, ":").toUpperCase() !== String(d.address).toUpperCase()) })
    v.sort(function(a, b) { return (b.connected - a.connected) || (b.paired - a.paired) || String(a.name).localeCompare(String(b.name)) })
    return v.slice(0, 30)
  }
  Binding { target: root.btAd; property: "discovering"; value: true; when: root.btAd !== null && root.btLigado && root.mostrarBt && painel.visible }
  function glifoBt(d) {
    var i = String(d.icon || "")
    if (i.indexOf("headset") >= 0 || i.indexOf("headphone") >= 0 || i.indexOf("audio") >= 0) return "\u{F0970}"
    if (i.indexOf("mouse") >= 0) return "\u{F037D}"
    if (i.indexOf("keyboard") >= 0) return "\u{F030C}"
    if (i.indexOf("phone") >= 0) return "\u{F011C}"
    if (i.indexOf("speaker") >= 0) return "\u{F071F}"
    if (i.indexOf("gaming") >= 0 || i.indexOf("joystick") >= 0) return "\u{F0297}"
    return "\u{F00AF}"
  }
  function btOcupado(d) { return !!(d.pairing || d.state === BluetoothDeviceState.Connecting || d.state === BluetoothDeviceState.Disconnecting) }
  function btAlternar() {
    var r = root, novo = !r.st.bluetooth
    r.acao(["bluetooth"]); r.st = Object.assign({}, r.st, { bluetooth: novo })
  }
  property string redeAberta: ""      // rede com a linha expandida (senha / desconectar)
  property var menuRede: null         // rede do menu do botão direito (Propriedades / Esquecer)
  property real menuX: 0
  property real menuY: 0
  property string tentando: ""        // rede que mandamos conectar
  property string avisoPara: ""
  property string aviso: ""
  property bool avisoErro: false
  function sinal(n) { var s = n.signalStrength <= 1 ? n.signalStrength * 100 : n.signalStrength
                      return s >= 75 ? "\u{F0928}" : s >= 50 ? "\u{F0925}" : s >= 25 ? "\u{F0922}" : "\u{F091F}" }
  function conectarRede(n, senha) {
    tentando = n.name; avisoPara = ""; aviso = ""; avisoErro = false; redeAberta = ""
    limiteRede.restart()
    if (senha !== undefined) n.connectWithPsk(senha); else n.connect()
  }
  // Cancela a conexão em andamento (a pedida aqui ou uma tentativa automática do sistema).
  // Desconectar o dispositivo também impede o NetworkManager de insistir sozinho na mesma rede.
  function cancelarRede(n) {
    limiteRede.stop(); esperarIp.stop(); tentando = ""
    if (wifiDev) wifiDev.disconnect()
    avisoPara = n.name; aviso = I18n.t("Conexão cancelada."); avisoErro = false
    apagarAvisoRede.restart()
  }
  function falhouRede(nome, texto) {
    if (tentando !== nome) return
    limiteRede.stop(); tentando = ""
    avisoPara = nome; aviso = texto; avisoErro = true
  }
  function textoFalha(reason, protegida) {
    if (protegida && (reason === ConnectionFailReason.NoSecrets || reason === ConnectionFailReason.WifiAuthTimeout))
      return I18n.t("Senha incorreta. Confira (maiúsculas contam) e tente de novo.")
    // WPA3 com senha errada: o roteador recusa e o NetworkManager desiste como "rede perdida"
    if (protegida && (reason === ConnectionFailReason.WifiNetworkLost || reason === ConnectionFailReason.WifiClientFailed))
      return I18n.t("O roteador recusou a senha. Confira (maiúsculas contam) e tente de novo.")
    if (reason === ConnectionFailReason.WifiNetworkLost) return I18n.t("A rede saiu do alcance. Chegue mais perto do roteador e tente de novo.")
    if (reason === ConnectionFailReason.WifiClientDisconnected || reason === ConnectionFailReason.WifiClientFailed)
      return I18n.t("O roteador recusou a conexão. Tente de novo; se continuar, reinicie o roteador.")
    return I18n.t("Não foi possível conectar. Tente de novo.")
  }
  Process {
    id: conferirIp
    property string nome: ""
    command: ["sh", "-c", "ip -4 -o addr show scope global | grep -q inet"]
    onExited: function(code) {
      if (root.avisoPara !== nome) return
      if (code === 0) { root.aviso = I18n.t("Conectado"); root.avisoErro = false; apagarAvisoRede.restart() }
      else { root.aviso = I18n.t("Conectado, mas o roteador não entregou um endereço (IPv4): sem internet. Desconecte e conecte de novo; se repetir, reinicie o roteador."); root.avisoErro = true }
    }
  }
  Timer { id: esperarIp; interval: 12000; onTriggered: conferirIp.running = true }
  Timer { id: apagarAvisoRede; interval: 4000; onTriggered: if (!root.avisoErro) { root.avisoPara = ""; root.aviso = "" } }
  Timer {
    id: limiteRede
    interval: 50000
    onTriggered: {
      var nome = root.tentando
      for (var i = 0; i < root.redes.length; i++) if (root.redes[i].name === nome && !root.redes[i].connected) root.redes[i].disconnect()
      root.falhouRede(nome, I18n.t("A rede não respondeu em 50 segundos. A senha pode estar certa, mas o roteador não liberou a conexão (não entregou endereço). Tente de novo, chegue mais perto ou reinicie o roteador."))
    }
  }
  readonly property var saidasAudio: st.saidas_audio || []
  readonly property var entradasAudio: st.entradas_audio || []
  readonly property var saidaAtual: {
    for (var i = 0; i < saidasAudio.length; i++) {
      if (saidasAudio[i].padrao) return saidasAudio[i]
    }
    return saidasAudio.length > 0 ? saidasAudio[0] : null
  }
  readonly property var entradaAtual: {
    for (var i = 0; i < entradasAudio.length; i++) {
      if (entradasAudio[i].padrao) return entradasAudio[i]
    }
    return entradasAudio.length > 0 ? entradasAudio[0] : null
  }
  function gTipoSaida(tipo) {
    if (tipo === "bluetooth") return "\u{F0970}"
    if (tipo === "headphones") return "\u{F02CB}"
    if (tipo === "hdmi") return "\u{F0A24}"
    return "\u{F04C3}"
  }
  function gTipoEntrada(tipo) {
    if (tipo === "bluetooth") return "\u{F0970}"
    if (tipo === "headset") return "\u{F02CB}"
    return "\u{F036C}"
  }
  readonly property string gSaidaAtual: saidaAtual ? gTipoSaida(saidaAtual.tipo) : "\u{F0142}"

  function trocarSaidaAudio(disp) {
    if (st.saidas_audio) {
      var arr = st.saidas_audio.map(function(s) {
        return Object.assign({}, s, { padrao: s.id === disp.id || (s.nome && s.nome === disp.nome) })
      })
      st = Object.assign({}, st, { saidas_audio: arr })
    }
    acao(["saida-audio", String(disp.id), disp.nome || ""])
  }

  function trocarEntradaAudio(disp) {
    if (st.entradas_audio) {
      var arr = st.entradas_audio.map(function(s) {
        return Object.assign({}, s, { padrao: s.id === disp.id || (s.nome && s.nome === disp.nome) })
      })
      st = Object.assign({}, st, { entradas_audio: arr })
    }
    acao(["entrada-audio", String(disp.id), disp.nome || ""])
  }

  // ── cores do painel (segue o tema; destaque cinza vira o texto, como na Configurações) ──
  function lum(c) { return 0.2126 * c.r + 0.7152 * c.g + 0.0722 * c.b }
  function sat(c) { var mx = Math.max(c.r, c.g, c.b), mn = Math.min(c.r, c.g, c.b); return mx === 0 ? 0 : (mx - mn) / mx }
  readonly property color fundo: Color.popups.background
  readonly property color texto: Color.popups.text
  readonly property bool escuro: lum(fundo) < 0.5
  readonly property color realce: sat(Color.accent) > 0.18 ? Color.accent : texto
  readonly property color sobreRealce: Math.abs(lum(realce) - lum(fundo)) > Math.abs(lum(realce) - lum(texto)) ? fundo : texto
  function alfa(c, a) { return Qt.rgba(c.r, c.g, c.b, a) }

  // ── ícones de estado ─────────────────────────────────────────────────────
  readonly property bool wifiConectando: st.wifi && !st.ssid && (!!st.conectando || tentando !== "")
  readonly property string gWifi: !st.wifi ? "\u{F092D}" : (st.ssid ? "\u{F0928}" : "\u{F092F}")
  // opacidade do ícone do Wi-Fi na barra enquanto conecta
  property real piscaWifi: 1
  SequentialAnimation on piscaWifi {
    running: root.wifiConectando; loops: Animation.Infinite
    onRunningChanged: if (!running) root.piscaWifi = 1
    NumberAnimation { to: 0.25; duration: 550; easing.type: Easing.InOutQuad }
    NumberAnimation { to: 1; duration: 550; easing.type: Easing.InOutQuad }
  }
  readonly property string gVol: st.mudo || st.volume === 0 ? "\u{F075F}" : (st.volume < 34 ? "\u{F057F}" : (st.volume < 67 ? "\u{F0580}" : "\u{F057E}"))
  function gBat(p, c) {
    if (p === null || p === undefined) return "\u{F06A5}"
    var i = Math.max(0, Math.min(10, Math.round(p / 10)))
    if (c) return ["\u{F089F}", "\u{F089C}", "\u{F0086}", "\u{F0087}", "\u{F0088}", "\u{F089D}", "\u{F0089}", "\u{F089E}", "\u{F008A}", "\u{F008B}", "\u{F0085}"][i]
    return ["\u{F008E}", "\u{F007A}", "\u{F007B}", "\u{F007C}", "\u{F007D}", "\u{F007E}", "\u{F007F}", "\u{F0080}", "\u{F0081}", "\u{F0082}", "\u{F0079}"][i]
  }

  implicitWidth: vertical ? barSize : linha.implicitWidth + 16
  implicitHeight: vertical ? coluna.implicitHeight + 10 : barSize

  // ── leitura do estado ────────────────────────────────────────────────────
  Process {
    id: ler
    // direto no binário nativo (o simba-central estado só faria exec dele, depois de abrir um bash)
    command: ["/usr/lib/simba-residente/simba-residente", "central-estado"]
    stdout: StdioCollector {
      onStreamFinished: { try { var v = JSON.parse(text); if (!root.arrastando) root.aplicarLido(v); else root.stPendente = v } catch (e) {} }
    }
  }
  property bool arrastando: false
  property var stPendente: null
  onArrastandoChanged: if (!arrastando && stPendente) { aplicarLido(stPendente); stPendente = null }
  // Leitura que saiu ANTES de uma mudança feita aqui volta com o valor antigo: sem esta trava o
  // controle piscava no volume anterior e só depois ia para o clicado. Enquanto a trava vale,
  // volume/mudo/brilho da leitura são ignorados (o valor local é o que acabou de ser aplicado).
  property double travaVol: 0
  property double travaBri: 0
  function travarVol() { travaVol = Date.now() + 1500 }
  function travarBri() { travaBri = Date.now() + 1500 }
  // Tema: a troca leva um instante; enquanto não confirma, a leitura antiga não desfaz o ícone.
  property double travaTema: 0
  property bool temaPedido: false
  function aplicarLido(v) {
    var agora = Date.now()
    if (agora < travaVol) { v.volume = st.volume; v.mudo = st.mudo }
    if (agora < travaBri) v.brilho = st.brilho
    if (agora < travaTema) { if (v.claro === temaPedido) travaTema = 0; else v.claro = temaPedido }
    st = v
  }
  // "plim" no volume novo, como no Windows 11 (ao soltar o controle / a cada giro da roda)
  Timer { id: somVol; interval: 160; onTriggered: Quickshell.execDetached(["simba-som-volume"]) }
  function atualizar() { if (!ler.running) ler.running = true }
  Timer { interval: painel.visible ? 1500 : 6000; running: true; repeat: true; triggeredOnStart: true; onTriggered: root.atualizar() }
  function acao(args, depois) {
    Quickshell.execDetached([root.ajudante].concat(args))
    reler.restart()
  }
  Timer { id: reler; interval: 450; onTriggered: root.atualizar() }

  // ── chamada no navegador (simba-central chamada) ─────────────────────────
  property var chamada: ({ ativa: false })
  Process {
    id: lerChamada
    command: [root.ajudante, "chamada"]
    stdout: StdioCollector { onStreamFinished: { try { root.chamada = JSON.parse(text) } catch (e) {} } }
  }
  Timer {
    interval: 1500; running: painel.visible; repeat: true; triggeredOnStart: true
    onTriggered: if (!lerChamada.running) lerChamada.running = true
  }
  function alternarMudoChamada() {
    root.chamada = Object.assign({}, root.chamada, { mudo: !root.chamada.mudo })
    Quickshell.execDetached([root.ajudante, "chamada-mudo"])
  }

  // ── mídia (MPRIS) ────────────────────────────────────────────────────────
  // o que está tocando; senão o último com música carregada
  readonly property var player: {
    var ps = Mpris.players.values.filter(function(p) { return p && p.trackTitle })
    var tocando = ps.filter(function(p) { return p.isPlaying })
    return tocando.length ? tocando[0] : (ps.length ? ps[ps.length - 1] : null)
  }

  // ── botão na barra ───────────────────────────────────────────────────────
  Rectangle {
    anchors.fill: parent; anchors.margins: 3; radius: 8
    color: root.fg
    opacity: area.pressed ? 0.16 : (area.containsMouse || painel.visible ? 0.09 : 0)
    Behavior on opacity { NumberAnimation { duration: 100 } }
  }
  Row {
    id: linha
    visible: !root.vertical
    anchors.centerIn: parent
    spacing: 10
    Repeater {
      model: [root.gWifi, root.gVol, root.gBat(root.st.bateria, root.st.carregando)]
      Text {
        required property var modelData
        required property int index
        text: modelData; color: root.fg
        opacity: index === 0 ? root.piscaWifi : 1
        font.family: root.fonte; font.pixelSize: Math.round(root.barSize * 0.5)
        anchors.verticalCenter: parent.verticalCenter
      }
    }
  }
  Column {
    id: coluna
    visible: root.vertical
    anchors.centerIn: parent
    spacing: 6
    Repeater {
      model: [root.gWifi, root.gVol, root.gBat(root.st.bateria, root.st.carregando)]
      Text { required property var modelData; required property int index; text: modelData; color: root.fg; opacity: index === 0 ? root.piscaWifi : 1; font.family: root.fonte; font.pixelSize: Math.round(root.barSize * 0.5) }
    }
  }
  MouseArea {
    id: area
    anchors.fill: parent
    hoverEnabled: true
    cursorShape: Qt.PointingHandCursor
    onClicked: { if (painel.visible) painel.visible = false; else { root.atualizar(); painel.visible = true } }
    onWheel: function(w) {
      var v = Math.max(0, Math.min(100, root.st.volume + (w.angleDelta.y > 0 ? 5 : -5)))
      root.travarVol()
      root.st = Object.assign({}, root.st, { volume: v, mudo: false })
      root.acao(["volume", String(v)])
      somVol.restart()
    }
  }

  // simba-shell central alternar|abrir|fechar  (Super+A, como no Windows 11)
  IpcHandler {
    target: "central"
    function alternar(): void { if (painel.visible) painel.visible = false; else { root.atualizar(); painel.visible = true } }
    function abrir(): void { root.atualizar(); painel.visible = true }
    function fechar(): void { painel.visible = false }
    function wifi(): void { root.atualizar(); painel.visible = true; root.mostrarRedes = true }
    function bluetooth(): void { root.atualizar(); painel.visible = true; root.mostrarBt = true }
  }

  // ── a central ────────────────────────────────────────────────────────────
  PopupWindow {
    id: painel
    visible: false
    color: "transparent"
    implicitWidth: 372
    implicitHeight: caixa.implicitHeight + 8 * 2 + 14 * 2   // margem da moldura (8) + do conteúdo (14), em cima e embaixo
    anchor.item: root
    anchor.rect.x: root.vertical ? (root.bar && root.bar.position === "right" ? -implicitWidth - 6 : root.width + 6) : root.width - implicitWidth + 4
    anchor.rect.y: root.vertical ? root.height - implicitHeight : (root.bar && root.bar.position === "bottom" ? -implicitHeight - 6 : root.height + 6)

    property bool grabPronto: false
    onVisibleChanged: { grabPronto = false; if (!visible) { mostrarSaidas = false; mostrarRedes = false; mostrarBt = false; redeAberta = ""; menuRede = null } if (visible) ativarGrab.restart() }
    Timer { id: ativarGrab; interval: 60; onTriggered: painel.grabPronto = painel.visible }
    HyprlandFocusGrab { active: painel.grabPronto; windows: [painel]; onCleared: painel.visible = false }

    Rectangle {
      id: fundoPainel
      anchors.fill: parent; anchors.margins: 8
      radius: 16
      color: root.fundo
      border.width: 1; border.color: root.alfa(root.texto, root.escuro ? 0.12 : 0.14)
      opacity: painel.visible ? 1 : 0
      transform: Translate { y: painel.visible ? 0 : 8; Behavior on y { NumberAnimation { duration: 180; easing.type: Easing.OutCubic } } }
      Behavior on opacity { NumberAnimation { duration: 140 } }

      Column {
        id: caixa
        visible: root.fase < 1
        opacity: 1 - root.fase
        transform: Translate { x: -28 * root.fase }
        anchors { left: parent.left; right: parent.right; top: parent.top; margins: 14 }
        spacing: 14

        // chamada de vídeo no navegador
        Rectangle {
          visible: root.chamada.ativa === true
          width: parent.width; height: visible ? 60 : 0
          radius: 12
          color: root.alfa(root.texto, root.escuro ? 0.06 : 0.05)
          border.width: 1; border.color: root.alfa(root.texto, 0.08)
          Row {
            // vai até os botões da direita (antes a largura era fixa e o texto passava por baixo deles)
            anchors { left: parent.left; leftMargin: 12; right: botoesChamada.left; rightMargin: 8; verticalCenter: parent.verticalCenter }
            spacing: 10
            Rectangle {
              id: iconeChamada
              width: 36; height: 36; radius: 18; anchors.verticalCenter: parent.verticalCenter
              color: "#c42b1c"
              Text { anchors.centerIn: parent; text: "\u{F0567}"; color: "white"; font.family: root.fonte; font.pixelSize: 18 }
              SequentialAnimation on opacity { running: painel.visible && root.chamada.ativa === true; loops: Animation.Infinite
                NumberAnimation { to: 0.55; duration: 900 } NumberAnimation { to: 1; duration: 900 } }
            }
            Column {
              anchors.verticalCenter: parent.verticalCenter
              width: parent.width - iconeChamada.width - parent.spacing
              Text { width: parent.width; text: I18n.t("Chamada em andamento"); color: root.texto; font.pixelSize: 12; font.weight: Font.DemiBold; elide: Text.ElideRight }
              Text {
                width: parent.width; elide: Text.ElideRight; color: root.texto; opacity: 0.72; font.pixelSize: 10
                text: (root.chamada.plataforma || I18n.t("No navegador")) + (root.chamada.mudo ? I18n.t(" · mudo") : I18n.t(" · microfone ligado"))
              }
            }
          }
          Row {
            id: botoesChamada
            anchors { right: parent.right; rightMargin: 10; verticalCenter: parent.verticalCenter }
            spacing: 6
            Rectangle {
              width: 36; height: 36; radius: 18
              color: root.chamada.mudo ? "#c42b1c" : (mMic.containsMouse ? root.alfa(root.texto, 0.14) : root.alfa(root.texto, 0.08))
              Text { anchors.centerIn: parent; text: root.chamada.mudo ? "\u{F036D}" : "\u{F036C}"; color: root.chamada.mudo ? "white" : root.texto; font.family: root.fonte; font.pixelSize: 17 }
              // sem fluxo do microfone (desligado na própria chamada) não há o que ligar daqui: abre a chamada
              MouseArea { id: mMic; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor
                onClicked: { if (root.chamada.controle) root.alternarMudoChamada(); else { painel.visible = false; Quickshell.execDetached([root.ajudante, "chamada-abrir"]) } } }
            }
            Rectangle {
              visible: !!root.chamada.janela
              width: 36; height: 36; radius: 18
              color: mIr.containsMouse ? root.alfa(root.texto, 0.14) : root.alfa(root.texto, 0.08)
              Text { anchors.centerIn: parent; text: "\u{F03CC}"; color: root.texto; font.family: root.fonte; font.pixelSize: 16 }
              MouseArea { id: mIr; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor
                onClicked: { painel.visible = false; Quickshell.execDetached([root.ajudante, "chamada-abrir"]) } }
            }
          }
        }

        // tocando agora (MPRIS)
        Rectangle {
          id: midia
          readonly property var p: root.player
          visible: p !== null
          width: parent.width; height: visible ? 76 : 0
          radius: 12
          color: root.alfa(root.texto, root.escuro ? 0.06 : 0.05)
          border.width: 1; border.color: root.alfa(root.texto, 0.08)
          clip: true
          Rectangle {
            id: capa
            anchors { left: parent.left; leftMargin: 10; verticalCenter: parent.verticalCenter }
            width: 56; height: 56; radius: 8
            color: root.alfa(root.texto, 0.10)
            clip: true
            Text { anchors.centerIn: parent; visible: arte.status !== Image.Ready; text: "\u{F075A}"; color: root.texto; opacity: 0.6; font.family: root.fonte; font.pixelSize: 24 }
            Image {
              id: arte
              anchors.fill: parent
              source: midia.p && midia.p.trackArtUrl ? midia.p.trackArtUrl : ""
              fillMode: Image.PreserveAspectCrop
              asynchronous: true; smooth: true
              sourceSize: Qt.size(112, 112)
            }
          }
          Column {
            anchors { left: capa.right; leftMargin: 10; right: controles.left; rightMargin: 6; verticalCenter: parent.verticalCenter }
            spacing: 2
            Text { width: parent.width; text: midia.p ? midia.p.trackTitle : ""; color: root.texto; font.pixelSize: 12; font.weight: Font.DemiBold; elide: Text.ElideRight }
            Text {
              width: parent.width; elide: Text.ElideRight; color: root.texto; opacity: 0.72; font.pixelSize: 10
              text: midia.p ? (midia.p.trackArtist || midia.p.trackAlbum || "") : ""
              visible: text !== ""
            }
            Text { width: parent.width; text: midia.p ? midia.p.identity : ""; color: root.texto; opacity: 0.5; font.pixelSize: 9; elide: Text.ElideRight }
          }
          Row {
            id: controles
            anchors { right: parent.right; rightMargin: 8; verticalCenter: parent.verticalCenter }
            spacing: 2
            Repeater {
              model: [
                { g: "\u{F04AE}", pode: midia.p && midia.p.canGoPrevious, fazer: function() { midia.p.previous() } },
                { g: midia.p && midia.p.isPlaying ? "\u{F03E4}" : "\u{F040A}", pode: midia.p && midia.p.canTogglePlaying, fazer: function() { midia.p.togglePlaying() }, grande: true },
                { g: "\u{F04AD}", pode: midia.p && midia.p.canGoNext, fazer: function() { midia.p.next() } }
              ]
              delegate: Rectangle {
                required property var modelData
                width: modelData.grande ? 36 : 30; height: width; radius: width / 2
                anchors.verticalCenter: parent.verticalCenter
                opacity: modelData.pode ? 1 : 0.35
                color: modelData.grande ? root.realce : (mc.containsMouse && modelData.pode ? root.alfa(root.texto, 0.12) : "transparent")
                Text { anchors.centerIn: parent; text: parent.modelData.g; color: parent.modelData.grande ? root.sobreRealce : root.texto; font.family: root.fonte; font.pixelSize: parent.modelData.grande ? 18 : 16 }
                MouseArea { id: mc; anchors.fill: parent; hoverEnabled: true; enabled: !!parent.modelData.pode; cursorShape: Qt.PointingHandCursor; onClicked: parent.modelData.fazer() }
              }
            }
          }
        }

        // botões rápidos (3 × 2)
        Grid {
          id: grade
          columns: 3; spacing: 10
          width: parent.width
          Repeater {
            model: [
              { id: "wifi", g: root.gWifi, t: I18n.t("Wi-Fi"), s: !root.st.wifi ? I18n.t("Desligado") : (root.st.ssid || (root.wifiConectando ? I18n.t("Conectando…") : I18n.t("Sem conexão"))), on: root.st.wifi, cfg: "rede" },
              { id: "bluetooth", g: "\u{F00AF}", t: I18n.t("Bluetooth"), s: root.st.bluetooth ? I18n.t("Ligado") : I18n.t("Desligado"), on: root.st.bluetooth, cfg: "bluetooth" },
              { id: "naoperturbe", g: "\u{F009B}", t: I18n.t("Não perturbe"), s: root.st.naoperturbe ? I18n.t("Ligado") : I18n.t("Desligado"), on: root.st.naoperturbe, cfg: "notificacoes" },
              { id: "escuro", g: root.st.claro ? "\u{F0599}" : "\u{F0594}", t: root.st.claro ? I18n.t("Modo claro") : I18n.t("Modo escuro"), s: I18n.t("Tema do sistema"), on: !root.st.claro, cfg: "personalizacao" },
              { id: "luznoturna", g: "\u{F06E8}", t: I18n.t("Luz noturna"), s: root.st.luznoturna ? I18n.t("Ligada") : I18n.t("Desligada"), on: root.st.luznoturna, cfg: "tela" },
              { id: "economia", g: "\u{F032A}", t: I18n.t("Economia"), s: root.st.economia ? I18n.t("Ligada") : I18n.t("Desempenho"), on: root.st.economia, cfg: "energia" }
            ]
            delegate: Rectangle {
              id: bloco
              required property var modelData
              width: (grade.width - grade.spacing * 2) / 3
              height: 76
              radius: 12
              color: modelData.on ? root.realce : (m.containsMouse ? root.alfa(root.texto, 0.10) : root.alfa(root.texto, root.escuro ? 0.06 : 0.05))
              border.width: modelData.on ? 0 : 1
              border.color: root.alfa(root.texto, 0.08)
              scale: m.pressed ? 0.96 : 1
              Behavior on color { ColorAnimation { duration: 140 } }
              Behavior on scale { NumberAnimation { duration: 90 } }
              readonly property color cor: modelData.on ? root.sobreRealce : root.texto
              readonly property bool temSeta: modelData.id === "wifi" || modelData.id === "bluetooth"
              readonly property bool setaAberta: modelData.id === "wifi" ? root.mostrarRedes : root.mostrarBt
              Column {
                anchors { left: parent.left; right: parent.right; verticalCenter: parent.verticalCenter; leftMargin: 10; rightMargin: bloco.temSeta ? 30 : 8 }
                spacing: 2
                Text { text: bloco.modelData.g; color: bloco.cor; font.family: root.fonte; font.pixelSize: 19 }
                Text { width: parent.width; text: bloco.modelData.t; color: bloco.cor; font.pixelSize: 12; font.weight: Font.DemiBold; elide: Text.ElideRight }
                Text { width: parent.width; text: bloco.modelData.s; color: bloco.cor; opacity: 0.72; font.pixelSize: 10; elide: Text.ElideRight }
              }
              MouseArea {
                id: m
                anchors.fill: parent
                hoverEnabled: true
                acceptedButtons: Qt.LeftButton | Qt.RightButton
                cursorShape: Qt.PointingHandCursor
                onClicked: function(e) {
                  if (e.button === Qt.RightButton) {   // botão direito: as configurações daquilo
                    painel.visible = false
                    Quickshell.execDetached(["/usr/bin/configuracoes", bloco.modelData.cfg])
                    return
                  }
                  // a ação vai primeiro: trocar root.st recria este botão (o modelo
                  // depende dele) e, depois disso, "root" já não existe neste handler
                  var r = root, k = bloco.modelData.id, o = {}
                  if (k === "escuro") { r.temaPedido = !r.st.claro; r.travaTema = Date.now() + 8000 }
                  r.acao([k])
                  o[k === "escuro" ? "claro" : k] = k === "escuro" ? !r.st.claro : !r.st[k]
                  r.st = Object.assign({}, r.st, o)   // responde na hora; o estado real vem logo depois
                }
              }
              // seta: abre a lista de redes / dispositivos aqui mesmo (Wi-Fi e Bluetooth)
              Rectangle {
                visible: bloco.temSeta
                anchors { right: parent.right; top: parent.top; bottom: parent.bottom; margins: 4 }
                width: 24; radius: 9
                color: ms2.containsMouse ? root.alfa(bloco.cor, 0.16) : "transparent"
                Rectangle {
                  anchors.left: parent.left
                  anchors.verticalCenter: parent.verticalCenter
                  width: 1
                  height: parent.height - 16
                  color: root.alfa(bloco.cor, 0.22)
                }
                Text {
                  anchors.centerIn: parent
                  text: bloco.setaAberta ? "\u{F0140}" : "\u{F0142}"
                  color: bloco.cor; font.family: root.fonte; font.pixelSize: 15
                }
                MouseArea {
                  id: ms2
                  anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor
                  onClicked: {
                    if (bloco.modelData.id === "wifi") root.mostrarRedes = !root.mostrarRedes
                    else root.mostrarBt = !root.mostrarBt
                    if (root.mostrarRedes || root.mostrarBt) root.mostrarSaidas = false
                    root.redeAberta = ""
                  }
                }
              }
            }
          }
        }

        // controles deslizantes
        component Deslizante: Item {
          id: d
          property string glifo: ""
          property int valor: 0
          property int minimo: 0
          property bool temAcaoDireita: false
          property string glifoDireita: ""
          property bool ativaDireita: false
          signal mudou(int v)
          signal soltou()
          signal clicouGlifo()
          signal clicouDireita()
          width: parent.width; height: 34
          Text {
            id: ig
            anchors { left: parent.left; verticalCenter: parent.verticalCenter }
            width: 26
            text: d.glifo; color: root.texto; font.family: root.fonte; font.pixelSize: 17
            MouseArea { anchors.fill: parent; anchors.margins: -6; cursorShape: Qt.PointingHandCursor; onClicked: d.clicouGlifo() }
          }
          Item {
            id: trilho
            anchors { left: ig.right; leftMargin: 8; right: num.left; rightMargin: 10; verticalCenter: parent.verticalCenter }
            height: 22
            readonly property real k: Math.max(0, Math.min(1, d.valor / 100))
            Rectangle { anchors.verticalCenter: parent.verticalCenter; width: parent.width; height: 6; radius: 3; color: root.alfa(root.texto, 0.14) }
            Rectangle { anchors.verticalCenter: parent.verticalCenter; width: Math.max(6, parent.width * trilho.k); height: 6; radius: 3; color: root.realce }
            Rectangle {
              x: (parent.width - width) * trilho.k; anchors.verticalCenter: parent.verticalCenter
              width: 18; height: 18; radius: 9
              color: root.escuro ? "white" : root.fundo
              border.width: root.escuro ? 0 : 1; border.color: root.alfa(root.texto, 0.25)
              scale: arr.pressed ? 1.15 : 1
              Behavior on scale { NumberAnimation { duration: 90 } }
            }
            MouseArea {
              id: arr
              anchors.fill: parent; anchors.margins: -6
              cursorShape: Qt.PointingHandCursor
              preventStealing: true
              function valorEm(x) { return Math.round(Math.max(d.minimo, Math.min(100, (x - 6) / (trilho.width) * 100))) }
              onPressed: function(e) { root.arrastando = true; d.mudou(valorEm(e.x)) }
              onPositionChanged: function(e) { if (pressed) d.mudou(valorEm(e.x)) }
              onReleased: { root.arrastando = false; d.soltou() }
              onWheel: function(w) { d.mudou(Math.max(d.minimo, Math.min(100, d.valor + (w.angleDelta.y > 0 ? 5 : -5)))); d.soltou() }
            }
          }
          Text {
            id: num
            anchors { right: d.temAcaoDireita ? btnExtra.left : parent.right; rightMargin: d.temAcaoDireita ? 6 : 0; verticalCenter: parent.verticalCenter }
            width: 30; horizontalAlignment: Text.AlignRight
            text: d.valor; color: root.texto; opacity: 0.7; font.pixelSize: 12
          }
          Rectangle {
            id: btnExtra
            visible: d.temAcaoDireita
            anchors { right: parent.right; verticalCenter: parent.verticalCenter }
            width: 28; height: 28; radius: 14
            color: d.ativaDireita ? root.realce : (me.containsMouse ? root.alfa(root.texto, 0.14) : root.alfa(root.texto, 0.07))
            scale: me.pressed ? 0.92 : 1
            Behavior on scale { NumberAnimation { duration: 80 } }
            Behavior on color { ColorAnimation { duration: 100 } }
            Text {
              anchors.centerIn: parent
              text: d.glifoDireita
              color: d.ativaDireita ? root.sobreRealce : root.texto
              font.family: root.fonte
              font.pixelSize: 15
            }
            MouseArea {
              id: me
              anchors.fill: parent
              hoverEnabled: true
              cursorShape: Qt.PointingHandCursor
              onClicked: d.clicouDireita()
            }
          }
        }
        // aplica no máximo a cada 60 ms enquanto arrasta
        Timer { id: aplicaVol; interval: 60; onTriggered: root.acao(["volume", String(root.st.volume)]) }
        Timer { id: aplicaBri; interval: 60; onTriggered: root.acao(["brilho", String(root.st.brilho)]) }

        Deslizante {
          glifo: root.gVol
          valor: root.st.mudo ? 0 : root.st.volume
          temAcaoDireita: true
          glifoDireita: root.mostrarSaidas ? "\u{F0140}" : root.gSaidaAtual
          ativaDireita: root.mostrarSaidas
          onMudou: function(v) { root.travarVol(); root.st = Object.assign({}, root.st, { volume: v, mudo: false }); if (!aplicaVol.running) aplicaVol.start() }
          onSoltou: somVol.restart()
          onClicouGlifo: { root.travarVol(); root.acao(["mudo"]); root.st = Object.assign({}, root.st, { mudo: !root.st.mudo }) }
          onClicouDireita: { root.mostrarSaidas = !root.mostrarSaidas; if (root.mostrarSaidas) { root.mostrarRedes = false; root.mostrarBt = false } }
        }

        // seletor de saída e entrada de áudio (fone, microfone, bluetooth, alto-falante)
        Rectangle {
          id: painelSaidas
          visible: root.mostrarSaidas && (root.saidasAudio.length > 0 || root.entradasAudio.length > 0)
          width: parent.width
          height: visible ? colSaidas.implicitHeight + 16 : 0
          radius: 12
          color: root.alfa(root.texto, root.escuro ? 0.08 : 0.05)
          border.width: 1; border.color: root.alfa(root.texto, 0.10)
          clip: true

          Column {
            id: colSaidas
            anchors { left: parent.left; right: parent.right; top: parent.top; margins: 8 }
            spacing: 4

            Row {
              width: parent.width
              spacing: 6
              Text {
                text: I18n.t("Saída de som")
                color: root.texto; opacity: 0.65; font.pixelSize: 11; font.weight: Font.DemiBold
              }
            }

            Repeater {
              model: root.saidasAudio
              delegate: Rectangle {
                id: itemSaida
                required property var modelData
                width: colSaidas.width; height: 36; radius: 8
                color: itemSaida.modelData.padrao ? root.alfa(root.realce, 0.20) : (ms.containsMouse ? root.alfa(root.texto, 0.08) : "transparent")
                border.width: itemSaida.modelData.padrao ? 1 : 0
                border.color: root.realce

                Row {
                  anchors { left: parent.left; leftMargin: 10; right: parent.right; rightMargin: 10; verticalCenter: parent.verticalCenter }
                  spacing: 10

                  Text {
                    anchors.verticalCenter: parent.verticalCenter
                    text: root.gTipoSaida(itemSaida.modelData.tipo)
                    color: itemSaida.modelData.padrao ? root.realce : root.texto
                    font.family: root.fonte; font.pixelSize: 16
                  }

                  Text {
                    anchors.verticalCenter: parent.verticalCenter
                    width: parent.width - 60
                    text: itemSaida.modelData.descricao || itemSaida.modelData.nome
                    color: root.texto
                    font.pixelSize: 12
                    font.weight: itemSaida.modelData.padrao ? Font.DemiBold : Font.Normal
                    elide: Text.ElideRight
                  }

                  Text {
                    anchors.verticalCenter: parent.verticalCenter
                    visible: itemSaida.modelData.padrao
                    text: "\u{F012C}"
                    color: root.realce
                    font.family: root.fonte; font.pixelSize: 14
                  }
                }

                MouseArea {
                  id: ms
                  anchors.fill: parent
                  hoverEnabled: true
                  cursorShape: Qt.PointingHandCursor
                  onClicked: {
                    root.trocarSaidaAudio(itemSaida.modelData)
                  }
                }
              }
            }

            // divisor para entrada de som
            Rectangle {
              visible: root.entradasAudio.length > 0
              width: colSaidas.width; height: 1
              color: root.alfa(root.texto, 0.08)
            }

            Row {
              visible: root.entradasAudio.length > 0
              width: parent.width
              spacing: 6
              Text {
                text: I18n.t("Entrada de som (Microfone)")
                color: root.texto; opacity: 0.65; font.pixelSize: 11; font.weight: Font.DemiBold
              }
            }

            Repeater {
              model: root.entradasAudio
              delegate: Rectangle {
                id: itemEntrada
                required property var modelData
                width: colSaidas.width; height: 36; radius: 8
                color: itemEntrada.modelData.padrao ? root.alfa(root.realce, 0.20) : (meMic.containsMouse ? root.alfa(root.texto, 0.08) : "transparent")
                border.width: itemEntrada.modelData.padrao ? 1 : 0
                border.color: root.realce

                Row {
                  anchors { left: parent.left; leftMargin: 10; right: parent.right; rightMargin: 10; verticalCenter: parent.verticalCenter }
                  spacing: 10

                  Text {
                    anchors.verticalCenter: parent.verticalCenter
                    text: root.gTipoEntrada(itemEntrada.modelData.tipo)
                    color: itemEntrada.modelData.padrao ? root.realce : root.texto
                    font.family: root.fonte; font.pixelSize: 16
                  }

                  Text {
                    anchors.verticalCenter: parent.verticalCenter
                    width: parent.width - 60
                    text: itemEntrada.modelData.descricao || itemEntrada.modelData.nome
                    color: root.texto
                    font.pixelSize: 12
                    font.weight: itemEntrada.modelData.padrao ? Font.DemiBold : Font.Normal
                    elide: Text.ElideRight
                  }

                  Text {
                    anchors.verticalCenter: parent.verticalCenter
                    visible: itemEntrada.modelData.padrao
                    text: "\u{F012C}"
                    color: root.realce
                    font.family: root.fonte; font.pixelSize: 14
                  }
                }

                MouseArea {
                  id: meMic
                  anchors.fill: parent
                  hoverEnabled: true
                  cursorShape: Qt.PointingHandCursor
                  onClicked: {
                    root.trocarEntradaAudio(itemEntrada.modelData)
                  }
                }
              }
            }

            Rectangle {
              width: colSaidas.width; height: 26; radius: 6
              color: mCfgSom.containsMouse ? root.alfa(root.texto, 0.08) : "transparent"
              Row {
                anchors.centerIn: parent; spacing: 6
                Text { text: "\u{F0493}"; color: root.texto; opacity: 0.6; font.family: root.fonte; font.pixelSize: 12; anchors.verticalCenter: parent.verticalCenter }
                Text { text: I18n.t("Mais configurações de som"); color: root.texto; opacity: 0.7; font.pixelSize: 11; anchors.verticalCenter: parent.verticalCenter }
              }
              MouseArea {
                id: mCfgSom; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor
                onClicked: { painel.visible = false; Quickshell.execDetached(["/usr/bin/configuracoes", "som"]) }
              }
            }
          }
        }
        Deslizante {
          glifo: "\u{F00E0}"
          minimo: 1
          valor: root.st.brilho
          onMudou: function(v) { root.travarBri(); root.st = Object.assign({}, root.st, { brilho: v }); if (!aplicaBri.running) aplicaBri.start() }
        }

        // rodapé: bateria e atalhos
        Rectangle { width: parent.width; height: 1; color: root.alfa(root.texto, 0.10) }
        Item {
          width: parent.width; height: 30
          Row {
            anchors { left: parent.left; verticalCenter: parent.verticalCenter }
            spacing: 8
            Text { text: root.gBat(root.st.bateria, root.st.carregando); color: root.texto; font.family: root.fonte; font.pixelSize: 16; anchors.verticalCenter: parent.verticalCenter }
            Text {
              anchors.verticalCenter: parent.verticalCenter
              text: root.st.bateria === null || root.st.bateria === undefined ? I18n.t("Na tomada") : root.st.bateria + "%" + (root.st.carregando ? I18n.t(" · carregando") : "")
              color: root.texto; font.pixelSize: 12
            }
          }
          Row {
            anchors { right: parent.right; verticalCenter: parent.verticalCenter }
            spacing: 4
            Repeater {
              model: [{ g: "\u{F0493}", dica: I18n.t("Configurações"), cmd: ["/usr/bin/configuracoes"] },
                      { g: "\u{F0425}", dica: I18n.t("Energia"), cmd: ["simba-shell", "shell", "toggle", "simba.menu", '{"menu":"system"}'] }]
              delegate: Rectangle {
                required property var modelData
                width: 30; height: 30; radius: 15
                color: mb.containsMouse ? root.alfa(root.texto, 0.10) : "transparent"
                Text { anchors.centerIn: parent; text: parent.modelData.g; color: root.texto; font.family: root.fonte; font.pixelSize: 16 }
                MouseArea { id: mb; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; onClicked: { painel.visible = false; Quickshell.execDetached(parent.modelData.cmd) } }
              }
            }
          }
        }
      }

      // menu do botão direito numa rede salva (fecha ao clicar fora dele)
      MouseArea {
        anchors.fill: parent; z: 19
        visible: root.menuRede !== null
        acceptedButtons: Qt.LeftButton | Qt.RightButton
        onClicked: root.menuRede = null
      }
      Rectangle {
        id: menuRedeCaixa
        visible: root.menuRede !== null
        z: 20
        x: root.menuX; y: Math.min(root.menuY, fundoPainel.height - height - 8)
        width: 190; height: colMenu.implicitHeight + 10
        radius: 10
        color: root.fundo
        border.width: 1; border.color: root.alfa(root.texto, 0.18)
        Column {
          id: colMenu
          anchors { left: parent.left; right: parent.right; top: parent.top; margins: 5 }
          Repeater {
            model: {
              var n = root.menuRede; if (!n) return []
              var l = []
              if (n.connected) l.push({ id: "desconectar", g: "\u{F092E}", t: I18n.t("Desconectar") })
              l.push({ id: "props", g: "\u{F02FD}", t: I18n.t("Propriedades") })
              l.push({ id: "esquecer", g: "\u{F09E7}", t: I18n.t("Esquecer") })
              return l
            }
            delegate: Rectangle {
              required property var modelData
              width: colMenu.width; height: 32; radius: 7
              color: mi.containsMouse ? root.alfa(root.texto, 0.10) : "transparent"
              Row {
                anchors { left: parent.left; leftMargin: 10; verticalCenter: parent.verticalCenter }
                spacing: 10
                Text { text: modelData.g; color: root.texto; font.family: root.fonte; font.pixelSize: 15; anchors.verticalCenter: parent.verticalCenter }
                Text { text: modelData.t; color: root.texto; font.pixelSize: 12; anchors.verticalCenter: parent.verticalCenter }
              }
              MouseArea {
                id: mi
                anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor
                onClicked: {
                  var n = root.menuRede, nome = n ? n.name : ""
                  root.menuRede = null
                  if (!n) return
                  if (modelData.id === "desconectar") n.disconnect()
                  else if (modelData.id === "esquecer") { n.forget(); if (root.avisoPara === nome) { root.avisoPara = ""; root.aviso = "" } }
                  else { painel.visible = false; Quickshell.execDetached(["/usr/bin/configuracoes", "rede", "props:" + nome]) }
                }
              }
            }
          }
        }
      }

      // ── página do Wi-Fi (seta do botão do Wi-Fi), como no Windows 11: ocupa a central toda ──
      Column {
        id: paginaRedes
        visible: root.fase > 0 && root.pagina === "wifi"
        opacity: root.fase
        transform: Translate { x: 28 * (1 - root.fase) }
        anchors { left: parent.left; right: parent.right; top: parent.top; margins: 14 }
        height: caixa.implicitHeight      // mesma altura da central: a lista rola por dentro
        spacing: 10
        Item {
          id: topoRedes
          width: parent.width; height: 36
          Rectangle {
            id: voltarRedes
            anchors.verticalCenter: parent.verticalCenter
            width: 32; height: 32; radius: 16
            color: mVoltar.containsMouse ? root.alfa(root.texto, 0.10) : "transparent"
            Text { anchors.centerIn: parent; text: "\u{F0141}"; color: root.texto; font.family: root.fonte; font.pixelSize: 20 }
            MouseArea { id: mVoltar; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor
                        onClicked: { root.mostrarRedes = false; root.redeAberta = "" } }
          }
          Text {
            anchors { left: voltarRedes.right; leftMargin: 8; verticalCenter: parent.verticalCenter }
            text: I18n.t("Wi-Fi"); color: root.texto; font.pixelSize: 15; font.weight: Font.DemiBold
          }
          Rectangle {
            id: chaveWifi
            anchors { right: parent.right; rightMargin: 4; verticalCenter: parent.verticalCenter }
            width: 42; height: 22; radius: 11
            color: root.st.wifi ? root.realce : root.alfa(root.texto, 0.18)
            Behavior on color { ColorAnimation { duration: 140 } }
            Rectangle {
              anchors.verticalCenter: parent.verticalCenter
              x: root.st.wifi ? parent.width - width - 3 : 3
              width: 16; height: 16; radius: 8
              color: root.st.wifi ? root.sobreRealce : root.texto
              Behavior on x { NumberAnimation { duration: 140 } }
            }
            MouseArea {
              anchors.fill: parent; cursorShape: Qt.PointingHandCursor
              onClicked: { var r = root; r.acao(["wifi"]); r.st = Object.assign({}, r.st, { wifi: !r.st.wifi }) }
            }
          }
        }
        Rectangle { width: parent.width; height: 1; color: root.alfa(root.texto, 0.10) }
        Text {
          id: avisoRedes
          visible: !root.st.wifi || root.redes.length === 0
          height: visible ? implicitHeight : 0
          width: parent.width; wrapMode: Text.WordWrap
          text: !root.st.wifi ? I18n.t("O Wi-Fi está desligado.") : I18n.t("Procurando redes…")
          color: root.texto; opacity: 0.7; font.pixelSize: 12; topPadding: 8; bottomPadding: 8; leftPadding: 4
        }
            Flickable {
              visible: root.st.wifi && root.redes.length > 0
              width: parent.width
              height: Math.max(80, paginaRedes.height - topoRedes.height - avisoRedes.height - 26 - 6 * paginaRedes.spacing)
              contentHeight: listaRedes.implicitHeight
              clip: true; boundsBehavior: Flickable.StopAtBounds
              Column {
                id: listaRedes
                width: parent.width
                spacing: 2
                Repeater {
                  model: root.redes
                  delegate: Rectangle {
                    id: linhaRede
                    required property var modelData
                    readonly property bool protegida: modelData.security !== WifiSecurityType.Open
                    readonly property bool aberta: root.redeAberta === modelData.name
                    readonly property bool comAviso: root.avisoPara === modelData.name && root.aviso !== ""
                    readonly property bool conectando: !modelData.connected &&
                      (root.tentando === modelData.name || modelData.state === ConnectionState.Connecting)
                    width: listaRedes.width
                    height: 40 + (aberta ? 42 : 0) + (comAviso ? avisoRede.implicitHeight + 6 : 0)
                    radius: 8
                    color: modelData.connected ? root.alfa(root.realce, 0.18) : (mr.containsMouse ? root.alfa(root.texto, 0.08) : "transparent")
                    Connections {
                      target: linhaRede.modelData
                      function onConnectionFailed(reason) {
                        var nossa = root.tentando === linhaRede.modelData.name
                        root.falhouRede(linhaRede.modelData.name, root.textoFalha(reason, linhaRede.protegida))
                        if (nossa && linhaRede.protegida && reason !== ConnectionFailReason.WifiClientDisconnected) {
                          if (root.wifiDev) root.wifiDev.disconnect()   // para de insistir na senha errada
                          root.redeAberta = linhaRede.modelData.name; focoSenha.restart()
                        }
                      }
                      function onConnectedChanged() {
                        if (linhaRede.modelData.connected && root.tentando === linhaRede.modelData.name) {
                          limiteRede.stop(); root.tentando = ""; root.aviso = I18n.t("Conectado · conferindo a internet…")
                          conferirIp.nome = linhaRede.modelData.name; esperarIp.restart()
                        }
                      }
                    }
                    Item {
                      id: topoRede
                      width: parent.width; height: 40
                      Row {
                        anchors { left: parent.left; leftMargin: 10; right: parent.right; rightMargin: 10; verticalCenter: parent.verticalCenter }
                        spacing: 10
                        Text { anchors.verticalCenter: parent.verticalCenter; text: root.sinal(linhaRede.modelData); color: linhaRede.modelData.connected ? root.realce : root.texto; font.family: root.fonte; font.pixelSize: 16 }
                        Column {
                          anchors.verticalCenter: parent.verticalCenter
                          width: parent.width - (linhaRede.conectando ? 130 : 60)
                          Text { width: parent.width; text: linhaRede.modelData.name; color: root.texto; font.pixelSize: 12; font.weight: linhaRede.modelData.connected ? Font.DemiBold : Font.Normal; elide: Text.ElideRight }
                          Text {
                            width: parent.width; color: root.texto; opacity: 0.6; font.pixelSize: 10; elide: Text.ElideRight
                            text: linhaRede.conectando ? I18n.t("Conectando…")
                                  : linhaRede.modelData.connected ? I18n.t("Conectada") : (linhaRede.modelData.known ? I18n.t("Salva") : (linhaRede.protegida ? I18n.t("Protegida") : I18n.t("Aberta")))
                          }
                        }
                        Text { anchors.verticalCenter: parent.verticalCenter; visible: linhaRede.protegida && !linhaRede.conectando; text: "\u{F033E}"; color: root.texto; opacity: 0.5; font.family: root.fonte; font.pixelSize: 12 }
                      }
                      MouseArea {
                        id: mr
                        anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor
                        enabled: root.tentando === ""
                        acceptedButtons: Qt.LeftButton | Qt.RightButton
                        onClicked: function(e) {
                          var n = linhaRede.modelData
                          if (e.button === Qt.RightButton) {     // menu: Propriedades / Esquecer (redes salvas)
                            if (!n.known && !n.connected) return
                            var pt = mr.mapToItem(fundoPainel, e.x, e.y)
                            root.menuX = Math.min(pt.x, fundoPainel.width - 196); root.menuY = pt.y
                            root.menuRede = n
                            return
                          }
                          root.menuRede = null
                          if (n.connected || (!n.known && linhaRede.protegida)) {
                            root.redeAberta = linhaRede.aberta ? "" : n.name
                            if (root.redeAberta && !n.connected) focoSenha.restart()
                          } else root.conectarRede(n)
                        }
                      }
                      Rectangle {
                        id: btnCancelar
                        visible: linhaRede.conectando
                        anchors { right: parent.right; rightMargin: 8; verticalCenter: parent.verticalCenter }
                        width: textoCancelar.implicitWidth + 20; height: 26; radius: 7
                        color: maCancelar.containsMouse ? root.alfa(root.texto, 0.18) : root.alfa(root.texto, 0.10)
                        Text {
                          id: textoCancelar
                          anchors.centerIn: parent
                          text: I18n.t("Cancelar"); color: root.texto
                          font.pixelSize: 11; font.weight: Font.DemiBold
                        }
                        MouseArea {
                          id: maCancelar
                          anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor
                          onClicked: root.cancelarRede(linhaRede.modelData)
                        }
                      }
                    }
                    // expandida: senha (rede nova protegida) ou Desconectar (conectada)
                    Item {
                      visible: linhaRede.aberta
                      x: 10; y: 40; width: parent.width - 20; height: 36
                      Rectangle {
                        visible: !linhaRede.modelData.connected
                        anchors { left: parent.left; right: btnRede.left; rightMargin: 8; verticalCenter: parent.verticalCenter }
                        height: 32; radius: 8
                        color: root.alfa(root.texto, 0.06)
                        border.width: 1; border.color: senhaRede.activeFocus ? root.realce : root.alfa(root.texto, 0.16)
                        TextInput {
                          id: senhaRede
                          anchors { fill: parent; leftMargin: 10; rightMargin: 10 }
                          verticalAlignment: TextInput.AlignVCenter
                          echoMode: TextInput.Password
                          color: root.texto; font.pixelSize: 12; clip: true
                          onAccepted: btnRede.acionar()
                          Text {
                            anchors.verticalCenter: parent.verticalCenter
                            visible: senhaRede.text === ""; text: I18n.t("Senha da rede")
                            color: root.texto; opacity: 0.4; font.pixelSize: 12
                          }
                        }
                        Timer { id: focoSenha; interval: 60; onTriggered: senhaRede.forceActiveFocus() }
                      }
                      Rectangle {
                        id: btnRede
                        anchors { right: parent.right; verticalCenter: parent.verticalCenter }
                        width: textoBtnRede.implicitWidth + 24; height: 32; radius: 8
                        color: linhaRede.modelData.connected ? root.alfa(root.texto, 0.12) : root.realce
                        function acionar() {
                          var n = linhaRede.modelData
                          if (n.connected) { n.disconnect(); root.redeAberta = ""; return }
                          if (senhaRede.text.length < 8) { root.avisoPara = n.name; root.aviso = I18n.t("A senha do Wi-Fi tem pelo menos 8 caracteres."); root.avisoErro = true; return }
                          var senha = senhaRede.text; senhaRede.text = ""
                          root.conectarRede(n, senha)
                        }
                        Text {
                          id: textoBtnRede
                          anchors.centerIn: parent
                          text: linhaRede.modelData.connected ? I18n.t("Desconectar") : I18n.t("Conectar")
                          color: linhaRede.modelData.connected ? root.texto : root.sobreRealce
                          font.pixelSize: 12; font.weight: Font.DemiBold
                        }
                        MouseArea { anchors.fill: parent; cursorShape: Qt.PointingHandCursor; onClicked: btnRede.acionar() }
                      }
                    }
                    Text {
                      id: avisoRede
                      visible: linhaRede.comAviso
                      x: 36; y: 40 + (linhaRede.aberta ? 42 : 0); width: parent.width - 46
                      text: root.aviso; wrapMode: Text.WordWrap
                      color: root.avisoErro ? "#e5484d" : root.texto; opacity: root.avisoErro ? 1 : 0.7; font.pixelSize: 11
                    }
                  }
                }
              }
            }
        Rectangle { width: parent.width; height: 1; color: root.alfa(root.texto, 0.10) }
        Text {
          text: I18n.t("Mais configurações de Wi-Fi")
          color: root.realce; font.pixelSize: 12; font.weight: Font.DemiBold
          topPadding: 2; bottomPadding: 4; leftPadding: 4
          MouseArea {
            anchors.fill: parent; cursorShape: Qt.PointingHandCursor
            onClicked: { painel.visible = false; Quickshell.execDetached(["/usr/bin/configuracoes", "rede"]) }
          }
        }
      }

      // ── página do Bluetooth (seta do botão do Bluetooth), igual à do Wi-Fi ──
      Column {
        id: paginaBt
        visible: root.fase > 0 && root.pagina === "bt"
        opacity: root.fase
        transform: Translate { x: 28 * (1 - root.fase) }
        anchors { left: parent.left; right: parent.right; top: parent.top; margins: 14 }
        height: caixa.implicitHeight
        spacing: 10
        Item {
          id: topoBt
          width: parent.width; height: 36
          Rectangle {
            id: voltarBt
            anchors.verticalCenter: parent.verticalCenter
            width: 32; height: 32; radius: 16
            color: mVoltarBt.containsMouse ? root.alfa(root.texto, 0.10) : "transparent"
            Text { anchors.centerIn: parent; text: "\u{F0141}"; color: root.texto; font.family: root.fonte; font.pixelSize: 20 }
            MouseArea { id: mVoltarBt; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor
                        onClicked: root.mostrarBt = false }
          }
          Text {
            anchors { left: voltarBt.right; leftMargin: 8; verticalCenter: parent.verticalCenter }
            text: I18n.t("Bluetooth"); color: root.texto; font.pixelSize: 15; font.weight: Font.DemiBold
          }
          Rectangle {
            anchors { right: parent.right; rightMargin: 4; verticalCenter: parent.verticalCenter }
            width: 42; height: 22; radius: 11
            color: root.st.bluetooth ? root.realce : root.alfa(root.texto, 0.18)
            Behavior on color { ColorAnimation { duration: 140 } }
            Rectangle {
              anchors.verticalCenter: parent.verticalCenter
              x: root.st.bluetooth ? parent.width - width - 3 : 3
              width: 16; height: 16; radius: 8
              color: root.st.bluetooth ? root.sobreRealce : root.texto
              Behavior on x { NumberAnimation { duration: 140 } }
            }
            MouseArea { anchors.fill: parent; cursorShape: Qt.PointingHandCursor; onClicked: root.btAlternar() }
          }
        }
        Rectangle { width: parent.width; height: 1; color: root.alfa(root.texto, 0.10) }
        Text {
          id: avisoBt
          visible: !root.btAd || !root.btLigado || root.btDisps.length === 0
          width: parent.width; wrapMode: Text.WordWrap
          text: !root.btAd ? I18n.t("Nenhum adaptador Bluetooth encontrado.")
                : !root.btLigado ? I18n.t("O Bluetooth está desligado.")
                : I18n.t("Procurando dispositivos… Deixe o aparelho em modo de pareamento.")
          color: root.texto; opacity: 0.7; font.pixelSize: 12; topPadding: 8; bottomPadding: 8; leftPadding: 4
        }
        Flickable {
          visible: root.btLigado && root.btDisps.length > 0
          width: parent.width
          height: Math.max(80, paginaBt.height - topoBt.height - (avisoBt.visible ? avisoBt.implicitHeight : 0) - 26 - 6 * paginaBt.spacing)
          contentHeight: listaBt.implicitHeight
          clip: true; boundsBehavior: Flickable.StopAtBounds
          Column {
            id: listaBt
            width: parent.width
            spacing: 2
            Repeater {
              model: root.btDisps
              delegate: Rectangle {
                id: linhaBt
                required property var modelData
                readonly property bool ocupado: root.btOcupado(modelData)
                width: listaBt.width; height: 44
                radius: 8
                color: modelData.connected ? root.alfa(root.realce, 0.18) : (mb.containsMouse ? root.alfa(root.texto, 0.08) : "transparent")
                Row {
                  anchors { left: parent.left; leftMargin: 10; right: parent.right; rightMargin: 10; verticalCenter: parent.verticalCenter }
                  spacing: 10
                  Text { anchors.verticalCenter: parent.verticalCenter; width: 18; text: root.glifoBt(linhaBt.modelData); color: linhaBt.modelData.connected ? root.realce : root.texto; font.family: root.fonte; font.pixelSize: 16 }
                  Column {
                    anchors.verticalCenter: parent.verticalCenter
                    width: parent.width - 28 - (esquecer.visible ? 34 : 0)
                    Text { width: parent.width; text: linhaBt.modelData.name || linhaBt.modelData.address; color: root.texto; font.pixelSize: 12; font.weight: linhaBt.modelData.connected ? Font.DemiBold : Font.Normal; elide: Text.ElideRight }
                    Text {
                      width: parent.width; color: root.texto; opacity: 0.6; font.pixelSize: 10; elide: Text.ElideRight
                      text: linhaBt.modelData.pairing ? I18n.t("Pareando…")
                            : linhaBt.modelData.state === BluetoothDeviceState.Connecting ? I18n.t("Conectando…")
                            : linhaBt.modelData.state === BluetoothDeviceState.Disconnecting ? I18n.t("Desconectando…")
                            : linhaBt.modelData.connected ? I18n.t("Conectado") + (linhaBt.modelData.batteryAvailable ? " · " + Math.round(linhaBt.modelData.battery * 100) + "%" : "")
                            : linhaBt.modelData.paired ? I18n.t("Pareado · clique para conectar") : I18n.t("Disponível · clique para parear")
                    }
                  }
                }
                MouseArea {
                  id: mb
                  anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor
                  enabled: !linhaBt.ocupado
                  onClicked: {
                    var d = linhaBt.modelData
                    if (d.connected) d.disconnect()
                    else if (d.paired) d.connect()
                    else { d.trusted = true; d.pair() }
                  }
                }
                // esquecer (só pareados, aparece ao passar o mouse)
                Rectangle {
                  id: esquecer
                  visible: linhaBt.modelData.paired && (mb.containsMouse || me.containsMouse) && !linhaBt.ocupado
                  anchors { right: parent.right; rightMargin: 6; verticalCenter: parent.verticalCenter }
                  width: 28; height: 28; radius: 14
                  color: me.containsMouse ? root.alfa(root.texto, 0.12) : "transparent"
                  Text { anchors.centerIn: parent; text: "\u{F01B4}"; color: root.texto; opacity: 0.7; font.family: root.fonte; font.pixelSize: 14 }
                  MouseArea { id: me; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; onClicked: linhaBt.modelData.forget() }
                }
              }
            }
          }
        }
        Rectangle { width: parent.width; height: 1; color: root.alfa(root.texto, 0.10) }
        Text {
          text: I18n.t("Mais configurações de Bluetooth")
          color: root.realce; font.pixelSize: 12; font.weight: Font.DemiBold
          topPadding: 2; bottomPadding: 4; leftPadding: 4
          MouseArea {
            anchors.fill: parent; cursorShape: Qt.PointingHandCursor
            onClicked: { painel.visible = false; Quickshell.execDetached(["/usr/bin/configuracoes", "bluetooth"]) }
          }
        }
      }
    }
  }
}
