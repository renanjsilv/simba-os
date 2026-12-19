import QtQuick
import QtQuick.Layouts
import Quickshell
import qs.Comum
import qs.Janela

// Contas › Opções de entrada (como no Windows 11): senha, reconhecimento facial e
// impressão digital. Rosto e digital só aparecem se o hardware existir — câmera
// infravermelha (simba-hw-camera-ir) e leitor de digital (simba-hw-fingerprint).
// A configuração roda num terminal flutuante (os assistentes pedem para olhar/tocar).
Pagina {
  id: pg
  titulo: I18n.t("Opções de entrada")
  subtitulo: I18n.t("Como você entra no computador e desbloqueia a tela.")

  property var s: null   // {digitalHw, digital, rostoHw, rosto}
  property bool trocaRapida: false
  property int contas: 1

  function atualizar() {
    Sistema.sh("d=false; r=false; dc=false; rc=false; "
      + "simba-hw-fingerprint && d=true; simba-hw-camera-ir >/dev/null && r=true; "
      + "command -v fprintd-list >/dev/null && fprintd-list \"$USER\" 2>/dev/null | grep -qi finger && dc=true; "
      + "[ -e /etc/simba/rosto-ativo ] && rc=true; "
      + "echo \"{\\\"digitalHw\\\":$d,\\\"digital\\\":$dc,\\\"rostoHw\\\":$r,\\\"rosto\\\":$rc}\"",
      function(out) { try { pg.s = JSON.parse(out) } catch (e) {} })
  }
  Component.onCompleted: { atualizar(); lerTroca() }
  function lerTroca() {
    Sistema.rodar(["simba-usuarios", "troca-rapida"], function(o) { pg.trocaRapida = o.trim() === "sim" })
    Sistema.json(["simba-usuarios", "listar"], function(v) { if (v) pg.contas = v.length })
  }
  onVisibleChanged: if (visible) atualizar()
  Timer { interval: 4000; running: pg.visible; repeat: true; onTriggered: pg.atualizar() }

  function terminal(argv) { Sistema.solto(["simba-launch-floating-terminal-with-presentation"].concat(argv)) }

  Cartao {
    Linha {
      chave: "acessoSenha"; glifo: Icones.lock
      titulo: I18n.t("Senha")
      descricao: I18n.t("Entre com a senha da sua conta")
      Botao { texto: I18n.t("Alterar"); onClicado: pg.terminal(["passwd"]) }
    }
    Linha {
      visible: !!(pg.s && pg.s.rostoHw)
      chave: "acessoRosto"; glifo: Icones.account
      titulo: I18n.t("Reconhecimento facial")
      descricao: pg.s && pg.s.rosto ? I18n.t("Ligado · olhe para a câmera para desbloquear")
                                    : I18n.t("Desbloqueie olhando para a câmera infravermelha")
      Botao {
        texto: pg.s && pg.s.rosto ? I18n.t("Remover") : I18n.t("Configurar")
        tipo: pg.s && pg.s.rosto ? "fantasma" : "primario"
        onClicado: pg.terminal(pg.s.rosto ? ["simba-setup-security-face", "--remover"] : ["simba-setup-security-face"])
      }
    }
    Linha {
      visible: !!(pg.s && pg.s.digitalHw)
      chave: "acessoDigital"; glifo: Icones.shieldCheck
      titulo: I18n.t("Impressão digital")
      descricao: pg.s && pg.s.digital ? I18n.t("Ligada · toque no leitor para desbloquear")
                                      : I18n.t("Desbloqueie com o leitor de impressão digital")
      Botao {
        texto: pg.s && pg.s.digital ? I18n.t("Remover") : I18n.t("Configurar")
        tipo: pg.s && pg.s.digital ? "fantasma" : "primario"
        onClicado: pg.s.digital ? Sistema.rodar(["fprintd-delete", Quickshell.env("USER")], function() { pg.atualizar() })
                                : pg.terminal(["simba-setup-security-fingerprint"])
      }
    }
  }

  Secao { visible: pg.contas > 1; titulo: I18n.t("Troca de usuário") }
  Cartao {
    visible: pg.contas > 1
    Linha {
      chave: "trocaRapida"; glifo: Icones.swapHorizontal
      titulo: I18n.t("Voltar para minha sessão sem senha")
      descricao: pg.trocaRapida
        ? I18n.t("Ligado · quem trocar para a sua sessão aberta entra sem digitar a senha. Menos seguro.")
        : I18n.t("Quando alguém trocar para a sua sessão já aberta, não pedir a senha (como num computador da família)")
      Interruptor {
        ligado: pg.trocaRapida
        onAlternado: function(v) {
          Sistema.rodar(["simba-usuarios", "troca-rapida", v ? "sim" : "nao"], function() { pg.lerTroca() })
        }
      }
    }
  }

  Aviso {
    visible: !!(pg.s && !pg.s.rostoHw && !pg.s.digitalHw)
    texto: I18n.t("Este computador não tem leitor de impressão digital nem câmera infravermelha. Se você conectar um, as opções aparecem aqui.")
  }
}
