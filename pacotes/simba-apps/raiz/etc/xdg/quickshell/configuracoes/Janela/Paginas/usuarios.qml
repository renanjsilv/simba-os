import QtQuick
import QtQuick.Layouts
import QtQuick.Effects
import Quickshell
import qs.Comum
import qs.Janela

// Contas › Usuários: outras pessoas nesta máquina (simba-usuarios). Criar e apagar
// pedem a senha de administrador (pkexec). Com mais de uma pessoa, a máquina abre na
// tela de escolha de usuário e a tela de bloqueio mostra as outras contas.
Pagina {
  id: pg
  titulo: I18n.t("Usuários")
  subtitulo: I18n.t("Cada pessoa tem a própria área de trabalho, arquivos e configurações. Com mais de uma conta, o computador pergunta quem vai entrar ao ligar e na tela de bloqueio.")

  property var lista: []
  property bool novoAberto: false
  property bool criando: false
  property string erroNovo: ""
  property string apagando: ""       // login com a confirmação aberta
  property bool apagarArquivos: true
  property bool ocupado: false

  property bool precisaReiniciar: false     // sessão no VT 1 (login automático): troca só depois de reiniciar
  property int versaoFoto: 0
  function atualizar() {
    Sistema.json(["simba-usuarios", "listar"], function(v) { if (v) pg.lista = v })
    Sistema.sh("loginctl show-session \"$XDG_SESSION_ID\" -p VTNr --value", function(o) { pg.precisaReiniciar = o.trim() === "1" })
  }
  function escolherFoto() {
    Sistema.rodar(["simba-file-select", "--title", I18n.t("Escolher foto da conta"), "--extensions", "png jpg jpeg webp bmp"], function(o, code) {
      var p = o.trim().split("\n")[0]
      if (code !== 0 || !p) return
      Sistema.rodar(["simba-usuarios", "foto", decodeURIComponent(p.replace(/^file:\/\//, ""))], function(out, c, err) {
        if (c === 0) { Navegacao.versaoFoto++; pg.versaoFoto++; Navegacao.confirmar(I18n.t("Foto da conta atualizada"), Icones.account) }
        else Navegacao.confirmar((err || "").trim() || I18n.t("Não foi possível usar essa imagem"), Icones.alert)
      })
    })
  }
  function removerFoto() {
    Sistema.rodar(["simba-usuarios", "foto", "--remover"], function() { Navegacao.versaoFoto++; pg.versaoFoto++ })
  }
  Component.onCompleted: atualizar()
  onVisibleChanged: if (visible) atualizar()
  Timer { interval: 8000; running: pg.visible; repeat: true; onTriggered: pg.atualizar() }

  // nome completo → sugestão de login: "Ana Lima" → "ana"
  function sugerirLogin(nome) {
    var s = String(nome).trim().split(/\s+/)[0] || ""
    s = s.normalize("NFD").replace(/[\u0300-\u036f]/g, "").toLowerCase().replace(/[^a-z0-9_-]/g, "")
    if (/^[0-9-]/.test(s)) s = "u" + s
    return s.slice(0, 32)
  }

  readonly property string problemaNovo: {
    var l = campoLogin.text
    if (!campoNome.text.trim()) return I18n.t("Digite o nome da pessoa.")
    if (!/^[a-z_][a-z0-9_-]{0,31}$/.test(l)) return I18n.t("O nome de usuário usa só letras minúsculas sem acento, números, - e _.")
    for (var i = 0; i < lista.length; i++) if (lista[i].login === l) return I18n.t("Esse nome de usuário já existe.")
    if (campoSenha.text.length < 4) return I18n.t("A senha precisa ter pelo menos 4 caracteres.")
    if (campoSenha.text !== campoSenha2.text) return I18n.t("As senhas não são iguais.")
    return ""
  }

  function limparNovo() {
    campoNome.text = ""; campoLogin.text = ""; campoSenha.text = ""; campoSenha2.text = ""
    interAdmin.ligado = false; loginEditado = false; erroNovo = ""
  }
  property bool loginEditado: false

  function criar() {
    if (problemaNovo || criando) return
    criando = true; erroNovo = ""
    var nome = campoNome.text.trim(), login = campoLogin.text
    Sistema.rodar(["pkexec", "/usr/bin/simba-usuarios", "criar", login, nome, interAdmin.ligado ? "sim" : "nao"],
      function(out, code, err) {
        pg.criando = false
        if (code === 0) {
          pg.limparNovo(); pg.novoAberto = false
          Navegacao.confirmar(I18n.t("Conta criada: ") + nome, Icones.account)
        } else if (code !== 126 && code !== 127) {
          pg.erroNovo = (err || "").trim() || I18n.t("Não foi possível criar a conta.")
        }
        pg.atualizar()
      }, campoSenha.text + "\n")
  }

  function apagar(u) {
    ocupado = true
    var args = ["pkexec", "/usr/bin/simba-usuarios", "remover", u.login]
    if (!apagarArquivos) args.push("--manter-arquivos")
    Sistema.rodar(args, function(out, code, err) {
      pg.ocupado = false
      if (code === 0) { pg.apagando = ""; Navegacao.confirmar(I18n.t("Conta apagada: ") + u.nome, Icones.deleteOutline) }
      else if (code !== 126 && code !== 127) Navegacao.confirmar(I18n.t("Não foi possível apagar: ") + ((err || "").trim() || code), Icones.alert)
      pg.atualizar()
    })
  }

  Aviso {
    visible: pg.lista.length > 1 && pg.precisaReiniciar
    tipo: "aviso"
    texto: I18n.t("Reinicie o computador uma vez para ativar a troca de usuário. Esta sessão entrou pelo login automático, que fica desligado a partir de agora.")
    acoes: Botao { texto: I18n.t("Reiniciar agora"); compacto: true; onClicado: Sistema.solto(["systemctl", "reboot"]) }
  }

  Secao { titulo: I18n.t("Contas neste computador") }
  Cartao {
    Repeater {
      model: pg.lista
      delegate: Linha {
        id: lin
        required property var modelData
        glifo: Icones.account
        titulo: lin.modelData.nome + (lin.modelData.atual ? I18n.t("  · você") : "")
        descricao: lin.modelData.login + " · " + (lin.modelData.admin ? I18n.t("Administrador") : I18n.t("Usuário padrão"))
                   + (lin.modelData.sessao && !lin.modelData.atual ? I18n.t(" · com sessão aberta") : "")
        expandido: pg.apagando === lin.modelData.login
        Item {
          width: 36; height: 36
          anchors.verticalCenter: parent.verticalCenter
          Avatar {
            visible: lin.modelData.atual
            anchors.fill: parent
            nome: lin.modelData.nome
            redondo: true
          }
          Image {
            id: fotoOutro
            visible: false
            anchors.fill: parent
            source: lin.modelData.atual ? "" : "file:///var/lib/simba/entrada/" + lin.modelData.login + ".foto?v=" + pg.versaoFoto
            sourceSize: Qt.size(72, 72); fillMode: Image.PreserveAspectCrop; cache: false; asynchronous: true
          }
          Rectangle {
            visible: !lin.modelData.atual
            anchors.fill: parent; radius: width / 2; clip: true
            color: Tema.realce
            Texto { visible: fotoOutro.status !== Image.Ready; anchors.centerIn: parent; text: lin.modelData.nome.charAt(0).toUpperCase(); color: Tema.sobreRealce; font.weight: Font.Bold }
          }
          Rectangle { id: mascaraOutro; anchors.fill: parent; radius: width / 2; visible: false; layer.enabled: true }
          MultiEffect {
            anchors.fill: parent
            visible: !lin.modelData.atual && fotoOutro.status === Image.Ready
            source: fotoOutro; maskEnabled: true; maskSource: mascaraOutro; maskThresholdMin: 0.5; maskSpreadAtMin: 1.0
          }
        }
        Botao {
          visible: lin.modelData.atual
          compacto: true; texto: I18n.t("Alterar foto")
          onClicado: pg.escolherFoto()
        }
        Botao {
          visible: lin.modelData.atual
          compacto: true; tipo: "fantasma"; texto: I18n.t("Remover foto")
          onClicado: pg.removerFoto()
        }
        Botao {
          visible: !lin.modelData.atual
          compacto: true; texto: I18n.t("Trocar para")
          onClicado: Sistema.solto(["simba-usuarios", "trocar", lin.modelData.login])
        }
        Botao {
          visible: !lin.modelData.atual
          compacto: true; tipo: "fantasma"; glifo: Icones.deleteOutline; texto: I18n.t("Apagar")
          onClicado: { pg.apagarArquivos = true; pg.apagando = lin.modelData.login }
        }
        extra: [
          Aviso {
            Layout.fillWidth: true
            tipo: "perigo"
            texto: (lin.modelData.sessao ? I18n.t("A sessão aberta dessa pessoa será fechada. ") : "")
                   + (pg.apagarArquivos ? I18n.t("Todos os arquivos dela (Documentos, Imagens, Downloads…) serão apagados. Isso não pode ser desfeito.")
                                        : I18n.t("A conta some, mas a pasta pessoal fica em /home para você copiar o que quiser."))
          },
          RowLayout {
            Layout.fillWidth: true
            Layout.bottomMargin: 12
            spacing: 10
            Interruptor { ligado: pg.apagarArquivos; onAlternado: function(v) { pg.apagarArquivos = v } }
            Texto { text: I18n.t("Apagar também os arquivos"); Layout.fillWidth: true }
            Botao { texto: I18n.t("Cancelar"); onClicado: pg.apagando = "" }
            Botao { texto: I18n.t("Apagar conta"); tipo: "perigo"; ocupado: pg.ocupado; habilitado: !pg.ocupado; onClicado: pg.apagar(lin.modelData) }
          }
        ]
      }
    }
  }

  Secao { titulo: I18n.t("Outras pessoas") }
  Cartao {
    Linha {
      chave: "usuarioNovo"; glifo: Icones.plusCircle
      titulo: I18n.t("Adicionar outra pessoa")
      descricao: I18n.t("Cria uma conta com nome e senha · pede a senha de administrador")
      expandido: pg.novoAberto
      Botao {
        visible: !pg.novoAberto
        texto: I18n.t("Adicionar conta"); tipo: "primario"
        onClicado: { pg.limparNovo(); pg.novoAberto = true; campoNome.forceActiveFocus() }
      }
      extra: [
        GridLayout {
          Layout.fillWidth: true
          columns: 2; columnSpacing: 12; rowSpacing: 8
          Texto { text: I18n.t("Nome") }
          Campo {
            id: campoNome; Layout.fillWidth: true; dica: I18n.t("Ex.: Ana Lima")
            onTextChanged: if (!pg.loginEditado) campoLogin.text = pg.sugerirLogin(text)
            Keys.onReturnPressed: campoLogin.forceActiveFocus()
          }
          Texto { text: I18n.t("Nome de usuário") }
          Campo {
            id: campoLogin; Layout.fillWidth: true; dica: I18n.t("ex.: ana")
            onTextEdited: pg.loginEditado = true
            Keys.onReturnPressed: campoSenha.forceActiveFocus()
          }
          Texto { text: I18n.t("Senha") }
          Campo { id: campoSenha; Layout.fillWidth: true; echoMode: TextInput.Password; Keys.onReturnPressed: campoSenha2.forceActiveFocus() }
          Texto { text: I18n.t("Repita a senha") }
          Campo { id: campoSenha2; Layout.fillWidth: true; echoMode: TextInput.Password; Keys.onReturnPressed: pg.criar() }
        },
        RowLayout {
          Layout.fillWidth: true
          spacing: 10
          Interruptor { id: interAdmin; onAlternado: function(v) { ligado = v } }
          Texto {
            Layout.fillWidth: true; wrapMode: Text.WordWrap
            text: I18n.t("Administrador — pode instalar programas, mudar o sistema e criar ou apagar contas")
          }
        },
        Texto {
          Layout.fillWidth: true; wrapMode: Text.WordWrap
          visible: text !== ""
          color: pg.erroNovo ? Tema.perigo : Tema.texto3
          text: pg.erroNovo || (campoNome.text || campoSenha.text ? pg.problemaNovo : "")
        },
        RowLayout {
          Layout.fillWidth: true
          Layout.bottomMargin: 12
          spacing: 10
          Item { Layout.fillWidth: true }
          Botao { texto: I18n.t("Cancelar"); onClicado: { pg.limparNovo(); pg.novoAberto = false } }
          Botao { texto: I18n.t("Criar conta"); tipo: "primario"; ocupado: pg.criando; habilitado: !pg.problemaNovo && !pg.criando; onClicado: pg.criar() }
        }
      ]
    }
  }

  Aviso {
    visible: pg.lista.length > 1
    texto: I18n.t("Com mais de uma conta, o login automático fica desligado: ao ligar o computador, cada pessoa escolhe a própria conta e digita a senha.")
  }
}
