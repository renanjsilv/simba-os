"""Mais de uma conta no mesmo agente (Claude Code e Codex/ChatGPT).

A conta principal é a de sempre (~/.claude, ~/.codex) e nunca é tocada aqui. Cada conta a mais
é um agente próprio na lista ("claude-2", "codex-2"), com modelo, ordem e limite de uso dela, e
uma pasta de configuração só dela, pelo caminho oficial de cada CLI (CLAUDE_CONFIG_DIR e
CODEX_HOME). Só o login é separado: ajustes, skills e sessões são atalhos para a pasta principal.
"""
import base64
import json
import os
from pathlib import Path
import re
import shutil

HOME = Path.home()
PASTA = HOME / ".local/share/agentes/contas"   # fora da ISO (gerar-iso/excluir-logins.txt)

SUPORTA = {
    "claude": {"env": "CLAUDE_CONFIG_DIR", "principal": ".claude", "login": ".credentials.json",
               "pastas": ("projects", "skills", "plugins", "agents", "commands", "themes"),
               "arquivos": ("settings.json", "CLAUDE.md")},
    "codex": {"env": "CODEX_HOME", "principal": ".codex", "login": "auth.json",
              "pastas": ("sessions", "skills", "prompts"),
              "arquivos": ("config.toml", "AGENTS.md")},
}
_ID = re.compile(r"(%s)-\d+" % "|".join(SUPORTA))


def base(a):
    """'claude-2' → 'claude'; os outros ids voltam iguais (vale também para conta já removida)."""
    m = _ID.fullmatch(str(a or ""))
    return m.group(1) if m else a


def eh_extra(a):
    return base(a) != a


def _ler():
    try:
        d = json.loads((PASTA / "contas.json").read_text())
        return d if isinstance(d, dict) and isinstance(d.get("contas"), dict) else {"contas": {}}
    except (OSError, ValueError):
        return {"contas": {}}


def _gravar(d):
    PASTA.mkdir(parents=True, exist_ok=True)
    PASTA.chmod(0o700)
    tmp = PASTA / "contas.json.tmp"
    tmp.write_text(json.dumps(d, ensure_ascii=False, indent=1))
    tmp.replace(PASTA / "contas.json")


def registrar(agentes):
    """Deixa em `agentes` (dicionário de definições) exatamente as contas extras que existem."""
    contas = {a: n for a, n in _ler()["contas"].items() if eh_extra(a) and base(a) in agentes}
    for a in [a for a in agentes if eh_extra(a) and a not in contas]:
        agentes.pop(a, None)
    for a, nome in contas.items():
        b = base(a)
        info = dict(agentes[b], nome=f"{agentes[b]['nome']} · {nome}", contaNome=nome,
                    conta=[str(PASTA / a / SUPORTA[b]["login"])])
        if agentes.get(a) != info:
            agentes[a] = info


def criar(b, nome=""):
    """Cria uma conta a mais (ainda sem login) do agente `b`; devolve o id dela."""
    d = _ler()
    # o número nunca é reaproveitado: conversas antigas continuam apontando para a conta certa
    n = max([int(d.get("ultimo", {}).get(b, 1))]
            + [int(a.rsplit("-", 1)[1]) for a in d["contas"] if base(a) == b]) + 1
    a = f"{b}-{n}"
    d["contas"][a] = _nome_livre(d, b, nome.strip() or f"Conta {n}")
    d.setdefault("ultimo", {})[b] = n
    _gravar(d)
    preparar(a)
    return a


def _nome_livre(d, b, nome, menos=None):
    usados = {v for k, v in d["contas"].items() if base(k) == b and k != menos}
    final, i = nome, 2
    while final in usados:
        final, i = f"{nome} ({i})", i + 1
    return final


def renomear(a, nome):
    d = _ler()
    if a in d["contas"] and nome.strip():
        d["contas"][a] = _nome_livre(d, base(a), nome.strip(), menos=a)
        _gravar(d)


def remover(a):
    """Apaga o login e a pasta da conta extra (os atalhos somem; o que eles apontam fica)."""
    if not eh_extra(a):
        return False
    pasta = PASTA / a
    if pasta.is_dir() and not pasta.is_symlink():
        shutil.rmtree(pasta)
    d = _ler()
    d["contas"].pop(a, None)
    _gravar(d)
    return True


def preparar(a):
    """Cria a pasta da conta e os atalhos que faltarem. Nunca troca algo que já existe."""
    b = base(a)
    info, pasta = SUPORTA[b], PASTA / a
    principal = HOME / info["principal"]
    pasta.mkdir(parents=True, exist_ok=True)
    pasta.chmod(0o700)
    for nome in info["pastas"]:
        (principal / nome).mkdir(parents=True, exist_ok=True)
    for nome in info["pastas"] + info["arquivos"]:
        destino = pasta / nome
        if (principal / nome).exists() and not destino.exists() and not destino.is_symlink():
            destino.symlink_to(principal / nome)
    if b == "claude" and not (pasta / ".claude.json").exists():
        # o que o Claude Code guarda fora da pasta: só apresentação e servidores MCP, nunca a conta
        try:
            geral = json.loads((HOME / ".claude.json").read_text())
            geral = {k: geral[k] for k in ("hasCompletedOnboarding", "theme", "mcpServers") if k in geral}
        except (OSError, ValueError, TypeError):
            geral = {}
        with open(os.open(pasta / ".claude.json", os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600), "w") as f:
            json.dump(geral, f)
    return pasta


def ambiente(a):
    """Variáveis que fazem a CLI usar esta conta ({} na conta principal)."""
    if not eh_extra(a):
        return {}
    return {SUPORTA[base(a)]["env"]: str(preparar(a))}


def identidade(a):
    """(e-mail, chave da conta) de quem está logado; ("", "") se não der para saber."""
    b = base(a)
    try:
        if b == "claude":
            arq = PASTA / a / ".claude.json" if eh_extra(a) else HOME / ".claude.json"
            c = json.loads(arq.read_text()).get("oauthAccount") or {}
            # a mesma pessoa pode ter a conta pessoal e a da empresa no mesmo e-mail
            chave = f"{c.get('accountUuid', '')}/{c.get('organizationUuid', '')}"
            return c.get("emailAddress") or "", chave if len(chave) > 1 else ""
        if b == "codex":
            arq = (PASTA / a if eh_extra(a) else HOME / ".codex") / "auth.json"
            t = json.loads(arq.read_text()).get("tokens") or {}
            corpo = (t.get("id_token") or "").split(".")[1]
            dados = json.loads(base64.urlsafe_b64decode(corpo + "=" * (-len(corpo) % 4)))
            email = dados.get("email") or ""
            conta = t.get("account_id") or ""
            return email, f"{email}/{conta}" if email or conta else ""
    except (OSError, ValueError, IndexError, AttributeError, TypeError):
        pass
    return "", ""


def repetida(a, agentes):
    """Outro agente da lista que já está logado nesta mesma conta (ou None)."""
    chave = identidade(a)[1]
    if not chave:
        return None
    return next((x for x in agentes if x != a and base(x) == base(a) and identidade(x)[1] == chave), None)
