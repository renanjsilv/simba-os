#!/usr/bin/env python3
"""Converts Kyutai's Pocket TTS (Portuguese, CC-BY 4.0) into the small ONNX files Draco speaks with.

  python -m venv v && v/bin/pip install torch --index-url https://download.pytorch.org/whl/cpu
  v/bin/pip install pocket-tts "tokenizers<1" onnx onnxruntime
  v/bin/python exportar.py OUTDIR voice [voice...]

corpo.onnx  text/sound so far -> next 80 ms (latent), and whether it's over. Only the new keys and
            values come out; lib/pocket.py keeps them in one growing block (no copies).
som.onnx    latents -> 24 kHz sound
letras.npy  one vector per token      <voice>.npy  the voice      letras.json  tokenizer
"""
import math, os, shutil, sys

import numpy as np, torch
from torch import nn
from torch.nn import functional as F
from pocket_tts import TTSModel
from pocket_tts.modules.conv import StreamingConv1d, StreamingConvTranspose1d
from pocket_tts.modules.attention import StreamingMultiheadAttention

OUT, VOZES = sys.argv[1], sys.argv[2:]
os.makedirs(OUT, exist_ok=True)
torch.set_grad_enabled(False)
M = TTSModel.load_model(language="portuguese")
LM, MIMI = M.flow_lm.eval(), M.mimi.eval()
print("frames minimos", M._MIN_FRAMES_BEFORE_EOS, "eos", M.eos_threshold, "temp", M.temp, "fluxo", LM.flow_type)


def girar(x, pos, periodo):   # RoPE; x [1, T, H, D]
    D = x.shape[-1]
    f = torch.exp(torch.arange(D // 2, dtype=torch.float32) * (-math.log(periodo) * 2 / D))
    a = pos.float().view(-1, 1, 1) * f
    c, s = torch.cos(a), torch.sin(a)
    r, i = x[..., 0::2], x[..., 1::2]
    return torch.stack([r * c - i * s, r * s + i * c], -1).flatten(-2)


def atencao(at, x, antes, pos0, periodo, contexto):
    """`antes` [P, 2, H, D] -> (out, new [T, 2, H, D])"""
    T, H, D = x.shape[1], at.num_heads, at.dim_per_head
    q, k, v = at.in_proj(x).view(1, -1, 3, H, D).unbind(2)
    pos = pos0 + torch.arange(T)
    q, k = girar(q, pos, periodo), girar(k, pos, periodo)
    novo = torch.stack([k[0], v[0]], 1)
    kv = torch.cat([antes, novo], 0)
    P = antes.shape[0]
    q, k, v = q[0].transpose(0, 1), kv[:, 0].permute(1, 2, 0), kv[:, 1].transpose(0, 1)
    d = (P + torch.arange(T)).view(-1, 1) - torch.arange(P + T).view(1, -1)
    ok = d >= 0
    if contexto:
        ok = ok & (d < contexto)
    w = (q @ k) / math.sqrt(D) + torch.where(ok, 0.0, -1e9)
    return at.out_proj((torch.softmax(w, -1) @ v).transpose(0, 1).flatten(1)[None]), novo


def camadas(tr, x, antes, pos0):
    novos = []
    for i, c in enumerate(tr.layers):
        y, n = atencao(c.self_attn, c.norm1(x), antes[:, i], pos0, tr.max_period, tr.context)
        x = x + c.layer_scale_1(y)
        x = x + c.layer_scale_2(c.linear2(F.gelu(c.linear1(c.norm2(x)), approximate="tanh")))
        novos.append(n)
    return x, torch.stack(novos, 1)


class Corpo(nn.Module):
    def __init__(self):
        super().__init__()
        self.lm = LM

    def forward(self, entra, antes, ruido):
        """entra [1, T, 1024]: text vectors, or `conv` of the last latent"""
        x, novo = camadas(self.lm.transformer, entra, antes, antes.shape[0])
        c = self.lm.out_norm(x[:, -1:])
        if self.lm.z_proj is not None:
            c = self.lm.z_proj(c)
        c = c[:, 0]
        um = torch.ones(1, 1)
        if self.lm.flow_type == "lsd":
            lat = ruido + self.lm.flow_net(c, 0 * um, um, ruido)
        else:
            from pocket_tts.models import flow_lm as f
            from functools import partial
            lat = {"drifting": f.drifting_decode, "pointwise": f.pointwise_decode}[self.lm.flow_type](partial(self.lm.flow_net, c), ruido, 1)
        prox = self.lm.input_linear(lat[:, None])
        return lat * self.lm.emb_std + self.lm.emb_mean, prox, self.lm.out_eos(c), novo


ESTADO = {}   # name -> tensor, read and replaced while tracing


def conv(self, x, _):
    n = self._module_absolute_name
    if ESTADO[n].shape[-1]:
        x = torch.cat([ESTADO[n], x], -1)
        ESTADO[n] = x[..., -ESTADO[n].shape[-1]:]
    return self.conv(x)


def convtr(self, x, _):
    n = self._module_absolute_name
    p = ESTADO[n]
    y = self.convtr(x)
    k = p.shape[-1]
    if k:
        y = torch.cat([y[..., :k] + p, y[..., k:]], -1)
        r = y[..., -k:]
        ESTADO[n] = r if self.convtr.bias is None else r - self.convtr.bias[:, None]
        y = y[..., :-k]
    return y


StreamingConv1d.forward, StreamingConvTranspose1d.forward = conv, convtr


class Som(nn.Module):
    def __init__(self):
        super().__init__()
        self.m = MIMI
        self.nomes = [m._module_absolute_name for p in (self.m.upsample, self.m.decoder) for m in p.modules()
                      if isinstance(m, (StreamingConv1d, StreamingConvTranspose1d))]

    def inicial(self):
        r = []
        for n in self.nomes:
            s = dict(self.m.named_modules())[n].init_state(1, 0)
            r.append(s.get("previous", s.get("partial")))
        return r

    def forward(self, latentes, antes, pos, *estado):
        ESTADO.update(zip(self.nomes, estado))
        x = self.m.quantizer(latentes.transpose(-1, -2))
        x = self.m._to_encoder_framerate(x, None).transpose(1, 2)
        t = self.m.decoder_transformer
        if t.input_proj is not None:
            x = t.input_proj(x)
        x, novo = camadas(t.transformer, x, antes, pos[0])
        x = t.output_projs[0](x).transpose(1, 2)
        y = self.m.decoder(x, None)
        return (y.view(-1), torch.cat([antes, novo], 0)[-t.transformer.context:], *[ESTADO[n] for n in self.nomes])


def exportar(mod, args, nome, ent, sai, dim):
    torch.onnx.export(mod, args, f"{OUT}/{nome}", input_names=ent, output_names=sai, dynamic_axes=dim,
                      opset_version=17, dynamo=False, do_constant_folding=True)


lt, mt = LM.transformer, MIMI.decoder_transformer.transformer
hl, dl, hm, dm = (*[(a.num_heads, a.dim_per_head) for a in (lt.layers[0].self_attn,)][0],
                  *[(a.num_heads, a.dim_per_head) for a in (mt.layers[0].self_attn,)][0])
exportar(Corpo().eval(), (torch.randn(1, 3, LM.dim), torch.randn(5, len(lt.layers), 2, hl, dl), torch.randn(1, LM.ldim)),
         "corpo-cheio.onnx", ["entra", "antes", "ruido"], ["latente", "prox", "eos", "novo"],
         {"entra": {1: "t"}, "antes": {0: "p"}, "novo": {0: "t"}})
s = Som().eval()
ini = s.inicial()
nomes = [f"e{i}" for i in range(len(ini))]
exportar(s, (torch.randn(1, 2, LM.ldim), torch.randn(7, len(mt.layers), 2, hm, dm), torch.tensor([7]), *ini), "som.onnx",
         ["latentes", "antes", "pos", *nomes], ["som", "depois", *["s" + n for n in nomes]],
         {"latentes": {1: "t"}, "antes": {0: "p"}, "som": {0: "n"}, "depois": {0: "q"}})

from onnxruntime.quantization import quantize_dynamic, QuantType
import onnx
PESADAS = ("in_proj", "out_proj", "linear1", "linear2")   # the transformer; the rest stays as it is
g = onnx.load(f"{OUT}/corpo-cheio.onnx").graph
fluxo = [n.name for n in g.node if n.op_type in ("MatMul", "Gemm") and not any(x in n.name for x in PESADAS)]
quantize_dynamic(f"{OUT}/corpo-cheio.onnx", f"{OUT}/corpo.onnx", weight_type=QuantType.QInt8, per_channel=True,
                 op_types_to_quantize=["MatMul", "Gemm"], nodes_to_exclude=fluxo)
os.unlink(f"{OUT}/corpo-cheio.onnx")
n = LM.conditioner.embed.num_embeddings
letras = LM.conditioner(torch.arange(n)[None])[0]                 # one line per token
inicio = LM.input_linear(LM.bos_emb.view(1, 1, -1))[0]            # last line: "start speaking"
np.save(f"{OUT}/letras.npy", torch.cat([letras, inicio]).numpy().astype(np.float16))
from pocket_tts.utils.utils import download_if_necessary, get_predefined_voice
from safetensors.numpy import load_file
for v in VOZES:
    g = load_file(str(download_if_necessary(get_predefined_voice(language="portuguese", name=v))))
    n = int(g["transformer.layers.0.self_attn/offset"][0])
    a = np.stack([g[f"transformer.layers.{i}.self_attn/cache"][:, 0, :n] for i in range(len(lt.layers))])   # L 2 T H D
    np.save(f"{OUT}/{v}.npy", a.transpose(2, 0, 1, 3, 4).astype(np.float16))
shutil.copy(download_if_necessary(M.config.flow_lm.lookup_table.tokenizer_path), f"{OUT}/letras.json")
for f in sorted(os.listdir(OUT)):
    print(os.path.getsize(f"{OUT}/{f}"), f)
