# I. Primeiro ciclo Java Maven na IDE nativa Rust

> **Registro histórico de 2026-11-11.** O planejamento canônico de `epico-001` está agora em [docs/prototipo 01/05-epico-001.md](../prototipo%2001/05-epico-0001.md), consolidado em 2026-11-12 como rascunho para revisão. Consulte a [ordem de leitura](../prototipo%2001/00-LEIA-ME.md). O conteúdo abaixo foi preservado como histórico; seus critérios foram refinados no documento novo, sem duplicar o épico ou criar outro backlog.

- **ID:** `epico-001`.
- **Estado:** em elaboração; planejamento local, sem implementação.
- **Origem:** conversa de planejamento de 2026-11-11 e decisões em [08-decisoes-e-pendencias](08-decisoes-e-pendencias.md).
- **Consolidação:** Nexus, com consultas de Produto (BBB) e Arquitetura (Vorcaro); registro documental por Paulo.
- **Referência externa:** nenhuma publicação realizada.

## II. Dependências e pertencimento

Pertence à primeira versão Java da Black-Hole-IDE. Não há dependências bloqueantes identificadas por IDs de outros itens. Plataforma, toolkit/editor, versões Java e estratégia de build/run precisam ser definidos antes da implementação afetada.

A divisão por áreas ainda não foi confirmada. Não há issues ou tarefas de implementação alocadas; as capacidades abaixo não constituem uma divisão por áreas adotada.

## III. Descrição resumida

Permitir que o criador abra um projeto Maven existente ou crie uma aplicação Java com `main` e estrutura Maven padrão, edite com assistência Java do ecossistema Eclipse, compile, execute, acompanhe o resultado, pare a aplicação e retome o trabalho posteriormente em uma IDE desktop nativa Rust.

O **protótipo** deverá provar a integração em ambiente controlado, podendo usar dependências previamente configuradas. O **MVP** deverá tornar esse ciclo repetível no projeto de referência, com salvamento confiável, configurações reutilizáveis e tratamento das falhas relevantes. O sucesso do protótipo não aprova automaticamente o MVP.

## IV. Detalhamento

### Decisões confirmadas

- Interface desktop e Core nativos em Rust. Toolkit e editor ainda não escolhidos.
- Primeira versão focada em Java, usando o ecossistema Eclipse como base da integração Java.
- Abertura de projetos Maven existentes e criação de novos projetos Maven.
- O novo projeto será uma aplicação Java com `main` e estrutura Maven padrão. Um criador Spring Boot não faz parte desse fluxo inicial.
- Interface web, Java sem ferramenta de build e Gradle ficam para depois.
- Esta etapa é de planejamento, sem autorização de implementação inferida do documento.

### Jornada proposta

1. **Entrar:** escolher abrir uma pasta Maven existente ou criar um projeto. A criação poderá solicitar nome, destino, `groupId`, `artifactId` e JDK; campos e método de geração ainda são propostas. Destino ocupado e dados inválidos precisam de comportamento definido antes de implementar.
2. **Preparar:** mostrar arquivos e estado da integração Java — iniciando, importando/indexando, pronto ou falhou — sem bloquear a edição.
3. **Editar:** trabalhar com explorer, abas, editor, diagnósticos, autocomplete e navegação para definição. Problemas e saída terão visualizações próprias. Proposta inicial: uma janela e um workspace ativo por vez.
4. **Executar:** selecionar uma configuração reutilizável com classe principal, JDK, argumentos e diretório de trabalho; resolver dependências/classpath e compilar antes da execução. A política para alterações não salvas será explícita.
5. **Acompanhar:** exibir saída, erros e estado da execução; permitir parar e executar novamente.
6. **Retomar:** preservar arquivos salvos e configurações ao fechar e reabrir. Restauração de abas/layout e recuperação de texto não salvo ainda precisam de recorte próprio.

### Fronteiras propostas

| Componente | Responsabilidade no ciclo inicial |
| --- | --- |
| Interface nativa Rust | Documentos em edição, interação, apresentação dos estados, sugestões, problemas e saída |
| Core Rust | Workspace, arquivos, configurações, contratos e supervisão de processos |
| Integração Java / JDT LS | Comunicação de linguagem e modelo de projeto; sincronização de documentos e recuperação do serviço |
| Integração de build/run | Resolver preparação, classe principal, JDK e classpath compatíveis com o projeto Maven |
| Task Runner mínimo | Identificar cada execução, acompanhar estado/saída/resultado e parar seus processos associados |

O JDT LS e a aplicação Java possuem processos/ciclos de vida distintos. A JVM executa a aplicação; os componentes Eclipse participam da integração Java. Ainda será investigada a ponte de lançamento associada ao JDT LS, por exemplo com uma extensão como [Java Debug](https://github.com/microsoft/java-debug), ou um adaptador próprio que use o modelo Java e inicie a JVM. Nenhuma dessas opções foi escolhida; Maven CLI não é um requisito confirmado.

A compilação incremental usada na edição não comprova, por si, que o ciclo Maven com plugins ou geração de código foi atendido. A estratégia deverá definir essa relação e demonstrar classpath correto. O runtime que inicia o JDT LS também deve ser distinguido do JDK alvo do projeto; versões serão fixadas após seleção e validação. Referência técnica: [Eclipse JDT LS](https://github.com/eclipse-jdtls/eclipse.jdt.ls), consultada por Nexus durante o planejamento.

Contratos a detalhar antes da integração: identidade/versão dos documentos e texto não salvo; sessão e capacidades do serviço Java; configuração de execução versus instância em execução; localização de configurações e caches; encerramento e recuperação ao fechar ou trocar workspace. Preservar a separação interface/Core permite estudar uma interface web futura sem introduzir servidor remoto neste MVP.

### Limites e decisões pendentes

- Sistema operacional inicial, hardware e projeto Maven de referência.
- Toolkit/editor nativo, acessibilidade, layout e atalhos essenciais.
- JDKs suportados; instalação, descoberta e distribuição de JDT LS/JDK.
- Suporte Maven multimódulo, plugins e geração de código; estrutura exata e método de criação dos novos projetos.
- Estratégia de build/run e descoberta da classe principal/classpath.
- Necessidade de debugger e de entrada interativa (`stdin`); painel de saída não equivale a terminal interativo.
- Política de salvamento antes de executar, alterações externas e fechamento com arquivos modificados.
- Formato/local das configurações, limites de saída e política de encerramento de processos.

Banco de dados, IA, Docker, colaboração, marketplace e demais módulos futuros permanecem fora do MVP conforme [04-mvp-java](04-mvp-java.md). Não se propõe SDK público de plugins neste épico.

### Integração e validação futura

Categoria prevista: **coordenada**, pela integração entre interface, Core e serviços/processos Java. Nexus coordena o aceite integrado; a atribuição de componentes e a decomposição em issues dependerão das áreas confirmadas. A execução futura requer checks pertinentes, validação de comportamento por Jacquin e revisão técnica independente conforme as políticas do projeto.

Proposta de sequência: interface/editor e workspace → assistência Java → build/run → criação Maven → recuperação e persistência → cenário integrado. A ordem poderá mudar após as decisões estruturais; não é um plano de tarefas liberadas.

O projeto de referência deverá incluir ao menos uma dependência externa para verificar classpath, além de cenário de erro de compilação e execução longa para testar Stop. Medir separadamente abertura da janela, preparação Java e resposta do editor; metas numéricas dependem do hardware/projeto definidos.

## V. Critérios de aceite propostos

Todos os critérios abaixo são do **épico**, estão **não validados** e ainda precisam de refinamento com as decisões pendentes. Nenhum resultado de execução foi produzido nesta etapa.

| ID | Cenário e resultado observável | Verificação prevista |
| --- | --- | --- |
| CA-EP-01 | Abrir o Maven de referência apresenta seus arquivos e estado Java, mantendo a edição disponível durante a preparação | Percorrer abertura/importação no ambiente alvo |
| CA-EP-02 | Criar uma aplicação com `main` e estrutura Maven padrão produz um projeto que a própria IDE consegue abrir, compilar e executar | Criar em destino novo e percorrer o ciclo completo |
| CA-EP-03 | Editar e salvar preserva o conteúdo; fechamento com modificações oferece tratamento explícito; falha de salvamento não aparece como sucesso | Alterar, salvar, tentar fechar e simular falha de escrita |
| CA-EP-04 | Diagnósticos acompanham o conteúdo em edição; autocomplete e navegação funcionam no mesmo projeto | Introduzir/corrigir erro e usar completion/definição antes e após salvar |
| CA-EP-05 | Run usa a configuração escolhida e a versão esperada do código, incluindo uma dependência externa no classpath; saída e resultado são visíveis | Executar projeto com dependência e observar resultado |
| CA-EP-06 | Build com erro informa a falha e não executa silenciosamente uma versão antiga da aplicação | Introduzir erro e acionar Run |
| CA-EP-07 | Stop encerra os processos associados à execução e permite iniciar novamente | Parar execução longa e conferir ausência de processo órfão |
| CA-EP-08 | Falha do JDT LS ou da aplicação não congela a interface nem elimina texto em edição; há estado e ação de recuperação claros | Interromper processos controladamente durante edição/execução |
| CA-EP-09 | Fechar e reabrir preserva arquivos salvos e configurações de execução válidas, sem reutilizar uma sessão de processo encerrada | Reabrir e repetir o ciclo |
| CA-EP-10 | Ambiente incompatível ou projeto não suportado informa a causa e uma ação possível, sem indicar prontidão indevida | Exercitar ausência de JDK e projeto fora do recorte |

Concluir futuras tarefas ou issues não concluirá o épico sem demonstrar essa integração. O rascunho não publica nem encerra registros externos.
