# Decisões e pendências

Origem: requisitos explícitos da conversa de planejamento com Nexus, consolidados em 2026-11-12. O usuário solicitou documentos para ler e validar. **O pacote é rascunho; requisitos confirmados não tornam as propostas técnicas aprovadas.**

## Confirmado

| Tema | Decisão |
| --- | --- |
| Plataforma | Desktop nativo Rust, interface e Core; Windows primeiro |
| Evolução | Web futura; Linux possibilidade posterior, sem suporte prometido |
| Java | Eclipse/JDT LS como base; Java 21 padrão dos projetos e outros JDKs por caminho |
| Workspace | Arquivo lógico com referências a vários projetos em pastas distintas |
| Maven | Projetos independentes com `pom.xml` próprio; abrir existentes e criar `main` com estrutura padrão |
| Editor | Árvore lateral, edição, salvar e indicação de erros; autocomplete ao ponto opcional conforme esforço |
| Salvamento automático antes do Run | Configurável; valor padrão e alcance dos arquivos a salvar ainda abertos |
| Execuções | Múltiplas JVMs e versões coexistentes; nova execução não substitui anterior |
| Lançamentos | Uma inicialização por vez, sem exigir o término da aplicação anterior |
| Console | Aba/entrada/Stop por execução, stdout/stderr e linhas enviadas por Enter; cursor disponível em foco |
| Agilidade | Desejado build incremental automático e serviço persistente inspirado no Eclipse; técnica/desempenho não comprovados |

## Propostas que precisam de avaliação

- Fronteiras de componentes e contratos descritas em [arquitetura](02-arquitetura.md).
- Liberar a fila quando processo e console estiverem associados, sem confundir isso com prontidão da aplicação.
- Isolar artefatos/classpath por execução para preservar versões; técnica ainda investigável.
- Campos de criação Maven, método template/archetype e tratamento de destino ocupado.
- Marcos técnicos e critérios do [épico](05-epico-0001.md), incluindo projeto de referência e medições.

## Pendências antes da implementação afetada

| Decisão | Consequência |
| --- | --- |
| Run com salvamento automático desligado e alterações não salvas | Escolher bloquear/pedir salvar **ou** oferecer salvar e executar / última compilação válida / cancelar; sem decisão por silêncio |
| Padrão e alcance do salvamento automático antes do Run | Definir se vem ativado e quais arquivos são salvos, considerando o projeto alvo/configuração |
| Toolkit/editor nativo | Define integração de documentos, eventos, renderização e acessibilidade |
| Build e ponte de lançamento | Definir JDT LS/extensão/adaptador e relação entre incremental e lifecycle Maven/plugins |
| Runtime e distribuição Java | Fixar versão JDT LS, runtime compatível, descoberta de JDKs e configuração manual ou gerenciada |
| Arquivo de workspace | Definir formato, caminhos, referências ausentes, duplicatas, caches e configurações compartilháveis |
| Fila e versões | Aprovar ponto de liberação, cancelamento/falha e forma de preservar artefatos/classpath |
| Fechamento e arquivos externos | Decidir processos ativos, buffers modificados, falha de escrita e conflitos externos |
| Console | Definir encoding, EOF, entrada após término e retenção/limites de saída |
| Cobertura e medição | Escolher hardware/projetos, compatibilidade JDK/plugins e métricas; debugger não confirmado |

Decisões pendentes suspendem somente sua implementação dependente. Nenhuma delas foi preenchida automaticamente para tornar este documento aparentemente completo.

## Relação com o histórico

O primeiro rascunho de 2026-11-11 permanece em [11-epico-0001-base-ide-java](../ideias%20IDE/11-epico-0001-base-ide-java.md), identificado como histórico. As decisões desta etapa ampliam workspace, execuções e console, confirmam Windows/Java 21 e tornam autocomplete opcional. IDs do épico e dos critérios anteriores foram preservados; alterações estão indicadas no documento canônico.

Os demais documentos antigos de ideias não foram reescritos nesta etapa. Para o Protótipo 01, usar este pacote e levar divergências à revisão do usuário. Não foi criada outra lista de issues ou publicação externa.
