"""Backup da conta com o Google Drive cheio: a rodada do timer não tenta enviar de novo
enquanto a cota continuar esgotada (antes passava ~5 min enviando a cada 5 min para falhar).
Tudo com HOME temporário e o rclone trocado por falsos; nada vai para a rede."""
import atexit
import os
from pathlib import Path
import shutil
import sys
import tempfile
import time
import types
import unittest

CONTA = Path(__file__).resolve().parents[2] / "pacotes/simba-apps/raiz/usr/share/simba-apps/conta"
_TMP = Path(tempfile.mkdtemp(prefix="conta-teste-"))
atexit.register(shutil.rmtree, _TMP, True)
# Isola de verdade: só CONTA_HOME não basta, o envio iria para o Drive real da máquina.
os.environ["CONTA_HOME"] = str(_TMP / "home")
os.environ["CONTA_REMOTO"] = str(_TMP / "remoto")
_RCLONE = _TMP / "rclone-falso"
_RCLONE.write_text("#!/bin/sh\necho \"rclone chamado no teste: $*\" >&2\nexit 99\n")
_RCLONE.chmod(0o755)
os.environ["CONTA_RCLONE"] = str(_RCLONE)
sys.path.insert(0, str(CONTA))
sys.path.insert(0, str(CONTA.parents[0] / "idiomas"))

import conta as C  # noqa: E402

assert C.rclone_bin() == str(_RCLONE) and not C.remoto_base().startswith("conta-gdrive"), "teste não isolado"

# como o rclone devolve hoje nesta máquina: `used` já inclui a lixeira; acima do limite
CHEIA = {"total": 15 << 30, "used": 26 << 30, "other": 43 << 30, "trashed": 2 << 30}
VAZIA = {"total": 15 << 30, "used": 1 << 30, "other": 0, "trashed": 0, "free": 14 << 30}
MB = 1 << 20


class DriveCheio(unittest.TestCase):
    def setUp(self):
        C.ESTADO.parent.mkdir(parents=True, exist_ok=True)
        C.ESTADO.unlink(missing_ok=True)
        # backup das configurações recente: a rodada do timer só envia as pastas (falsas)
        C.salvar_estado(ultimo_backup_config=C.datetime.datetime.now().astimezone().isoformat())
        self.cota = CHEIA
        self.cota_velha = False          # True = `about` falhou e obter_cota_drive deu o cache
        self.envios = 0
        self.avisos = []
        fakes = dict(
            conectado=lambda: True, precisa_escolher=lambda: False,
            config=lambda: {"categorias": {"pastas": True}, "escolha_feita": True},
            atualizar_pasta_local=lambda: None, esta_pausado=lambda: (False, None),
            rede_limitada=lambda: False, puxar_alteracoes_remotas=lambda **k: None,
            aplicar_brave_se_pendente=lambda: None, pode_enviar=lambda: True,
            _atualizar_timer=lambda: None, encerrar_envio=lambda: None,
            obter_cota_drive=self._cota,
            avisar=lambda titulo, corpo="", urgente=False: self.avisos.append(titulo),
            sincronizar_pastas=self._enviar,
        )
        self._orig = {k: getattr(C, k) for k in fakes}
        for k, v in fakes.items():
            setattr(C, k, v)

    def tearDown(self):
        for k, v in self._orig.items():
            setattr(C, k, v)

    def _cota(self, forcado=False, somente_cache=False):
        ts = 0 if (self.cota_velha and not somente_cache) else time.time()
        return dict(self.cota, timestamp=ts)

    def _enviar(self, c, silencioso):
        self.envios += 1
        if C.cota_esgotada(self.cota) or self.cota.get("precisa", 0) > C.espaco_livre(self.cota):
            return False, "googleapi: Error 403: The user's Drive storage quota has been exceeded., storageQuotaExceeded"
        return True, ""

    def rodar(self, silencioso=True):
        return C._sincronizar(types.SimpleNamespace(silencioso=silencioso, substituir=False, forcar=False))

    def test_timer_para_de_tentar_enquanto_cheio(self):
        self.assertEqual(self.rodar(), 0)               # 1ª falha: avisa; timer não fica "falho"
        self.assertEqual(self.envios, 1)
        self.assertTrue(C.estado()["drive_cheio"])
        self.assertEqual(len(self.avisos), 1)
        for _ in range(5):                               # rodadas seguintes: nem tenta, sem erro
            self.assertEqual(self.rodar(), 0)
        self.assertEqual(self.envios, 1)
        self.assertEqual(len(self.avisos), 1)            # sem repetir o aviso a cada 5 min

    def test_aviso_repete_depois_do_intervalo(self):
        self.rodar()
        C.salvar_estado(aviso_drive_cheio=time.time() - C.AVISAR_CHEIO_INTERVALO - 1)
        self.assertEqual(self.rodar(), 0)
        self.assertEqual(self.envios, 1)
        self.assertEqual(len(self.avisos), 2)

    def test_volta_sozinho_quando_libera_espaco(self):
        self.rodar()
        self.cota = VAZIA
        self.assertEqual(self.rodar(), 0)
        self.assertEqual(self.envios, 2)
        self.assertFalse(C.estado()["drive_cheio"])

    def test_manual_sempre_tenta(self):
        self.rodar()
        self.assertEqual(self.rodar(silencioso=False), 1)   # manual: erro aparece no terminal
        self.assertEqual(self.envios, 2)

    def test_cota_esgotada(self):
        self.assertTrue(C.cota_esgotada(CHEIA))
        self.assertFalse(C.cota_esgotada(VAZIA))
        self.assertFalse(C.cota_esgotada({}))            # sem resposta do Drive: não bloqueia
        # lixeira não conta duas vezes: `used` já a inclui; 1 GB livre não está esgotado
        self.assertFalse(C.cota_esgotada({"total": 15 << 30, "used": 14 << 30, "other": 0,
                                          "trashed": 1800 * MB, "free": 1 << 30}))
        self.assertTrue(C.cota_esgotada({"total": 15 << 30, "used": 15 << 30, "other": 0, "trashed": 0}))

    def test_pouco_espaco_liberado_nao_retenta(self):
        # sobra 300 MB, o envio precisa de 500 MB: o upload falha sem ocupar cota
        self.cota = {"total": 15 << 30, "used": 0, "other": 0, "free": 300 * MB, "precisa": 500 * MB}
        self.assertEqual(self.rodar(), 0)
        self.assertEqual(self.rodar(), 0)
        self.assertEqual(self.envios, 1)                 # free igual ao da falha: não tenta
        self.cota = dict(self.cota, free=700 * MB)       # liberou mais 400 MB
        self.assertEqual(self.rodar(), 0)
        self.assertEqual(self.envios, 2)
        self.assertFalse(C.estado()["drive_cheio"])

    def test_cache_velho_nao_trava(self):
        self.rodar()
        self.cota_velha = True                           # `about` falhou: não decide pelo cache
        self.rodar()
        self.assertEqual(self.envios, 2)

    def test_retenta_de_tempos_em_tempos(self):
        self.rodar()
        C.salvar_estado(cheio_em=time.time() - C.RETENTAR_CHEIO - 1)
        self.rodar()                                     # mantém as pastas (bisync) andando
        self.assertEqual(self.envios, 2)


class ListaVazia(unittest.TestCase):
    """Só "Pastas"/"Programas" marcados: lista de configurações vazia não pode virar
    `rclone sync --delete-excluded` (moveria o backup compartilhado para a lixeira)."""

    def test_nao_sincroniza_home_com_lista_vazia(self):
        C.ESTADO.parent.mkdir(parents=True, exist_ok=True)
        C.ESTADO.unlink(missing_ok=True)
        chamadas = []

        class Proc:
            def __init__(self, args, **k):
                chamadas.append(args)

        class Acomp:
            def __init__(self, *a, **k):
                pass

            def acompanhar(self, p):
                return 0

            def erro(self):
                return ""

        fakes = dict(
            conectado=lambda: True, precisa_escolher=lambda: False,
            config=lambda: {"categorias": {"pastas": True}, "escolha_feita": True},
            atualizar_pasta_local=lambda: None, esta_pausado=lambda: (False, None),
            rede_limitada=lambda: False, puxar_alteracoes_remotas=lambda **k: None,
            aplicar_brave_se_pendente=lambda: None, pode_enviar=lambda: True,
            _atualizar_timer=lambda: None, encerrar_envio=lambda: None,
            sincronizar_pastas=lambda c, s: (True, ""), listar_arquivos=lambda c: ([], 0),
            preparar_extras=lambda c, l: {}, rc=lambda *a, **k: None, limpar_lixeira=lambda d: None,
            publicar_ferramenta=lambda: None, marcar_base_enviada=lambda: None,
            Acompanhamento=Acomp, avisar=lambda *a, **k: None,
        )
        orig = {k: getattr(C, k) for k in fakes}
        orig_popen = C.subprocess.Popen
        try:
            for k, v in fakes.items():
                setattr(C, k, v)
            C.subprocess.Popen = Proc
            r = C._sincronizar(types.SimpleNamespace(silencioso=True, substituir=False, forcar=False))
        finally:
            C.subprocess.Popen = orig_popen
            for k, v in orig.items():
                setattr(C, k, v)
        self.assertEqual(r, 0)
        self.assertFalse(any("--delete-excluded" in a for a in chamadas), chamadas)
        self.assertTrue(any(str(C.EXTRA) in a for a in chamadas))   # o resto continua


if __name__ == "__main__":
    unittest.main()
