# Velocidade de build (medicoes)

Data: 2026-12-17. Worktree `perf-build`, branch `perf/build`, target proprio.
Todos os builds rodaram pelo wrapper de slot (janela oculta, `CARGO_BUILD_JOBS=3`,
prioridade `BelowNormal`); os tempos sao de parede, com outros builds da maquina
disputando os slots.

## O que entrou

- `.cargo/config.toml`: `[target.x86_64-pc-windows-msvc] linker = "rust-lld"`
  (o `rust-lld` ja vem no toolchain stable; nao instala nada).
- `Cargo.toml`:
  - `[profile.dev] debug = "line-tables-only"` (mantem backtrace com
    arquivo/linha, evita o PDB/DWARF completo).
  - `[profile.fast]` herda `dev`, `debug = 0`, `incremental = true`,
    `codegen-units = 256`, `lto = false` para iteracao local.
  - `[profile.release-iter]` herda `release` (opt-level=3), mas com
    `incremental = true`, `codegen-units = 256` e `lto = false` para compilar
    release rapido sem tocar no release enviado.
- `[profile.release]` usa `debug = false` e `lto = "thin"`, com os defaults
  `opt-level=3` e `codegen-units=16`. O efeito do thin LTO (tempo de build,
  tamanho e velocidade) ainda nao foi medido.

## Tempos medidos

| Medicao | Antes | Depois |
| --- | ---: | ---: |
| Build limpo `cargo build -p godri` (dev) | 1631.8 s (27m06s) | 1068.3 s (17m47s) |
| Incremental dev tocando `app/src/main.rs` | 74.5 s | 15.8 s |
| Build limpo `cargo build --profile fast -p godri` | - | 876.2 s (14m36s) |
| Incremental `--profile fast` tocando `app/src/main.rs` | - | 16.4 s |

- Limpo dev: -563.5 s (-34.5%, 1.53x) com `rust-lld` + debug line-tables-only.
  A medicao "depois" combina as duas mudancas; nao foram medidas separadas.
- Incremental dev: 74.5 s -> 15.8 s (4.7x). O custo dominante era o PDB/link
  com DWARF completo (PDB caia de ~1.2 GB para ~750 MB so nessa troca).
- `fast` (sem debuginfo): limpo 876.2 s (1.86x sobre a baseline) e incremental
  16.4 s (4.5x); na pratica empata com `dev` no incremental do binario.
- Piso restante: a compilacao limpa continua dominada por dependencias
  (Servo) e link; o ganho de config nao elimina isso.
- `cargo check -p godri` continua sendo o loop mais barato para erro de tipo;
  a primeira execucao depois de um build limpo ainda precisa gerar os rmeta
  das dependencias, depois reaproveita.
- Testes: `cargo test -p godri` em dev falha o teste de tempo
  `feed_parse::tests::huge_inputs_with_bad_patterns_stay_linear` (limite de
  10 s, estourou com 16 s sem otimizacao); use `--release` (ou
  `--profile release-iter` para iterar) para rodar a suite.
  `cargo test --release -p godri`: 978 passaram, 0 falharam, 5 ignorados
  (suite rodou em 12.2 s; build limpo release + testes levou 1654.6 s).

## sccache

Nao esta instalado (`Get-Command sccache` vazio), entao nao foi usado. Se for
aprovado instalar depois:

- `winget install Mozilla.sccache` (ou `scoop install sccache`);
- `.cargo/config.toml` com `[build] rustc-wrapper = "sccache"`, lembrando que
  crates que linkam (bin/dylib/cdylib/proc-macro) nao entram no cache.

## Proximos passos (nao implementados)

O `app` e um unico binario com ~39 mil linhas; qualquer edicao recompila e
relinka tudo. Em ordem de menor risco:

1. Extrair modulos quase independentes para uma lib (ex.: `feed_parse.rs` tem
   0 refs a `crate::`; `ai_provider.rs` 0; `grouping.rs` 2; `crx.rs`/
   `crx_sig.rs` 1-2).
2. Separar o chrome (toolbar, abas, omnibox) em crate proprio e deixar o
   binario `godri` fino.
3. Mover testes unitarios para as libs; no bin mono eles recompilam o crate
   inteiro a cada teste.
4. Rodar `cargo check -p <crate>` no loop e `--profile fast` para rodar/testar.
