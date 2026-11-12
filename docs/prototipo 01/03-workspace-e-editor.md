# Workspace, projetos e editor

## Workspace lógico

**Confirmado:** um arquivo representa o workspace e contém referências por caminho a vários projetos em pastas distintas. Os projetos Maven são independentes, cada qual com seu `pom.xml`; não se trata de um único projeto Maven multimódulo.

**Proposta de comportamento:** abrir o workspace recompõe a lista de projetos e a árvore lateral sem mover suas pastas. Adicionar ou remover uma referência altera a composição lógica; remoção da referência não deve excluir o projeto do disco. Caminho ausente deve produzir um estado explicável, com possibilidade de correção.

Formato/extensão do arquivo, caminhos absolutos ou relativos, resolução de duplicatas, portabilidade, destino de caches e tratamento de projetos movidos ainda são pendências. Configurações locais e configurações compartilháveis também precisam ser separadas.

## Abertura e criação

Abrir um Maven existente deve apresentar seus arquivos e estado de preparação Java. A leitura e a edição devem continuar utilizáveis durante operações demoradas; essa é uma proposta de critério de confiabilidade.

Criar um projeto deve produzir uma aplicação Java com `main` e estrutura Maven padrão. Nome, destino, `groupId`, `artifactId` e JDK são campos sugeridos. Geração por template ou archetype, arquivos exatos, validações e reação a destino já ocupado ainda não foram escolhidos. O projeto criado deverá entrar no mesmo fluxo de abertura e execução dos existentes.

## Edição e erros

A árvore lateral e o editor permitem abrir, modificar e salvar arquivos. A indicação de erros precisa distinguir diagnóstico do texto em edição de falha da compilação usada para executar. Erros de salvamento não podem aparentar sucesso; tratamento de alterações externas e conflitos depende de política ainda a definir.

Sugestões ao digitar ponto são opcionais, conforme esforço de integração. Seu adiamento não bloqueia o aceite do protótipo. Toolkit/editor, abas de arquivos, atalhos, navegação e grau de personalização da interface ainda serão delimitados.

## Salvamento automático antes do Run

O usuário confirmou salvamento automático antes do Run configurável, **desativado por padrão**. Quando ativado, abrange os arquivos modificados do projeto executado. A configuração se refere ao acionamento de Run, sem incluir salvamento periódico. Fonte da decisão: resposta explícita do usuário em 2026-11-12, registrada em [INV-04](investigacoes/INV-04-salvamento-e-run.md).

Com esse salvamento automático desligado e arquivos modificados, o Run oferece escolha explícita entre **salvar e executar**, **executar a última compilação válida disponível** ou **cancelar**. “Última compilação válida” não significa usar código antigo silenciosamente. Se não houver uma versão válida disponível, essa opção não poderá ser apresentada como executável. Falha de build tampouco autoriza lançamento silencioso de versão anterior. A implementação e os cenários da matriz ainda não foram testados na IDE.

Fechar documentos ou a IDE com alterações não salvas, restaurar buffers e lidar com falha de escrita exigem decisões antes de implementar esses fluxos.
