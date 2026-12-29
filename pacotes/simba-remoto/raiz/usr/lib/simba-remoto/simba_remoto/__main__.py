"""simba-remoto [--segundo-plano] [--servidor] [--aceitar-tudo] [--sem-lan] [-v] [CODIGO]

--segundo-plano: liga só o servidor e o ícone da bandeja (início junto com o sistema)."""
import os
import sys


def configurar_log(nivel=None):
    """Terminal + ~/.local/state/simba-remoto/simba-remoto.log (1 MB, guarda 2 anteriores)."""
    import logging
    import logging.handlers
    import os
    from pathlib import Path
    nivel = nivel or logging.INFO
    fmt = logging.Formatter("%(asctime)s %(name)s %(levelname)s %(message)s")
    raiz = logging.getLogger()
    raiz.setLevel(nivel)
    if sys.stderr is not None:
        h = logging.StreamHandler()
        h.setFormatter(fmt)
        raiz.addHandler(h)
    try:
        d = Path(os.environ.get("XDG_STATE_HOME", Path.home() / ".local/state")) / "simba-remoto"
        d.mkdir(parents=True, exist_ok=True)
        h = logging.handlers.RotatingFileHandler(d / "simba-remoto.log", maxBytes=1_000_000,
                                                 backupCount=2, encoding="utf-8")
        h.setFormatter(fmt)
        raiz.addHandler(h)
    except OSError:
        pass
    for n in ("aioice", "aiortc"):
        logging.getLogger(n).setLevel(logging.WARNING)


def main():
    args = sys.argv[1:]
    if "--bandeja" in args:
        from .bandeja import main as bandeja_main
        bandeja_main()
        return
    if "--arquivos" in args or "--arquivos-pedido" in args:
        from . import rede_linux
        (rede_linux.pedido if "--arquivos-pedido" in args else rede_linux.main)()
        return
    if "--servidor" in args or "--aceitar-tudo" in args:
        import asyncio
        import logging
        from .host import Servidor
        configurar_log(logging.DEBUG if "-v" in args else logging.INFO)

        async def aprovar(info):
            log = __import__("logging").getLogger("simba-remoto")
            log.info("pedido de %s (%s, foto %s)", info.get("nome"), info.get("so"),
                     f"{len(info['foto'])} bytes" if info.get("foto") else "não")
            if os.environ.get("SIMBA_REMOTO_TESTE_SO_VER"):
                return {"aceito": True, "controle": False, "sempre": False}
            return {"aceito": "--aceitar-tudo" in args, "controle": True,
                    "sempre": bool(os.environ.get("SIMBA_REMOTO_TESTE_SEMPRE"))}

        async def rodar():
            s = Servidor(aprovar=aprovar)
            print("Código deste PC:", s.cfg["codigo"], flush=True)
            await s.iniciar()
            if "--sem-lan" in args and getattr(s, "lan", None):
                s.lan.fechar()
                s.lan = None
            await asyncio.Event().wait()
        asyncio.run(rodar())
    else:
        from .app import main as app_main
        alvo = None
        for a in args:
            digitos = "".join(c for c in a if c.isdigit())
            if len(digitos) == 9:
                alvo = digitos
                break
        app_main(codigo_alvo=alvo, segundo_plano="--segundo-plano" in args)


if __name__ == "__main__":
    main()
