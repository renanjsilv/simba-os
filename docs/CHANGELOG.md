# Histórico de versões do Simba OS

Cada versão é uma ISO de instalação. As atualizações chegam pelo **Atualizar tudo**, sem reinstalar.

## 1.0 — 31 de dezembro de 2026

A primeira versão do Simba OS, com a área de trabalho própria feita do zero em Rust.

**Área de trabalho**
- Gerenciador de janelas, barra, Menu Iniciar, central de notificações, Configurações, tela de entrada, tela de
  bloqueio e compartilhamento de tela próprios e leves.
- **Aparência** clara ou escura, com papéis de parede em pixel art, parados e animados.
- **Roda de Arquivos:** Shift + botão direito num arquivo para converter, comprimir ou girar sem abrir programas.
- **Atalhos de apps:** programas podem pedir atalhos que valem fora deles (ex.: ligar o microfone). O Simba
  pergunta antes, e dá para trocar em Configurações › Atalhos.
- Várias contas no mesmo computador, com troca de usuário na tela de bloqueio.

**Aplicativos**
- **Explorador de Arquivos** em Rust: abas, Google Drive, OneDrive, servidores SFTP e FTP e os arquivos dos seus
  outros aparelhos.
- **Agentes de IA:** conversas em paralelo, várias contas, plano da tarefa ao lado da conversa, navegador embutido
  e plugins (GitHub, Google Drive, Canva e outros).
- **Simba Web:** navegador com seus sites na barra lateral e bloqueio de anúncios.
- **Simba Remoto:** controle o computador e abra os arquivos dele pelo celular ou por outro computador, com conexão
  direta e criptografada.
- **Draco:** segure F10 e fale. A transcrição é feita no próprio computador.
- **Loja de Apps** com programas de Linux e aplicativos de Android, **Gerenciador de Tarefas**, **Transcrever**,
  **Gerar ISO**, **Calculadora** e **Boas-vindas**.

**Sistema**
- Disco criptografado, Secure Boot ligado, desbloqueio pelo chip TPM opcional e driver NVIDIA detectado
  pelo instalador.
- Pontos de restauração, backup no Google Drive e atualizações assinadas.
- O Simba guarda cópias das bibliotecas de que a área de trabalho precisa. Se uma atualização do Arch trocar
  uma delas por outra incompatível, ele passa a usar a cópia sozinho. Depois de cada atualização, confere se a área
  de trabalho ainda abre e avisa antes de reiniciar se algo estiver errado.
