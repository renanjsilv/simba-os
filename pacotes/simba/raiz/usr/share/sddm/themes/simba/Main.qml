import QtQuick 2.15
import QtQuick.Effects
import SddmComponents 2.0

// Tela de entrada do Simba OS = a mesma tela de bloqueio,
// no jeito do Windows 11:
//  1. Cortina: o papel de parede com a hora e a data no canto inferior esquerdo.
//  2. Qualquer tecla ou clique levanta a cortina: fundo desfocado, foto, nome e senha.
//  3. Com mais de uma conta, a lista fica no canto inferior esquerdo; clicar escolhe.
// Papel de parede, foto e nome de cada pessoa vêm de /var/lib/simba/entrada/<login>.*,
// publicados pela tela de bloqueio dela (simba-usuarios publicar) — o SDDM não lê a pasta
// pessoal. O "Entrar" da tela de bloqueio deixa a pessoa escolhida em
// /tmp/simba-trocar-usuario (lido por XHR: GreeterEnvironment=QML_XHR_ALLOW_FILE_READ=1).
// Com ReuseSession (padrão do SDDM), a senha de quem já tem sessão aberta volta para ela.
Rectangle {
  id: root
  width: 1280
  height: 720
  color: "#101418"

  readonly property string fonte: "Adwaita Sans"
  readonly property string pub: "file:///var/lib/simba/entrada/"
  readonly property string fundoPadrao: "file:///usr/share/backgrounds/simba/aurora-escura.jpg"

  // ── contas ──
  property var contas: []          // [{login, nome}]
  property var nomes: ({})         // nomes publicados (conta Google), por login
  property string usuario: ""
  property bool mostrarLogin: false
  property bool menuEnergia: false
  property bool loginFailed: false
  property bool entrando: false
  property date agora: new Date()

  function nomeDe(login) {
    if (nomes[login]) return nomes[login]
    for (var i = 0; i < contas.length; i++) if (contas[i].login === login) return contas[i].nome
    return login
  }

  function carregarContas() {
    var l = []
    for (var i = 0; i < userModel.rowCount(); i++) {
      var idx = userModel.index(i, 0)
      var login = String(userModel.data(idx, Qt.UserRole + 1) || "")
      if (!login) continue
      var real = String(userModel.data(idx, Qt.UserRole + 2) || "")
      l.push({ login: login, nome: real !== "" ? real : login.charAt(0).toUpperCase() + login.slice(1) })
    }
    contas = l
    // mantém quem já foi escolhido (clique ou "Entrar" do bloqueio) se a lista recarregar
    if (usuario && l.some(function(c) { return c.login === usuario })) { /* fica */ }
    else {
      var ultimo = String(userModel.lastUser || "")
      usuario = ultimo && l.some(function(c) { return c.login === ultimo }) ? ultimo : (l.length ? l[0].login : ultimo)
    }
    l.forEach(function(c) { lerTexto(pub + c.login + ".nome", function(t) {
      t = t.trim()
      if (t) { var n = Object.assign({}, root.nomes); n[c.login] = t; root.nomes = n }
    }) })
    lerTexto("file:///tmp/simba-trocar-usuario", function(t) {
      var p = t.trim().split(/\s+/)
      if (p.length === 2 && Date.now() / 1000 - Number(p[1]) < 60 && l.some(function(c) { return c.login === p[0] })) {
        root.usuario = p[0]
        root.levantar()
      }
    })
  }

  function lerTexto(url, feito) {
    var x = new XMLHttpRequest()
    x.onreadystatechange = function() {
      if (x.readyState === XMLHttpRequest.DONE && x.responseText) feito(String(x.responseText))
    }
    try { x.open("GET", url); x.send() } catch (e) {}
  }

  // O modelo do SDDM não responde a Qt.DisplayRole: o arquivo .desktop é UserRole + 2.
  function sessao(arquivo) {
    for (var i = 0; i < sessionModel.rowCount(); i++)
      if (String(sessionModel.data(sessionModel.index(i, 0), Qt.UserRole + 2) || "").endsWith("/" + arquivo)) return i
    return -1
  }
  // Sempre a sessão do Simba, nunca "a última usada" (que pode ter sido um teste).
  readonly property int sessionIndex: {
    var i = sessao("simba.desktop")
    return i < 0 ? sessionModel.lastIndex : i
  }

  function levantar() {
    mostrarLogin = true
    ocioso.restart()
    senha.forceActiveFocus()
  }
  function baixar() {
    mostrarLogin = false
    menuEnergia = false
    senha.text = ""
    senha.forceActiveFocus()
  }
  function escolher(login) {
    usuario = login
    senha.text = ""
    loginFailed = false
    levantar()
  }
  function entrar() {
    if (!mostrarLogin) { levantar(); return }
    if (entrando) return
    if (!usuario) carregarContas()
    if (!usuario) { loginFailed = true; return }    // nunca manda login sem usuário (o PAM demora 2 s para recusar)
    entrando = true
    loginFailed = false
    sddm.login(usuario, senha.text, sessionIndex)
  }

  // A lista de contas do SDDM pode chegar depois de a tela montar: relê quando mudar.
  Connections {
    target: userModel
    ignoreUnknownSignals: true
    function onCountChanged() { root.carregarContas() }
    function onModelReset() { root.carregarContas() }
    function onRowsInserted() { root.carregarContas() }
  }

  Connections {
    target: sddm
    function onLoginFailed() {
      root.entrando = false
      root.loginFailed = true
      senha.text = ""
      senha.forceActiveFocus()
    }
    function onLoginSucceeded() { root.loginFailed = false }
  }

  Timer { interval: 1000; running: true; repeat: true; onTriggered: root.agora = new Date() }
  Timer {
    id: ocioso
    interval: 30000
    running: root.mostrarLogin && senha.text.length === 0 && !root.entrando
    onTriggered: root.baixar()
  }

  // ── fundo: o papel de parede de quem está escolhido ──
  Image {
    id: fundo
    anchors.fill: parent
    source: root.usuario ? root.pub + root.usuario + ".fundo" : root.fundoPadrao
    onStatusChanged: if (status === Image.Error && source != root.fundoPadrao) source = root.fundoPadrao
    fillMode: Image.PreserveAspectCrop
    asynchronous: true
    cache: false
    sourceSize.width: width
    sourceSize.height: height
  }
  MultiEffect {
    anchors.fill: fundo
    source: fundo
    autoPaddingEnabled: false
    visible: opacity > 0
    opacity: root.mostrarLogin ? 1 : 0
    Behavior on opacity { NumberAnimation { duration: 350; easing.type: Easing.OutCubic } }
    blurEnabled: fundo.status === Image.Ready
    blur: 0.55
    blurMax: 48
    blurMultiplier: 0.6
    brightness: 0.04
  }

  MouseArea {
    anchors.fill: parent
    hoverEnabled: true
    acceptedButtons: Qt.LeftButton | Qt.RightButton | Qt.MiddleButton
    onPressed: { root.menuEnergia = false; root.levantar() }
    onPositionChanged: if (root.mostrarLogin) ocioso.restart()
    onWheel: root.levantar()
  }

  // ── 1. Cortina: hora e data ──
  Item {
    id: cortina
    anchors.fill: parent
    opacity: root.mostrarLogin ? 0 : 1
    visible: opacity > 0
    transform: Translate { y: root.mostrarLogin ? -cortina.height * 0.06 : 0; Behavior on y { NumberAnimation { duration: 350; easing.type: Easing.OutCubic } } }
    Behavior on opacity { NumberAnimation { duration: 300; easing.type: Easing.OutCubic } }

    Column {
      anchors { left: parent.left; bottom: parent.bottom; leftMargin: Math.round(parent.width * 0.026); bottomMargin: Math.round(parent.height * 0.1) }
      spacing: -Math.round(cortina.height * 0.005)
      Text {
        text: Qt.formatTime(root.agora, "HH:mm")
        color: "white"
        font.family: root.fonte
        font.pixelSize: Math.round(Math.max(72, Math.min(160, cortina.height * 0.125)))
        font.weight: Font.Light
      }
      Text {
        leftPadding: Math.round(cortina.height * 0.004)
        text: Qt.locale().toString(root.agora, "dddd, d 'de' MMMM")
        color: "white"
        font.family: root.fonte
        font.pixelSize: Math.round(Math.max(26, Math.min(52, cortina.height * 0.042)))
        font.weight: Font.Light
      }
      layer.enabled: true
      layer.effect: MultiEffect { shadowEnabled: true; shadowColor: Qt.rgba(0, 0, 0, 0.5); shadowBlur: 0.7; shadowVerticalOffset: 1 }
    }
  }

  // ── 2. Login: foto, nome e senha ──
  Item {
    id: login
    anchors.fill: parent
    opacity: root.mostrarLogin ? 1 : 0
    visible: opacity > 0
    Behavior on opacity { NumberAnimation { duration: 300; easing.type: Easing.OutCubic } }

    Column {
      anchors.centerIn: parent
      anchors.verticalCenterOffset: -Math.round(parent.height * 0.03)
      transform: Translate { y: root.mostrarLogin ? 0 : 30; Behavior on y { NumberAnimation { duration: 350; easing.type: Easing.OutCubic } } }

      Item {
        id: avatar
        anchors.horizontalCenter: parent.horizontalCenter
        readonly property int tam: Math.round(Math.max(140, Math.min(200, login.height * 0.18)))
        width: tam; height: tam
        Image {
          id: foto
          anchors.fill: parent
          source: root.usuario ? root.pub + root.usuario + ".foto" : ""
          cache: false
          asynchronous: true
          fillMode: Image.PreserveAspectCrop
          sourceSize: Qt.size(400, 400)
          visible: false
        }
        Rectangle { id: mascara; anchors.fill: parent; radius: width / 2; visible: false; layer.enabled: true }
        MultiEffect {
          anchors.fill: parent
          visible: foto.status === Image.Ready
          source: foto
          maskEnabled: true
          maskSource: mascara
          maskThresholdMin: 0.5
          maskSpreadAtMin: 1.0
        }
        Rectangle {
          anchors.fill: parent
          visible: foto.status !== Image.Ready
          radius: width / 2
          color: Qt.rgba(1, 1, 1, 0.16)
          Image {
            anchors.centerIn: parent
            width: Math.round(avatar.tam * 0.58); height: width
            source: "file:///usr/share/simba-apps/marca-pixel/retrato-288.png"
            fillMode: Image.PreserveAspectFit
            smooth: false
          }
        }
      }

      Item { width: 1; height: Math.round(login.height * 0.028) }

      Text {
        anchors.horizontalCenter: parent.horizontalCenter
        text: root.nomeDe(root.usuario)
        color: "white"
        font.family: root.fonte
        font.pixelSize: Math.round(Math.max(28, Math.min(40, login.height * 0.035)))
        layer.enabled: true
        layer.effect: MultiEffect { shadowEnabled: true; shadowColor: Qt.rgba(0, 0, 0, 0.45); shadowBlur: 0.5 }
      }

      Item { width: 1; height: Math.round(login.height * 0.03) }

      Rectangle {
        id: campo
        anchors.horizontalCenter: parent.horizontalCenter
        width: Math.round(Math.max(280, Math.min(340, login.width * 0.2)))
        height: 36
        radius: 4
        color: senha.activeFocus ? Qt.rgba(1, 1, 1, 0.92) : Qt.rgba(1, 1, 1, 0.75)
        border.width: 1
        border.color: root.loginFailed ? "#ff99a4" : Qt.rgba(1, 1, 1, 0.9)
        clip: true

        TextInput {
          id: senha
          anchors { left: parent.left; right: botaoEntrar.left; verticalCenter: parent.verticalCenter; leftMargin: 10; rightMargin: 6 }
          focus: true
          clip: true
          readOnly: root.entrando
          echoMode: TextInput.Password
          passwordCharacter: "●"
          passwordMaskDelay: 0
          color: "#1b1b1b"
          selectionColor: "#0067c0"
          selectedTextColor: "white"
          font.family: root.fonte
          font.pixelSize: 15
          cursorVisible: activeFocus && root.mostrarLogin && !root.entrando
          cursorDelegate: Rectangle { width: 1; color: "#1b1b1b"; visible: senha.cursorVisible }
          onTextChanged: {
            if (text.length > 0) { if (!root.mostrarLogin) root.mostrarLogin = true; ocioso.restart(); root.loginFailed = false }
          }
          onAccepted: root.entrar()
          Keys.onPressed: function(event) {
            if (!root.mostrarLogin) {
              root.levantar()
              if (event.text.length === 0 || event.key === Qt.Key_Space || event.key === Qt.Key_Return
                  || event.key === Qt.Key_Enter || event.key === Qt.Key_Escape) event.accepted = true
              return
            }
            ocioso.restart()
            if (event.key === Qt.Key_Escape) {
              if (root.menuEnergia) root.menuEnergia = false
              else if (senha.text.length > 0) senha.text = ""
              else root.baixar()
              event.accepted = true
            }
          }
        }
        Text {
          anchors.fill: senha
          verticalAlignment: Text.AlignVCenter
          visible: senha.text.length === 0
          text: root.entrando ? "Entrando…" : "Senha"
          color: "#5f5f5f"
          font.family: root.fonte
          font.pixelSize: 15
        }
        Rectangle {
          id: botaoEntrar
          anchors { right: parent.right; top: parent.top; bottom: parent.bottom; margins: 1 }
          width: height
          radius: 3
          color: areaEntrar.pressed ? "#d0d0d0" : (areaEntrar.containsMouse ? "#e6e6e6" : "transparent")
          Text {
            anchors.centerIn: parent
            text: root.entrando ? "󰔟" : "󰁔"
            color: "#1b1b1b"
            font.family: "JetBrainsMono Nerd Font"
            font.pixelSize: 18
          }
          MouseArea { id: areaEntrar; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; onClicked: root.entrar() }
        }
      }

      Item { width: 1; height: 14 }

      Text {
        anchors.horizontalCenter: parent.horizontalCenter
        width: campo.width + 80
        horizontalAlignment: Text.AlignHCenter
        wrapMode: Text.WordWrap
        visible: root.loginFailed
        text: "A senha está incorreta. Tente novamente."
        color: "white"
        font.family: root.fonte
        font.pixelSize: 15
        layer.enabled: true
        layer.effect: MultiEffect { shadowEnabled: true; shadowColor: Qt.rgba(0, 0, 0, 0.6); shadowBlur: 0.5 }
      }
    }
  }

  // ── contas (canto inferior esquerdo) ──
  Column {
    visible: root.mostrarLogin && root.contas.length > 1
    anchors { left: parent.left; bottom: parent.bottom; leftMargin: 22; bottomMargin: 22 }
    spacing: 4
    Repeater {
      model: root.contas
      delegate: Rectangle {
        id: item
        required property var modelData
        width: Math.max(230, linha.implicitWidth + 28)
        height: 52
        radius: 6
        color: root.usuario === modelData.login ? Qt.rgba(1, 1, 1, 0.2) : (area.containsMouse ? Qt.rgba(1, 1, 1, 0.1) : "transparent")
        Row {
          id: linha
          anchors { left: parent.left; leftMargin: 10; verticalCenter: parent.verticalCenter }
          spacing: 12
          Item {
            width: 34; height: 34
            anchors.verticalCenter: parent.verticalCenter
            Rectangle {
              anchors.fill: parent; radius: 17
              color: Qt.rgba(1, 1, 1, 0.22)
              Text {
                anchors.centerIn: parent
                text: root.nomeDe(item.modelData.login).charAt(0).toUpperCase()
                color: "white"; font.family: root.fonte; font.pixelSize: 16; font.weight: Font.Medium
              }
            }
            Image { id: mini; anchors.fill: parent; visible: false; source: root.pub + item.modelData.login + ".foto"; sourceSize: Qt.size(80, 80); fillMode: Image.PreserveAspectCrop; asynchronous: true; cache: false }
            Rectangle { id: mascaraMini; anchors.fill: parent; radius: 17; visible: false; layer.enabled: true }
            MultiEffect {
              anchors.fill: parent; visible: mini.status === Image.Ready
              source: mini; maskEnabled: true; maskSource: mascaraMini; maskThresholdMin: 0.5; maskSpreadAtMin: 1.0
            }
          }
          Text {
            anchors.verticalCenter: parent.verticalCenter
            text: root.nomeDe(item.modelData.login)
            color: "white"; font.family: root.fonte; font.pixelSize: 15
          }
        }
        MouseArea { id: area; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; onClicked: root.escolher(item.modelData.login) }
      }
    }
    layer.enabled: true
    layer.effect: MultiEffect { shadowEnabled: true; shadowColor: Qt.rgba(0, 0, 0, 0.45); shadowBlur: 0.5 }
  }

  // ── 3. Energia (canto inferior direito) ──
  Rectangle {
    id: botaoEnergia
    visible: root.mostrarLogin
    anchors { right: parent.right; bottom: parent.bottom; rightMargin: 28; bottomMargin: 26 }
    width: 44; height: 44; radius: 6
    color: areaEnergia.containsMouse || root.menuEnergia ? Qt.rgba(1, 1, 1, 0.15) : "transparent"
    Text { anchors.centerIn: parent; text: "󰐥"; color: "white"; font.family: "JetBrainsMono Nerd Font"; font.pixelSize: 24 }
    MouseArea { id: areaEnergia; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; onClicked: { root.menuEnergia = !root.menuEnergia; ocioso.restart() } }
  }
  Rectangle {
    visible: root.menuEnergia && root.mostrarLogin
    anchors { right: parent.right; bottom: botaoEnergia.top; rightMargin: 20; bottomMargin: 8 }
    width: 190
    height: opcoes.implicitHeight + 12
    radius: 8
    color: Qt.rgba(0.13, 0.13, 0.13, 0.96)
    border.width: 1
    border.color: Qt.rgba(1, 1, 1, 0.12)
    Column {
      id: opcoes
      anchors { left: parent.left; right: parent.right; top: parent.top; margins: 6 }
      Repeater {
        model: [
          { rotulo: "Suspender", glifo: "󰒲", acao: "suspend", pode: sddm.canSuspend },
          { rotulo: "Desligar", glifo: "󰐥", acao: "powerOff", pode: sddm.canPowerOff },
          { rotulo: "Reiniciar", glifo: "󰜉", acao: "reboot", pode: sddm.canReboot }
        ]
        delegate: Rectangle {
          required property var modelData
          visible: modelData.pode
          width: opcoes.width
          height: visible ? 38 : 0
          radius: 5
          color: areaOpcao.containsMouse ? Qt.rgba(1, 1, 1, 0.1) : "transparent"
          Row {
            anchors { left: parent.left; leftMargin: 12; verticalCenter: parent.verticalCenter }
            spacing: 12
            Text { text: modelData.glifo; color: "white"; font.family: "JetBrainsMono Nerd Font"; font.pixelSize: 16; anchors.verticalCenter: parent.verticalCenter }
            Text { text: modelData.rotulo; color: "white"; font.family: root.fonte; font.pixelSize: 14; anchors.verticalCenter: parent.verticalCenter }
          }
          MouseArea {
            id: areaOpcao
            anchors.fill: parent
            hoverEnabled: true
            cursorShape: Qt.PointingHandCursor
            onClicked: { root.menuEnergia = false; sddm[modelData.acao]() }
          }
        }
      }
    }
  }

  Component.onCompleted: {
    carregarContas()
    senha.forceActiveFocus()
  }
}
