# Compatibilidade do Servo (P4.1)

Medido em 2026-12-10 com `scripts/compat.ps1`. Cada página abre uma vez no Servo e uma vez no Chromium, com janela oculta e pasta de dados isolada. O script grava as duas capturas lado a lado, os erros de console do Chromium e uma nota automática. A coluna "Final" abaixo vem da nota automática corrigida à mão depois de olhar cada captura.

## Como ler

- **Servo não tem porta de DevTools.** O script o avalia só por pixels: o framebuffer (`GODRI_SNAPSHOT`) dá a fatia de pixels que diferem da cor dominante, comparada com a da captura do Chromium. Automático: verde com 70% ou mais, amarelo de 35% a 70%, vermelho abaixo disso, em branco ou sem imagem.
- **A nota automática é só triagem e erra.** O WhatsApp saiu verde (97%) porque a tela "WhatsApp works with Firefox 115+, update" ocupa tantos pixels quanto a tela do QR. Por isso a coluna "Final" existe: olhe as capturas antes de confiar numa cor.
- **Verde quer dizer "desenha", não "funciona".** Clique, login e edição não são testados. O vídeo é julgado só pelo que a página mostra.
- O Chromium rodou no tema escuro e o Servo no claro, e a janela do Servo é menor. Isso desloca a razão em alguns pontos, não em 50% ou mais.
- O tempo até o primeiro desenho só existe para o Chromium (`first-contentful-paint`, de 0,3 a 2,2 s). Para o Servo não há medida confiável.
- Para abrir o Servo em hosts de `CHROMIUM_HOSTS` (YouTube, WhatsApp), o script usa a política "auto" com uma regra aprendida por host (`engine-rules.json` numa pasta de dados isolada). As regras vêm antes da lista fixa em `router.rs`, então nada no roteador muda.

## Resultado

| Site | Página | Auto | Final | Observação (capturas) |
|---|---|---|---|---|
| controle | example.com | verde | verde | igual ao Chromium |
| controle | about:blank (quebrada de propósito) | vermelho | vermelho | o controle negativo funciona |
| YouTube | início | vermelho | **vermelho** | só o esqueleto cinza: barra de busca vazia e três círculos; nenhum conteúdo |
| YouTube | busca | vermelho | **vermelho** | tela em branco no Servo |
| YouTube | vídeo (`/watch`) | amarelo | **vermelho** | o player desenha, mas diz "Your browser can't play this video"; título e lista de vídeos relacionados ficam em esqueleto |
| WhatsApp Web | tela do QR | verde | **vermelho** | o site recusa o navegador: "WhatsApp works with Mozilla Firefox 115+, update"; o QR não aparece |
| GitHub | início | amarelo | amarelo | |
| GitHub | repositório | amarelo | amarelo | cabeçalho sem o logo e sem a busca; a lista de arquivos fica em esqueleto, sem commits nem datas; faltam as abas de branches e tags |
| GitHub | arquivo (README) | amarelo | amarelo | |
| GitHub | issue | amarelo | amarelo | 2 erros de console no Chromium |
| GitHub | pull request (`/pull/50697`) | amarelo | amarelo | a aba "Files changed" (diff) não foi aberta |
| GitHub | login | vermelho | **amarelo** | formulário e botão aparecem; faltam "Continue with Google/Apple" e o link de passkey (carregados por script) |

## Conclusão para o roteador (P4.3)

- YouTube e WhatsApp Web ficam no Chromium: o Servo falha nos dois (conteúdo que não carrega, vídeo recusado, navegador não suportado). Isso confirma a hipótese do `PROPOSALS.md` com evidência.
- GitHub no Servo **não está verde em nenhuma página**: desenha a estrutura e perde o que depende de script (lista de arquivos, commits, cabeçalho). A regra "GitHub só leitura no Servo" só vale se a matriz mostrar verde; hoje mostra amarelo. Recomendação: não mover GitHub para o Servo por enquanto.
- Para P4.2 (queda automática): os sinais mais úteis que a matriz mostra são tela em branco ou só esqueleto, e a mensagem "navegador não suportado". Uma sonda de `MediaSource` e do navegador cobriria YouTube e WhatsApp.

## Sinais automáticos e sugestão (#44)

- **Queda automática (P4.2, `servo_fallback::verdict`)**: a sonda roda uma vez no fim do carregamento e move a aba para o Chromium (com os cookies) quando a página fica em branco, recusa o navegador em página curta, não toca vídeo por falta de `MediaSource`, ou responde `Content-Disposition: attachment`; uma queda do Servo (`notify_crashed`) também move. A escolha fica em `engine-rules.json` para o site (`rules.remember`).
- **Só sugestão (`servo_fallback::suggestion` e `stalled`)**: erro de script não capturado numa página com menos de 200 caracteres de texto legível, ou carregamento que passa de 20 s sem terminar, mostram a barra "Abrir no Chromium" com "Dispensar". Nada troca sozinho; um artigo longo com erro de script não é sugerido. Sem o usuário aceitar, a aba continua no Servo.
- **Abrir no Chromium**: o botão da barra envia `suggestion_accept` (usa a mesma troca manual de `swap` e grava a regra do site em `engine-rules.json`). "Dispensar" envia `suggestion_dismiss`.
- **Lista de sites sempre em Chromium**: a lista fixa `CHROMIUM_HOSTS` em `router.rs`, mais as regras aprendidas por site em `engine-rules.json` (troca manual pelo selo/menu, aceite da sugestão ou queda automática). `enginePolicy: "servo"` ainda respeita as regras de Chromium; `enginePolicy: "chromium"` sempre usa Chromium.
- **Limites**: o gancho de erro (`ERROR_HOOK_SCRIPT`) é avaliado em `HeadParsed`, então erros de scripts do `<head>` antes disso não são contados, e erros de console do Servo continuam sem porta. A barra é da UI WebView2; a UI nativa (`--native-ui`, opcional) ainda não desenha sugestões de motor. A detecção de travamento mede o carregamento da aba ativa e só sugere; páginas legitimamente lentas podem gerar a oferta, que é dispensável.

## Limites desta medida

- Uma execução por página; GitHub e YouTube mudam todo dia e os números oscilam um pouco (52% e 53% na mesma página em duas execuções).
- A captura do Servo sai no 20º quadro desenhado. O script espera 20 s antes e força redesenhos; uma página mais lenta que isso pode sair incompleta.
- Sem erros de console do Servo.
- Nenhuma página testada exige login.

## Rodar de novo

```
scripts\compat.ps1 -Out C:\tmp\compat [-Only github] [-Wait 20] [-Settle 20]
scripts\compat.ps1 -SelfTest      # só a lógica de nota (10 verificações)
```

Precisa do PowerShell 7 e de um `godri.exe` de release (usa `$env:CARGO_TARGET_DIR\release` se definido). O script copia o exe para a pasta de saída e roda a cópia, para não dividir estado com outra instância. Saída: `report.md`, `results.json`, `NN-lado-a-lado.png`. Leva cerca de 15 minutos.
