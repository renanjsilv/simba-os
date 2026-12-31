//! Interface imediata: quem desenha também diz o que cada pedaço faz ao ser tocado.

use crate::{bandeja::Opcao, dados::Tema, compositor::Janela, tela::*};

#[derive(Clone, PartialEq, Debug)]
pub enum Acao {
    Nada, Fechar, FecharSub,
    // barra
    Iniciar, Tarefa(usize), Icone(usize), Seta, Atualizar, Central, Relogio, Area(i64), Item(&'static str), Ind(&'static str), Revela,
    // comuns
    Cmd(Vec<String>), Focar(Janela), FecharJanelas(Vec<Janela>), Novo(String), FixarBarra(String, bool),
    Opcao(usize, i32), Sub(usize, String, Vec<Opcao>),
    // Menu Iniciar
    App(String), Resultado(usize), Pagina(Pagina), FixarInicio(String, bool), Frente(String), Ini(&'static str), Cat(usize), Trocar(String), Energia, Pedir(&'static str),
    // central e calendário
    Ligar(&'static str), Volume, Brilho, Mudo, Mes(i32), Pag(Folha), Midia(String, &'static str), Som(&'static str, String, String),
    Rede { nome: String, salva: bool, usa: bool, senha: bool }, Conectar(String), Desligar(String), Aparelho(String, bool),
    // notificações e prévias
    Colar(usize), SoCopiar(usize), TirarCopia(usize), LimparCopias, EsvaziarCopias, NaoLimpar,
    Aviso(u32), FecharAviso(u32), Nuvem(&'static str),
    // área de trabalho
    MenuLinha(bool, usize), Id(&'static str), Hist(usize), TirarHist(usize), LimparHist, Silencio, FecharJanela(Janela), Remover(String),
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Pagina { Inicio, Todos, Recentes }
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Folha { Geral, Wifi, Bt, Som }

pub struct Ui<'a, 'b> {
    pub t: &'a mut Tela<'b>,
    pub zonas: &'a mut Vec<(Ret, Acao)>,
    pub mouse: Option<(f32, f32)>,
    pub apertado: bool,
    pub c: &'a Tema,
}
impl Ui<'_, '_> {
    /// Registra a área tocável; diz se o mouse está nela.
    pub fn zona(&mut self, r: Ret, a: Acao) -> bool {
        let r = self.t.corte.map_or(r, |k| r.cruza(&k));
        if r.w <= 0.0 || r.h <= 0.0 { return false }
        self.zonas.push((r, a));
        self.mouse.is_some_and(|m| r.tem(m))
    }
    /// Área tocável com o fundo que acende.
    pub fn toque(&mut self, r: Ret, raio: f32, a: Acao) -> bool {
        let em = self.zona(r, a);
        if em { let c = self.c.texto.alfa(if self.apertado { 0.16 } else { 0.09 }); self.t.caixa(r, raio, c) }
        em
    }
    pub fn texto(&mut self, s: &str, px: f32, c: Cor, r: Ret) -> f32 { self.t.texto(s, px, false, c, r, Al::Esq) }
    pub fn cartao(&mut self, r: Ret, raio: f32) { self.cartao_alfa(r, raio, 1.0) }
    pub fn cartao_alfa(&mut self, r: Ret, raio: f32, alfa: f32) { let f = self.c.cartao().alfa(alfa); self.cartao_de(r, raio, f, true) }
    pub fn cartao_de(&mut self, r: Ret, raio: f32, fundo: Cor, borda: bool) {
        // sombra curta: três camadas bastam para descolar do fundo
        for (i, a) in [(4.0, 0.06), (3.0, 0.12), (2.0, 0.20), (1.0, 0.30)] { self.t.borda(ret(r.x - i, r.y - i, r.w + 2.0 * i, r.h + 2.0 * i), raio + i, Cor(0, 0, 0, 255).alfa(a)) }
        self.t.caixa(r, raio, fundo);
        if borda { let l = self.c.texto.alfa(0.14); self.t.borda(r, raio, l) }
        self.zona(r, Acao::Nada);
    }
}
