# Decisões e pendências

> Atualização de 2026-11-18 (2ª fatia): o usuário confirmou para a 2ª fatia (1) compilação e execução direta com JDK 21 (`D1`), (2) ocultação de `.class` em `.black-hole/build` com atributo `Hidden` no Windows + execução imediata do exemplo `orbit-demo` em cache oculto da sessão (`D2`), (3) encerramento automático das árvores de processos Java ativas ao fechar a IDE (`D3`) e (4) inclusão da integração futura com **PowerShell** no roadmap ([06-modulos-futuros.md](../ideias%20IDE/06-modulos-futuros.md#11-terminal-integrado-e-powershell)). Ver [registro da 2ª fatia](implementacao/09-entrega-execucao-java.md).

Origem: requisitos explícitos da conversa de planejamento com Nexus, consolidados em 2026-11-12. O usuário solicitou documentos para ler e validar. **O pacote é rascunho; requisitos confirmados não tornam as propostas técnicas aprovadas.**

## Confirmado

| Tema | Decisão |
| --- | --- |
| Plataforma | Desktop nativo Rust, interface e Core; Windows primeiro |
| Evolução | Web futura; Linux possibilidade posterior, sem suporte prometido |
| Java | Eclipse/JDT LS como base; Java 21 padrão dos projetos e outros JDKs por caminho |
| Baseline Java para o próximo ensaio | Par instalado JDT LS `1.63.0.202610161533` + Java Debug `0.53.2`; servidor Java `25.0.4.1` e aplicação Oracle Java `21.0.10`, separados. [Inventário escolhido](investigacoes/03-baseline-java-fixada.md); aplicação do pin e reteste pendentes |
| Organização inicial do desenvolvimento | Opção 2 aceita pelo usuário: um responsável, o próprio usuário no Windows, com revisões dirigidas da equipe; sem publicação de issues nesta etapa |
| Workspace | Arquivo lógico com referências a vários projetos em pastas distintas |
| Maven | Projetos independentes com `pom.xml` próprio; abrir existentes e criar `main` com estrutura padrão |
| Editor | Árvore lateral, edição, salvar e indicação de erros; autocomplete ao ponto opcional conforme esforço |
| Salvamento automático antes do Run | Configurável; desativado por padrão; quando ativado, salva arquivos modificados do projeto executado |
| Run com arquivos modificados e salvamento automático desligado | Oferece salvar e executar, última compilação válida disponível ou cancelar; decisão explícita do usuário em 2026-11-12, registrada em [INV-04](investigacoes/INV-04-salvamento-e-run.md) |
| Execuções | Múltiplas JVMs e versões coexistentes; nova execução não substitui anterior |
| Lançamentos | Uma inicialização por vez, sem exigir o término da aplicação anterior |
| Console | Aba/entrada/Stop por execução, stdout/stderr e linhas enviadas por Enter; cursor disponível em foco |
| Agilidade | Desejado build incremental automático e serviço persistente inspirado no Eclipse; técnica/desempenho não comprovados |

## Propostas que precisam de avaliação

- Fronteiras de componentes e contratos descritas em [arquitetura](02-arquitetura.md).
- Liberar a fila quando processo e console estiverem associados, sem confundir isso com prontidão da aplicação.
- Isolar artefatos/classpath por execução para preservar versões; técnica ainda investigável.
- Campos de criação Maven, método template/archetype e tratamento de destino ocupado.
- Marcos técnicos e critérios do [épico](05-epico-001.md), incluindo projeto de referência e medições.

## Pendências antes da implementação afetada

| Decisão | Consequência |
| --- | --- |
| Toolkit/editor nativo | Define integração de documentos, eventos, renderização e acessibilidade |
| Build e ponte de lançamento | Definir JDT LS/extensão/adaptador e relação entre incremental e lifecycle Maven/plugins |
| Runtime e distribuição Java | Preparar snapshot isolado e verificação dos hashes da baseline escolhida; validar servidor 25/aplicação 21, descoberta de JDKs e distribuição. O lock ainda não é consumido pelos scripts |
| Arquivo de workspace | Definir formato, caminhos, referências ausentes, duplicatas, caches e configurações compartilháveis |
| Fila e versões | Aprovar ponto de liberação, cancelamento/falha e forma de preservar artefatos/classpath |
| Fechamento e arquivos externos | Decidir processos ativos, buffers modificados, falha de escrita e conflitos externos |
| Console | Definir encoding, EOF, entrada após término e retenção/limites de saída |
| Cobertura e medição | Escolher hardware/projetos, compatibilidade JDK/plugins e métricas; debugger não confirmado |

Decisões pendentes suspendem somente sua implementação dependente. A decisão de salvamento acima tem origem identificada; seus testes de implementação ainda estão pendentes.

## Relação com o histórico

O primeiro rascunho de 2026-11-11 permanece em [10-epico-001-base-ide-java](../ideias%20IDE/10-epico-001-base-ide-java.md), identificado como histórico. As decisões desta etapa ampliam workspace, execuções e console, confirmam Windows/Java 21 e tornam autocomplete opcional. IDs do épico e dos critérios anteriores foram preservados; alterações estão indicadas no documento canônico.

Os demais documentos antigos de ideias não foram reescritos nesta etapa. Para o Protótipo 01, usar este pacote e levar divergências à revisão do usuário. Não foi criada outra lista de issues ou publicação externa.
