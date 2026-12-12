# Modelo de issue

Cada issue é uma unidade lógica que um subagente executa sozinho, do começo ao fim. Frases curtas, voz ativa, português.
Se a especificação passar de ~150 linhas ou servir a várias issues, ela vai para `docs/issues/<slug>.md` e a issue aponta para lá.

```markdown
## Problema
O que falta ou está errado, e por que importa.

## O que fazer
A feature ou a correção, em poucas frases.

## Onde
Arquivos e símbolos reais (confirmados no codegraph) e módulos novos com nome e lugar.

## Estrutura
Tipos, funções, fluxo de dados, comandos IPC, onde fica o estado, como persiste. Diagrama mermaid se ajudar.

## Passos
1. Cada passo é um commit atômico (compila e passa em `cargo test --release -p godri` sozinho).

## Testes (escritos ANTES do código)
- Caminho feliz, bordas, erros.
- Testes de UI headless (`app/ui/tests/<nome>.html`, rodados por `scripts/ui-check.mjs`) quando houver UI.

## Critérios de pronto
- [ ] ...

## Segurança e privacidade
Riscos específicos desta issue.

## Depende de
`#N`

## Regras do projeto
Ver "Antes de todo push" em CLAUDE.md. Resumo: nunca abrir o app sem APPDATA e WEBVIEW2_USER_DATA_FOLDER isolados; janelas sempre ocultas; CARGO_TARGET_DIR definido; `cargo test --release -p godri`; merge --no-ff; sem menção a IA.
```

## Labels

- Área: `area:ai`, `area:ui`, `area:network`, `area:perf`, `area:security`, `area:engine`, `area:tooling`, `area:research`.
- Tipo: `type:feature`, `type:bug`, `type:research`.
- Prioridade: `priority:high`, `priority:medium`, `priority:low`.
- `needs-decision`: o dono precisa decidir antes (ou o item está adiado).
- Onda: `wave:2`, `wave:3`, `wave:4`, `wave:5` (ver `docs/research/vivaldi-gap.md`, Parte 8).

## Convenções

- Commits: Conventional Commits, `Refs DanielGodriNeto/godri#N`. Docs em commit separado do código.
- O repositório é público: nada de nome, caminho pessoal (`C:\Users\...`), aba ou dado pessoal em código, teste, print ou texto.
- Arquivos com mais de ~300 linhas (`tabs.rs`, `webview2_ext.rs`, `servo_engine.rs`, `settings.js`, `startpage.js`): consultar o codegraph e ler só os trechos.
- Depois de mudança estrutural: `codegraph sync`.
