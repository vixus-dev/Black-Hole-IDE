# Módulos futuros

Este documento organiza módulos desejados depois do MVP. A ordem não é definitiva.

## 1. Database Manager
**Objetivo:** administrar conexões, explorar bancos e executar SQL dentro da IDE.

Capacidades:
- Providers/drivers de banco.
- Perfis de conexão por ambiente.
- Armazenamento seguro de credenciais.
- Schema explorer.
- Editor SQL.
- Autocomplete contextual.
- Result grids.
- Histórico e exportação.
- Transações e controle de permissões.

Candidato inicial: JDBC. Não assumir JDBC como única abstração para sempre.

## 2. API Client
**Objetivo:** testar e documentar chamadas HTTP sem sair do workspace.

Capacidades:
- Métodos HTTP, URL, headers, query e body.
- Autenticação.
- Variáveis e ambientes.
- Coleções.
- Histórico.
- Resposta formatada.
- Status, headers e duração.
- Scripts/encadeamento quando necessário.
- Integração com arquivos e documentação do projeto.

## 3. Browser / Web Preview
**Objetivo:** oferecer preview local e ferramentas de desenvolvimento web.

Capacidades:
- Servidor local.
- Live reload.
- Preview em painéis/abas.
- Várias aplicações simultâneas.
- Console e inspeção.
- Integração com tarefas Node.
- Possível suporte a WebView2 no Windows e alternativas conforme plataforma.

Não construir motor de navegador próprio.

## 4. Git Manager
**Objetivo:** fornecer controle de versão visual integrado.

Capacidades:
- Status, stage e unstage.
- Diff.
- Commit.
- Branches.
- Histórico gráfico.
- Merge/rebase.
- Conflitos.
- Remotes.
- Blame.
- Integração com serviços de hospedagem.

Candidatos: Git CLI inicialmente; avaliar libgit2 ou outra biblioteca se trouxer benefício.

## 5. Docker / Container Manager
**Objetivo:** administrar containers relacionados ao desenvolvimento.

Capacidades:
- Containers, imagens, volumes e redes.
- Logs.
- Start/stop/restart.
- Exec.
- Portas e inspeção.
- Docker Compose.
- Associação contextual ao workspace.
- Provider futuro para Podman.

## 6. Project Intelligence
**Objetivo:** criar uma representação navegável e atualizada da estrutura e das relações do projeto.

Capacidades:
- Índice de arquivos e símbolos.
- Grafo de módulos e dependências.
- Relações entre classes, métodos e referências.
- Pontos de entrada.
- Fluxos e dependências relevantes.
- Visões por linguagem.
- Atualização incremental.
- API de consulta para recursos e agentes de IA.

A fonte de verdade deve ser o parser, language server, build system ou ferramenta apropriada. A IA pode explicar e explorar os dados, mas não deve inventar relações.

## 7. Quality & Security Intelligence
**Objetivo:** reunir resultados de testes, cobertura, análise estática e dependências.

Possíveis integrações:
- JaCoCo para cobertura Java.
- SonarQube para qualidade/análise.
- SpotBugs.
- OWASP Dependency-Check.
- Semgrep.
- Outras ferramentas conforme linguagem.

A IA pode resumir, priorizar, explicar e sugerir correções. Achados devem preservar referência à ferramenta, regra, arquivo e linha. Correções precisam ser verificadas por testes/análise.

## 8. AI & Agent Platform
**Objetivo:** disponibilizar assistentes e agentes que compreendam o workspace e executem tarefas controladas.

Capacidades:
- Provedores locais e remotos.
- Seleção de modelo.
- Contexto de projeto.
- Ferramentas e tool calling.
- Planejamento.
- Agentes especializados.
- Memória de projeto.
- Histórico de decisões.
- Avaliação de resultados.
- Integração MCP.
- Aprovação para ações sensíveis.

### Melhoria contínua
A evolução deverá ser baseada inicialmente em:
- Memória persistente.
- Feedback.
- Avaliação de tarefas.
- Testes de prompts e ferramentas.
- Comparação de resultados.
- Promoção controlada de melhorias.

Não permitir autoalteração irrestrita do Core, credenciais ou políticas de segurança.

## 9. Sync & Collaboration
Separar:
- **Settings Sync:** preferências, layouts, atalhos e extensões.
- **Workspace Sync:** arquivos e configurações do projeto.
- **Remote Workspace:** execução em uma máquina remota.
- **Live Collaboration:** edição simultânea.

Tecnologias CRDT/OT, como Yjs, podem ser avaliadas para edição colaborativa. Não assumir que sincronizar arquivos equivale a colaboração em tempo real.

## 10. Profiler e ferramentas adicionais
- CPU, memória e threads.
- Análise de performance.
- API Client.
- Documentação e notas por projeto.
- Scratch files.
- Diagramas.
- Integração com pipelines e deployment.

## 11. Terminal Integrado e PowerShell
**Objetivo:** expandir o Terminal Nativo de execução de processos da IDE para oferecer sessões completas de shell do sistema operacional, com suporte de primeira classe ao PowerShell no Windows.

Contexto de evolução:
- No Protótipo 01 (2ª fatia), a IDE introduziu o **Terminal Nativo Java**, focado na compilação (`javac`) e execução isolada de processos JVM (`java`) com captura em tempo real de `stdout`/`stderr` (incluindo prompts parciais sem quebra de linha), envio de `stdin` por linha e controle de ciclo de vida por instância.
- O módulo futuro de Terminal Integrado complementará esse console de execução com um emulador de terminal interativo conectado a shells do sistema.

Capacidades planejadas:
- Sessões interativas do **PowerShell** (`pwsh.exe` / `powershell.exe`) e seleção de perfis de shell (`cmd.exe`, WSL ou shells POSIX em outras plataformas).
- Uso de pseudo-console nativo do Windows (**Win32 ConPTY**) para suportar aplicações interativas de terminal, cores/sequências ANSI/VT, histórico de comandos, autocompletar do shell e redimensionamento dinâmico de colunas/linhas.
- Múltiplas abas e divisão de painéis, coexistindo no painel inferior com as abas de execução de aplicações Java.
- Abertura automática no diretório raiz do projeto ou módulo ativo do workspace.
- Injeção controlada de variáveis de ambiente do projeto (como `JAVA_HOME` configurado na IDE e `PATH` de ferramentas locais) apenas na sessão do terminal, sem alterar variáveis globais do sistema.
- Execução assistida de comandos de build e ferramentas (Maven, Git, scripts PowerShell) com links clicáveis na saída para navegar diretamente a arquivos e linhas no editor.

## 12. Criador Unificado Multilinguagem & Marketplace Interativo de Dependências
**Objetivo:** evoluir a base modular de criação de projetos introduzida na `v0.7.0` (Java e Maven) para um ponto único de criação multilinguagem e um buscador/instalador visual de pacotes por ecossistema.

Capacidades planejadas:
- **Botão único "Novo Projeto" (Assistente Multilinguagem):** reunir em uma tela única os provedores de linguagem (Java, Rust, Python, Node/TypeScript, C#, etc.), reaproveitando o motor de templates, pré-visualização em memória e Presets globais (`.bhpreset`).
- **Marketplace Interativo de Dependências:** busca online em registros oficiais por linguagem (Maven Central para Java, npm para Node/TypeScript, PyPI para Python, crates.io para Rust), permitindo pesquisar termos como `.env`, `express` ou `pytorch` e adicionar a dependência ao projeto de forma visual e interativa (atualizando `pom.xml`, `package.json`, `pyproject.toml`, `Cargo.toml` e gerando arquivos acompanhantes), sem exigir comandos manuais ou arrastar arquivos — mantendo sempre o suporte a arquivos/bibliotecas locais fornecidos pelo usuário.
