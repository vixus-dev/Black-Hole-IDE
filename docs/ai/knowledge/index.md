# Conhecimento do projeto

## Investigações do Protótipo 01 — 2026-11-12

- Rodada executada sobre HEAD `5ee4621` e alterações locais preexistentes, sem código de aplicação. Fonte: [resumo e cinco registros INV-01 a INV-05](../../prototipo%2001/investigacoes/02-resultados.md), com fixtures e comandos reproduzíveis. Os testes foram autoverificados nesta sessão; não houve revisão independente.
- Decisão explícita do usuário: salvamento automático antes do Run desativado por padrão e restrito, quando ligado, aos arquivos modificados do projeto executado; quando desligado com alterações, oferecer salvar e executar, última compilação válida disponível ou cancelar. Fonte detalhada: [INV-04](../../prototipo%2001/investigacoes/INV-04-salvamento-e-run.md). Matriz da IDE ainda não executada.
- Achado técnico: JDT LS retornou `WITH_ERROR` após erro salvo, mas produziu `.class` que lança `java.lang.Error`. Guarda por status/diagnósticos e versão válida identificada são necessárias para Run; bytecode existente não prova build válido. Fonte: [INV-02](../../prototipo%2001/investigacoes/INV-02-build-e-lancamento.md).
- Isolamento A/B demonstrado apenas em fixture com snapshots; editor nativo e integração da IDE permanecem pendentes. Nenhum critério CA-EP do épico foi aprovado por estas investigações.

## Planejamento anterior à rodada de investigações — Protótipo 01, 2026-11-12

- Fonte canônica: [pacote para leitura e validação](../../prototipo%2001/00-LEIA-ME.md) e [epico-001](../../prototipo%2001/05-epico-001.md). Nome e ID atuais preservados; registros históricos anteriores usam `epico-0001`. Rascunho sem aprovação do usuário, implementação ou publicação externa; critérios revisados explicitamente no épico.
- Confirmado nesta etapa: Windows primeiro; workspace lógico multiprojeto com referências a Maven independentes; Java 21 padrão dos projetos e JDKs alternativos por caminho; salvamento automático antes do Run configurável; JVMs/versões coexistentes, lançamentos seriais, console por instância com stdin por linhas/Enter. Autocomplete ao ponto é opcional. Interface/Core Rust nativos e web futura permanecem.
- Pendente naquela etapa: valor padrão e alcance dos arquivos do salvamento automático antes do Run, além do comportamento quando desligado com arquivos modificados; essas três escolhas foram resolvidas na rodada de investigações acima. Toolkit/editor, integração de build/lançamento, distribuição do runtime JDT LS, preservação de artefatos por execução e demais políticas seguem em [decisões](../../prototipo%2001/06-decisoes-e-pendencias.md). Runtime do servidor não é confundido com Java 21 dos projetos.
- Registro documental por `/root/registro_planejamento` (Paulo, `paulo-main`), a partir do contrato de Nexus e das decisões da conversa. Snapshot: alterações locais do pacote, deste índice e aviso no épico histórico, sobre o estado anterior; outras alterações preexistentes preservadas.
- Sem issues formais por área, branch, staging ou commit. Critérios de produto não validados; checagem documental não demonstra funcionamento da IDE.
- Passagem para outra conversa, 2026-11-12: [instruções](../../prototipo%2001/investigacoes/00-INICIAR-OUTRA-CONVERSA.md), [roteiro](../../prototipo%2001/investigacoes/01-roteiro-das-investigacoes.md) e [resultados](../../prototipo%2001/investigacoes/02-resultados.md). INV-01 a INV-05 não iniciadas. Registro por Paulo a partir de Nexus; snapshot-base `5ee4621`, mais estas notas e correções mínimas de apontadores. Sem PoC, fixture ou teste de produto nesta entrega.

## Registro histórico — planejamento de 2026-11-11

O registro abaixo foi sucedido pelo pacote de 2026-11-12. Seus links representam as fontes consultadas naquela etapa; o épico atual está indicado acima.

- Snapshot documental: HEAD `149ed83` mais alterações locais de planejamento nos documentos 03, 04, 08, 11 e neste índice. Não há implementação entregue ou critérios de produto validados nesta etapa.
- Fonte: respostas explícitas do usuário na conversa com Nexus; consultas de Produto por `/root/produto_mvp` (BBB, `bbb-main`) e Arquitetura por `/root/arquitetura_mvp` (Vorcaro, `vorcaro-main`). Registro por `/root/registro_planejamento` (Paulo, `paulo-main`).
- Confirmado: desktop com interface e Core nativos Rust; interface web futura; primeira versão Java com ecossistema Eclipse; abrir Maven existentes e criar aplicações Java com `main` e estrutura Maven padrão. Java sem ferramenta de build e Gradle ficam para depois.
- Em aberto: toolkit/editor, sistema operacional, versões/distribuição Java, ponte de build/run, limites Maven, debugger e entrada interativa. Nenhuma estratégia específica de execução foi adotada.
- Fonte de verdade do item local: [epico-0001 — Primeiro ciclo Java Maven na IDE nativa Rust](../../ideias%20IDE/10-epico-001-base-ide-java.md), em elaboração, sem publicação externa. Áreas, issues e tarefas de implementação ainda não alocadas. Critérios CA-EP-01 a CA-EP-10 propostos e não validados. O rótulo histórico foi mantido; o destino acompanha o nome atual do arquivo.
- Documentos dirigidos: [arquitetura](../../ideias%20IDE/03-arquitetura-conceitual.md), [MVP](../../ideias%20IDE/04-mvp-java.md) e [decisões](../../ideias%20IDE/08-decisoes-e-pendencias.md). A atualização não equivale a revisão integral de todo o acervo.
- Alterações preexistentes em `docs/ideias IDE/10-REQUISITOS.md` e `.obsidian/workspace.json` foram preservadas, sem atribuição de autoria. O planejamento documental não autoriza staging, commit ou publicação.

## Registro histórico — inicialização de 2026-11-09

O registro abaixo descreve o snapshot daquela inicialização. As lacunas de produto ali relatadas foram parcialmente resolvidas pelo planejamento acima; seus comandos não foram executados novamente nesta atualização.

- Projeto: Black-Hole-IDE, raiz deste repositório.
- Atualização: 2026-11-09.
- Snapshot: commit `1eca74f` e alterações locais da inicialização WWAI; `.gitignore` modificado e arquivos de integração e conhecimento adicionados, ainda não commitados.
- Cobertura: inventário dos arquivos do consumidor e leitura do README e da configuração gerada. O clone `wwai/`, arquivos gerados de integração, caches e segredos foram excluídos da análise da aplicação.
- Exploração e documentação: realizadas nesta sessão, sem agentes independentes.

## Visão geral

O [README](../../../README.md) contém apenas o nome Black-Hole-IDE. Não foram encontrados código de aplicação, manifesto de dependências, testes, pontos de entrada ou instruções de execução no consumidor. Não há stack ou comportamento de produto comprovados.

## Executar e verificar

- `node --version`: executado na raiz, Node.js v25.7.0.
- `node wwai/wwai.mjs init --project <raiz> --json`: executado com sucesso; preparou as integrações para cinco hosts.
- `node wwai/wwai.mjs doctor --project <raiz> --json`: executado com sucesso; os checks da instalação passaram. A descoberta dos agentes pelo host não foi verificada.
- Build, testes, inicialização e fluxo da aplicação: não aplicáveis ao estado observado, pois não foi encontrada aplicação nem comandos correspondentes. A integração WWAI não valida uma aplicação.
- `git status` e `git ls-files`: consultados; Git avisou que não conseguiu ler o arquivo global de exclusões por permissão. A inspeção do repositório local foi possível.

## Decisões e lacunas

Uso, ambiente, escala, requisitos, stack e critérios de validação do futuro produto ainda não foram informados. Não foram criados comandos ou arquitetura para suprir essas lacunas. Ao iniciar o desenvolvimento, reconfirmar o conteúdo do repositório e definir os checks pertinentes. A revisão independente e a descoberta efetiva dos agentes nos hosts não foram verificadas.
