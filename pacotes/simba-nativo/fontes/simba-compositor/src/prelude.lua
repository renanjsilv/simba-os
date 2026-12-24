-- Camada `simba` do compositor Simba: aceita os mesmos arquivos de configuração que já existem.
-- Nada aqui mexe em janelas direto: tudo vira uma ação ({ __d = nome, n = argumentos }) que o
-- compositor executa depois que o Lua termina.
__cfg, __ouvintes, __binds, __regras, __camadas, __monitores, __env, __erros = {}, {}, {}, {}, {}, {}, {}, {}
__timers, __prox = {}, 0

local function arvore(nome)
  return setmetatable({}, {
    __index = function(t, k)
      local n = arvore(nome == "" and k or nome .. "." .. k)
      rawset(t, k, n)
      return n
    end,
    __call = function(_, ...)
      return { __d = nome, n = table.pack(...) }
    end,
  })
end

simba = { dsp = arvore(""), plugin = {}, layout = { register = function() end } }
janelas, foco = arvore("janelas"), arvore("foco")

function simba.dispatch(d)
  if type(d) == "function" then return simba.dispatch(d()) end
  if type(d) == "table" and d.__d then
    if d.__d ~= "no_op" then __acao(d.__d, table.unpack(d.n, 1, d.n.n)) end
  end
end

local function mesclar(em, de)
  for k, v in pairs(de) do
    if type(v) == "table" and type(em[k]) == "table" and #v == 0 then mesclar(em[k], v)
    elseif type(v) == "table" and #v == 0 then em[k] = {}; mesclar(em[k], v)
    else em[k] = v end
  end
end
function simba.config(t) mesclar(__cfg, t); __mudou() end
function simba.get_config(nome)
  local v = __cfg
  for p in tostring(nome):gmatch("[^.:]+") do
    if type(v) ~= "table" then return nil end
    v = v[p]
  end
  return v
end

local function normal(t) return (tostring(t):upper():gsub("%s+", "")) end
function simba.bind(teclas, d, o)
  o = o or {}
  table.insert(__binds, { teclas = teclas, norma = normal(teclas), d = d, o = o })
  __mudou()
end
function simba.unbind(teclas)
  local n = normal(teclas)
  for i = #__binds, 1, -1 do if __binds[i].norma == n then table.remove(__binds, i) end end
  __mudou()
end
function __disparar(i) local b = __binds[i]; if b then simba.dispatch(b.d) end end

-- disposição por área é coisa do compositor: aqui quem arruma é janelas.*
function simba.workspace_rule() end
function simba.on(ev, f) __ouvintes[ev] = __ouvintes[ev] or {}; table.insert(__ouvintes[ev], f) end
function __evento(ev, ...)
  for _, f in ipairs(__ouvintes[ev] or {}) do
    local ok, e = pcall(f, ...)
    if not ok then table.insert(__erros, ev .. ": " .. tostring(e)) end
  end
end

function simba.timer(f, o)
  __prox = __prox + 1
  local id = __prox
  local t = { ligado = true, set_enabled = function(s, v) s.ligado = v end }
  __timers[id] = { f = f, t = t, rep = o and o.type == "repeat" }
  __timer(id, o and o.timeout or 0, o ~= nil and o.type == "repeat")
  return t
end
function __disparar_timer(id)
  local t = __timers[id]
  if not t then return false end
  if t.t.ligado then t.f() end
  if not t.rep or not t.t.ligado then __timers[id] = nil; return false end
  return true
end

function simba.env(k, v) table.insert(__env, { tostring(k), tostring(v) }) end
function simba.exec_cmd(c) __acao("exec_cmd", c) end
function simba.window_rule(r) table.insert(__regras, r); __mudou() end
function simba.layer_rule(r) table.insert(__camadas, r); __mudou() end
__aparelhos = {}
function simba.device(d) table.insert(__aparelhos, d); __mudou() end
__curvas, __animacoes = {}, {}
function simba.curve(n, c) __curvas[n] = c; __mudou() end
function simba.animation(a) table.insert(__animacoes, a); __mudou() end
function simba.monitor(m) table.insert(__monitores, m); __mudou() end

local function sel(s)
  if s == nil or s == "" then return simba.get_active_window() end
  local tipo, v = tostring(s):match("^(%w+):(.*)$")
  for _, w in ipairs(__retrato("janelas")) do
    if (tipo == "address" and w.address == v) or (tipo == "class" and w.class == v) or (tipo == "title" and w.title == v) then return w end
  end
end
function simba.get_windows() return __retrato("janelas") end
function simba.get_window(s) return sel(s) end
function simba.get_active_window()
  for _, w in ipairs(__retrato("janelas")) do if w.focus_history_id == 0 then return w end end
end
function simba.get_workspace_windows(ws)
  local l = {}
  for _, w in ipairs(__retrato("janelas")) do if w.workspace.name == tostring(ws) then table.insert(l, w) end end
  return l
end
function simba.get_monitors() return __retrato("monitores") end
function simba.get_cursor_pos() return __retrato("cursor") end

__gestos = {}
function simba.gesture(g) table.insert(__gestos, g); __mudou() end
function __gesto(i) local g = __gestos[i]; if g then simba.dispatch(g.action) end end

-- Apps Android: toda janela nasce com o tamanho atual da tela do Android (ver janelas.lua do compositor).
rawset(janelas, "android_tamanho", function(l, a)
  l, a = tonumber(l), tonumber(a)
  if l and a and l > 0 and a > 0 then simba.window_rule({ match = { class = "^(waydroid\\..*|Waydroid)$" }, size = { l, a } }) end
  return simba.dsp.no_op()
end)
do
  local f = io.open((os.getenv("HOME") or "") .. "/.local/state/simba-android/tamanho", "r")
  if f then
    local l, a = f:read("*n", "*n")
    f:close()
    janelas.android_tamanho(l, a)
  end
end

-- o que ainda não tem suporte é aceito sem efeito
setmetatable(simba, { __index = function() return function() end end })

-- O que o compositor já faz sozinho em Rust não roda como script.
for _, m in ipairs({ "compositor.janelas", "compositor.foco", "compositor.super", "default.compositor.nvidia" }) do
  package.preload[m] = function() return true end
end
