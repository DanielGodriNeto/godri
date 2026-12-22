# Guia do Godri

Este guia mostra os recursos prontos do Godri.
Quando um recurso é parcial, o item diz o que falta.
Os atalhos são os padrões. Você pode mudá-los em Configurações > Atalhos.

## Abas

### Barra de abas
- Arraste uma aba para mudar a ordem.
- Fixe uma aba pelo menu dela, em "Fixar aba".
- Abas fixadas não fecham com "Fechar outras abas" nem com "Fechar abas à direita".
- Mude a posição em Configurações > Abas > "Posição das abas".
- Opções: topo, embaixo, esquerda e direita. Esquerda e direita mostram uma lista vertical.

### Grupos e pilhas
- Para agrupar uma aba, use "Mover para grupo" no menu da aba.
- Para criar uma pilha, solte uma aba sobre o meio de outra aba solta.
- Escolha o estilo em Configurações > Abas > "Pilhas de abas".
- Os estilos são "Em linha" e "Dois níveis".
- No estilo "Dois níveis" com lista vertical, a pilha vira sanfona: só a pilha ativa fica aberta.
- Para desfazer um grupo, use "Desagrupar abas".

### Organizar lado a lado
- Ctrl+clique nas abas que quer juntar.
- Depois, use "Organizar lado a lado" no menu da aba ou na paleta (Ctrl+K).
- Arraste as divisórias para mudar o tamanho.
- Clique duas vezes na divisória para voltar ao tamanho padrão.
- Clicar dentro de um bloco torna essa aba a ativa. A barra de endereço segue a aba.
- Para desfazer, use "Separar abas lado a lado".
- Salve um layout com "Salvar layout lado a lado…" na paleta.
- Os layouts ficam por espaço de trabalho e aparecem no painel Janelas e abas.
- Limite: junte de duas a quatro abas Chromium. Com quatro, a grade fica em 2x2.
- Limite: abas Servo não entram em lado a lado.

### Hibernar abas
- Use "Hibernar aba" no menu da aba, ou "Hibernar aba atual" na paleta.
- Hibernação automática: abas paradas hibernam sozinhas. O tempo é ajustável em Configurações > Desempenho.
- Também em Desempenho: teto de memória e "Liberar memória agora".
- Limite: a aba ativa não hiberna. Na hibernação automática, abas fixadas, lado a lado, privadas, da IA, com som, em chamada, de sites marcados como "Nunca hibernar" (no menu de ações do site) ou com formulário alterado ficam de fora; nada hiberna durante um download.

### Ctrl+Tab
- Ctrl+Tab vai para a aba usada antes. Ctrl+Shift+Tab vai para a anterior.
- Segure Ctrl para ver a lista com miniaturas.
- Solte Ctrl para escolher a aba.
- Em Configurações > Abas > "Ctrl+Tab", escolha ordenar pelo uso recente ou pela ordem da barra.
- Limite: as miniaturas são de abas Chromium normais. Outras abas mostram o ícone do site.

### Prévia ao passar o mouse
- Passe o mouse sobre uma aba para ver título, endereço e miniatura.
- As miniaturas vêm do WebView2, em abas Chromium normais.
- Ficam só na memória, até 40. Nunca são salvas em disco.

### Menu da aba
- Ações: duplicar, copiar endereço, fechar aba, fechar outras, fechar à direita e fechar duplicadas.
- "Fechar aba" tem o atalho Ctrl+W.
- "Fechar abas duplicadas" também está na paleta.

### Silenciar aba
- Clique no alto-falante da aba para silenciá-la.
- Ou use "Silenciar aba" no menu da aba.
- Limite: só abas Chromium. O Servo não tem essa função.
- O silêncio dura até trocar ou hibernar o motor da aba.

### Espaços de trabalho
- Um espaço agrupa abas. Troque de espaço pelo seletor na barra de abas.
- Crie um espaço com "Novo espaço de trabalho" na paleta.
- Mova uma aba com "Mover para espaço" no menu da aba.
- Ctrl+1 a Ctrl+9 vão para a aba de número N no espaço atual. Ctrl+9 vai para a última.

### Sessões
- Abra o painel Janelas e abas pelo trilho, pela paleta ou com Ctrl+Shift+Y.
- Salve todas as abas, ou só um espaço, com um nome.
- Abra uma sessão salva ao lado das abas atuais.
- Exclua uma sessão pelo mesmo painel.
- As sessões ficam no arquivo `sessions.json`.

### Reabrir aba fechada
- Use Ctrl+Shift+T ou "Reabrir aba fechada" na paleta.

### Motor da aba
- Com "Mostrar detalhes técnicos" ligado em Configurações > Motores, clique no selo do motor na barra de endereço para trocar entre Servo e Chromium.
- Também dá para trocar pelo menu da aba ("Trocar para...") ou pela paleta, em "Trocar motor da aba (Servo/Chromium)".
- Páginas internas não têm motor. Abas privadas e abas de agente usam sempre Chromium.
- Em abas normais, a troca leva os cookies do site junto. O login não cai.

### Aba privada
- Abra com Ctrl+Shift+N ou pelo menu Arquivo, em "Nova aba privada". A aba mostra um cadeado.
- Roda sempre no Chromium, no perfil InPrivate em memória. Não troca para Servo e não usa preenchimento automático de senhas.
- Não grava histórico, sessão, "Reabrir aba fechada", grupos, miniaturas, zoom nem ajustes por site, e não hiberna.
- Links e popups abertos a partir dela continuam privados. Os dados somem quando a última aba privada fecha.
- Limite: há um perfil só; não existem perfis de usuário. A aba privada é temporária.

## Barra de endereço

### Sugestões
- Ao digitar, a lista mostra o que Enter vai abrir, até duas abas abertas, sugestões de pesquisa (se ligadas), favoritos, histórico e o resultado da calculadora quando a conta é válida.
- Com o campo vazio, a lista mostra até três sites escolhidos com frequência na barra e completa com páginas recentes, até seis linhas.
- O restante do endereço aparece completado em linha. Setas ou Esc dispensam a conclusão.
- Expressões matemáticas simples, como `2+2` ou `pi*3`, mostram o resultado no topo; Enter copia o resultado.
- Sugestões de pesquisa do mecanismo são opcionais e vêm desligadas. Ligadas, enviam o texto digitado ao buscador e mostram até quatro frases (DuckDuckGo, Google, Bing e Brave; Startpage não tem sugestões).
- Limite: com as sugestões de pesquisa desligadas, nada do texto digitado sai da máquina por esse recurso.

### Apelidos de busca
- Digite o apelido, um espaço e a busca. Exemplo: `g rust`.
- Há cinco mecanismos prontos.
- Crie o seu em Configurações > Barra de endereço e busca > "Mecanismos personalizados".
- Informe o nome, o apelido (de 1 a 8 letras ou números) e o endereço http(s) com `%s` no lugar da busca.
- O mecanismo personalizado pode ser o padrão.

### Paleta de comandos
- Abra com Ctrl+K ou F2.
- A paleta busca abas, ações, cadeias, configurações, favoritos, histórico, notas e painéis web.
- Escolher uma nota abre o painel de notas no cartão escolhido, reabilitando o painel se ele estiver oculto.
- Escolher um painel web abre o painel escolhido.
- Quando há texto digitado, a última linha oferece pesquisar ou abrir esse texto. Setas navegam, Enter abre e Esc fecha.

### Abrir em nova aba
- Digite o endereço ou a busca e pressione Alt+Enter.
- Ctrl+T abre uma aba nova.

### Selos
- A barra mostra o selo de segurança (cadeado, aviso ou página interna), a pílula de zoom quando o zoom difere do padrão e o selo do motor quando "Mostrar detalhes técnicos" está ligado.
- Com o selo do motor visível, clicar nele troca de motor.

### Ações do site
- Abra pelo botão do site na barra de endereço, ou pela paleta, em "Ações deste site".
- Zoom do site: fica salvo para aquele site.
- Carregar imagens: liga e desliga as imagens. Vale para os dois motores.
- JavaScript: liga e desliga o script. Só em abas Chromium.
- "Redefinir tudo neste site" volta as opções do site ao padrão.
- Permissões de câmera, microfone, localização, notificações e área de transferência ficam em Configurações > Privacidade > "Permissões dos sites", com opção de revogar.
- Limite: não há bloqueio de cookies por site.

## Painéis

### Trilho e painel lateral
- O trilho mostra um botão por painel visível; os painéis web aparecem depois de um separador, e o "+" adiciona um painel web.
- O botão de ajustes no fim do trilho abre "Personalizar a barra lateral".
- Mude o lado do painel em Configurações > Painéis > "Lado do painel".
- Escolha os painéis visíveis em Configurações > Painéis > "Painéis visíveis".
- Mostre ou oculte o painel com F4 ou "Mostrar/ocultar painel lateral" na paleta.
- Ajuste a largura arrastando a borda do painel.

### Painéis prontos
- Favoritos: Ctrl+B. Ctrl+D adiciona ou remove a página atual dos favoritos. O painel agrupa os favoritos por pasta quando o arquivo tem pastas; sem pasta, ficam em "Favoritos".
- Histórico: Ctrl+H. Tem busca, agrupamento por dia e botão de limpar histórico.
- Downloads: Ctrl+J. Mostra o estado de cada arquivo e abre a pasta com "Mostrar na pasta".
- Notas: Ctrl+Shift+O. Você escreve notas livres e pode anexar o endereço da página atual. Também salva um trecho selecionado da página: no menu de contexto da página (Chromium e Servo), com texto selecionado fora de um campo, use "Salvar seleção em nota". A nota guarda o trecho e o endereço da página, mostra o trecho num bloco de citação com o site e permite editar o comentário sem perder o trecho nem a URL. O painel busca por texto, endereço e trecho; a paleta acha a nota pelo texto, pelo trecho e pelo site. A seleção salva pelo menu de uma aba privada não é gravada. Limite: o trecho guardado tem até 2000 caracteres.
- Lista de leitura: Ctrl+Shift+L. O "+" salva a página atual; o botão de marcar remove da lista.
- Feeds: sem atalho. Leitor de feeds RSS e Atom. Assine pelo botão "Assinar esta página" (procura feeds anunciados na página aberta) ou por "Endereço…" com uma URL https de site público. O painel filtra por feed, marca itens como lidos, abre os itens no navegador (Ctrl+clique ou botão do meio em nova aba) e atualiza a cada 30 minutos. Limite: até 30 assinaturas, só https de sites públicos (sem IP nem endereço local). As assinaturas e o cache ficam no computador; "Limpar histórico" apaga o cache e as marcações de lido, mas mantém as assinaturas.
- Janelas e abas: Ctrl+Shift+Y. Mostra a árvore de abas por espaço, as sessões salvas e os layouts lado a lado.
- Memória: sem atalho. Só aparece no trilho com "Mostrar detalhes técnicos" ligado. Mostra o uso de memória, abas em memória e hibernadas, e tem "Hibernar abas inativas".

### Painéis web
- Abra qualquer site http ou https como painel lateral.
- Limite: até 12 painéis web.
- Adicione um site pelo botão "+" do trilho, que abre o diálogo de novo painel. O painel dos painéis web lista os sites fixados.
- Cada painel web tem um botão no trilho.
- Os painéis usam sempre Chromium e o mesmo perfil das abas Chromium. O login vale nas duas.
- Zoom: fica salvo para cada painel (de 25% a 300%).
- Layout de celular: alterna para o modo de celular e recarrega a página.
- Badge de não lidas: aparece no trilho quando o título tem um prefixo entre parênteses ou colchetes, como "(3) Chat" ou "[12] Inbox".
- Limite: cada painel já aberto continua na memória até fechar o Godri.
- Limite: painéis web não são filtrados pelo bloqueador, não têm gestos do mouse nem preenchem senhas.

## Página inicial

- Abra com "Abrir página inicial" na paleta, pelo botão de casa ou ao abrir uma aba nova.
- O botão de casa só aparece com "Mostrar botão Página inicial" ligado em Configurações > Geral e abre o endereço definido em "Página inicial" (padrão `godri://start`).
- A página tem campo de busca; Enter pesquisa ou abre o endereço, e Alt+Enter abre em nova aba.
- O botão de ajustes no canto abre "Ajustes rápidos": fundo, atalhos por linha e quais widgets e a busca aparecem.
- Atalhos e pastas: arraste um atalho sobre outro para criar uma pasta.
- Arraste um atalho sobre uma pasta para adicioná-lo.
- Abra a pasta para usar os atalhos ou tirar alguns.
- Limite: uma pasta não pode ter outra pasta dentro.
- Os atalhos ficam em grupos, em abas no topo do quadro. O "+" cria um grupo; clique direito numa aba renomeia ou remove o grupo.
- Widgets: relógio, clima, favoritos, recentes e estatísticas do Godri (as estatísticas só aparecem com "Mostrar detalhes técnicos" ligado em Configurações > Motores).
- Ligue ou desligue os widgets em Configurações > Página inicial ou nos "Ajustes rápidos".
- O clima usa a cidade de Configurações > Página inicial > "Cidade do clima". Essa cidade vai ao Open-Meteo.
- Listas: favoritos e recentes, com seis linhas cada. Ligue ou desligue em Configurações > Página inicial.
- Fundo: escolha entre texturas (Liso, Brasa, Mar, Duo ou Grade) ou use uma imagem própria nos "Ajustes rápidos", em "Usar minha imagem…". A imagem precisa ser PNG, JPEG ou WebP, é reduzida para até 1920 px de largura em JPEG e fica guardada no armazenamento local; os dados guardados precisam caber em 2,5 MB.

## Personalização

### Tema e aparência
- Configurações > Aparência: tema claro, escuro ou do sistema.
- Também em Aparência: estilo do tema (Koi, Vivaldi ou Quente), cor de destaque, ícone do navegador (Koi Dia, Koi Noite ou imagem própria), densidade, zoom da interface, barra de status, esconder a barra de ferramentas e botões da barra.
- Densidade "Compacta" reduz a altura de barras e listas.
- O "Editor de temas" em Aparência permite escolher cores e raio dos cantos, salvar temas, importar e exportar em JSON.
- Mods de interface em Configurações > Mods de interface: galeria de mods prontos (Taskbar, Abas, Layout e Tema), criar mod com CSS e ajustes, importar e exportar JSON, ativar ou desativar.
- Limite: não há loja online de temas nem compartilhamento direto pela rede; a troca é por arquivo ou texto JSON.

### Agendar tema
- Em Aparência, ative "Agendar tema".
- Escolha horários fixos em "Horários do tema".
- Ou ative "Seguir o sol" para trocar no nascer e no pôr do sol da sua cidade.
- O nome da cidade vai ao Open-Meteo. Só o nome e a posição ficam guardados.
- O horário do sol tem margem de alguns minutos. No inverno, em latitudes altas, pode chegar a cerca de dez minutos.
- Em dia de sol constante ou noite constante, o Godri usa os horários fixos.

### Atalhos de teclado
- Abra Configurações > Atalhos.
- Clique no atalho e pressione a nova combinação.
- Esc cancela. Backspace ou Delete remove o atalho.
- Use Ctrl, Alt ou uma tecla F. Outras teclas não são aceitas.
- Se a combinação já é de outra ação, o Godri avisa.
- "Restaurar atalhos" volta tudo ao padrão.
- Também em Configurações > Atalhos: "Cadeias de comandos", listas de até 10 passos (até 20 cadeias) que rodam em ordem pela paleta. "Limpar histórico" não pode entrar numa cadeia, e o arquivo importado de configurações não traz cadeias.
- Limite: o editor grava uma combinação por ação; o motor de atalhos aceita duas etapas (por exemplo `Ctrl+K Ctrl+B`) em atalhos vindos de configurações importadas, mas não há campo para montá-las. Não há atalhos de mouse em Atalhos.
- Limite: fora da lista fixa, o atalho só funciona com o foco na interface do Godri.

### Gestos do mouse
- Ligados por padrão. Desligue em Configurações > Motores > "Gestos do mouse".
- Segure o botão direito e arraste.
- Para a esquerda: voltar. Para a direita: avançar.
- Para cima: nova aba. Para baixo e depois para a direita: fechar a aba.
- Funciona em abas Chromium e em abas Servo. Em Configurações > Motores > "O que cada gesto faz", troque a ação de cada um dos oito movimentos (L, R, U, D, DR, DL, UL e UR) ou escolha "Nada".
- As ações disponíveis são Voltar, Avançar, Nova aba, Fechar aba e Recarregar.
- Limite: os oito movimentos são fixos; não há gestos de dois botões (rocker).
- Limite: em abas Chromium, não funcionam dentro de iframes.

### Gestos de trackpad (Windows Precision Touchpad)
- Os mesmos gestos ficam em `gestureMap`; desligue em Configurações > Motores > "Gestos do mouse".
- Dois dedos para a esquerda/direita: flick horizontal curto (padrão: voltar/avançar). Rolagem comum de dois dedos (vertical, diagonal ou lenta) nunca é capturada.
- Três dedos para a esquerda/direita: próxima aba/aba anterior. Três dedos para cima/baixo: nova aba/fechar aba.
- Pinça com dois dedos afastando/aproximando: aumentar/diminuir zoom em passos de 10% (25% a 500%).
- Editável em Configurações > Motores > "O que cada gesto faz" (linhas "Trackpad: ..."), com as ações Próxima aba, Aba anterior, Aumentar zoom e Diminuir zoom.
- Implementação: `app/src/gestures.rs` (reconhecedor puro + gancho WH_CALLWNDPROC para WM_POINTER de trackpad e subclasse da janela para WM_GESTURE GID_ZOOM); eventos são observados sem consumir rolagem; o reconhecedor só dispara um gesto por toque.
- Limite: gestos de trackpad não têm teste em hardware real neste ambiente; as sequências de teste são sintéticas. Depende de driver Precision Touchpad entregando WM_POINTER/WM_GESTURE.

### Configurações
- Seções: Geral, Aparência, Navegador padrão, Abas, Páginas da web, Desempenho, Painéis, Página inicial, Barra de endereço e busca, Motores, Privacidade, Rede, Modelo de IA, IA (agentes), Extensões, Mods de interface, Atalhos e Sobre.
- Pasta de downloads: Configurações > Geral, junto com as opções de PDF, "Perguntar onde salvar cada arquivo", "Mostrar o arquivo ao terminar", restaurar sessão, botão Página inicial e endereço da página inicial.
- Privacidade: bloqueador, sites sem bloqueio, ícones dos sites, "Salvar e preencher senhas" (só abas Chromium normais; abas da IA, privadas e painéis não preenchem; as senhas ficam neste computador, cifradas pelo Windows), "Só HTTPS" (sobe http:// para https://, exceto endereços locais, redes internas e portas explícitas; só abas Chromium), "Limpar ao fechar" e "Permissões dos sites" de câmera, microfone, localização, notificações e área de transferência.
- "Limpar ao fechar" vem desligado. Ao ligar, escolha entre cookies, cache, histórico do Godri, armazenamento de sites e permissões. Não apaga favoritos, notas, lista de leitura, sessões, layouts salvos, painéis, zoom e ajustes por site, grupos, configurações nem senhas salvas. Abas do Servo não guardam dados em disco e não entram na limpeza.
- Navegador padrão: Configurações > Navegador padrão mostra se o Godri está registrado como candidato no Windows (chaves por usuário `HKCU\Software\Clients\StartMenuInternet\Godri` e `RegisteredApplications`). "Registrar como navegador padrão" grava a chave com o caminho deste executável; "Abrir Configurações do Windows" abre a página de aplicativos padrão. O Windows não permite que um programa se torne o padrão sozinho: escolha Godri na página do Windows. Nada é gravado sem clicar no botão.
- Rede: proxy do Windows (padrão), sem proxy ou proxy HTTP manual (`host:porta`, sem usuário, senha ou caminho). A mudança vale depois de reiniciar o Godri; endereços locais não passam pelo proxy.
- Modelo de IA: provedor (Ollama, LM Studio, API compatível com OpenAI ou Anthropic), modelo e chave guardada no Gerenciador de Credenciais do Windows. É usado pelo Assistente, pela tradução e pela pesquisa; sem modelo, nada é enviado.
- Extensões: instale por ID ou link da Chrome Web Store, ou por pasta. O Godri mostra as permissões antes de instalar (pacotes da Chrome Web Store passam por conferência de assinatura); dá para ligar, desligar e remover. Só funcionam em abas Chromium, e algumas funções do Chrome, como o painel lateral, ainda não existem.
- Exportar e importar configurações fica em Geral: copia e importa texto JSON só com opções de aparência e comportamento; ficam de fora busca, página inicial, HTTPS, bloqueador, limpar ao fechar, pasta de downloads, cidade e agente de IA.
- Limite: não há perfis de usuário, troca de idioma da interface nem sincronização.

## Página

### Bloqueador de anúncios e rastreadores
- Abra Configurações > Privacidade.
- Escolha entre "Desligado", "Só rastreadores" e "Rastreadores e anúncios".
- O escudo na barra de endereço mostra quantos itens foram bloqueados e abre o menu do site e dos modos.
- Exceções por site ficam na mesma seção e no menu do escudo; valem para o site e os subdomínios.
- No modo "Só rastreadores", o Godri baixa a EasyPrivacy. Em "Rastreadores e anúncios", baixa também a EasyList e as listas uBlock filters e Quick fixes (uBlock Origin). Depois, atualiza uma vez por semana.
- Sem as listas baixadas, o Godri usa uma lista pequena embutida.
- No modo "Rastreadores e anúncios", abas Chromium e Servo também escondem elementos das listas cosméticas.
- Nesse modo, regras de scriptlet das listas do uBlock também rodam nas abas Chromium e Servo. Só os scriptlets que o Godri implementa funcionam; os desconhecidos são ignorados e regras com redirect são descartadas.
- Limite: abas de IA e painéis web não são filtrados.
- Limite no Servo: esconde elementos só depois do cabeçalho e no fim do carregamento, sem observador de mudanças, e os scriptlets rodam depois do cabeçalho. Vale só para a página principal.

### Modo leitura
- Abra com F9, pelo botão da barra ou pelo menu Exibir, em "Modo leitura".
- Funciona em abas Chromium e Servo.
- Ajuste o texto com os botões de diminuir e aumentar e escolha serifa ou sem serifa com o botão "Serif"/"Sans". "Sair da leitura" ou F9 fecha.
- Limite: páginas internas, abas hibernadas e abas de agente ficam de fora.
- Limite: só mostra imagens https.

### Capturas de tela
- Capture com o botão da barra, pelo menu Ferramentas, ou pela paleta.
- Ctrl+Shift+S captura a página. Ctrl+Shift+A captura uma área.
- Capture a página inteira ou copie a página visível. A cópia da página inteira também está na paleta e no menu do botão de captura.
- Limite da captura inteira: 8000 x 16000 px CSS e 32 milhões de pixels.
- O arquivo PNG vai para `Pictures\Godri`.
- A captura visível, a área e a cópia funcionam em abas Chromium e Servo. No Servo, a captura pega só a parte visível.
- Limite: a página inteira só funciona em abas Chromium.
- Limite: abas internas, hibernadas, em modo leitura e de agente não capturam.
- Limite: não há anotação na captura.

### Localizar na página
- Abra com Ctrl+F. F3 também funciona.
- A barra mostra a contagem de resultados.
- Enter vai para o próximo. Shift+Enter vai para o anterior. Esc fecha.
- Funciona em abas Chromium e Servo.
- Limite: abas internas e hibernadas ficam de fora; no Servo, uma ocorrência dividida entre elementos pode não ser encontrada.

### Imprimir e salvar em PDF
- Ctrl+P abre a caixa de impressão.
- "Salvar como PDF" está no menu e na paleta. O arquivo vai para a pasta de downloads, sem sobrescrever outro.
- Em Configurações > Geral, escolha orientação, margens, fundos, papel (A4, Carta ou Ofício), cabeçalho e rodapé.
- Limite: só abas Chromium com página aberta; abas hibernadas, em modo leitura e de agente ficam de fora.

### Notas
- O painel de notas (Ctrl+Shift+O) guarda notas livres e também notas ligadas a um trecho da página.
- No menu de contexto de uma página (Chromium e Servo), com texto selecionado fora de um campo, use "Salvar seleção em nota". A nota guarda o trecho e o endereço da página.
- O cartão mostra o trecho num bloco de citação com o host da página. O comentário é editável sem perder o trecho nem a URL.
- O painel busca por texto, endereço e trecho. A paleta acha a nota pelo texto, pelo trecho e pelo site guardado na URL, e abre o painel no cartão escolhido.
- Limite: a seleção salva pelo menu de uma aba privada não é gravada. O trecho guardado tem até 2000 caracteres.

### Traduzir página
- Use "Traduzir a página" no menu Exibir, na paleta ou pelo botão de globo na barra de endereço.
- Antes, escolha um modelo de IA em Configurações > Modelo de IA. Sem modelo, o Godri avisa e nada é enviado.
- A tradução vai para o idioma do sistema, entre os códigos aceitos: pt, en, es, fr, de, it, nl, pl, sv, tr, ru, uk, ar, hi, ja, ko e zh.
- O resultado aparece numa caixa de leitura, sem alterar a página. Páginas longas são cortadas e avisam que só o começo foi traduzido.
- Limite: só abas Chromium com página web aberta e não hibernada. Abas de agente e privadas pedem confirmação antes de enviar o texto ao modelo.
- Limite: uma tradução por vez.

### Menu de contexto
- Clique com o botão direito numa página.
- Abas Chromium: abrir link em nova aba, em segundo plano ou em pilha; copiar endereço do link; salvar seleção em nota; salvar imagem; pesquisar seleção e inspecionar.
- Também: voltar, avançar, recarregar, imprimir e as ações de edição.
- Sugestões de ortografia do navegador aparecem no topo do menu quando existirem para a palavra.
- Abas Servo têm um menu menor: abrir link em nova aba, em segundo plano ou em pilha; copiar endereço do link; abrir imagem em nova aba; copiar endereço da imagem; pesquisar seleção; salvar seleção em nota; voltar, avançar, recarregar e ações de edição.
- Limite: o Servo não tem inspetor nem imprimir no menu da página.

### Barra de status
- Mostra o controle de zoom, o relógio e o endereço do link sob o mouse. Com "Mostrar detalhes técnicos" ligado, mostra também o motor e o uso de memória.
- Ligue ou desligue em Configurações > Aparência > "Barra de status".
- Ou use "Mostrar/ocultar barra de status" na paleta.

### Downloads
- Abra o painel de downloads com Ctrl+J.
- A pasta de downloads fica em Configurações > Geral.
- Em Configurações > Geral, ligue "Perguntar onde salvar cada arquivo" ou "Mostrar o arquivo ao terminar" se quiser; o arquivo nunca substitui outro, ganha um número no nome.
- No painel, cada item mostra Baixando, OK ou Falhou, e clicar nele abre a pasta com o arquivo selecionado.
- Limite: o Servo não tem manipulador de download.

## Modo IA

O Modo IA deixa uma IA controlar abas do espaço "Agentes", pela CLI do próprio Godri.
Ligue em Configurações > IA (agentes). Com o modo desligado, a resposta é `disabled`.
Os comandos usam o executável `Godri.exe`.

```
Godri.exe agent open https://example.com      # {"ok":true,"data":{"id":3}}
Godri.exe agent tabs
Godri.exe agent goto 3 https://example.com/outra
Godri.exe agent read 3                        # título, url e innerText (até ~42 KB)
Godri.exe agent click 3 "a.entrar"
Godri.exe agent type 3 "input[name=q]" "texto"
Godri.exe agent wait 3 load [timeout_ms]      # ou um seletor CSS; padrão 10 s, máximo 60 s
Godri.exe agent eval 3 "document.title"
Godri.exe agent handoff 3 "preciso do seu login"
Godri.exe agent status [3]
Godri.exe agent close 3
```

- A saída é uma linha JSON.
- O código de saída é 0 quando `ok`, e 1 quando não.
- Com o Godri fechado, a resposta é `{"ok":false,"error":"godri_not_running"}`.
- Erros possíveis, entre outros: `unauthorized`, `revoked`, `rate_limited`, `no_such_tab`, `waiting_human`, `not_found`, `unsupported`, `timeout`, `disabled`, `blocked_host`, `eval_denied`, `denied_by_user`, `too_many_tabs`, `tab_create_failed`, `cancelled`, `bad_request`, `bad_url`, `bad_selector`, `eval_failed`, `page_changed`, `overwrite_denied`, `file_required` e `capture_failed`.
- `type` recusa campos de senha e de cartão.
- O máximo de abas da IA é ajustável em Configurações > IA (agentes), de 1 a 16 (padrão 8). Acima disso a resposta é `too_many_tabs`.
- Abrir um site onde o perfil tem cookies, sair dos sites da tarefa, clicar em algo com efeito e rodar `eval` pedem confirmação numa caixa nativa. `eval` mostra o código e vale só para aquela execução.
- O CLI anexa o console de quem chama, mas o PowerShell não espera o executável. Use `| Out-String`, ou `Start-Process` com `-Wait` e `-RedirectStandardOutput`.
- `screenshot` salva um PNG da aba. O caminho deve ser absoluto, local e terminar em `.png`.
- Arquivo existente dá erro `file_exists`. Use `--force` para sobrescrever; com `--force`, o Godri pergunta antes de substituir.
- `eval` falha em páginas com CSP que bloqueia `eval`.
- Campos em shadow DOM e em iframes de outra origem não são lidos.
- Conexões ociosas por 60 s são fechadas. O limite é de 16 ao mesmo tempo.
- Antivírus como o Avast podem rodar o CLI duas vezes. Se isso acontecer, libere a pasta de instalação do Godri.

## Recursos de IA locais

- **Skills do assistente** (Configurações > Modelo de IA): trechos de prompt com nome (até 20; nome com 40 caracteres, texto com 2000). No painel do assistente, um clique acrescenta o texto à pergunta; nada é enviado sozinho.
- **Comandos em linguagem natural** (paleta > "Comando em linguagem natural"): parser local determinístico em português e inglês, sem chamar modelo. Reconhece nova aba, fechar aba, recarregar, voltar, avançar, zoom (aumentar, diminuir, normal, N% de 25 a 500), modo leitura (ligar, desligar, alternar), localizar texto, silenciar/desmutar e abrir/pesquisar texto. O resto é recusado sem mudar nada.
- **Automações por site** (Configurações > Páginas da web): quando uma aba web do Chromium termina de carregar, aplica "modo leitura" ou "silenciar aba" se o endereço combinar com o site (`example.com` ou `*.example.com`). Até 20 regras; abas da IA, privadas, internas e Servo ficam de fora; roda uma vez por carregamento.
- **Servidores MCP** (Configurações > Modelo de IA): lista com até 10 servidores. "Testar" faz só o aperto de mão JSON-RPC (`initialize` e `notifications/initialized`) por HTTP POST, com tempo curto; não chama ferramentas e não guarda tokens nem cabeçalhos. https para a internet; http só para localhost/127.0.0.1/::1. Em https a sessão devolvida pelo servidor não é reenviada no teste.
- **Boost** (Configurações > Modelo de IA): instrução extra de até 500 caracteres acrescentada às instruções do assistente e da tradução; vazia não muda nada.
- **Tema por descrição** (Configurações > Aparência): palavras em português ou inglês (escuro, claro, quente, vivaldi, verde, sistema, azul, laranja, rosa e outras) escolhem um tema existente de forma determinística, sem IA. Descrição desconhecida é recusada sem mudar o tema.

## Ainda não existe

- Ferramentas MCP e tokens/autenticação de MCP (o Godri só valida o endereço e testa o aperto de mão).
- Perfis de usuário (há um perfil só; abas privadas são temporárias).
- Sincronização.
- Troca de idioma da interface.
- Email e calendário.
