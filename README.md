# Godri

Navegador híbrido em Rust: usa o **Servo** nos sites que ele renderiza bem e troca sozinho para o **Chromium** nos que precisam dele. Interface própria, inspirada em Vivaldi, Firefox e Brave, com hibernação de abas nativa.

Guia de uso em português: [docs/GUIA.md](docs/GUIA.md)
## Estado
- Fase 0 concluída: Servo e Chromium (WebView2) juntos numa janela Rust ([spike/](spike/), [docs/fase0.png](docs/fase0.png)).
- Fase 1 concluída: abas, barra de endereço, trait `Engine`, roteador por site e troca manual de motor ([app/](app/)).
  Capturas: [aba Chromium](docs/fase1-chromium.png), [framebuffer do Servo](docs/fase1-servo.png).

- [PLAN.md](PLAN.md): arquitetura, funcionalidades, fases e riscos.
- [mockup.html](mockup.html): mockup interativo da interface.

- Fase 2 concluída: se o Servo trava ou mostra página vazia, a aba vai sozinha para o Chromium e o site fica lembrado
  (`%APPDATA%\Godri\engine-rules.json`); a troca leva os cookies do site junto (login não cai); teclado completo nas abas Servo.

- Fase 3 concluída (interface estilo Vivaldi + recursos do núcleo):
  - Abas no topo com espaços de trabalho, grupos coloridos e abas fixadas; abas verticais opcionais.
  - Trilho lateral com painéis: favoritos, downloads, histórico, notas, lista de leitura e memória.
  - Página inicial com discagem rápida e widgets; página de configurações com 10 categorias e busca; paleta de comandos (Ctrl+K / F2); tema claro e escuro com cor de destaque.
  - Barra de status com zoom, contagem de abas vivas e hibernadas e uso de memória.
  - Hibernação automática de abas paradas (tempo ajustável); sessão restaurada ao abrir; reabrir aba fechada.
  - Agrupamento automático: um modelo leve (naive Bayes) sugere o grupo de cada aba e aprende quando você aceita, troca ou recusa (`%APPDATA%\Godri\groups.json`; desliga em `autoGroup`).
  Captura: [docs/fase3-real.png](docs/fase3-real.png).

## Rodar
```
cargo build --release -p godri
target/release/godri.exe servo.org youtube.com
```
Cada argumento abre uma aba. Ctrl+T nova aba, Ctrl+L barra de endereço, Ctrl+K paleta, clique no selo SERVO/CHROMIUM para trocar de motor.

Só a interface, sem o núcleo: `python -m http.server 8765 -d app/ui` e abra `http://localhost:8765/` (modo simulado).

`GODRI_SNAPSHOT=arquivo.ppm` salva o framebuffer do Servo (ferramentas de captura de janela não enxergam a janela GL filha).

## Modo IA
Uma IA (Claude Code, script) controla abas do espaço "Agentes" pelo CLI do próprio exe, por um pipe local com token. Ela devolve o controle quando aparece senha, cartão, captcha ou pagamento. O botão "Parar IA" revoga. Uso e proteções: [docs/AI-MODE.md](docs/AI-MODE.md).
```
Godri.exe agent open https://example.com
Godri.exe agent read 3
```

## Listas de filtros e créditos
O bloqueador baixa as listas por HTTPS ao ligar o modo (e as renova toda semana). Nenhuma lista fica no repositório nem dentro do programa.
- [EasyList e EasyPrivacy](https://easylist.to/): GPL-3 ou CC BY-SA 3.0.
- [uBlock filters e uBlock filters – Quick fixes](https://github.com/uBlockOrigin/uAssets), de Raymond Hill e colaboradores (uBlock Origin): GPL-3.0. Usadas só no modo com anúncios.

Só as listas do uBlock podem pedir scriptlets. Os scriptlets que rodam nas páginas são código próprio do Godri (`app/src/scriptlets.rs`), não código do uBlock Origin.

## Download paralelo e créditos
O download paralelo adaptativo (`app/src/download_accel.rs`) usa padrões de segmentação, escalonamento moderado de conexões, work-stealing e recuo em limite do servidor inspirados no [Prism Download Manager](https://github.com/FortoGraphy/prism-download-manager), de Jan Sechovec e contribuidores, sob a licença MIT:

```
MIT License

Copyright (c) 2026 Jan Sechovec and Prism contributors

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## Próximo passo
Fase 4: atalhos que funcionem com o foco dentro da página, painéis web, bloqueio de anúncios e testes de login real com troca de motor.
