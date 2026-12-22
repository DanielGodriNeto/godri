# Fundação da UI nativa

Melhoria na branch `feat/v4-fundacao`: preparar a UI nativa para várias equipes em paralelo, com velocidade como requisito.

## O que mudou

- O estado, as ações, o snapshot, o teste de clique e a lógica de perfis saíram de arquivos grandes para arquivos próprios.
- Os tipos do contrato (`Item`, `Role`, `HitTarget::Part`) entraram na branch.
- 14 fatias novas têm arquivo próprio com as assinaturas congeladas.
- Um despacho único (`native_ui/slices.rs`) leva layout, pintura, clique, teclado e texto a cada fatia.
- Os cliques e teclas de menus, perfis, ajustes, barra lateral, página inicial e barra de status saíram de `input.rs` e `keys.rs` para o arquivo de cada um.
- Texto digitado e composição IME não passam de uma aba para outra. Cada aba guarda seu rascunho só em memória.
- Pintura, clique e limites da página usam um único layout em cache, calculado uma vez por mudança.

## Verificação

- `cargo test -p godri native_ui::`: 97 aprovados, 0 falhas.
- `cargo check -p godri`: sem erros.
- A suíte completa não foi rodada depois destas mudanças.
- Nenhum benchmark foi feito. Não há número de velocidade a afirmar.
- A aparência não foi conferida em tela.

## Em aberto

- Ativar o desenho V4 e apagar o `Classic`: depende da faixa superior e da linha de abas, ainda não desenhadas no crate `chrome`.
- Menus, perfis, ajustes, barra lateral, página inicial e barra de status ainda não seguem `layout`/`items`. O teste de contrato cobre só as 14 fatias novas.
- Cliques da barra de abas e da barra de ferramentas continuam em `input.rs`.
- O `tick` de animação das fatias existe, mas o laço principal ainda não o agenda.
- Todo clique ainda repinta a janela inteira.
- Fatias sobre a página só aparecem quando a camada flutuante estiver pronta.
