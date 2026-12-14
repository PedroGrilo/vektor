## Vektor 1.5.0

### Novidades no Counter-Strike 2
- **Assistente de configuração**: verifica a instalação, lê o teu PC e o monitor, recomenda um preset e uma resolução e aplica tudo sem apagar a tua mira, o rato e os binds.
- **Editor por secções**: mira (com pré-visualização), rato (eDPI e cm/360), viewmodel, HUD e radar, e binds. Só muda as secções que ligares; com o jogo aberto aplica sem mexer no vídeo.
- **Códigos de mira**: cola o código de um pro ou de um amigo (os atuais `CS…` e os antigos `CSGO-…`) e o Vektor guarda-o. Também gera o código da tua mira.
- **Monitor de FPS**: FPS real, 1% e 0.1% low e stutters enquanto jogas, com gráfico dos últimos 30 segundos. Pode gravar sozinho sempre que o CS2 abre e guarda cada sessão, com o mapa e se o Modo Jogo estava ligado.
- **Partidas e mapas**: com "Registar partidas" ligado, guarda o resultado, o placar, K/D/A, headshots e multi-kills de cada partida, e mostra o teu desempenho e o FPS por mapa.

### Outras novidades
- O Painel avisa quando o driver da gráfica tem mais de 3 meses, com o link para os drivers da NVIDIA, AMD ou Intel. A versão NVIDIA aparece como no site (ex.: 560.94).

### Notas
- Nada toca na memória do jogo. O monitor de FPS usa os eventos do próprio Windows (como o PresentMon) e as partidas usam o Game State Integration oficial da Valve.
- Depois de ligar "Registar partidas", reinicia o CS2.
- O monitor de FPS não funciona com `-vulkan`.
- A mira usa os comandos em píxeis do CS2. Os comandos antigos do CS:GO são retirados do `vektor.cfg`.
