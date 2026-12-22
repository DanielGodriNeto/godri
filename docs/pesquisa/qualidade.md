# Qualidade

## Crash de heap 0xC0000374
- Sintoma: o processo morria cerca de 1 s após a primeira pintura, em 12 de 12 execuções.
- Causa: o título da Jump List usava um ponteiro de um vetor Rust em um `PROPVARIANT`,
  liberado depois pelo COM (liberação dupla).
- Correção: alocar o texto com o alocador do COM. Há testes para a cópia e para a ida e volta.
- Depois disso houve várias rodadas de 20 de 20 partidas sem crash.

## Playtests
| Rodada | Achados |
|---|---|
| Primeira | Crash de heap; núcleo parava de aceitar comandos; histórico sem páginas abertas pela linha de comando; download falhava no Servo |
| Terceira | 1040 testes Rust passaram; 22 de 22 páginas de UI; popups, menu de contexto e submenu corrigidos |

## Regressões automatizadas
Cada bug dos playtests ganhou um teste, com prova por reversão da correção:
crash da Jump List, rajada de comandos, histórico de CLI, download no Servo, carregamento preso,
nota não salva, popups, menu de contexto, ciclos de partida, busca no Servo, pânico do bloqueador,
filtro cosmético, lazy load e roubo de foco.

Na integração: 1052 testes Rust passaram, 7 ignorados; 18 de 18 cenários ponta a ponta.

## Lacunas (2026-12-17)
- 103 das 184 ações sem benchmark nem issue específica.
- Pacotes do plano de desempenho sem implementação (instantâneo e restauração visual).
- Redesenho de ícones sem código.
- Ferramenta de medição por peça da interface incompleta.
- Créditos de inspirações novas não registrados.
- Issues já implementadas ainda abertas.
