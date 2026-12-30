"""Ponte para servidores FTP que não listam pastas pelo caminho (ftpd do Switch e outros).

Eles respondem "MLSD pasta" com uma lista vazia e só listam a pasta atual. O rclone
sempre manda o caminho, então toda pasta parecia vazia. A ponte fica entre os dois:
troca "MLSD pasta" por CWD pasta + MLSD + CWD de volta e repassa o resto sem mexer.
O rclone abre os dados no mesmo endereço dos comandos (a ponte), por isso ela também
leva a conexão de dados de cada PASV/EPSV até o servidor.

Uso: ftp_ponte.py <servidor> <porta> <comando do rclone…>
"""
import ftplib
import re
import signal
import socket
import subprocess
import sys
import threading

LISTAR = re.compile(rb"(MLSD|LIST|NLST)((?: -\w+)*) (.+)", re.I)


def precisa(servidor, porta, usuario, senha):
    """True se a listagem pelo caminho vem vazia e a de dentro da pasta não; None se não
    deu para saber (nenhuma pasta com conteúdo na raiz)."""
    with ftplib.FTP() as f:
        f.connect(servidor, porta, timeout=10)
        f.login(usuario, senha)

        def listar(cmd):
            linhas = []
            f.retrlines(cmd, linhas.append)
            # "." e ".." não contam, nem a linha "total 0" do LIST
            return [x for x in linhas if not re.search(r"(^total \d+|[ ;]\.\.?)$", x)]
        inicio = f.pwd()
        try:
            raiz, cmd = listar("MLSD"), "MLSD"
            pastas = [x.split("; ", 1)[1] for x in raiz if re.search(r"type=dir;", x, re.I) and "; " in x]
        except ftplib.error_perm:
            raiz, cmd = listar("LIST"), "LIST"
            pastas = [c[8] for x in raiz if x.startswith("d") and len(c := x.split(None, 8)) == 9]
        for pasta in pastas[:12]:
            try:
                f.cwd(pasta)
                dentro = listar(cmd)
                f.cwd(inicio)
                if dentro:
                    return not listar(f"{cmd} {pasta}")
            except ftplib.error_perm:
                f.cwd(inicio)
    return None


def _resposta(arq):
    """Uma resposta inteira do servidor (pode ter várias linhas: "250-… 250 fim")."""
    linha = arq.readline()
    if not linha:
        raise ConnectionError
    tudo = linha
    if linha[3:4] == b"-":
        fim = linha[:3] + b" "
        while not linha.startswith(fim):
            linha = arq.readline()
            if not linha:
                raise ConnectionError
            tudo += linha
    return tudo


def _copiar(de, para):
    try:
        while dados := de.recv(262144):
            para.sendall(dados)
        para.shutdown(socket.SHUT_WR)       # fim normal: o outro lado ainda pode responder
    except OSError:                         # um lado desistiu: solta os dois
        for s in (de, para):
            try:
                s.shutdown(socket.SHUT_RDWR)
            except OSError:
                pass


def _dados(escuta, destino):
    try:
        with escuta:
            escuta.settimeout(60)
            cliente, _ = escuta.accept()
        with cliente, socket.create_connection(destino, timeout=15) as serv:
            serv.settimeout(None)
            volta = threading.Thread(target=_copiar, args=(cliente, serv), daemon=True)
            volta.start()
            _copiar(serv, cliente)
            volta.join()
    except OSError:
        pass


def _porta_local(resposta, servidor):
    """Troca a porta de dados do servidor (227/229) por uma da ponte."""
    if m := re.match(rb"227 .*?\d+,\d+,\d+,\d+,(\d+),(\d+)", resposta):
        porta = int(m[1]) * 256 + int(m[2])
    elif m := re.match(rb"229 .*\|\|\|(\d+)\|", resposta):
        porta = int(m[1])
    else:
        return resposta
    escuta = socket.create_server(("127.0.0.1", 0))
    local = escuta.getsockname()[1]
    threading.Thread(target=_dados, args=(escuta, (servidor, porta)), daemon=True).start()
    if resposta.startswith(b"229"):
        return b"229 Entering Extended Passive Mode (|||%d|)\r\n" % local
    return b"227 Entering Passive Mode (127,0,0,1,%d,%d).\r\n" % divmod(local, 256)


def _atender(cliente, destino):
    try:
        with cliente, socket.create_connection(destino, timeout=15) as serv:
            serv.settimeout(None)
            for s in (cliente, serv):
                s.setsockopt(socket.SOL_SOCKET, socket.SO_KEEPALIVE, 1)
            do_cliente, do_serv = cliente.makefile("rb"), serv.makefile("rb")

            def pedir(cmd):
                serv.sendall(cmd + b"\r\n")
                return _resposta(do_serv)

            def repassar(cmd):
                r = _porta_local(pedir(cmd), destino[0])
                cliente.sendall(r)
                while r[:1] == b"1":        # 150: a transferência começou; falta o resultado
                    r = _resposta(do_serv)
                    cliente.sendall(r)
            cliente.sendall(_resposta(do_serv))
            for linha in do_cliente:
                cmd = linha.rstrip(b"\r\n")
                m = LISTAR.fullmatch(cmd)
                if not m:
                    repassar(cmd)
                    continue
                atual = re.match(rb'257 "((?:[^"]|"")*)"', pedir(b"PWD"))
                r = pedir(b"CWD " + m[3])
                if r[:1] != b"2" or not atual:
                    cliente.sendall(r if r[:1] != b"2" else b"550 PWD\r\n")
                    continue
                repassar(m[1] + m[2])
                if pedir(b"CWD " + atual[1].replace(b'""', b'"'))[:1] != b"2":
                    return                  # pasta errada daqui em diante: o rclone reconecta
    except OSError:
        pass


def main():
    destino = (sys.argv[1], int(sys.argv[2]))
    escuta = socket.create_server(("127.0.0.1", 0), backlog=32)

    def aceitar():
        while True:
            c, _ = escuta.accept()
            threading.Thread(target=_atender, args=(c, destino), daemon=True).start()
    threading.Thread(target=aceitar, daemon=True).start()
    p = subprocess.Popen([*sys.argv[3:], "--ftp-host", "127.0.0.1", "--ftp-port",
                          str(escuta.getsockname()[1])])
    for s in (signal.SIGTERM, signal.SIGINT):
        signal.signal(s, lambda n, _q: p.send_signal(n))
    return p.wait()


if __name__ == "__main__":
    sys.exit(main())
