## Vektor 1.8.0

### Novidades
- **Diagnóstico**: carrega em Iniciar e joga. Quando o jogo fechar, crashar ou levar o PC com ele, o Vektor diz a causa mais provável e o que fazer. Tem também um benchmark de 3 minutos e um teste de 1 minuto à latência dos drivers, como o LatencyMon.
- O CS2 saiu do menu: a página dele abre a partir do cartão do jogo em **Jogos**. Quem não tem o CS2 deixa de ver as opções dele.

### Correções
- **Memória**: o serviço já se instala com o Vektor em qualquer pasta. Antes, fora da Program Files, dizia que era a versão portátil. A versão portátil do Lite também já o instala.
- Ao instalar uma versão nova por cima, o serviço de memória volta sozinho se estava ligado.
- "Arrancar com o Windows" já não fecha o Vektor ao fim de 3 dias nem quando o portátil sai da corrente.
- Fechar o Vektor com um jogo aberto repõe a resolução e as apps fechadas pelo Modo Jogo.
- Um `autoexec.cfg` do CS2 com acentos já não perde o conteúdo ao aplicar uma config.
- Uma falha de luz ou um ecrã azul já não estraga o registo que permite reverter as alterações.
- A Steam aberta pelo Vektor já não corre como administrador.
- O Painel mostra a gráfica certa em PCs com mais do que uma.
- Só fica aberta uma cópia do Vektor de cada vez, e o menu cabe em janelas pequenas.

### Notas
- O Diagnóstico mede FPS em jogos DirectX 10, 11 e 12. Vulkan e OpenGL não aparecem.
- A temperatura do processador só aparece com o MSI Afterburner aberto.
