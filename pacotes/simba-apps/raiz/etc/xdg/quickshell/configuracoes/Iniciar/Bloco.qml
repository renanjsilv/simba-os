import QtQuick
import qs.Comum

// Bloco de app de grade (ícone em cima, nome embaixo), como os fixados do Windows 11.
Item {
  id: b
  property var menu
  property var entrada: null          // DesktopEntry
  property int icone: 32
  property bool quadrado: false       // estilo bloco (compacto): fundo sempre visível
  property var ordem: null            // OrdemFixados: arrastar para reordenar (null = sem arrastar)
  property int indice: -1
  readonly property bool arrastado: area.arrastando
  width: 96; height: 86
  z: arrastado ? 100 : 0
  scale: arrastado ? 1.08 : 1
  opacity: arrastado ? 0.85 : 1
  Behavior on scale { NumberAnimation { duration: 110 } }
  Rectangle {
    anchors.fill: parent
    anchors.margins: 2
    radius: 6
    color: area.pressed ? Tema.pressionado : (area.containsMouse ? Tema.hover : (b.quadrado ? Tema.alfa(Tema.texto, 0.04) : "transparent"))
    border.width: b.quadrado ? 1 : 0
    border.color: Tema.linha
    Behavior on color { ColorAnimation { duration: 90 } }
  }
  Icone {
    id: ic
    anchors.horizontalCenter: parent.horizontalCenter
    y: b.quadrado ? (b.height - b.icone) / 2 - 8 : Math.max(6, (b.height - b.icone - 34) / 2)
    tamanho: b.icone
    fonte: b.menu.iconeApp(b.entrada)
    scale: area.pressed ? 0.9 : 1
    Behavior on scale { NumberAnimation { duration: 90 } }
  }
  Texto {
    anchors { top: ic.bottom; topMargin: 6; left: parent.left; right: parent.right; leftMargin: 4; rightMargin: 4 }
    text: b.entrada ? b.entrada.name : ""
    horizontalAlignment: Text.AlignHCenter
    elide: Text.ElideRight
    // Quebra só entre palavras; uma palavra comprida demais vira "Configuraç…".
    maximumLineCount: b.quadrado || text.indexOf(" ") < 0 ? 1 : 2
    wrapMode: b.quadrado || text.indexOf(" ") < 0 ? Text.NoWrap : Text.WordWrap
    font.pixelSize: Tema.tLegenda
    lineHeight: 0.95
  }
  MouseArea {
    id: area
    anchors.fill: parent
    hoverEnabled: true
    acceptedButtons: Qt.LeftButton | Qt.RightButton
    cursorShape: arrastando ? Qt.ClosedHandCursor : Qt.PointingHandCursor
    // com arrastar ligado a grade/rolagem não rouba o gesto (páginas: roda do mouse e pontinhos)
    preventStealing: b.ordem !== null
    property point inicio
    property bool arrastando: false
    property bool arrastou: false     // o clique que termina um arraste não abre o app
    onPressed: function(ev) { inicio = Qt.point(ev.x, ev.y); arrastou = false }
    onPositionChanged: function(ev) {
      if (!b.ordem || !(pressed && pressedButtons & Qt.LeftButton)) return
      if (!arrastando) {
        if (Math.abs(ev.x - inicio.x) + Math.abs(ev.y - inicio.y) < 10) return
        arrastando = true
        arrastou = true
        b.ordem.comecar()
      }
      // bloco irmão sob o cursor (vale para GridView, Grid e Flow: todos são filhos do mesmo pai)
      var pai = b.parent
      if (!pai) return
      var p = area.mapToItem(pai, ev.x, ev.y)
      var filhos = pai.children
      for (var i = 0; i < filhos.length; i++) {
        var f = filhos[i]
        if (f === b || f.indice === undefined || f.ordem !== b.ordem || !f.visible) continue
        if (p.x >= f.x && p.x < f.x + f.width && p.y >= f.y && p.y < f.y + f.height) {
          b.ordem.mover(b.indice, f.indice)
          break
        }
      }
    }
    onReleased: if (arrastando) { arrastando = false; b.ordem.soltar() }
    onCanceled: if (arrastando) { arrastando = false; b.ordem.soltar() }
    onClicked: function(ev) {
      if (!b.entrada || arrastou) return
      if (ev.button === Qt.RightButton) b.menu.menuApp(b.entrada.id, area, ev.x, ev.y)
      else b.menu.abrirApp(b.entrada.id)
    }
    // Clicar e segurar (sem mover) também abre o menu (o clique solto não dispara depois).
    onPressAndHold: function(ev) { if (b.entrada && !arrastando && !arrastou) b.menu.menuApp(b.entrada.id, area, ev.x, ev.y) }
  }
}
