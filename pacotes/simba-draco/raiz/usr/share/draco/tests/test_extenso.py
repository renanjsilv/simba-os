#!/usr/bin/env python3
import os, sys, unittest
sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "lib"))
from extenso import falado

CASOS = {
    "A bateria está em 42% e dura mais 3 horas.": "A bateria está em quarenta e dois por cento e dura mais três horas.",
    "O café custa R$ 12,50.": "O café custa doze reais e cinquenta centavos.",
    "Custa R$1.234 ou R$ 1,00": "Custa mil duzentos e trinta e quatro reais ou um real",
    "São R$ 3 milhões, ok?": "São três milhões de reais, ok?",
    "Às 15h45, às 7h e às 9:30": "Às quinze e quarenta e cinco, às sete horas e às nove e meia",
    "Tem 2 mensagens, 1 reunião e 2 problemas": "Tem duas mensagens, uma reunião e dois problemas",
    "Faz 28°C e -3 graus": "Faz vinte e oito graus e menos três graus",
    "Em 2026 foram 1.000 km": "Em dois mil e vinte e seis foram mil quilômetros",
    "Dia 25/12/2026": "Dia vinte e cinco de dezembro de dois mil e vinte e seis",
    "O 1º e a 2ª": "O primeiro e a segunda",
    "São 3,5 GB livres": "São três vírgula cinco gigabytes livres",
    "Aperte F10": "Aperte F dez",
    "Abra simba.com agora": "Abra simba ponto com agora",
    "A versão 1.2.1": "A versão um ponto dois ponto um",
    "200 pessoas e 121 reais": "duzentas pessoas e cento e vinte e um reais",
    "Olá (tudo bem?), **negrito**": "Olá (tudo bem?), negrito",
    "2.000 pessoas, 2 milhões de músicas": "duas mil pessoas, dois milhões de músicas",
    "1.500.000 reais": "um milhão e quinhentos mil reais",
}


class Extenso(unittest.TestCase):
    def test_casos(self):
        for t, certo in CASOS.items():
            with self.subTest(t):
                r = falado(t)
                self.assertEqual(len(r), len(t.split()))
                self.assertEqual(" ".join(x for x in r if x), certo)


if __name__ == "__main__":
    unittest.main()
