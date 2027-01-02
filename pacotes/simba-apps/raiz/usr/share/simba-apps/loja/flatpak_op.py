#!/usr/bin/env python3
"""flatpak_op.py instalar|atualizar <app> system|user — a transação do Flatpak contando o que faz.

O `flatpak --noninteractive` não diz porcentagem nenhuma. Aqui, uma linha JSON por novidade:
{"n": bytes, "total": bytes, "etapa": 1 baixar | 2 instalar, "parte": 1, "partes": 3}.
Processo separado: cancelar = terminar o processo. Sai com 3 se a biblioteca não existe (a Loja
usa então o comando `flatpak`)."""
import json
import sys
import time
import warnings

try:
    import gi
    gi.require_version("Flatpak", "1.0")
    from gi.repository import Flatpak, GLib
except (ImportError, ValueError):
    sys.exit(3)
warnings.simplefilter("ignore")   # avisos do PyGObject não vão para os detalhes que a pessoa lê


def diz(**k):
    print(json.dumps(k), flush=True)


def alvo(inst, acao, app):
    if acao == "atualizar":
        return inst.get_current_installed_app(app, None).format_ref()
    arq = Flatpak.get_default_arch()
    ramo = inst.get_remote_by_name("flathub", None).get_default_branch()
    ramos = [r for r in (ramo, "stable") if r]
    try:
        inst.fetch_remote_ref_sync("flathub", Flatpak.RefKind.APP, app, arq, ramos[0], None)
        return f"app/{app}/{arq}/{ramos[0]}"
    except GLib.Error:   # só existe em outro ramo
        for r in inst.list_remote_refs_sync("flathub", None):
            if r.get_kind() == Flatpak.RefKind.APP and r.get_name() == app and r.get_arch() == arq:
                return r.format_ref()
        raise


def main(acao, app, onde):
    inst = Flatpak.Installation.new_user(None) if onde == "user" else Flatpak.Installation.new_system(None)
    inst.set_no_interaction(True)
    t = Flatpak.Transaction.new_for_installation(inst, None)
    t.set_no_interaction(True)
    t.add_default_dependency_sources()
    ref = alvo(inst, acao, app)
    if acao == "atualizar":
        t.add_update(ref, None, None)
    else:
        t.add_install("flathub", ref, None)
    est = {"ops": [], "pesos": [], "i": 0, "feito": 0, "ult": 0.0}

    def pronta(_t):
        est["ops"] = [o.get_ref() for o in t.get_operations()]
        est["pesos"] = [max(o.get_download_size(), 1) for o in t.get_operations()]
        return True

    def conta(n, etapa):
        total = sum(est["pesos"])
        diz(n=int(min(est["feito"] + n, total)), total=total, etapa=etapa, parte=est["i"] + 1, partes=len(est["pesos"]))

    def nova(_t, op, prog):
        try:
            est["i"] = est["ops"].index(op.get_ref())
        except ValueError:
            return
        peso = est["pesos"][est["i"]]
        prog.set_update_frequency(250)

        def mudou(p):
            agora = time.monotonic()
            f = min(p.get_progress(), 100) / 100
            if agora - est["ult"] >= 0.2 or f >= 1:
                est["ult"] = agora
                conta(peso * f, 2 if f >= 1 else 1)
        prog.connect("changed", mudou)
        conta(0, 1)

    def feita(_t, op, _c, _r):
        if op.get_ref() in est["ops"]:
            est["feito"] += est["pesos"][est["ops"].index(op.get_ref())]
            conta(0, 2)

    def erro(_t, op, e, detalhes):
        print(f"{op.get_ref()}: {e.message}", flush=True)
        # uma extensão opcional que falha não derruba o app (o mesmo que o comando faz)
        # (`detalhes` nem sempre chega certo no Python: extensão = pedaço de outro ref já na lista)
        nome = op.get_ref().split("/")[1]
        extensao = any(nome.startswith(r.split("/")[1] + ".") for r in est["ops"] if r != op.get_ref())
        return extensao or bool(int(detalhes) & int(Flatpak.TransactionErrorDetails.NON_FATAL))

    t.connect("ready", pronta)
    t.connect("new-operation", nova)
    t.connect("operation-done", feita)
    t.connect("operation-error", erro)
    try:
        t.run(None)
    except GLib.Error as e:
        print(e.message, flush=True)
        return 1
    return 0


if __name__ == "__main__":
    try:
        sys.exit(main(*sys.argv[1:4]))
    except GLib.Error as e:
        if e.matches(Flatpak.Error.quark(), Flatpak.Error.ALREADY_INSTALLED):
            sys.exit(0)   # já está lá: era o que a pessoa queria
        print(e.message, flush=True)
        sys.exit(1)
