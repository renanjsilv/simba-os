# simba-barra

Barra de tarefas e Menu Iniciar do Simba OS em Rust. Programa separado do compositor:
se ela cair, a sessão continua. Fala pelos soquetes do compositor.

    cargo build --release
    simba-barra                                  roda a barra
    simba-barra menu-iniciar|central|calendario|fechar|sair
    python3 testes/aceitacao.py [nome...]        ponta a ponta no compositor invisível (fotos em /tmp/barra-fotos)

Lê `~/.config/simba/shell.json`, tema em `~/.local/state/simba/current`,
`preferencias.json` (Menu Iniciar). `SIMBA_BARRA_SEMPRE=1` ignora o "ocultar barra"; `SIMBA_BARRA_TEMPO=1` mostra o tempo de cada quadro.

- `main.rs` Wayland, entrada e ações · `barra.rs` módulos · `iniciar.rs` menu e pesquisa · `paineis.rs` menus, central, calendário
- `bandeja.rs` ícones de programas (D-Bus) · `apps.rs` atalhos e ícones · `tela.rs` desenho · `dados.rs` tema e preferências
- Desenhar registra as áreas tocáveis (`Ui::zona`); só redesenha quando algo muda.
- `area.rs` papel de parede + área de trabalho (processo `simba-barra area`, aberto e reaberto pela barra) · `senha.rs` pedido de senha do sistema (polkit) · `janela.rs` base comum das janelas próprias

## Área de trabalho e papel de parede (`src/area.rs`)
- Camadas `simba-papel` (fundo) e `simba-area` (ícones, só na parte livre da tela); menus em `simba-area-menu`, `-renomear`, `-propriedades`.
- Mesmos dados de antes: pasta da área de trabalho, `preferencias.json` → `area`, auxiliar `configuracoes/area` (listar, renomear, lixeira, colar…).
- Fundo animado: a imagem é a capa; `simba-fundo auto` anima por cima e a capa sai (fica 1×1) para não gastar memória. Se ele cair, a capa volta.
- `simba-barra area-estado | area-acao <id> | area-zoom N | area-roda N | area-menu | area-selecionar <nome> | area-fechar`.

## Pedido de senha (`src/senha.rs`)
- O agente registra `/org/simba/PolkitAgent` na sessão; cada pedido abre `simba-barra senha-janela`, que conversa com `/run/polkit/agent-helper.socket`.
- A senha só existe nesse processo curto (sem core dump, apagada da memória); o polkit tem de ser quem pede (confere o remetente).
- Testes: `SIMBA_TESTE_POLKIT=<pasta>` (só no programa de depuração) usa o barramento do teste e um auxiliar falso; `SIMBA_SEM_SENHA=1` desliga o agente.

## Menu do sistema (`src/sistema.rs`)
O de Super+Esc, Ctrl+Alt+Del e botão direito no Iniciar. Lê `/usr/share/simba/default/simba/simba-menu.jsonc` e
`~/.config/simba/extensions/simba-menu.jsonc` a cada abertura; `when`/`checked` num só `bash -lc` em segundo plano
(abre com as respostas anteriores); provedores `fonts`, `power-profiles` e a lista de apps. Também atende o modo de
escolha dos scripts (`simba-menu-select`, `simba-menu-input`): a resposta vai para os arquivos que o script passou, e
fechar de qualquer jeito responde "cancelou". Pedido: `simba-barra sistema-menu toggle|summon|fechar '<json>'` — o
`simba-shell` traduz `shell toggle|summon|hide simba.menu`.

## Serviços (`src/servicos.rs`)
`simba-barra servicos`, filho da barra (como a área de trabalho): contagem de inatividade pelo `ext-idle-notify`
(tempos em `shell.json` → `idle`, "Manter acordado" = `~/.local/state/simba/indicators/stay-awake`), aviso de bateria
fraca e perfil de energia ao ligar/tirar da tomada (lendo `/sys/class/power_supply`), e os vigias `wl-paste` que gravam
`clipboard-history.json` (0600, 300 itens).

## Configurações (`src/config/`)
`simba-barra configuracoes [página|fechar|estado]`: janela única (soquete `simba-configuracoes.sock`), 24 páginas em `paginas/<id>.rs`,
peças em `kit.rs`, moldura em `mod.rs`. Os auxiliares ficam em `/usr/share/simba-apps/configuracoes/`. Eles são chamados por caminho absoluto: nos testes NÃO são falsos,
então não clique em Aplicar/Criar ponto/Apagar. `testes/configuracoes.py` abre e rola todas; `... fotos <ids>` tira fotos.
Limites: sem medidores de pico no Som; "Identificar" telas só no rodapé; Bluetooth por `bluetoothctl` (aparelho com PIN pode não parear).

`escolher.rs`: `escolher-tela` (o que compartilhar), `conta-gotas` e congelar; também pelos nomes `simba-escolher-tela` e `simba-pipeta`.
Ajustes do Draco: página `draco` das Configurações (`src/config/paginas/draco.rs`, fala com `/usr/share/draco/lib/config.py`; `DRACO_CONFIG_PY` nos testes).

## Roda de Arquivos (`src/roda/`)
Shift + botão direito num arquivo (Explorador e área de trabalho): converter, ferramentas e ações em círculo. Versão nativa do FileWheel (MIT).
- `simba-barra roda [arquivos…]` abre a roda (sem arquivos, deixa escolher) · `roda-trabalho` faz o serviço e mostra o cartão (uma fila por sessão) · `roda-fazer <converter|ferramentas> <opção> <arquivos…>` sem tela, resposta em JSON.
- `motor.rs` tabela de opções, receitas e conversão · `mod.rs` a roda · `trabalho.rs` fila e cartão · `formatos.py` EPUB, recorte do Mac, gzip e CSV → XLSX.
- Escritório: quem converte é a suíte Craft do sistema (WordCraft, GridCraft, DeckCraft, PdfCraft), pelos `*craft-cli`. O LibreOffice é opcional e fica para o que ela não faz: `.odp`, `.pages`, gravar ODS e manter o visual de `.xls`/`.ods` (`Motores::escritorio`). `RODA_SEM=libreoffice|craft` testa sem um deles.
- O resultado nasce em `.simba-roda-<pid>-N` ao lado do original e só aparece pronto, com nome livre (`renameat2` sem substituir).
- Testes: `testes/roda_motor.py [família…]` (todas as opções com arquivos de verdade; famílias podem rodar ao mesmo tempo) e `testes/roda.py [nome…]` (na tela).

## Falta
- plugins de terceiros na barra (os itens dela são os de `modulos-da-barra.json`)
- pareamento Bluetooth com PIN (`src/config/agente_bt.rs`) e digital (`src/digital.rs`) nunca rodaram com aparelho de verdade
- baterias: `testes/{aceitacao,barra_iniciar,sobrepostas,configuracoes,biometria}.py` (biometria usa o binário de debug: compile antes)

## Bloqueio (`src/bloqueio.rs`)
`simba-barra bloquear` → `bloqueio-vigia` → `bloqueio`, fora do processo da barra. Senha pelo PAM (`simba-lock-password`).
Se o bloqueio morre, o compositor continua bloqueado e o vigia abre outro. `bloqueio-estado` responde como `simba-shell lock status`.
Nos testes, `SIMBA_TESTE_PAM` troca as regras do PAM: só existe no programa de depuração. Nunca testar senha errada no PAM real (o faillock trava a conta).

## Cuidados
- `fc-match` custa ~30 ms por chamada: `Letras::para` procura antes nas fontes já abertas.
- ícones do Menu Iniciar são decodificados logo após o início (`aquecer`), para a primeira abertura não esperar.
