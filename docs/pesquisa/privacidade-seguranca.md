# Privacidade e segurança

Os itens abaixo descrevem o estado na data de cada auditoria (2026-12-22).

## Aba privada em IA e rede
Veredito para a interface padrão: aprovado. Método: leitura de código, sem execução.

| Recurso | Barreira para aba privada |
|---|---|
| Assistente e resumo | Contexto exclui privadas; leitura e consentimento recusam |
| Automações por site | Ignoradas |
| Agrupamento | Só aprende com abas persistentes |
| Índice e busca semântica | Privada não gera evento de histórico |
| Sugestões remotas e locais | Exigem aba persistente; privada não grava |
| Canal do agente | Só abas criadas para o agente |
| Miniaturas, sessão, histórico, zoom | Filtrados antes do disco |
| Permissões | Não são lembradas |

Achado médio, só na interface legada e com opção desligada por padrão: o serviço de ícones
de sites podia receber o host de uma aba privada. A correção proposta é usar o ícone de letra.

Não verificado: tráfego de rede real, o que extensões enxergam em InPrivate e
composição de teclado durante a troca de aba.

## Tradução e consentimento
Revisão aprovada: tradução recusada em aba privada e consentimento de IA ligado à aba
e ao endereço, com texto claro sobre o que é enviado.

## Auditoria de pré-release
Problemas apontados para resolver antes da release:
- Pedido de permissão de site não aparecia.
- "Limpar ao fechar" não apagava cookies nem cache na interface nativa.
- Atalhos básicos eram engolidos.
- Não havia como abrir aba privada.
- Sem aviso de site inseguro nem painel do site.
- Painel de downloads não abria itens e mostrava texto de depuração.
- Itens de menu de espaço de trabalho não faziam nada.

Antes do MVP: acessibilidade, erros de gravação em disco, listas fixas em 30 itens,
animação contínua na página inicial e instalação/atualização.

## Plano de dados antes da release
Ordem, com um responsável por arquivo: gravador durável; regras puras do agente; lógica de
permissões; limpeza; integração de permissões; encerramento e "limpar agora"; início;
rótulos; interfaces nativas.
