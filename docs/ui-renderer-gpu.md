# UI renderer: decisão sobre GPU (issue #192)

Data: 2026-12-17. Sem benchmark novo nesta mudança (a máquina estava em uso para jogos).

## Decisão

Manter o renderer GDI como padrão nesta fase e **não** adicionar Direct2D/DirectWrite/DXGI ainda.

Motivo: o guia (`guia/pesquisa/ui-gpu-icones.md`) condiciona a migração a medir a pintura GDI
depois das otimizações de P0/P1 (dano parcial, cache GDI, estado sem mudança, texto medido).
Essas otimizações foram aplicadas nesta branch:

- dano parcial + backbuffer persistente com capacidade arredondada (#191, #193, #202);
- cache de brushes/pens/medições/ícones em `GdiCache` (#194, #197);
- snapshot comparado antes de reconstruir/redesenhar (#196);
- ícones vetoriais com máscara alfa anti-aliasizada via `AlphaBlend` (#204, #205).

O piso de latência perceptiva continua sendo o refresh do monitor (16,7 ms a 60 Hz, 6,9 ms a
144 Hz); trocar GDI por swapchain DXGI sem medir pode adicionar fila de present.

## Quando revisitar

Migrar para Direct2D + DirectWrite sobre swapchain DXGI (features `Win32_Graphics_Direct2D`,
`Win32_Graphics_DirectWrite`, `Win32_Graphics_Dxgi` do crate `windows`) se, no baseline GDI
otimizado, a pintura p95 passar de ~3 a 5 ms ou a CPU ficar saturada em resize/scroll/hover,
especialmente em 4K/200%. Manter fallback WARP/GDI para RDP e tratar perda de dispositivo.

## Plano de medição (quando houver máquina livre)

1. Instrumentar QPC em `NativeChrome::paint`: início, fim do desenho, fim do `BitBlt`,
   `dirty_area / window_area`, motivo do redraw.
2. 1000 teclas e 1000 movimentos de mouse em 1400x880 a 100/150/200%; p50/p95/p99.
3. A/B com PresentMon (`MsUntilDisplayed`), WPA/ETW de CPU/GPU e teste em RDP/WARP.
4. Diff de screenshots em 100/125/150/200% para texto/ícones e ausência de fantasma visual.
