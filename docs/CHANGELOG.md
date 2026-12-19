# Histórico de versões do Simba OS

Cada versão é uma ISO de instalação. Quem já tem o Simba OS instalado recebe tudo pelo
**Atualizar tudo**, sem reinstalar.

## Atualização — 19 de dezembro de 2026

**Simba Remoto 1.13.1**
- **Um aviso só quando alguém conecta:** saiu a notificação repetida; fica só o painel do canto,
  que depois de alguns segundos se recolhe numa barrinha com a foto de quem está conectado
  (clique nela para abrir de novo).
- **Teclado de PC do celular menor:** ocupa bem menos espaço e deixa a tela do computador visível.
  O botão no próprio teclado aumenta, se preferir.
- **Novidades da atualização no celular com rolagem:** o texto longo não passa mais do fim da tela.

**Simba Remoto 1.13 (celular, Windows e Linux)**
- **Pedido de acesso com foto e nome de quem está conectando:** o computador mostra a foto da conta
  (Windows ou Simba OS) ou a escolhida no celular, o nome da pessoa e o aparelho. Dá para aceitar
  só para ver a tela, sem liberar mouse e teclado, e marcar "Sempre aceitar deste aparelho".
- **Quem conecta vê o dono:** enquanto espera, aparece "Aguardando *nome* aceitar" com a foto da
  conta do computador. O código de segurança de 6 dígitos saiu.
- **Desconectar quem está conectado:** uma janela no canto mostra cada pessoa conectada, há quanto
  tempo e um botão Desconectar (ou Desconectar todos).
- **O dono do computador tem prioridade:** ao mexer no mouse, o controle remoto pausa na hora e
  volta sozinho quando o mouse para. Quem está conectando vê o aviso.
- **Conexão mais rápida, também de outra rede:** o celular manda o pedido direto para o endereço do
  computador e para os pontos da rede que o computador vigia. O pedido chega em menos de 1 segundo
  (antes, 7 a 8 segundos fora de casa).
- **No celular:** toque na sua foto no topo para escolher nome e foto do seu perfil.

**Simba Remoto 1.12.1 (celular, Windows e Linux)**
- **Zoom com o celular deitado não deixa mais a tela cinza.** O cálculo da posição da imagem
  falhava quando o vídeo ampliado ainda era mais estreito que a tela deitada.
- **Imagem nítida com o celular deitado e no zoom:** o computador com Simba OS envia a tela na
  resolução real (até 1080p, codificada pela placa de vídeo) em vez de reduzir para 720p, e o
  celular amplia a imagem com suavização. O limite de banda subiu para acompanhar.
- **Pronto para acesso gastando quase nada (Simba OS):** com o app fechado, o Simba Remoto fica esperando
  pedidos com cerca de 8 MB de memória (antes ~200 MB). O app abre sozinho quando alguém
  conecta e fecha quando a conexão termina.

**Várias contas no mesmo computador**
- Em **Configurações › Outros usuários** dá para criar e apagar contas, com foto (também para
  contas locais) e opção de administrador.
- Com mais de uma conta, a tela de bloqueio e a tela de entrada mostram as pessoas no canto,
  como no Windows 11, e a tela ao ligar o computador tem o mesmo visual da tela de bloqueio.
- **Opções de entrada:** trocar a senha, e reconhecimento facial ou impressão digital quando o
  computador tem o hardware. Opcional: voltar para a própria sessão sem senha.
- O instalador pergunta se mais pessoas vão usar o computador.

**Mais leve e mais rápido**
- A janela de Configurações abre num processo próprio e devolve a memória ao fechar.
- O Explorador e a voz do Draco saem sozinhos quando ficam sem uso e voltam na hora quando
  precisam.
- A imagem de inicialização ficou bem menor em computadores com placa NVIDIA sem saída de vídeo
  (o driver nouveau não é mais carregado no início), e o computador lê menos dados ao ligar.
- Índices de arquivos e manuais não rodam mais logo depois de ligar: esperam 15 minutos e
  usam só o tempo ocioso.

## Atualização — 17 de dezembro de 2026

- **Atualizações** tem janela própria: mostra o que vai ser atualizado (sistema, AUR, Loja,
  Escritório e firmware) e atualiza num clique, **sem pedir senha** a quem administra o
  computador e está usando ele. Barra de progresso por etapa, download medido de verdade e
  detalhes para quem quiser ver. Fechar a janela não interrompe a atualização; abrir de novo
  retoma de onde está. No fim, oferece reiniciar quando o kernel mudou.
- Internet instável não derruba mais a atualização: os pacotes são baixados antes, com novas
  tentativas, e só depois instalados. Se o sistema não atualizar, os programas do AUR esperam
  (evita atualização parcial).
- A tela de agradecimento e doação do Hyprland não aparece mais depois das atualizações.
- Arquivos de backup de configurações (`.bak`) não entram mais nos pacotes nem na ISO.
- A barra se recompila sozinha também quando partes do Qt além da base são atualizadas.

**Simba Remoto 1.12 (celular e Windows)**
- **Rolar com dois dedos ficou fácil:** a página acompanha os dedos de forma suave, continua
  andando quando você solta rápido (como no celular) e também rola para os lados. Rolar e dar
  zoom não se confundem mais.
- **Teclado de computador completo** no celular: Esc, F1 a F12, PrtSc, Ins, Del, Home, End,
  PgUp, PgDn, números, letras, pontuação e setas.
- **Várias teclas ao mesmo tempo:** toque uma vez em Ctrl, Alt, Shift ou Super para a próxima
  tecla, ou duas vezes para travar. Dá para juntar, como Ctrl+Shift+Esc.
- **Atalhos prontos:** copiar, colar, desfazer, salvar, procurar, trocar e fechar janelas, Área
  de trabalho, bloquear, captura de tela, Gerenciador de tarefas e Ctrl+Alt+Del.
- **Girar a tela:** botão para deixar o celular deitado, em pé ou na rotação automática.
- Imagem mais leve no computador que está sendo acessado. Quem tem a versão 1.11 no celular
  recebe o aviso no próprio app.

## 1.0.1 — 7 de dezembro de 2026

Nova ISO. Quem já tem o Simba OS recebe tudo pelo **Atualizar tudo**, sem reinstalar.

**Agentes de IA**
- **Sem censura na nuvem:** modelos grandes e sem filtros numa GPU grátis do Kaggle (cerca de
  30 horas por semana), para computadores fracos. Um assistente de boas-vindas leva do zero à
  primeira conversa em 5 passos: entrar no Kaggle (o site abre dentro da janela), verificar o
  telefone, pegar a chave de acesso (o assistente pega sozinho da página), escolher o modelo e
  pronto.
- Botão **Pausar** numa barra acima da caixa de mensagem, com as horas usadas na semana. A GPU
  também se desliga sozinha depois de 30 minutos parada.
- **IA local** mais leve: usa metade da memória para lembrar a conversa e responde mais rápido no
  processador.
- **Entrar em cada agente** (Claude, ChatGPT/Codex, Copilot, Grok, Antigravity…) numa tela
  própria dentro do chat, com o passo a passo ao lado. No fim, o Simba confere se a conta
  conectou.
- **Central de agentes** abre na hora, já com os agentes instalados. Instalação e atualização
  mostram o progresso. Remover desinstala de verdade, e o agente volta para a lista de
  "Adicionar agentes".
- Instalação nova já vem com o OpenCode (grátis, sem conta) e o Claude Code. Fica faltando só
  entrar na conta, e um aviso no topo do chat leva direto para o login.

**Simba Remoto 1.11**
- Fica ligado como serviço: fechar no X só esconde a janela, e o computador continua pronto para
  receber acesso. O ícone fica na bandeja (perto do relógio, no Linux e no Windows), com
  Abrir, copiar o endereço, "Iniciar junto com o sistema" e Sair.
- Depois de aberto pela primeira vez, já inicia junto com o sistema, direto na bandeja (dá para
  desligar no menu do ícone).
- Abrir de novo, ou abrir um link de conexão, usa o Simba Remoto que já está rodando, em vez de
  abrir outro.
- Logo novo em pixel art: o Simba espiando atrás do notebook (Linux, Windows e celular).
- App do celular se atualiza sozinho: avisa quando sai versão nova, baixa e abre o instalador.

**Sistema**
- Chaveiro: o Simba não pede mais a senha do chaveiro a cada login.
- Suspensão em notebooks com placa NVIDIA mais confiável.
- Google Drive cheio aparece na bandeja, e o backup não falha mais por isso.
- Ícone da sincronização na bandeja: erro aparece com uma marca vermelha, e a nuvem riscada
  fica só para quando a conta está desconectada.
- Registros da barra bem menores (antes, cerca de 36 MB por dia).

**Loja**
- Instalar apps da Google Play pela Aurora não trava mais.
- Apps de banco, que não funcionam no Android do PC, abrem direto no navegador.

## Atualização — 3 de dezembro de 2026

Chega pelo **Atualizar tudo**, sem reinstalar.

**Simba Remoto 1.10**
- Visual novo no Linux e no Windows, no mesmo estilo do app do celular, numa janela larga com
  duas colunas: de um lado, acessar outro computador; do outro, o endereço deste computador.
- Mensagens mais claras durante a conexão e quando algo não dá certo, sem termos técnicos.
- Novo item no menu: "Nome deste computador", o nome que aparece para quem se conecta.
- Corrigido: depois de algumas atualizações do sistema, o computador recusava todas as conexões
  ("o compartilhamento de tela foi cancelado"). Agora o compartilhamento de tela se recupera
  sozinho.
- App do celular e versão para Windows também atualizados.

## 1.0 — 22 de novembro de 2026

A primeira versão estável.

**Conta Google e sincronização**
- Pastas iguais em todos os computadores: Documentos, Imagens, Área de trabalho e as pastas
  extras ficam idênticas em todas as máquinas da conta. Na primeira vez, o conteúdo de cada
  máquina é mesclado ao do Drive, sem perder nada. Depois disso, criar, alterar ou apagar um
  arquivo numa máquina vale para todas. Se o mesmo arquivo mudar em duas, fica a versão mais
  nova e a outra é guardada ao lado como `nome.conflito1`.
- A lista de pastas sincronizadas é da conta: marcar ou desmarcar numa máquina vale para todas.
- Acesso próprio do Simba OS ao Google Drive (o acesso compartilhado do rclone está sendo
  desativado pelo Google). O login mostra "Simba OS", sem aviso de app não verificado.
- Login do Google numa janela própria, na frente das boas-vindas. Antes abria escondido atrás
  delas e parecia lento.
- O login é detectado em cerca de 1 segundo e a janela fecha sozinha ao terminar.
- Painel da nuvem com o envio real: cada arquivo aparece com o próprio percentual, mais o total,
  o que está na fila e o histórico do que já foi sincronizado.
- "Abrir pasta" abre a nova pasta **Simba Conta**, com atalhos para tudo o que é sincronizado
  (como a do OneDrive).
- Papel de parede entre máquinas corrigido: a máquina parada não recebia a troca feita na outra.
- Interruptores de Configurações › Contas não travam mais durante um backup.
- Boas-vindas: interruptores respondem na hora, o cartão inteiro é clicável e "Começar a
  sincronizar" sempre salva a escolha.
- Sincronização a cada 5 minutos (as configurações vão para o backup a cada 30).

**Tela de bloqueio**
- Super+L bloqueia de novo (o bloqueio não carregava).
- Visual novo: papel de parede com hora e data; qualquer tecla mostra a foto da conta Google
  (ou o gato do Simba), o nome e a senha sobre o fundo desfocado; menu de energia no canto.

**Instalação e inicialização**
- "Entrar sem senha ao ligar" agora também dispensa a senha do disco em computadores sem TPM.
  Para máquinas já instaladas: `sudo simba-disco-sem-senha ligar`.
- Tela de ligar, desligar e reiniciar preta com o gato e o nome Simba OS, igual à do pendrive
  (tema "Simba OS", o novo padrão).

**Segurança**
- O registro do login do Google não guarda mais o token legível por outros usuários.

## 0.2.0 — 19 a 21 de novembro de 2026

- Identidade visual em pixel art: retrato do gato, papéis de parede e o mini game do instalador
  (gato tigrado, 3 vidas, pombos e buracos no telhado).
- Secure Boot sem desligar nada: shim da Microsoft e chave própria do Simba OS.
- Sincronização com visual do OneDrive: ícone na bandeja, situação no Explorador e na área de
  trabalho, escolha de pastas e programas nas boas-vindas.

## 0.1.9 — 18 de novembro de 2026

- Explorador de Arquivos residente: abre em cerca de 0,15 s e não vaza mais memória.
- Configurações mais rápidas (páginas carregadas em segundo plano).
- Fotos abrem com setas para a próxima da pasta.
- Central de notificações no relógio, no estilo do Windows 11, com 12 estilos de aviso.
- Troca de tema claro/escuro em cerca de 1 segundo, com transição suave.

## 0.1.8 — 16 de novembro de 2026

- Tema escuro como padrão, boot preto e logo de alto contraste.
- Papel de parede igual entre as máquinas na hora.
- Draco grátis por padrão, com diagnóstico.
- Agentes de IA com modo automático e Skills.
- Configurações na ordem do Windows 11; propriedades de rede completas (IP manual, DNS, rede
  limitada, MAC aleatório); Bluetooth e Wi-Fi em páginas próprias na Central.

## 0.1.6 — 16 de novembro de 2026

- Teste completo da ISO passa a conferir mais 8 funções (OpenCode, botões de janela,
  restauração de fábrica, papel de parede entre máquinas, som do volume e outras).

## 0.1.5 — 15 de novembro de 2026

- Draco: só F10 para falar, transcrição local (Parakeet) e IA grátis por padrão.
- Restauração de fábrica nas Configurações (ponto de fábrica criado na instalação).
- Desinstalar apps pelo Menu Iniciar; Central com 65% menos uso de CPU.
- Wi-Fi mais confiável nas boas-vindas e na Central.

## 0.1.4 — 13 de novembro de 2026

- Programas do Windows (.exe) abrem pelo Wine, com atalhos depois de instalar.
- GPU híbrida, seletor de microfone, codecs Bluetooth de alta qualidade e cuidados com a bateria.
- Conta Google: favoritos do Brave, modo viagem, resolução de conflitos e sincronização seletiva.
- Botão "Programa de testes (versões beta)" em Configurações › Sistema.

## 0.1.3 — 12 de novembro de 2026

- Boas-vindas com Wi-Fi e conta Google de verdade; boot direto; ISO mais rápida.
- AnyDesk funcionando; Lixeira na área de trabalho; Central com o que está tocando.

## 0.1.2 — 11 de novembro de 2026

- Correções do teste numa instalação nova: barra com ícones, botões de janela únicos, primeira
  tela do instalador alinhada.

## 0.1.1 — 11 de novembro de 2026

- Correções do teste em outra máquina: barra, boas-vindas, Loja, Draco e boot.
- Canal de teste para as atualizações.

## 0.1.0 — 10 de novembro de 2026

- Primeira ISO pública (beta): Hyprland com barra de tarefas, Menu Iniciar, Configurações,
  Explorador de Arquivos, Gerenciador de Tarefas, Agentes de IA, Draco e conta Google, tudo em
  português.
