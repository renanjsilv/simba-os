-- A barra, o menu e os painéis do Simba se animam sozinhos: sem animação de camada por cima.
simba.layer_rule({ match = { namespace = "^simba-(barra|painel)$" }, no_anim = true, animation = "none" })
