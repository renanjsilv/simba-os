# simba-compositor

Compositor Wayland do Simba OS, em Rust (base: Smithay). Configuração em `~/.config/compositor/compositor.lua`
(API Lua `simba.*`), comandos pelo `simbactl`.

| arquivo | o que faz |
|---|---|
| `geometria.rs` | contas de maximizar, encaixar e restaurar (sem Wayland) |
| `janelas.rs` | estados, foco, ordem, áreas de trabalho, ações |
| `entrada.rs` | teclado, mouse, atalhos, arrastar |
| `desenho.rs` | barra de título, animações, cursor |
| `config.rs`, `prelude.lua` | configuração Lua (`simba.*`, `o.*`) |
| `ipc.rs` | comandos e eventos (soquetes do `simbactl`), luz noturna, atalhos globais |
| `estado.rs`, `protocolos.rs`, `x11.rs` | protocolos Wayland e programas X11 |
| `saida.rs`, `drm.rs` | invisível, janela, tela real |

    cargo test                         contas e configuração
    python3 testes/aceitacao.py        ponta a ponta, compositor invisível e isolado
    python3 testes/tela.py             modo --tela numa máquina virtual (KMS, libinput, troca de terminal)
    python3 testes/medir.py            memória e CPU (precisa de cargo build --release)
    python3 testes/tela.py /tmp/x apagar   apagar e acender o monitor, na mesma máquina virtual
    simba-compositor --janela --sem-inicio -- foot

## Falta

- Testar tudo isto em vídeo real na placa Intel (na máquina virtual, `testes/tela.py`): compartilhar tela, monitor espelhado/girado, luz noturna.
- App que cai de repente some sem animação.
- `simba.gesture`: troca de área ao soltar os dedos (não acompanha o dedo). Na configuração padrão vem comentado.
- Apps Android: regras em `janelas.rs` (`e_android`), testadas só com janela de mentira.

## Desfoque, lupa e grupos

- `src/desfoque.rs`: lê `decoration.blur` (enabled/size/passes), `no_blur` das janelas e `blur`/`ignore_alpha` das camadas. A imagem borrada é guardada e só refeita
  quando algo atrás muda; sem nada translúcido, nada roda (`teste desfoques` conta). Some numa captura com janela secreta na tela.
- Lupa (`cursor.zoom_factor`): só no que vai para o monitor (`cena`); capturas saem no tamanho normal.
- `src/grupos.rs`: `group.toggle/next/prev/active`, `window.move` com `into_group`/`out_of_group`, `group.auto_group`. Só a janela da frente tem lugar; as outras (`atras`) recebem o dela ao trocar de aba.

## Testes

    python3 testes/cercado.py montar                          prepara o cercado (de novo a cada compilação)
    python3 testes/cercado.py python3 testes/sessao.py        a árvore dos pacotes com a configuração real convertida
    python3 testes/cercado.py python3 testes/entrada.py       a entrada (systemd de usuário à parte)
    python3 testes/cercado.py python3 testes/ligar.py /tmp/x  liga o sistema inteiro numa máquina virtual: tela de entrada, senha, área de trabalho, sair

`cercado.py` mostra ao comando o sistema como ficará com os pacotes instalados (sem os programas de terceiros) e não muda nada no sistema em uso.

## Sessão

`sessao/instalar <raiz>` monta a árvore do pacote `simba-nativo`.
- `iniciar` (chamado pela tela de entrada): converte a configuração antiga uma vez (`simba-migrar-configuracao`), prepara o ambiente
  (`/usr/share/simba/ambiente.d`, `~/.config/simba/ambiente`, `~/.config/simba/ambiente.d`) e abre `simba-compositor.service`.
  Se a entrada anterior não ficou 15 s de pé, a próxima desenha pelo processador (`~/.local/state/simba/entrada-tentando`).
- `bin/`: `simba-sessao sair|ver`, `simba-app` (abre um app num escopo próprio), `simba-shell`, `simba-restart-shell`, `configuracoes`.
- `portal/` é o `simba-portal`: compartilhar tela, foto, conta-gotas e atalhos globais (`~/.config/simba/atalhos-globais.json`). Não tem InputCapture.
- A barra (`../simba-barra`) é aberta pelo compositor (`--barra`), que a reabre se cair.
- A tela de entrada (SDDM) usa este mesmo compositor: `/usr/share/sddm/tela-entrada`.
