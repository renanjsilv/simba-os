# Histórico de versões do Simba OS

Cada versão é uma ISO de instalação. Quem já tem o Simba OS instalado recebe tudo pelo
**Atualizar tudo**, sem reinstalar.

## 1.0 — 24 de dezembro de 2026

A primeira versão com a área de trabalho própria do Simba, feita do zero em Rust.

**Área de trabalho**
- Gerenciador de janelas, barra, Menu Iniciar, central de notificações, Configurações, tela de entrada, tela de
  bloqueio e compartilhamento de tela próprios, leves e em português.
- **Atalhos de apps:** programas podem pedir atalhos que valem fora deles (ex.: ligar o microfone). O Simba
  pergunta antes, e dá para trocar em Configurações › Atalhos.
- Papéis de parede em pixel art, parados e animados, com temas claros e escuros.
- Várias contas no mesmo computador, com troca de usuário na tela de bloqueio.

**Atualizações que não quebram a área de trabalho**
- O Simba guarda cópias das bibliotecas de que a área de trabalho precisa. Se uma atualização do Arch trocar
  uma delas por outra incompatível, ele passa a usar a cópia sozinho até sair a versão nova.
- Depois de cada atualização o sistema confere se a área de trabalho ainda abre, e avisa antes de reiniciar
  se algo estiver errado. Há sempre um ponto de restauração no menu de boot.

**Aplicativos**
- **Draco:** segure F10 e fale. O orbe, a luz nas bordas e a linha de voz são desenhados na placa de vídeo.
- **Agentes de IA**, **Explorador de Arquivos**, **Gerenciador de Tarefas**, **Transcrever**, **Loja**,
  **Gerar ISO**, **Calculadora** e **Boas-vindas**.
- **Simba Remoto 1.16:** controle o computador pelo celular ou por outro computador, com conexão direta e
  criptografada. Várias conexões em abas, conversa, envio de arquivos e instalação opcional no Windows.

**Sistema**
- Disco criptografado, Secure Boot ligado, desbloqueio pelo chip TPM opcional e driver NVIDIA detectado
  pelo instalador.
- Pontos de restauração, backup no Google Drive e atualizações assinadas.
