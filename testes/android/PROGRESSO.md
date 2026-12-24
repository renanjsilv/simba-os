# Progresso — Android na Loja do Simba (correções do revisor)

Atualizado: 2026-11-30 12:15 (agente que continuou após o limite do anterior)

Nada aqui liga/desliga o Android. Testes de integração usam adb/simbactl falsos. O teste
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
- [x] M5 simbactl falhando não é “janela sumiu” (`estrito=True`).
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
      Nenhuma janela Android aberta. Republiquei uma vez `simbactl dispatch "janelas.android_tamanho(1035, 647)"` → `ok`.
      (Um `adb shell wm size` travou >120 s — Android congelado; não repetir adb com Android ocioso sem timeout.)
- [x] I1 (Loja passa aviso ao entrar; 4 textos "Feche o app… aberto/minimizado" traduzidos; minimizado detectado por workspace special) — código feito, teste pendente
- [x] I2 (notificar_sem_janela + release só depois do resultado) — código feito, teste pendente
- [x] I3 (restaurar_login(pode_fechar=janela_do_login) na faxina) — código feito, teste pendente
- [x] M1–M8 código feito (e_casca exata/Resolver ignorado; atividade None×""; Abrindo… 3 s; espera janela 30 s; faxina descongela+timeout 5; aceitar só termos/pular antes do toque; aviso ao girar ocupado; travas abrir-* no XDG_RUNTIME_DIR)
- [x] I4 APK HOME preta: fonte+build em ~/simba-os/android/simba-inicio (construir.sh; chave em ~/.local/share/simba-inicio/chave.jks, FORA do repo), saída apk/simba-inicio.apk (aapt2 badging: com.simba.inicio, HOME). janelas.garantir_inicio (ajustar_tela) + apk/app.py garantir_adb (preparo). Vigia: 2 leituras ~0,4 s. Falta: instalar arquivos, reiniciar serviço, adb install + set-home-activity
- [x] I5 botão voltar no plugin (BOTAO_VOLTAR, janelas.py voltar → input keyevent 4): compila em /tmp/jn-teste (rc=0). Falta instalar e recarregar

## Rodada 3 — concluída 2026-11-30 ~22h (sessão principal, após o especialista cair com o chat)
- Testes reescritos: 40 testes, PATH com comandos falsos (simbactl/adb/waydroid/notify-send/gdbus…),
  mock.patch com desfazer por teste, e teste final que confere que nenhum `simbactl dispatch` escapou.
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

---
# microG + Aurora Store no lugar do Google Play (MindTheGapps) — 2026-12-02

Objetivo: ninguém precisa registrar o aparelho em google.com/android/uncertified.

## Achados (verificados offline, sem mexer no Android)
- Spoofing: a imagem (lineage_waydroid_x86_64 13 TQ3A.230901.001, build 2026-09-27, userdebug)
  NÃO tem a permissão FAKE_PACKAGE_SIGNATURE no framework-res, mas o services.jar tem o spoofing
  RESTRITO do LineageOS para o microG (strings MICROG_REAL_SIGNATURE/MICROG_FAKE_SIGNATURE,
  isMicrogSigned, generateFakeSignature, meta-data "fake-signature"). Certificados embutidos
  (extraídos do classes2.dex): real = "C=DE, O=NOGAPPS Project" sha256 9BD06727…D14165 (chave
  oficial do microG); falso = Google (F0FD6C5B…DB83). Só funciona com APKs OFICIAIS do microG
  (assinados pela chave NOGAPPS) que tenham o meta-data fake-signature. MinMicroG/waydroid_script
  `install microg` = versões de 2023: descartado.
  Como conferir: debugfs -R "dump /system/framework/services.jar x" system.img; strings no dex.
- APKs fixados (sha256 = índice do repo; assinatura conferida com apksigner do ~/sdk):
  - microG Services com.google.android.gms 0.3.18.252432 (252432036)
    https://microg.org/fdroid/repo/com.google.android.gms-252432036.apk
    1094fa60ace2367ac52bd08d1bd4f33fa8144ba930e355121b28234b8ebbf382 (meta-data fake-signature ✓)
  - microG Companion com.android.vending 0.3.18.40226 (84022636)
    https://microg.org/fdroid/repo/com.android.vending-84022636.apk
    3f1bde2f72bca746fbb53b61a32c2a85fcb026f886ee96d6fe9a05de9a6c6d5b (fake-signature ✓)
  - Aurora Store 4.8.4 (76) F-Droid https://f-droid.org/repo/com.aurora.store_76.apk
    fd9c75d90d0f4a7c132b9b4a5a2cf1992a45e03b8d8ff988b7dcfbc0db2c4d11 (assinatura F-Droid 5c83c767…)
- ro.control_privapp_permissions=enforce → priv-app sem allowlist exata = bootloop. Permissões
  privilegiadas da plataforma pedidas (calculado do manifest x framework-res, flag 0x10):
  GmsCore: CHANGE_DEVICE_IDLE_TEMP_WHITELIST DUMP INSTALL_LOCATION_PROVIDER INTERACT_ACROSS_USERS
  LOCATION_HARDWARE MANAGE_USB MODIFY_PHONE_STATE NETWORK_SCAN START_ACTIVITIES_FROM_BACKGROUND
  UPDATE_APP_OPS_STATS UPDATE_DEVICE_STATS WATCH_APPOPS. Companion: DELETE_PACKAGES
  INSTALL_PACKAGES INTERACT_ACROSS_USERS. Aurora: nenhuma (vai em /system/app, não priv).
- Aurora: market:// passa por DeepLinkConfirmActivity (preferência "Confirmar links externos");
  ComposeActivity é a MAIN. Instala por sessão → diálogo do instalador do Android (sem
  INSTALL_PACKAGES). Tem passo de microG no onboarding (pulado se microG instalado).
- Esta máquina: /data/app tem ATUALIZAÇÕES assinadas pelo Google de com.google.android.gms e
  com.android.vending (+ apps.restore, partnersetup, contactkeys, verifier). Com versão maior
  que a do microG, o Android manteria o GMS do Google e ignoraria o microG do /system →
  a migração precisa `pm uninstall-system-updates` + `pm clear` com o Android LIGADO, antes de
  trocar os arquivos. Overlay atual do MindTheGapps: system/product/{priv-app,app,etc,overlay,
  framework,lib*}, system/system_ext/{priv-app,etc}, system/addon.d (30-gapps), product/etc/init/
  gapps.rc (este fora da lista do `remove gapps` do waydroid_script). Widevine está em
  overlay/vendor (não é tocado).

## Plano / estado
- [x] android-root: etapa "google" → microG+Aurora (instalar_microg, baixar_apk sha256, privapp xml);
      `android-root microg [--sem-reiniciar]` (migrar_microg) idempotente; `certificado` removido.
      O script pode ser `source`ado (testes) — exigir_root/OVERLAY/SYS substituíveis.
- [x] play.py: Aurora no lugar da Play (abrir/instalar); conta()/entrar() removidos; confirma o
      instalador do Android só com sessão do pacote criada pela Aurora (sessao_da_aurora)
- [x] janelas.py: Aurora no menu, vending (Companion) fora; garantir_lojas (appops/pm grant/deviceidle)
- [x] loja (fontes/app), simba-play-link.desktop, apk/app.py (precisa_migrar → preparo liga o
      Android antes e o preparo migra)
- [x] en.json (24 frases novas)
- [x] testes: 75 passando (02/12). Play/login → Aurora (TelaAurora, Instalar, Abrir, Lojas) e
      AndroidRoot (source do script, overlay temporário, APKs file:// com sha256, waydroid/systemctl
      falsos): migração completa + idempotente, Android desligado não mexe, atualização do Google
      que ficou em /data não troca, hash errado não instala, allowlist = lista calculada.
- Commit local feito; NADA instalado em /usr e nada rodado no Android desta máquina.

## Migração desta máquina (a fazer pelo agente principal, depois de instalar os arquivos)
1. `sudo -A /usr/share/simba-apps/apk/android-root microg --sem-reiniciar` (Android precisa estar
   com a sessão RUNNING; ele descongela e usa `waydroid shell`). Saída esperada: "REINICIAR …".
2. Por último, separado: `sudo -A systemctl restart waydroid-container.service`
   (depois a Loja/qualquer app religa a sessão).
- Tentativa de descompilar a Aurora com jadx foi NEGADA pelo classificador: usei só aapt2 (rótulos).

## Revisão do f7f5bc6 (APROVADO COM RESSALVAS, /tmp/revisao-microg.md) — correções em andamento
- Risco anotado: o spoofing do microG passa por ComputerEngine.isMicrogSigned → isDebuggable(),
  que nesta imagem é NATIVO e devolve 1 fixo (build userdebug; libandroid_servers.so), apesar de
  ro.debuggable=0 no waydroid_base.prop. Uma imagem "user" do Waydroid (ou uma mudança nessa
  função) desligaria o spoofing: microG apareceria "sem assinatura do Google" no Self-Check e apps
  que exigem GMS falhariam. Conferir a cada troca de imagem (Self-Check → Signature spoofing).
- Também do revisor (validar ao vivo): o GMS do Google tinha sharedUserId com.google.uid.shared e o
  microG não → no 1º boot o logcat mostra "shared user changed"; novo appId, dados antigos limpos.
- [ ] 1 instalar_microg atômico (pasta temporária no overlay, allowlist antes; desfaz na falha;
      preparar não reinicia com instalação parcial)
- [ ] 2 "Preparar o Android" refaz a etapa microG se microg=nao
- [ ] 3 pós-boot: GMS ativo é o microG (garantir_lojas)
- [ ] 4 play.py: reenviar market:// após 1º uso; folha "Continuar…" sem renovar contador; sessão
      do com.android.vending (instalador microG); regex exato
- [ ] 5 menores (apps Google da Aurora visíveis, garantir_sessao falho, 416, restos do login, janelas.lua)
