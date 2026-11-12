# Conhecimento do projeto

## Planejamento atual — Protótipo 01, 2026-11-12

- Fonte canônica: [pacote para leitura e validação](../../prototipo%2001/00-LEIA-ME.md) e [epico-0001](../../prototipo%2001/05-epico-0001.md). Rascunho sem aprovação do usuário, implementação ou publicação externa; IDs preservados e critérios revisados explicitamente.
- Confirmado nesta etapa: Windows primeiro; workspace lógico multiprojeto com referências a Maven independentes; Java 21 padrão dos projetos e JDKs alternativos por caminho; salvamento automático antes do Run configurável; JVMs/versões coexistentes, lançamentos seriais, console por instância com stdin por linhas/Enter. Autocomplete ao ponto é opcional. Interface/Core Rust nativos e web futura permanecem.
- Pendente: valor padrão e alcance dos arquivos do salvamento automático antes do Run, além do comportamento quando desligado com arquivos modificados; toolkit/editor, integração de build/lançamento, runtime JDT LS, preservação de artefatos por execução e demais políticas em [decisões](../../prototipo%2001/06-decisoes-e-pendencias.md). Runtime do servidor não é confundido com Java 21 dos projetos.
- Registro documental por `/root/registro_planejamento` (Paulo, `paulo-main`), a partir do contrato de Nexus e das decisões da conversa. Snapshot: alterações locais do pacote, deste índice e aviso no épico histórico, sobre o estado anterior; outras alterações preexistentes preservadas.
- Sem issues formais por área, branch, staging ou commit. Critérios de produto não validados; checagem documental não demonstra funcionamento da IDE.

## Registro histórico — planejamento de 2026-11-11

O registro abaixo foi sucedido pelo pacote de 2026-11-12. Seus links representam as fontes consultadas naquela etapa; o épico atual está indicado acima.

- Snapshot documental: HEAD `149ed83` mais alterações locais de planejamento nos documentos 03, 04, 08, 11 e neste índice. Não há implementação entregue ou critérios de produto validados nesta etapa.
- Fonte: respostas explícitas do usuário na conversa com Nexus; consultas de Produto por `/root/produto_mvp` (BBB, `bbb-main`) e Arquitetura por `/root/arquitetura_mvp` (Vorcaro, `vorcaro-main`). Registro por `/root/registro_planejamento` (Paulo, `paulo-main`).
- Confirmado: desktop com interface e Core nativos Rust; interface web futura; primeira versão Java com ecossistema Eclipse; abrir Maven existentes e criar aplicações Java com `main` e estrutura Maven padrão. Java sem ferramenta de build e Gradle ficam para depois.
- Em aberto: toolkit/editor, sistema operacional, versões/distribuição Java, ponte de build/run, limites Maven, debugger e entrada interativa. Nenhuma estratégia específica de execução foi adotada.
- Fonte de verdade do item local: [epico-0001 — Primeiro ciclo Java Maven na IDE nativa Rust](../../ideias%20IDE/11-epico-0001-base-ide-java.md), em elaboração, sem publicação externa. Áreas, issues e tarefas de implementação ainda não alocadas. Critérios CA-EP-01 a CA-EP-10 propostos e não validados.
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
