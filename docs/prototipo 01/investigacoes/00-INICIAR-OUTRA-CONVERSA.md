# Iniciar a investigação em outra conversa

> Registro histórico de passagem preparado antes dos testes. Os estados e decisões atuais estão em [02-resultados](02-resultados.md).

**Data:** 2026-11-12. **Estado:** notas preparadas; todas as investigações não iniciadas. A entrega atual autoriza apenas estes documentos: nenhuma PoC, fixture, teste de produto ou implementação foi realizada. Nenhum chat, branch ou commit foi criado.

## Contexto que deve acompanhar a conversa

- Projeto: `C:/Users/vixus/Desktop/Black-Hole-IDE`; instruções em `AGENTS.md`, configuração em `.agents/team/project.json`, kit em `.agents/wwai`.
- Fonte atual: [epico-001](../05-epico-001.md), ainda rascunho. O nome/ID atual foi preservado; registros anteriores usam `epico-0001`. Não renumerar critérios ou reescrever esse histórico.
- Interface e Core nativos Rust, desktop Windows primeiro; toolkit/editor abertos. Web futura e Linux posterior não são suporte prometido.
- Java/Eclipse JDT LS; Java 21 é padrão dos projetos, com JDKs alternativos por caminho. O runtime do JDT LS depende da versão escolhida e é separado.
- Workspace lógico referencia vários Maven independentes em pastas distintas; abrir existentes e criar aplicação com `main` e estrutura Maven padrão. Não incluir Maven multimódulo neste recorte.
- Árvore, edição, salvar e erros são centrais. Autocomplete ao ponto é opcional, condicionado ao esforço.
- Várias JVMs podem coexistir, inclusive do mesmo projeto em versões distintas. Apenas os lançamentos são seriais; novas execuções não substituem as anteriores.
- Cada instância tem aba, stdout/stderr, stdin por linha/Enter e Stop próprios. Cursor em foco não depende de detectar `Scanner`; aguardar uma leitura não implica bloquear todas as threads.
- Salvamento automático **antes do Run** é configurável. Padrão, alcance dos arquivos e comportamento desligado + alterações não salvas continuam pendentes. Não é autosave periódico.
- Build incremental automático/persistente é desejado; técnica, isolamento das versões, ponto de liberação da fila e desempenho não foram comprovados.

## Leituras

Começar por [ordem do pacote](../00-LEIA-ME.md), [decisões e pendências](../06-decisoes-e-pendencias.md), [arquitetura](../02-arquitetura.md), [workspace/editor](../03-workspace-e-editor.md) e [execução/console](../04-execucao-e-console.md). Depois usar o [roteiro INV-01 a INV-05](01-roteiro-das-investigacoes.md) e preencher [resultados](02-resultados.md).

## Prompt para copiar

```text
@nexus Quero sanear as dúvidas técnicas e de produto do Protótipo 01 em outra conversa, para depois levar os resultados à conversa de planejamento original.

Projeto: C:/Users/vixus/Desktop/Black-Hole-IDE.
Leia AGENTS.md e suas referências, docs/prototipo 01/investigacoes/00-INICIAR-OUTRA-CONVERSA.md, 01-roteiro-das-investigacoes.md e 02-resultados.md, além das fontes ali vinculadas. O épico atual é docs/prototipo 01/05-epico-001.md, ID epico-001.

Preserve o recorte confirmado: Rust nativo desktop Windows, Maven independentes em workspace lógico, Java 21 nos projetos separado do runtime JDT LS, múltiplas JVMs/versões coexistentes com lançamentos seriais, consoles e Stop por instância, stdin por linhas/Enter, salvamento automático antes do Run configurável e autocomplete opcional.

Comece identificando as decisões de entrada de cada investigação e faça as perguntas necessárias antes da parte afetada. Não escolha por silêncio o comportamento com salvamento automático desligado e alterações não salvas, nem o padrão/alcance desse salvamento. Separe propostas de decisões aceitas.

Use a ordem proposta INV-05 → INV-02 → INV-03; INV-01 pode ser investigada de modo independente, e INV-04 deve resolver a decisão de produto antes dos testes de Run que dependem dela. Essas relações não solicitam criar agentes ou chats paralelos automaticamente.

As notas existentes não autorizam por si a execução de PoCs: alinhe o escopo de experimentos desta nova conversa antes de executá-los. Preserve alterações locais, não implemente a IDE inteira nem faça branch/commit/push/publicação por consequência da investigação.

Registre somente evidências reais em 02-resultados.md, com comandos, ambiente, snapshot, cenários, resultados e limitações. Diferencie leitura de fonte, hipótese, experimento e resultado comprovado. Não declare o épico aprovado por concluir uma investigação. Ao terminar, gere o resumo portátil previsto no arquivo de resultados para eu trazer à conversa original.
```

Para retornar, trazer o resumo portátil e os caminhos das evidências, incluindo decisões ainda solicitadas. Resultados negativos ou inconclusivos também são úteis; ausência de execução permanece registrada como tal.
