import QtQuick

// Ordem dos apps fixados com arrastar e soltar. Modelo = ListModel (papel "idApp"): ao arrastar,
// os blocos trocam de lugar com move() — o bloco arrastado não é recriado no meio do gesto — e a
// ordem nova é salva ao soltar. Use como model da grade e passe para cada Bloco em `ordem`.
Item {
  id: o
  property var menu
  property int limite: -1             // só os primeiros N (estilo moderno: "Mostrar tudo" fechado)
  property bool arrastando: false
  readonly property ListModel modelo: ListModel {}
  visible: false

  function lista() {
    var l = (o.menu && o.menu.fixados) || []
    return o.limite >= 0 ? l.slice(0, o.limite) : l
  }
  function sincronizar() {
    if (o.arrastando) return
    var l = lista()
    var igual = l.length === modelo.count
    for (var i = 0; igual && i < l.length; i++) igual = modelo.get(i).idApp === l[i]
    if (igual) return
    modelo.clear()
    for (var j = 0; j < l.length; j++) modelo.append({ idApp: l[j] })
  }
  Component.onCompleted: sincronizar()
  onLimiteChanged: sincronizar()
  Connections { target: o.menu; function onFixadosChanged() { o.sincronizar() } }

  function comecar() { o.arrastando = true }
  function mover(de, para) {
    if (de < 0 || para < 0 || de === para || de >= modelo.count || para >= modelo.count) return
    modelo.move(de, para, 1)
  }
  function soltar() {
    o.arrastando = false
    var nova = []
    for (var i = 0; i < modelo.count; i++) nova.push(modelo.get(i).idApp)
    // fixados fora do recorte (limite) continuam depois, na ordem em que estavam
    var todos = (o.menu && o.menu.fixados) || []
    for (var j = 0; j < todos.length; j++) if (nova.indexOf(todos[j]) < 0) nova.push(todos[j])
    var mudou = nova.length !== todos.length
    for (var k = 0; !mudou && k < nova.length; k++) mudou = nova[k] !== todos[k]
    if (mudou) o.menu.definirFixados(nova)
  }
}
