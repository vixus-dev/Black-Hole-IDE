# Protótipo 01 — IDE Java nativa Rust

**Estado: rascunho para leitura e validação do usuário.** Atualizado em 2026-11-12. Este pacote registra planejamento; não representa aprovação, implementação, testes de produto ou liberação para desenvolver.

O objetivo é uma IDE desktop nativa Rust para Windows, inicialmente Java/Maven, com integração Eclipse/JDT LS. Um workspace lógico reúne referências a projetos em pastas diferentes. Várias aplicações e versões podem permanecer em execução, cada uma com console, entrada e Stop próprios.

## Ordem de leitura

1. [Escopo e experiência desejada](01-escopo.md).
2. [Arquitetura e limites dos componentes](02-arquitetura.md).
3. [Workspace, projetos e editor](03-workspace-e-editor.md).
4. [Build, execuções e console](04-execucao-e-console.md).
5. [Épico e critérios de aceite](05-epico-001.md).
6. [Decisões confirmadas e pendências](06-decisoes-e-pendencias.md).

## Como interpretar

- **Confirmado:** requisito explicitamente informado pelo usuário; não significa implementado.
- **Proposta:** solução ou critério para avaliação; ainda não aprovado como desenho final.
- **Pendente:** escolha sem resposta que afeta parte do comportamento ou da implementação.
- **Opcional:** capacidade que pode ser adiada sem reprovar o recorte principal.

O épico atual é [epico-001](05-epico-001.md), ligado ao [rascunho anterior](../ideias%20IDE/10-epico-001-base-ide-java.md); registros históricos anteriores usam `epico-0001`. Este pacote é a fonte principal do planejamento do Protótipo 01; o documento anterior permanece como histórico, sem backlog concorrente. A divisão por áreas ainda não foi confirmada, portanto o épico usa marcos técnicos, sem issues formais.

As decisões vêm da conversa de planejamento com Nexus, consolidada em 2026-11-12. Paulo registrou o pacote a partir desse contrato. As fontes técnicas citadas dão contexto às propostas; não comprovam a integração da IDE. A criação da branch será feita pelo usuário posteriormente; nenhuma branch, publicação ou commit faz parte desta entrega.

## Anotações para outra conversa

Usar [iniciar outra conversa](investigacoes/00-INICIAR-OUTRA-CONVERSA.md), seguir o [roteiro INV-01 a INV-05](investigacoes/01-roteiro-das-investigacoes.md) e registrar [resultados e resumo de retorno](investigacoes/02-resultados.md). As notas foram preparadas em 2026-11-12; todas as investigações estão não iniciadas, sem PoCs executadas.
