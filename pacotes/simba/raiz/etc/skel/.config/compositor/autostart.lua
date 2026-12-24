-- Extra autostart processes.
-- o.launch_on_start("my-service")

-- Draco speech server: keeps the Piper voice loaded so replies start instantly.
o.launch_on_start("draco servidor-voz")

-- Primeira inicialização após formatar (instalada pela ISO): boas-vindas da conta
-- Google em Configurações › Contas. Não faz nada nas outras vezes.
o.launch_on_start("/usr/bin/conta-boas-vindas")

-- Simba OS: apresentação do sistema só na primeira inicialização (marcador em
-- ~/.local/state/simba/boas-vindas-vista, nunca levado na ISO).
o.launch_on_start("/usr/bin/boas-vindas --primeira-vez")
