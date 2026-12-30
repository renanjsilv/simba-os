# Explorador de Arquivos (Rust)
Reescrita em Rust/GTK 4 do Explorador do Simba OS, com o visual Editorial (branco e preto, conforme o tema).

- `cargo build` · `./instalar` (ver as opções no topo do arquivo)
- `cargo test` e `testes/interface.py [teste…]`: interface de verdade no compositor invisível, com casa falsa
- `src/pasta.rs` substitui o `gtk::DirectoryList`, que trava com arquivos temporários renomeados depressa
- Ferramentas de fora: `zip`, `bsdtar`, `rclone`, `simba-remoto`, `simba-barra roda`, `localsend`, miniatura de APK em `/usr/share/simba-apps/apk`
- Fonte do título: Noto Serif Display (pacote `noto-fonts`); sem ela cai na serifada do sistema
