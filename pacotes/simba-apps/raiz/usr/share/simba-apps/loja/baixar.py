"""Baixa um arquivo em pedaços, por várias conexões e de vários endereços iguais ao mesmo tempo.

Cada conexão pega o próximo pedaço da fila: servidor rápido leva mais, lento leva menos, com erro
sai. No fim, quem está livre refaz os pedaços que ainda não chegaram, e vale o primeiro a chegar.
Não confere o conteúdo: quem chama confere o sha256."""
import http.client
import os
import threading
import time
import urllib.parse

PEDACO = 4 * 1024 * 1024
MINIMO = 8 * 1024 * 1024      # menor que isso, uma conexão só já é rápida
CONEXOES = 6                  # no total
POR_SERVIDOR = 3
ESPERA = 12                   # s sem resposta
QUEDA = 40                    # s sem chegar nada (Wi-Fi caiu): continua de onde parou se voltar antes


def _abrir(url):
    u = urllib.parse.urlsplit(url)
    classe = http.client.HTTPSConnection if u.scheme == "https" else http.client.HTTPConnection
    return classe(u.netloc, timeout=ESPERA), urllib.parse.quote(u.path, safe="/%") + (f"?{u.query}" if u.query else "")


def _pedir(con, caminho, ua, a, b):
    """Pede os bytes a..b; devolve (resposta, tamanho total do arquivo)."""
    con.request("GET", caminho, headers={"User-Agent": ua, "Range": f"bytes={a}-{b}", "Accept-Encoding": "identity"})
    r = con.getresponse()
    faixa = r.getheader("Content-Range") or ""
    if r.status != 206 or not faixa.startswith(f"bytes {a}-") or not faixa.rpartition("/")[2].isdigit():
        raise OSError(f"sem pedaços ({r.status})")
    return r, int(faixa.rpartition("/")[2])


def em_pedacos(urls, destino, ua, progresso=None, cancelado=lambda: False):
    """True se baixou tudo em `destino`; False se este arquivo não dá (o chamador usa outro jeito).
    Levanta InterruptedError se cancelado."""
    total = 0
    for u in urls:   # o tamanho, pelo primeiro que responder
        con = None
        try:
            con, cam = _abrir(u)
            total = _pedir(con, cam, ua, 0, 0)[1]
            break
        except (OSError, http.client.HTTPException):
            if cancelado():
                raise InterruptedError from None
        finally:
            if con:
                con.close()
    if total < MINIMO:
        return False
    n = (total + PEDACO - 1) // PEDACO
    trava, livres, prontos, baixados = threading.Lock(), list(range(n)), set(), [0] * n
    parar = threading.Event()
    fd = os.open(destino, os.O_RDWR | os.O_CREAT | os.O_TRUNC, 0o644)

    def proximo(ultimo):
        with trava:
            if livres:
                return livres.pop(0)
            faltam = [i for i in range(n) if i not in prontos and i != ultimo]
            return min(faltam, key=lambda i: baixados[i], default=None)   # reforço no fim

    def trabalhar(url):
        con, i = None, None
        try:
            con, cam = _abrir(url)
            while not parar.is_set():
                i = proximo(None)
                if i is None:
                    return
                a = i * PEDACO
                fim = min(a + PEDACO, total)
                r, t = _pedir(con, cam, ua, a, fim - 1)
                if t != total:
                    return   # espelho com outra versão do arquivo
                p = a
                while p < fim:
                    if parar.is_set() or i in prontos:
                        break
                    b = r.read1(min(128 * 1024, fim - p))
                    if not b:
                        raise OSError("cortou")
                    with trava:
                        if parar.is_set() or i in prontos:   # o arquivo já pode estar conferido e fechado
                            break
                        os.pwrite(fd, b, p)
                    p += len(b)
                    baixados[i] = max(baixados[i], p - a)
                if p == fim:
                    r.read()
                    with trava:
                        prontos.add(i)
                elif not parar.is_set():   # outro chegou antes: esta resposta ficou pela metade
                    con.close()
                    con, cam = _abrir(url)
                i = None
        except (OSError, http.client.HTTPException):
            pass
        finally:
            if con:
                con.close()
            with trava:
                if i is not None and i not in prontos and i not in livres:
                    livres.insert(0, i)   # o que ele não terminou volta para a fila

    fios, visto, quando, leva = [], 0, time.monotonic(), 0.0
    try:
        k = min(CONEXOES, POR_SERVIDOR * len(urls), n)
        while len(prontos) < n:
            if cancelado():
                raise InterruptedError
            agora, feito = time.monotonic(), sum(baixados)
            if feito != visto:
                visto, quando = feito, agora
            elif agora - quando > QUEDA:
                return False
            if agora >= leva and not any(f.is_alive() for f in fios):
                fios = [threading.Thread(target=trabalhar, args=(urls[j % len(urls)],), daemon=True) for j in range(k)]
                for f in fios:
                    f.start()
                leva = agora + 2   # todas caíram? tenta de novo daqui a pouco
            if progresso:
                progresso(feito, total)
            time.sleep(0.1)
        if progresso:
            progresso(total, total)
        return True
    finally:
        with trava:   # daqui em diante ninguém escreve; conexão parada numa leitura sai sozinha
            parar.set()
            os.close(fd)
