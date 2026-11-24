"""Cliente de teste (faz o papel do celular): conecta pelo código e salva um quadro.

uso: cliente_teste.py CODIGO [--sem-lan] [--sem-dht]
"""
import asyncio
import json
import os
import sys
import time

from aiortc import RTCConfiguration, RTCIceServer, RTCPeerConnection, RTCSessionDescription

from simba_remoto.dht import DHT
from simba_remoto.sinal import CanalDHT, CanalLAN, Chaves, chave_senha, codigo_verificacao, prova_senha


def enxugar_sdp(sdp: str) -> str:
    """Mesmo que o app faz: só H264/VP8, sem rtx/red/fec, sem extmaps (exceto mid), sem candidatos TCP."""
    linhas = sdp.split("\r\n")
    manter_pt = set()
    for l in linhas:
        if l.startswith("a=rtpmap:"):
            pt, nome = l[9:].split(" ", 1)
            if nome.split("/")[0].upper() in ("H264", "VP8"):
                manter_pt.add(pt)
    saida = []
    for l in linhas:
        if l.startswith("m=video"):
            p = l.split(" ")
            pts = [x for x in p[3:] if x in manter_pt]
            l = " ".join(p[:3] + pts)
        elif l.startswith(("a=rtpmap:", "a=fmtp:", "a=rtcp-fb:")):
            pt = l.split(":", 1)[1].split(" ", 1)[0]
            if pt not in manter_pt:
                continue
        elif l.startswith("a=extmap:") and "sdes:mid" not in l:
            continue
        elif l.startswith("a=candidate:") and " tcp " in l:
            continue
        elif l.startswith(("a=ssrc", "a=msid:")):
            continue
        saida.append(l)
    return "\r\n".join(saida)


async def main():
    codigo = sys.argv[1]
    usar_lan = "--sem-lan" not in sys.argv
    usar_dht = "--sem-dht" not in sys.argv
    ch = Chaves(codigo)
    t0 = time.time()
    pc = RTCPeerConnection(RTCConfiguration(iceServers=[RTCIceServer("stun:stun.l.google.com:19302")]))
    canal = pc.createDataChannel("controle")
    if "--com-audio" in sys.argv:          # imita o Android (OfferToReceiveAudio padrão)
        pc.addTransceiver("audio", direction="recvonly")
    pc.addTransceiver("video", direction="recvonly")
    recebido = asyncio.Event()

    @pc.on("track")
    def _track(track):
        async def ler():
            n = 0
            while True:
                q = await track.recv()
                n += 1
                if n == 30:
                    q.to_image().save("/tmp/simba-remoto-quadro.png") if False else None
                    print(f"[{time.time()-t0:.1f}s] 30 quadros recebidos ({q.width}x{q.height}) -> /tmp/simba-remoto-quadro.png")
                    recebido.set()
        asyncio.ensure_future(ler())

    @canal.on("message")
    def _m(m):
        print("canal:", m)

    await pc.setLocalDescription(await pc.createOffer())
    sdp = enxugar_sdp(pc.localDescription.sdp)
    sid = os.urandom(8).hex()
    cab = {"v": 1, "t": "oferta", "sid": sid, "ts": int(time.time()), "nome": "Cliente de teste"}
    for a in sys.argv:
        if a.startswith("--senha="):
            cab["prova"] = prova_senha(chave_senha(a[8:], codigo), sid, sdp)
    selado = ch.selar(cab, sdp)
    print(f"oferta: sdp {len(sdp)} bytes -> selado {len(selado)} bytes")

    resposta = asyncio.get_running_loop().create_future()

    def aceitar(dados, via):
        try:
            c, s = ch.abrir(dados)
        except Exception:
            return
        if c.get("sid") == sid and c.get("t") == "senha":
            print(f"[{time.time()-t0:.1f}s] PC pede senha (acesso não supervisionado ligado)")
        if c.get("sid") == sid and c.get("t") in ("resposta", "recusa") and not resposta.done():
            print(f"[{time.time()-t0:.1f}s] {c['t']} via {via}")
            resposta.set_result((c, s))

    tarefas = []
    if usar_lan:
        lan = CanalLAN(ch, host=False)
        await lan.iniciar()

        async def laco_lan():
            for _ in range(60):
                lan.enviar(selado)
                try:
                    d, _ = await asyncio.wait_for(lan.receber(), 1)
                    aceitar(d, "LAN")
                except asyncio.TimeoutError:
                    pass
        tarefas.append(asyncio.ensure_future(laco_lan()))
    if usar_dht:
        dht = DHT()
        await dht.iniciar()
        cdht = CanalDHT(dht, ch, "cliente")

        async def laco_dht():
            aq = asyncio.ensure_future(cdht.aquecer(escrita=False))
            ok = await cdht.enviar(selado)
            print(f"[{time.time()-t0:.1f}s] oferta gravada na DHT: {ok}")
            await aq
            while not resposta.done():
                d = await cdht.receber()
                if d:
                    aceitar(d, "DHT")
                await asyncio.sleep(1.0)
        tarefas.append(asyncio.ensure_future(laco_dht()))

    c, s = await asyncio.wait_for(resposta, 90)
    for t in tarefas:
        t.cancel()
    if c["t"] == "recusa":
        print("recusado:", c.get("motivo"))
        return
    print("verificação:", codigo_verificacao(pc.localDescription.sdp, s))
    print("candidatos do PC:", [l.split(" ", 4)[4] for l in s.split("\r\n") if l.startswith("a=candidate")][:8])
    await pc.setRemoteDescription(RTCSessionDescription(s, "answer"))
    await asyncio.wait_for(recebido.wait(), 40)
    print(f"[{time.time()-t0:.1f}s] OK, estado {pc.connectionState}")
    await pc.close()


asyncio.run(main())
