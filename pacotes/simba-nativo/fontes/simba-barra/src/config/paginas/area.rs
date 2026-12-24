//! Área de trabalho: preferências em preferencias.json → "area", lidas pela área nativa.
use super::*;
use serde_json::{json, Value};

pub fn nova() -> Box<dyn Pagina> {
    Box::new(Area { xdg: rodar(&["xdg-user-dir", "DESKTOP"]), telas: Tarefa::nova(telas), previa: Tarefa::nova(|| foto_fundo(700, 300)), escolher: Tarefa::vazia() })
}
struct Area { xdg: Tarefa<(i32, String)>, telas: Tarefa<Vec<String>>, previa: Tarefa<Option<tiny_skia::Pixmap>>, escolher: Tarefa<(i32, String)> }

fn telas() -> Vec<String> {
    let v: Value = serde_json::from_str(&crate::compositor::pedir("j/monitors")).unwrap_or_default();
    v.as_array().into_iter().flatten().filter_map(|m| m["name"].as_str().map(String::from)).collect()
}
fn foto_fundo(w: u32, h: u32) -> Option<tiny_skia::Pixmap> {
    let p = crate::dados::estado().join("simba/current/background");
    crate::tela::foto(&std::fs::canonicalize(&p).unwrap_or(p).to_string_lossy(), w, h)
}
fn b(chave: &str, padrao: bool) -> bool { pref(&format!("area.{chave}")).as_bool().unwrap_or(padrao) }
fn s(chave: &str, padrao: &str) -> String { pref(&format!("area.{chave}")).as_str().unwrap_or(padrao).to_string() }
fn curto(p: &str) -> String { let casa = crate::dados::casa().to_string_lossy().to_string(); let r = p.replacen(&casa, "~", 1); if r.is_empty() { "~".into() } else { r } }

impl Pagina for Area {
    fn subtitulo(&self) -> String { t("Ícones sobre o papel de parede e o menu do botão direito, como no Windows. Os ícones nunca ficam por cima das janelas.") }
    fn desenhar(&mut self, k: &mut Kit) {
        let c = k.c;
        let pasta_pref = s("pasta", "");
        let xdg = self.xdg.pronta().map(|x| x.1.trim().to_string()).unwrap_or_default();
        let atual = if pasta_pref.is_empty() { xdg } else { pasta_pref.clone() };

        // ── ilustração: o papel de parede com ícones de mentira ──
        let r = k.reservar(200.0);
        if k.visivel(r) {
            k.t.caixa(r, c.raio_grande, c.superficie);
            k.t.borda(r, c.raio_grande, c.linha);
            let dentro = r.dentro(14.0);
            k.t.caixa(dentro, c.raio, c.fundo);
            if let Some(Some(p)) = self.previa.pronta() {
                let corte = k.t.corte;
                k.t.corte = Some(corte.map_or(dentro, |x| x.cruza(&dentro)));
                k.t.colado(p, dentro, 1.0);
                k.t.corte = corte;
            }
            if b("mostrarIcones", true) {
                let tam = s("tamanho", "medio");
                let px = match tam.as_str() { "grande" => 30.0, "pequeno" => 16.0, _ => 22.0 };
                let passo = px * 1.4 + if tam == "grande" { 10.0 } else { 6.0 } + 6.0;
                for (i, g) in [FOLDER_HOME, FOLDER, FILE_DOCUMENT_OUTLINE, FILE_IMAGE, GAMEPAD_VARIANT].into_iter().enumerate() {
                    let (col, lin) = (i / 3, i % 3);
                    let q = ret(dentro.x + 14.0 + col as f32 * (px * 1.6 + 12.0), dentro.y + 14.0 + lin as f32 * passo, px * 1.4, px);
                    k.t.simbolo(g, px, Cor(255, 255, 255, 255), q);
                    k.t.caixa(ret(q.x, q.baixo() + 3.0, q.w, 3.0), 1.5, Cor(255, 255, 255, 204));
                }
            }
            let m = ret(dentro.x + dentro.w * 0.55, dentro.y + 12.0, 150.0, 6.0 * 20.0 + 12.0);
            k.t.caixa(m, c.raio, c.fundo.alfa(0.94));
            k.t.borda(m, c.raio, c.linha_forte);
            for (i, (g, s)) in [(VIEW_GRID_OUTLINE, "Exibir"), (SORT_VARIANT, "Classificar por"), (REFRESH, "Atualizar"), (PLUS_CIRCLE, "Novo"), (CONTENT_PASTE, "Colar"), (WALLPAPER, "Papel de parede")].into_iter().enumerate() {
                let y = m.y + 6.0 + i as f32 * 20.0;
                k.t.simbolo(g, 11.0, c.texto2, ret(m.x + 8.0, y, 14.0, 20.0));
                k.t.texto(&t(s), 10.0, false, if i == 2 { c.texto } else { c.texto2 }, ret(m.x + 28.0, y, m.w - 34.0, 20.0), Al::Esq);
            }
        }
        k.espaco(8.0);

        k.secao(&t("Ícones"));
        k.cartao("icones", |k| {
            let desc = format!("{}{}", t("Arquivos e pastas de "), curto(&atual));
            if let Resposta::Ligou(v) = k.linha(VIEW_GRID_OUTLINE, &t("Mostrar ícones da área de trabalho"), &desc, Controle::Interruptor(b("mostrarIcones", true))) { gravar_pref("area.mostrarIcones", json!(v)) }
            if let Resposta::Ligou(v) = k.linha(LIXEIRA, &t("Mostrar a Lixeira"), &t("Ícone da Lixeira no canto da área de trabalho"), Controle::Interruptor(b("lixeira", true))) { gravar_pref("area.lixeira", json!(v)) }
            let tamanhos = ["pequeno", "medio", "grande"];
            let nomes = [t("Pequenos"), t("Médios"), t("Grandes")];
            let refs: Vec<&str> = nomes.iter().map(String::as_str).collect();
            let i = if pref("area.iconePx").as_f64().unwrap_or(0.0) > 0.0 { usize::MAX } else { tamanhos.iter().position(|x| *x == s("tamanho", "medio")).unwrap_or(1) };
            if let Resposta::Escolheu(n) = k.linha(FORMAT_SIZE, &t("Tamanho dos ícones"), "", Controle::Segmentado(&refs, i)) { gravar_pref("area.iconePx", Value::Null); gravar_pref("area.tamanho", json!(tamanhos[n])) }
            let ordens = ["nome", "tamanho", "tipo", "data"];
            let rotulos = vec![t("Nome"), t("Tamanho"), t("Tipo de item"), t("Data de modificação")];
            let i = ordens.iter().position(|x| *x == s("ordenar", "nome")).unwrap_or(0);
            if let Resposta::Escolheu(n) = k.linha(SORT_VARIANT, &t("Classificar por"), &t("Pastas sempre primeiro"), Controle::Selecao(&rotulos, i)) { gravar_pref("area.ordenar", json!(ordens[n])); gravar_pref("area.posicoes", json!({})) }
            if let Resposta::Ligou(v) = k.linha(VIEW_DASHBOARD, &t("Organizar ícones automaticamente"), &t("Mantém tudo em colunas a partir do canto; desligado, você arrasta para onde quiser"), Controle::Interruptor(b("automatico", false))) {
                gravar_pref("area.automatico", json!(v));
                if v { gravar_pref("area.posicoes", json!({})) }
            }
            if let Resposta::Ligou(v) = k.linha(BORDER_ALL, &t("Alinhar ícones à grade"), "", Controle::Interruptor(b("grade", true))) { gravar_pref("area.grade", json!(v)) }
            if let Resposta::Ligou(v) = k.linha(EYE_OUTLINE, &t("Mostrar arquivos ocultos"), &t("Os que começam com ponto"), Controle::Interruptor(b("ocultos", false))) { gravar_pref("area.ocultos", json!(v)) }
        });

        // pasta escolhida no seletor de arquivos
        if let Some((0, o)) = self.escolher.pronta().map(|x| x.clone()) {
            let p = o.lines().next().unwrap_or("").trim().trim_start_matches("file://").to_string();
            if !p.is_empty() { gravar_pref("area.pasta", json!(p)); gravar_pref("area.posicoes", json!({})) }
            self.escolher = Tarefa::vazia();
        }
        k.secao(&t("Onde ficam"));
        k.cartao("onde", |k| {
            let desc = format!("{}{}", curto(&atual), if pasta_pref.is_empty() { t(" · a pasta “Área de trabalho” do sistema (xdg-user-dir)") } else { String::new() });
            let escolher = t("Escolher…");
            let we = k.largura(&escolher, T_CORPO, true) + 32.0;
            let area = k.linha_area(FOLDER_HOME, &t("Pasta da área de trabalho"), &desc, we + 80.0);
            let y = area.y + (area.h - 32.0) / 2.0;
            let mut x = area.dir() - 36.0;
            if k.botao_em(ret(x, y, 36.0, 32.0), "", OPEN_IN_NEW, Tipo::Fantasma) { soltar(&["xdg-open", &atual]) }
            x -= 40.0;
            if !pasta_pref.is_empty() && k.botao_em(ret(x, y, 36.0, 32.0), "", BACKUP_RESTORE, Tipo::Fantasma) { gravar_pref("area.pasta", json!("")); gravar_pref("area.posicoes", json!({})) }
            if k.botao_em(ret(area.x, y, we, 32.0), &escolher, '\0', Tipo::Normal) && !self.escolher.rodando() {
                self.escolher = rodar(&["simba-file-select", "--title", &t("Pasta da área de trabalho"), "--directory"]);
            }
            let telas = self.telas.pronta().cloned().unwrap_or_default();
            let mut valores = vec![String::new()];
            valores.extend(telas.iter().cloned());
            valores.push("*".into());
            let mut rotulos = vec![t("Tela principal")];
            rotulos.extend(telas);
            rotulos.push(t("Todas as telas"));
            let i = valores.iter().position(|v| *v == s("tela", "")).unwrap_or(0);
            if let Resposta::Escolheu(n) = k.linha(MONITOR, &t("Tela com os ícones"), &t("O menu do botão direito funciona em todas"), Controle::Selecao(&rotulos, i)) { gravar_pref("area.tela", json!(valores[n])) }
        });

        k.secao(&t("Menu do botão direito"));
        k.cartao("menu", |k| {
            if k.linha(CURSOR_DEFAULT, &t("Clique com o botão direito num espaço vazio da área de trabalho"),
                &t("Exibir, classificar, atualizar, novo, colar, abrir no terminal, trocar o papel de parede e abrir estas configurações. Num ícone: abrir, copiar, recortar, renomear, excluir e propriedades."),
                Controle::Botao(&t("Mostrar"), Tipo::Normal)) == Resposta::Clicou { soltar(&["simba-barra", "area-menu"]) }
        });
    }
}
