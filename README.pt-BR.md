# Godri

**Cada site recebe o motor que ele merece.**

O Godri é um navegador para Windows escrito em Rust. Uma janela, dois motores: o Chromium (pelo WebView2) para páginas que precisam de compatibilidade total, e o Servo, embutido no mesmo processo, para páginas que ele renderiza bem.

Por padrão (`Automático`), um site vai para o motor guardado para ele. Sem memória, vai para o Chromium se estiver na lista embutida, e para o Servo nos demais. Se o Servo falhar numa página, a aba passa para o Chromium e a escolha fica guardada para o site. Abas privadas não guardam essa escolha. Você também pode trocar a aba à mão.

[Baixar a v0.3.0-beta.1](../../releases/tag/v0.3.0-beta.1) · [English](README.md) · [![License: Apache-2.0](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](LICENSE)

> **Beta.** Só Windows, executável sem assinatura, nível de teste. Leia [Estado e limites](#estado-e-limites) antes de depender dele.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/media/hero-dark.png" />
    <img src="docs/media/hero-light.png" alt="Logo do Godri nos temas escuro e claro, com a carpa koi desenhada em caracteres ASCII" width="840" />
  </picture>
  <br/><sub>Ilustração, não é captura do app.</sub>
</p>

## Por que existe

A maioria dos navegadores usa um motor e uma interface. O Godri testa outra divisão:

- **Dois motores por aba.** O Chromium cuida dos sites que precisam dele. O Servo, escrito em Rust, cuida dos sites que consegue renderizar. Um site pode trocar de motor sem perder os cookies.
- **Interface nativa.** A interface padrão é desenhada em Rust com Win32 GDI e ClearType. Ela não roda uma página web para desenhar a própria barra. A UI web continua disponível com `--webview-ui`.
- **Um koi.** A interface nativa tem uma simulação de carpa koi. Ela aparece no fundo da página inicial e faz parte da identidade visual do app. É um detalhe pequeno, mas é o motivo de a interface não parecer a de qualquer outro navegador.

<p align="center">
  <img src="docs/media/koi.gif" alt="Carpa koi animada, desenhada em caracteres ASCII, nadando em loop" width="840" />
  <br/><sub>Renderizado no Chrome headless a partir do fundo Koi da página inicial web (<code>app/ui/js/koi.js</code>). A página inicial nativa roda a mesma simulação (<code>app/src/native_ui/koi.rs</code>). Este GIF não é captura do app.</sub>
</p>

[Estudos de logo (em andamento)](https://github.com/DanielGodriNeto/godri-logos)

## Telas

<p align="center">
  <img src="docs/media/classic.png" alt="Interface Classic, barra de abas no topo" width="840" />
  <br/><sub>Captura real: a interface nativa Classic, com a barra de abas no topo.</sub>
</p>

<p align="center">
  <img src="docs/media/v4-sumi.png" alt="UI v4 no tema sumi" width="840" />
  <br/><sub>Captura real: UI v4, tema sumi. A UI v4 é opcional e vem desligada. Ative com <code>GODRI_UI_V4=1</code>.</sub>
</p>

<p align="center">
  <img src="docs/media/v4-washi.png" alt="UI v4 no tema washi" width="840" />
  <br/><sub>Captura real: UI v4, tema washi.</sub>
</p>

## Destaques

- Roteamento por site entre Chromium e Servo, com volta ao Chromium quando o Servo falha ou mostra página vazia.
- Abas em segundo plano liberam o motor e guardam URL, título e rolagem. Ao selecionar de novo, a página volta.
- Abas privadas (`Ctrl+Shift+N`), sem hibernação.
- Perfis com `--profile <slug>`. Cada perfil guarda os próprios dados.
- Bloqueio de anúncios e rastreadores com listas baixadas em tempo de execução. Nenhuma lista fica no repositório.
- Assistente de IA que usa as suas chaves de API (guardadas no Gerenciador de Credenciais do Windows). Botões ou links de comprar, enviar, enviar formulário, excluir ou confirmar pedem confirmação quando o texto deixa isso claro. Nesta beta ele funciona só na UI web (`--webview-ui`). Veja [Estado e limites](#estado-e-limites).
- Modo leitor, notas, lista de leitura, histórico, favoritos e downloads segmentados com retomada.

<details>
<summary><strong>O que funciona hoje, e onde</strong></summary>

| Área | Interface nativa (padrão) | UI web (`--webview-ui`) |
|---|---|---|
| Barra de abas no topo | sim | sim |
| Abas verticais | não | sim |
| Picture-in-Picture | não | sim, só páginas Chromium |
| Instalar um site como PWA | não | sim, sem lista de remoção ainda |
| Importar de outros navegadores | não | sim, com consentimento |
| Extensões | só Chromium | só Chromium |

A UI v4 é opcional (`GODRI_UI_V4=1`). Nesta versão ela não lê a posição das abas.

</details>

## Comparação com o Vivaldi

[docs/COMPARISON.md](docs/COMPARISON.md) lista onde o Vivaldi está à frente hoje, onde o Godri é diferente e o que ainda não foi medido. Resumo: o Vivaldi tem muito mais recursos. O Godri é um teste de motores e de memória.

Memória, medida em 9/12/2026 no Windows 11, build release do `main` em `438c849`. Cinco abas, uma execução por navegador, máquina compartilhada e com ruído:

| Navegador | 5 abas (MB, working set privado) |
|---|---|
| Chrome | 400 |
| Godri, Chromium forçado | 424 |
| Godri, Servo automático | 553 |
| Vivaldi | 604 |

Método, CPU ociosa e início estão em [docs/PERFORMANCE.md](docs/PERFORMANCE.md). O Godri não afirma ganho de 100×. Os pisos de desempenho estão listados lá.

## Arquitetura

<p align="center">
  <img src="docs/media/engines.svg" alt="O Godri envia cada aba para o Servo ou para o Chromium, com a mesma interface nativa" width="840" />
</p>

O diagrama (texto em inglês) mostra a mesma interface nativa em Rust. Cada aba usa um motor: o Servo, embutido, ou o Chromium, pelo WebView2. A interface é a mesma nos dois casos.


```mermaid
flowchart LR
    UI["Interface nativa em Rust<br/>Win32 GDI, abas, barra de endereço"] --> R["Roteador<br/>por site"]
    R -->|"precisa de compatibilidade total"| C["Chromium<br/>pelo WebView2"]
    R -->|"renderiza bem"| S["Servo<br/>embutido"]
    C -. "cookies seguem" .-> S
    UI --> P["Perfis<br/>dados por perfil"]
    UI --> A["Camada de IA<br/>chaves no Gerenciador de Credenciais"]
```

Detalhes de projeto em [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) e [docs/IPC.md](docs/IPC.md).

## Início rápido

Requisitos: Windows 10 ou 11, uma versão estável recente do Rust e o WebView2 Runtime do Microsoft Edge (já vem no Windows 11).

```powershell
cargo build --release -p godri
target\release\godri.exe servo.org youtube.com
```

Cada argumento abre uma aba. Ou use o zip da release: confira o `SHA256SUMS`, extraia tudo e execute `godri.exe`. O executável não é assinado, então o SmartScreen pode avisar. Detalhes em [Instalar pelo zip da release](#instalar-pelo-zip-da-release).

Para abrir a UI web de reserva:

```powershell
target\release\godri.exe --webview-ui
```

## Atalhos

| Teclas | Ação |
|---|---|
| `Ctrl+T` | Nova aba |
| `Ctrl+Shift+N` | Nova aba privada |
| `Ctrl+W` | Fechar aba |
| `Ctrl+Shift+T` | Reabrir aba fechada |
| `Ctrl+Tab` | Próxima aba |
| `Ctrl+1` a `Ctrl+9` | Selecionar aba |
| `Ctrl+L` ou `F6` | Focar a barra de endereço |
| `F2` | Paleta de comandos (só na UI web) |
| `Alt+Esquerda` / `Alt+Direita` | Voltar / avançar |
| `Ctrl+R` ou `F5` | Recarregar |
| `Ctrl+F`, `F3` | Localizar, localizar próximo (a interface nativa ainda não tem barra de localizar) |
| `Ctrl+=` / `Ctrl+-` / `Ctrl+0` | Ampliar / reduzir / restaurar zoom |
| `Ctrl+D` | Favoritar (sem confirmação visual na interface nativa) |
| `F9` | Modo leitor |
| `Ctrl+Shift+S` / `Ctrl+Shift+A` | Captura de tela |
| `F10` | Menu principal |

Limites: com o foco numa página Servo, os atalhos do navegador não funcionam. Clique antes na interface. Na interface nativa, a paleta de comandos (`F2`) e a barra de localizar ainda não existem. `Ctrl+K` leva o foco à barra de endereço. `Ctrl+D` favorita sem confirmação visual. `Ctrl+Shift+N` abre aba privada, mas a interface nativa ainda não mostra indicador. Com o foco numa página Chromium, `Ctrl+F` ainda não foi verificado. Os atalhos de zoom (`Ctrl+=`, `Ctrl+-`, `Ctrl+0`) na interface nativa ainda não foram confirmados por teste manual nesta versão. O zoom funciona pelos botões da interface.

## Privacidade

- As chaves de API de IA ficam no Gerenciador de Credenciais do Windows. O app sobrescreve os buffers de chave que controla depois do uso. Não garante que não restem cópias na memória.
- As listas de bloqueio de anúncios são baixadas por HTTPS em tempo de execução e atualizadas toda semana.
- O que é apagado ao fechar está documentado por tipo de armazenamento em [docs/GUIA.md](docs/GUIA.md).
- Quando o agente de IA está ligado, ele pede sua confirmação antes de clicar em um botão ou link cujo texto indique comprar, enviar, enviar formulário, excluir ou confirmar, e antes de sair do site da tarefa. A checagem é pelo texto, então um botão com rótulo vago pode passar sem pedir. Digitar em campos não pede confirmação. Fique atento.

## Instalar pelo zip da release

Requisitos: Windows 10 ou 11 de 64 bits e o WebView2 Runtime. O runtime não vem no zip.

1. Na [página de releases](../../releases), baixe `godri-v<versão>-win64.zip` e `SHA256SUMS`.
2. Confira o hash: `(Get-FileHash <zip> -Algorithm SHA256).Hash.ToLower()`, e compare com a linha correspondente em `SHA256SUMS`.
3. Extraia o zip inteiro, mantendo as DLLs ao lado de `godri.exe`, e execute `godri.exe`.

Não há instalador. O perfil padrão fica em `%APPDATA%\Godri`.

**SmartScreen:** o executável não é assinado com certificado de código. Se o Windows mostrar "O Windows protegeu o computador", confira o SHA256 antes. Se bater, clique em **Mais informações** e depois em **Executar assim mesmo**. O hash igual mostra que o arquivo é o publicado aqui. Ele não garante o código.

## Estado e limites

- **Beta.** Serve para navegação do dia a dia em testes. Espere arestas.
- **Problema conhecido.** nos testes, este build fechou de repente em alguns sites reais, incluindo a Wikipedia. Estamos investigando; uma beta corrigida virá depois.
- **Lacunas da interface nativa.** A paleta de comandos (`F2`) fica só na UI web. A interface nativa ainda não tem barra de localizar nem indicador de aba privada, e `Ctrl+D` não dá confirmação visual.
- **Só Windows.**
- **Perfis compartilham as chaves de IA e o canal do agente.** Dados, armazenamento do WebView2 e do Servo, e origens de extensões são por perfil.
- **PiP, PWA e importação** funcionam só na UI web (`--webview-ui`).
- **Assistente de IA.** O painel de IA nativo ainda é um espaço vazio. Os ajustes nativos escolhem o provedor, mas a chave só é digitada com `--webview-ui`.
- **Atalhos de zoom** na interface nativa ainda não foram confirmados por teste manual. O zoom funciona pelos botões da interface.
- **UI v4** é opcional e experimental (`GODRI_UI_V4=1`). Nesta versão ela não lê a posição das abas.
- **PWAs** não têm lista de gerenciamento, fluxo de remoção nem entrada no Menu Iniciar.
- **Sem aviso de http** na UI Classic ainda.
- **Servo** usa um processo para todas as abas. Não há isolamento de processo por site.
- **Números de desempenho** vêm de uma máquina com ruído. Veja [docs/PERFORMANCE.md](docs/PERFORMANCE.md).

## Roadmap

O plano completo está em [docs/ROADMAP.md](docs/ROADMAP.md). Ele tem sete partes. As principais:

1. Fundação da janela.
2. Barra de endereço.
3. Senhas e extensões, com o Chromium como primeiro alvo.
4. Acabamento visual.
5. Lateral, página inicial e status.
6. Extras.
7. Configuração e melhoria da IA.

## Contribuir

Abra uma issue antes de uma mudança grande. Para código, use uma mudança lógica por commit e rode os testes antes de enviar:

```powershell
cargo test --release -p godri --locked
```

Alguns testes sobem servidores locais e podem falhar com muita carga paralela. Rode esses testes sozinhos, pelo nome.

Ao testar localmente, isole `APPDATA`, `LOCALAPPDATA` e `WEBVIEW2_USER_DATA_FOLDER`. Assim o seu perfil normal fica intacto.

## Créditos

O Godri usa trabalho de projetos open source: Servo, bindings do WebView2, wry, winit, windows-rs, adblock-rust e outros. [CREDITS.md](CREDITS.md) lista cada projeto, a licença dele e se o código foi copiado ou só usado como referência. Componentes de terceiros mantêm as próprias licenças (o Servo, por exemplo, é MPL-2.0).

## Licença

O Godri é licenciado sob a [Licença Apache 2.0](LICENSE). Você pode usar, modificar e distribuir, inclusive comercialmente. Se redistribuir o código ou um derivado, mantenha os avisos do [NOTICE](NOTICE), no app, na documentação ou no repositório.

Crédito pronto para copiar:

```
Based on Godri (https://github.com/DanielGodriNeto/godri), Apache-2.0
```

Se usar só ideias, um crédito é bem-vindo, mas a licença não exige: licença de código não cobre ideias.
