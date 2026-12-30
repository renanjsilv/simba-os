"""Login sem terminal: o motor entende o que cada programa escreve (falas gravadas dos logins de verdade)."""
import os
from pathlib import Path
import sys
import tempfile
import time
import unittest

RAIZ = Path(__file__).resolve().parents[2] / "pacotes/simba-apps/raiz/usr"
sys.path.insert(0, str(RAIZ / "share/simba-apps/agentes"))
import login_motor as L  # noqa: E402

CLIS = {
    # abre um endereço e escreve outro (o que mostra o código); recusa código sem "#"
    "claude": r'''printf 'Opening browser to sign in…\r\n'; "$BROWSER" 'https://claude.com/cai/oauth/authorize?a=1&redirect_uri=http%3A%2F%2Flocalhost'
printf "If the browser didn't open, visit:\r\n  \033[34mhttps://claude.ai/oauth/authorize?b=2\033[39m\r\nPaste code here if prompted > "
while read x; do case "$x" in *#*) exit 0;; *) printf "That doesn't look like the full code. Copy all of it, including the # in the middle.\r\nPaste code here if prompted > ";; esac; done''',
    "codex": r'''if [ "$2" = --with-api-key ]; then read k; [ "$k" = sk-certa-123 ] && exit 0; echo "Bad key: $k"; exit 1; fi
printf "Open this link\r\n   \033[94mhttps://auth.openai.com/codex/device\033[0m\r\n\r\n2. Enter this one-time code \033[90m(expires in 15 minutes)\033[0m\r\n   \033[94mV7Q2-K0NM0\033[0m\r\n"; sleep 30''',
    "grok": r'''xdg-open 'https://accounts.x.ai/oauth2/device?user_code=43QR-P7M7'
printf 'Confirm this code in your browser:\r\n\r\n  43QR-P7M7\r\n'; sleep 30''',
    "agy": r'''printf '\033[6n'; read -r -d R pos; [ -n "$pos" ] || exit 9
printf '\033[?1049hSelect login method:\r\n > 1. Continue with Google\r\n'; read x
printf 'https://accounts.google.com/o/oauth2/auth?x=1\r\n'; "$BROWSER" 'https://accounts.google.com/o/oauth2/auth?x=1'
printf "If you aren't automatically redirected, paste the authorization code below:\r\n"; read x
printf 'Got an error: token exchange failed: invalid_grant\r\nPress any key to go back'; sleep 30''',
    "opencode": r'''echo "$@" > "$HOME/args"
printf ' ┌   Connect an integration\r\n │\r\n ◆   Enter your Groq API key\r\n │   _\r\n └\r\n'; read k
if [ "$k" = gsk_boa_12345 ]; then printf ' ◇   Connected to Groq\r\n └   Done\r\n'; else printf ' ■   Invalid key %s\r\n │\r\n └   Failed\r\n' "$k"; exit 1; fi''',
}


class Motor(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.casa = Path(self.tmp.name)
        for n, corpo in CLIS.items():
            (self.casa / n).write_text("#!/bin/bash\n" + corpo + "\n")
            (self.casa / n).chmod(0o755)
        self.ev = []
        self.sessao = None

    def tearDown(self):
        if self.sessao:
            self.sessao.parar()
            p = self.sessao._proc
            self.espera(lambda: p is None or p.poll() is not None)
        self.tmp.cleanup()

    def abrir(self, base, forma="conta", **k):
        env = dict(os.environ, HOME=str(self.casa), PATH=f"{self.casa}:/usr/bin")
        self.sessao = L.Sessao(L.comando(base, forma), env, lambda t, v: self.ev.append((t, v)), **k).iniciar()
        return self.sessao

    def espera(self, cond, limite=8):
        fim = time.monotonic() + limite
        while time.monotonic() < fim:
            if cond():
                return True
            time.sleep(0.03)
        return False

    def veio(self, *ev):
        self.assertTrue(self.espera(lambda: ev in self.ev), f"{ev} não veio: {self.ev}\n{self.sessao.texto}")

    def test_claude(self):
        s = self.abrir("claude")
        self.veio("url", "https://claude.com/cai/oauth/authorize?a=1&redirect_uri=http%3A%2F%2Flocalhost")
        self.veio("url_codigo", "https://claude.ai/oauth/authorize?b=2")
        self.veio("pede_codigo", None)
        s.enviar("errado")
        self.veio("codigo_ruim", 1)
        s.enviar(" abc#def\n")
        self.assertTrue(self.espera(lambda: any(t == "fim" for t, _ in self.ev)))
        self.assertEqual(self.ev[-1][1][0], 0)
        self.assertFalse(os.path.exists(s._dir))

    def test_codigos(self):
        self.abrir("codex", "aparelho")
        self.veio("codigo", "V7Q2-K0NM0")
        self.veio("url", "https://auth.openai.com/codex/device")
        self.sessao.parar()
        self.abrir("grok")
        self.veio("url", "https://accounts.x.ai/oauth2/device?user_code=43QR-P7M7")
        self.veio("codigo", "43QR-P7M7")

    def test_antigravity(self):
        self.abrir("agy", conferir=lambda: False)
        self.veio("url", "https://accounts.google.com/o/oauth2/auth?x=1")
        self.veio("pede_codigo", None)
        self.sessao.enviar("x")
        self.veio("fim", (1, "token exchange failed: invalid_grant"))

    def test_antigravity_entrou(self):
        self.abrir("agy", conferir=lambda: True)
        self.veio("conectado", None)
        self.assertTrue(self.espera(lambda: self.sessao._proc.poll() is not None), "fecha o programa")

    def test_chaves(self):
        self.abrir("opencode", "chave:groq", chave="gsk_boa_12345")
        self.assertTrue(self.espera(lambda: any(t == "fim" for t, _ in self.ev)))
        self.assertEqual(self.ev[-1][1][0], 0, self.sessao.texto)
        self.assertNotIn("gsk", (self.casa / "args").read_text())       # nunca na linha de comando
        self.abrir("opencode", "chave:groq", chave="gsk_ruim_99999")
        self.veio("fim", (1, "Invalid key •••"))
        self.abrir("codex", "chave", chave="sk-certa-123")
        self.assertTrue(self.espera(lambda: self.ev[-1] != ("fim", (1, "Invalid key •••"))))
        self.assertEqual(self.ev[-1][1][0], 0)

    def test_parar_e_sem_programa(self):
        s = self.abrir("grok")
        self.veio("codigo", "43QR-P7M7")
        n = len(self.ev)
        s.parar()
        self.assertTrue(self.espera(lambda: s._proc.poll() is not None and s._fd is None))
        self.assertEqual(len(self.ev), n)                                # desistir não vira erro na tela
        (self.casa / "grok").unlink()
        env = dict(os.environ, HOME=str(self.casa), PATH=str(self.casa) + ":/nada")
        self.sessao = L.Sessao(["grok"], env, lambda t, v: self.ev.append((t, v))).iniciar()
        self.assertTrue(self.espera(lambda: self.ev[-1][0] == "fim" and self.ev[-1][1][0] == 127))

    def test_pedacos(self):
        self.assertEqual(L.URL.findall("veja https://a.com/x"), [])           # ainda chegando
        self.assertEqual(L.URL.findall("veja https://a.com/x?y=1\n"), ["https://a.com/x?y=1"])
        for t in ("●   Enter code: BDDH-RLPL\n", "one-time code (x)\n   V7Q2K-K0NM0 \n"):
            self.assertIn(L.CODIGO.search(t).group(1), ("BDDH-RLPL", "V7Q2K-K0NM0"))

    def test_provedor_invalido(self):
        for ruim in ("chave:--x", "chave:a b", "chave:"):
            with self.assertRaises(ValueError):
                L.comando("opencode", ruim)
        self.assertEqual(L.comando("opencode", "chave:openai")[-2:], ["--method", "key"])


if __name__ == "__main__":
    unittest.main()
