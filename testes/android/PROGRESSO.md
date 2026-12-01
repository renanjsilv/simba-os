# Progresso — Android na Loja do Simba (correções do revisor)

Atualizado: 2026-11-30 12:15 (agente que continuou após o limite do anterior)

Nada aqui liga/desliga o Android. Testes de integração usam adb/hyprctl falsos. O teste
ponta a ponta de verdade é manual (seção “Teste manual” no fim).

## Bloqueantes do revisor

- [x] **B1 — atalhos corrompidos.** `janelas.py` agora edita com `GLib.KeyFile`
      (`remove_group("Desktop Action app-settings")`, `Actions`, `Exec`) e repara os arquivos
      já corrompidos (`_reparar`, só o grupo `[Desktop Entry]` até a 1ª linha inválida).
      Teste: `test_acao_com_traducao_nao_corrompe` e `test_repara_arquivo_ja_corrompido`.
      Os 4 atalhos da máquina foram consertados na instalação.
- [x] **B2 — fechar a Loja no meio de instalação/login.** `Loja.iniciar` chama `app.hold()`
      e `release()` no fim; fechar a janela não mata o processo, então os `finally` do
      `play.py` rodam. Se o processo morrer à força, o `simba-android-janelas` faz a faxina
      (`faxina()`): fecha a janela escondida (`active_apps none`), solta a trava morta e
      restaura login (modo, `ime enable`+`ime set`, `policy_control`).
      Teste: `test_dono_morto_desfaz_estado` e `test_dono_vivo_nao_mexe`.
- [x] **B3 — toque no app errado.** `play.tela()` só devolve nós com
      `package="com.android.vending"`; `play.tocar()` reconfere `play-oculto` e o topo
      (`com.android.vending/…`) imediatamente antes de cada `input tap`. Trava única
      (`play.lock`, flock) para abrir/Play/login/instalar.
      Teste: `test_tela_so_da_play` e `test_tocar_so_com_play_na_frente`.
- [x] **B4 — celular inteiro.** HOME descoberto de verdade
      (`cmd package resolve-activity … HOME`, com cache); `immersive.full=*` esconde status e
      navegação; o vigia fecha a janela única na **primeira** leitura em que a frente é a
      casca (launcher/recentes), então a gaveta não fica acessível. A trava impede que a
      janela de um app em abertura seja confundida com a casca. Um HOME próprio em APK foi
      descartado (exigiria um APK extra e não é necessário com o fechamento imediato); ver
      comentário em `janelas.py`.
      Teste: `test_fecha_launcher_na_primeira_leitura`,
      `test_launcher_instalado_pelo_usuario`, `test_topo_desconhecido_nao_fecha`.

## Importantes do revisor

- [x] **I1 — instalar fechava o app da pessoa.** `instalar`/`entrar` esperam a janela Android
      fechar (avisando na Loja); nunca fecham a janela de quem está usando. `abrir` reusa a
      janela única (a tarefa anterior continua no Android).
- [x] **I2 — ✕ matava GMS/Play.** `NUNCA_MATAR`: gms, vending, settings, systemui, gsf nunca
      recebem `am force-stop`; nesses casos o ✕ só fecha a janela (`active_apps none`).
- [x] **I3 — instalação “tomada” congelava.** `descongelar()` a cada volta do laço.
- [x] **I4 — tela inesperada travava 30 min.** Watchdog de 45 s sem estado reconhecido →
      `mostrar_play()`: a Play aparece para a pessoa e a automação para. Termos/“Pular”
      também são aceitos antes do primeiro toque.
- [x] **I5 — `finally` que lançava deixava estado preso.** `_seguro()` em cada passo;
      limpeza local antes do Android; `modo`/`descongelar`/adb nunca lançam. `try` começa
      logo após pegar a trava. Teste: `test_finally_limpa_estado_mesmo_com_erro`.
- [x] **I6 — atalhos/área de trabalho.** `atalho-area` corrige a cópia na hora;
      `esconder_sistema()` migra cópias antigas e conserta os `.desktop` a cada mudança.
- [x] **I7 — abrir sem retorno.** `lancar` avisa “Abrindo X…” (some se abrir), mostra erro
      traduzido em notificação crítica, usa trava por pacote (duplo clique = 1 processo) e
      `am start` da atividade principal (com checagem de erro) em vez de `monkey`.
- [x] **I8 — botão de girar.** `barra.cpp`/`main.cpp` passam a tratar a classe `Waydroid`
      (janela única), não só `waydroid.*`. Recompilado com `janelas-nativo`.
- [x] **I9 — concorrência.** Mesma trava global; abrir “fura a fila” (pede a vez) e o dono
      termina logo; login/instalação não começam com janela aberta.
- [x] **I10 — `ErroPlay("android")` vazava.** `_play` trata erro do `entrar`; `fontes.py`
      (`abrir-play`, links `market://`) não mostra traceback e avisa; `play.py` CLI já trata.

## Menores

- [x] M1 topo desconhecido não fecha (teste).
- [x] M2 pid → flock (sem pid reaproveitado).
- [x] M3 `am start` com checagem (`am_ok`).
- [x] M4 login restaura `ime enable` + `ime set`.
- [x] M5 hyprctl falhando não é “janela sumiu” (`estrito=True`).
- [x] M6 Play pedindo login de novo → Play visível para a pessoa resolver.
- [x] M7 “pacote” traduzido na Loja.
- [x] M8 código morto removido (`ATUALIZAR`, `janelas.orientacao`, `IGNORAR`, `import re`
      duplicado, `simba-inicio.apk` que não existia).
- [x] M9 exceção no laço do vigia não mata a thread.
- [x] M10 foco após login só volta se a pessoa não mudou de janela.

## Testes automáticos

```
python3 -I ~/simba-os/testes/android/test_integracao.py
```

12 testes, todos passando (30/11 12:15). Não tocam no Android.

## Instalação

- Arquivos copiados do repo (`~/simba-os/pacotes/simba-apps/raiz`) para `/usr` com `install`.
- `simba-android-janelas` reiniciado; `janelas-nativo recarregar` (plugin recompilado).
- Os 4 `.desktop` corrompidos (Play, Instagram Lite, Aurora, Fossify Math) reparados.

## Teste manual (só a pessoa pode fazer)

1. Menu Iniciar → app Android com o Android desligado: deve ligar sozinho e mostrar só o app.
2. Loja → “Abrir” num app: só o app, com foco. Início no Android → janela fecha em ~1 s.
3. Loja → instalar `com.google.android.calculator` pela Play: nada aparece; progresso na Loja.
4. Fechar a Loja (✕) no meio da instalação: a instalação termina e o Android não fica preso
   (janela escondida some sozinha; teclado/barras voltam).
5. Girar/maximizar na barra de título da janela Android (botão novo).
6. Cancelar o login no ✕: notificações/sincronização do Google continuam funcionando.

---
# Rodada 3 (revisor: "perto de aprovar") — 2026-11-30 noite

- [x] **I6 urgente — tamanho publicado.** Leitura: `~/.local/state/simba-android/tamanho` = `1035 647`
      (gravado 19:46:54 pelo restart do serviço), `modo.json` = paisagem, `janelas.alvo()` real = (None, None, 1035, 647).
      Nenhuma janela Android aberta. Republiquei uma vez `hyprctl dispatch "janelas.android_tamanho(1035, 647)"` → `ok`.
      (Um `adb shell wm size` travou >120 s — Android congelado; não repetir adb com Android ocioso sem timeout.)
- [x] I1 (Loja passa aviso ao entrar; 4 textos "Feche o app… aberto/minimizado" traduzidos; minimizado detectado por workspace special) — código feito, teste pendente
- [x] I2 (notificar_sem_janela + release só depois do resultado) — código feito, teste pendente
- [x] I3 (restaurar_login(pode_fechar=janela_do_login) na faxina) — código feito, teste pendente
- [x] M1–M8 código feito (e_casca exata/Resolver ignorado; atividade None×""; Abrindo… 3 s; espera janela 30 s; faxina descongela+timeout 5; aceitar só termos/pular antes do toque; aviso ao girar ocupado; travas abrir-* no XDG_RUNTIME_DIR)
- [x] I4 APK HOME preta: fonte+build em ~/simba-os/android/simba-inicio (construir.sh; chave em ~/.local/share/simba-inicio/chave.jks, FORA do repo), saída apk/simba-inicio.apk (aapt2 badging: com.simba.inicio, HOME). janelas.garantir_inicio (ajustar_tela) + apk/app.py garantir_adb (preparo). Vigia: 2 leituras ~0,4 s. Falta: instalar arquivos, reiniciar serviço, adb install + set-home-activity
- [x] I5 botão voltar no plugin (BOTAO_VOLTAR, janelas.py voltar → input keyevent 4): compila em /tmp/jn-teste (rc=0). Falta instalar e recarregar

## Rodada 3 — concluída 2026-11-30 ~22h (sessão principal, após o especialista cair com o chat)
- Testes reescritos: 40 testes, PATH com comandos falsos (hyprctl/adb/waydroid/notify-send/gdbus…),
  mock.patch com desfazer por teste, e teste final que confere que nenhum `hyprctl dispatch` escapou.
  Cobrem lancar, entrar, instalar (minimizado, watchdog, pedido→acompanhar, termos×permissões),
  vigia (2 leituras, trava segurada, HOME ambígua, HOME do Simba), faxina (I3), ✕ no login, adb offline.
  Mutação conferida: desfazer I3 / vigia de 1 leitura / aceitar permissões → 7 testes falham.
- Corrigido: `elems` None em `termos = any(...)` (play.py) → TypeError no laço de instalação.
- NOVO bug achado e corrigido: adb "offline" depois do Android dormir — `adb connect` diz
  "already connected" e tudo falhava ("O Android não respondeu"; o preparo da Loja ainda pediria
  senha para autorizar o adb). `Adb.conectar` confere `get-state` e faz `adb disconnect` + connect.
- Instalado: play.py, janelas.py, apk/app.py, loja/app.py, en.json, simba-inicio.apk, fonte do plugin;
  plugin recompilado (botão voltar) e recarregado; serviço reiniciado.
- Tela inicial do Simba (preta) instalada no Android e definida como HOME (`com.simba.inicio/.Inicio`).
  Para voltar ao launcher antigo: `adb shell cmd package set-home-activity com.android.launcher3/.uioverrides.QuickstepLauncher`.
