<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/readme/banner-dark.svg">
    <img src="assets/readme/banner-light.svg" width="820" alt="Black Hole IDE — Native Rust IDE & Universal Task Runner">
  </picture>
</p>

<h3 align="center">Uma futura IDE desktop nativa em Rust feita para unificar executores, linguagens, containers e ferramentas de desenvolvimento em um único workspace.</h3>

<p align="center">
  <a href="src/changelog.rs"><img src="https://img.shields.io/badge/Vers%C3%A3o-0.8.7-48b8cc?style=for-the-badge&labelColor=0d1015" alt="Versão 0.8.7"></a>
  <a href="Cargo.toml"><img src="https://img.shields.io/badge/Stack-Rust_2024-2c3645?style=for-the-badge&labelColor=0d1015&logo=rust&logoColor=66dde8" alt="Rust 2024"></a>
  <a href="#executar-no-windows"><img src="https://img.shields.io/badge/Alvo-Windows_64--bit-2c3645?style=for-the-badge&labelColor=0d1015" alt="Windows 64-bit"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/Licen%C3%A7a-MIT_%2B_No_Claude_(MITNC--1.0)-c93b4b?style=for-the-badge&labelColor=0d1015" alt="Licença MIT + No Claude (MITNC-1.0)"></a>
</p>

<p align="center">
  <strong>
    <a href="#o-que-já-funciona-hoje">Estado Atual</a> &nbsp;·&nbsp;
    <a href="#universal-task-runner">Executores</a> &nbsp;·&nbsp;
    <a href="#como-funciona">Arquitetura</a> &nbsp;·&nbsp;
    <a href="#roadmap">Roadmap</a> &nbsp;·&nbsp;
    <a href="#executar-no-windows">Executar</a> &nbsp;·&nbsp;
    <a href="#o-que-há-no-repositório">Documentação</a> &nbsp;·&nbsp;
    <a href="#licença">Licença</a>
  </strong>
</p>

<p align="center">
  <img src="docs/prototipo%2001/implementacao/interface-execucao-java-1440x900.png" width="100%" alt="Black Hole IDE executando código Java no Terminal Nativo em 1440×900">
</p>

<p align="center">
  <sub>Black Hole IDE rodando em Rust nativo (egui/eframe + Glow): tema Obsidian / Glacier, compilação Java com artefatos <code>.class</code> ocultos e Terminal Nativo interativo.</sub>
</p>

**Black Hole IDE** é uma plataforma de desenvolvimento de software em construção, escrita em **Rust nativo**, projetada para reunir em uma única interface rápida e *local-first* o que hoje vive fragmentado entre IDE, terminal, cliente SQL, cliente HTTP, navegador, Git, Docker e agentes de IA.

A base nasce com foco em **Java** e evolui sobre uma arquitetura de **executores e *providers* plugáveis** — sem reimplementar compiladores ou navegadores, aproveitando motores maduros como Eclipse JDT LS, JVM, Node.js, Docker Engine e modelos de IA locais ou remotos.

> **Em desenvolvimento ativo (`v0.8.7`).** O editor virtualizado nativo (`O(linhas visíveis)` com highlight incremental), splits em árvore (até 16 painéis), workspaces/clusters com persistência e varredura assíncronas, visualizadores integrados com cache em background, arquitetura modular, o **Wizard de criação de projetos Java e Maven** (Simples/Avançado, catálogo offline de módulos, preview de árvore/`pom.xml`, presets `.bhpreset` e `git init`/`mvnw` assíncronos), o diálogo de **Propriedades do Projeto** e o ciclo de compilação/execução multi-JDK (`1.8`–`26`) já funcionam no Windows. Com a conclusão do `epico-004`, a IDE também entrega o provisionamento automático do **Eclipse JDT LS** via `src/tools/`, cliente LSP multi-root em `src/lsp/`, diagnósticos em tempo real no editor e na aba *Problemas* com HUD de status/instalação, motor de templates Prefix/Postfix em `src/templates/`, Edição Vinculada (*Linked Edit*), **Code Assistant** (popup, Javadoc, auto-import e Postfix) e as novas abas **Assistente** e **Templates** nas Configurações (`Ctrl+,`). Terminal Integrado (ConPTY), Node.js, containers e IA seguem no [Roadmap](#roadmap).

| Nativa & Local-First | Executores Unificados | Sua HUD, Seu Fluxo | Modular & Segura |
|---|---|---|---|
| Escrita em Rust nativo com foco em inicialização rápida e operação 100% local, sem exigir conta ou nuvem. | Java, Node.js, Python, scripts e containers orquestrados pelo mesmo **Universal Task Runner**. | Até 16 divisões em árvore, workspaces, clusters coloridos, temas e atalhos multi-tecla configuráveis. | Fronteiras claras entre Shell, Core e *Providers*, com permissões explícitas para plugins e agentes. |

---

## O que já funciona hoje

A versão atual (`v0.8.7`) entrega o núcleo interativo da interface no Windows — com arquitetura modular, editor virtualizado com highlight incremental, pipeline assíncrono de UI/Core, criador completo de projetos Java/Maven, runtime multi-JDK isolado por projeto e a experiência completa do `epico-004` (**Eclipse JDT LS**, diagnósticos ao vivo, **Code Assistant**, **Edição Vinculada** e **Templates Prefix/Postfix**):

- **Editor virtualizado multi-abas com splits em árvore.** Divida o workspace em até **16 painéis** horizontais e verticais com arraste de abas no estilo VS Code, editor `O(linhas visíveis)` em `src/app/code_editor/` com syntax highlighting incremental em background e cache persistente por aba, preservação de múltiplos encodings, IME PT-BR, cursor/seleção sincronizados em splits e culling da gutter.
- **Workspaces locais e Clusters não bloqueantes.** Agrupe projetos em clusters coloridos com persistência assíncrona coalescida (`workspace.dat`), varredura de árvore em background com cancelamento por geração, filtro configurável de pastas de build/IDE (`build`, `out`, `dist`, `.gradle`, `.idea`) e preferência global de pasta padrão de projetos (`default_projects_dir`).
- **Visualizadores integrados em background.** Preview nativo de **Markdown** com cache de AST/highlight e imagens inline em cache LRU assíncrono; visualizador de **imagens/mídia** com decodificação em worker, filtros *Pixelado/Suave* zero-copy e grade de transparência em GPU (`O(1)`); e inspeção segura de **binários**.
- **Wizard real de projetos Java e Maven (Simples/Avançado) e Presets.** Fluxo unificado no menu de contexto do Explorador (`Novo → Java → Projeto Java / Projeto Maven`) com pré-seleção de Cluster, seleção de Java `1.8`–`26` (com badge LTS, seletor por fornecedor, JDKs detectados e pasta manual), gerenciamento de Classpath (`CopyToLib`, `Reference`, `WorkspaceLib`), catálogo curado offline de módulos Maven (`@Lombok`, `.env`, Spring Boot, JUnit 5, Mockito, Jackson/Gson/SLF4J, drivers JDBC) + coordenadas manuais com validação de compatibilidade Java e correção em 1 clique, preview ao vivo da árvore de arquivos e `pom.xml`, pós-processamento assíncrono (`git init` e `mvnw`), 3 presets nativos somente leitura, presets globais personalizados e exportar/importar `.bhpreset`.
- **Runtime multi-JDK (`1.8`–`26`), Propriedades pós-criação e execução sem poluir o projeto.** Descoberta assíncrona de JDKs instalados (priorizando JDK 21 → maior LTS → mais recente), metadados atômicos em `.black-hole/project.dat`, compilação e execução isoladas por projeto (`--release <N>` / `-source 1.8 -target 1.8`, JDK próprio e classpath por projeto com `<projeto>/lib/*.jar` e `workspace_libs`), diálogo *Propriedades do projeto...* no Explorador (edição pós-criação de descrição, Java/JDK e Classpath preservando `pom.xml`), `.class` isolados em snapshots ocultos (`.black-hole/build/snapshots/`), pré-flight estritamente em memória e salvaguarda pré-Run (`INV-04`).
- **Gerenciador de ferramentas (`src/tools/`) e cliente LSP Eclipse JDT LS (`src/lsp/`) integrados.** Detecção ordenada e instalação assíncrona verificada por SHA-256 do Eclipse JDT LS (JDK 21+) com cancelamento/retry, transporte JSON-RPC 2.0 sobre `stdin`/`stdout` vinculado a Win32 Job Object, suporte multi-root para Maven e Java simples sem gerar `.project`/`.classpath` nos projetos, cache isolado, conversão exata UTF-8 <-> UTF-16 e ponte não bloqueante na UI (`src/app/lsp_bridge/`).
- **Code Assistant, Edição Vinculada (*Linked Edit*) e Templates Prefix/Postfix (`src/templates/`).** Ativação automática ao digitar `.` ou manual via `Ctrl+Space`, popup com ícones vetoriais (`src/icons/`), painel lateral de assinatura e Javadoc (`completionItem/resolve`), filtros *camelCase*/subword/`@Deprecated`/visibilidade, alternância Inserir/Sobrescrever (`Ctrl`), auto-import atômico, placeholders de argumentos navegáveis, Edição Vinculada com tabstops espelhados, dropdown contextual de variáveis por recência, expansão Prefix direta via `Tab` e templates Postfix reescrevendo `${expr}`, apoiados por catálogo curado e persistência global (`catalog.json`).
- **Diagnósticos em tempo real no editor, aba Problemas, HUD e Terminal Nativo.** Sublinhados ondulados (*squiggles*) virtualizados `O(linhas visíveis)` com tooltip por severidade em `src/app/code_editor/diagnostics_ui.rs`, aba *Problemas* unificando seções `[JDT LS]` e `[javac]` (`F5`) com navegação por clique até arquivo/linha/coluna, HUD não bloqueante (`src/app/hud_tools_ui.rs`) exibindo progresso de instalação do JDT LS, estados do servidor LSP com reinício e aviso de JDK 21+, além do Terminal Nativo multi-instância com streaming UTF-8, `stdin` e encerramento via Win32 Job Objects.
- **Configurações completas, Changelog e Governança Modular.** Janela em 6 abas (**Geral, Editor, Assistente, Templates, Temas, Atalhos**) com redimensionamento livre, snap no topo para tela cheia, painel *Assistente* para status/instalação do Eclipse JDT LS e preferências do Code Assistant, painel *Templates* com CRUD completo, *"Inserir variável..."* e preview ao vivo, campo *Pasta padrão de projetos*, filtros de visibilidade, gravador de atalhos multi-tecla com detecção de conflitos (incluindo `Ctrl+Space`), histórico de versões embutido e auditoria modular automatizada (`scripts/check-modularity.ps1`).

---

## Universal Task Runner

O botão **Executar** não foi desenhado para ficar preso a uma única linguagem. O **Universal Task Runner** separa o ciclo de vida do processo (gerenciado pelo Core) do runtime específico (fornecido por cada *provider*), permitindo disparar tarefas individuais ou stacks inteiras no mesmo painel:

| Cenário | Execução unificada | Modo |
|---|---|---|
| **Java / JVM** | `javac` / Maven / Gradle / Eclipse JDT LS | Pontual ou persistente |
| **Frontend & Node.js** | `npm run dev`, Vite, Next.js, TypeScript | Processo persistente + Web Preview |
| **Full Stack** | Backend (Java) + Frontend (Node.js) simultâneos | Grupo paralelo |
| **Containers & Pipelines** | `Build → Tests → Package → Docker Compose Up` | Sequencial / condicional |

<details>
<summary>Exemplo conceitual de configuração de stack (Universal Task Runner)</summary>

```json
{
  "name": "Full Stack",
  "mode": "parallel",
  "tasks": [
    {
      "id": "backend",
      "provider": "java",
      "lifecycle": "persistent",
      "workingDirectory": "${workspaceFolder}/backend"
    },
    {
      "id": "frontend",
      "provider": "command",
      "executable": "npm",
      "args": ["run", "dev"],
      "lifecycle": "persistent",
      "workingDirectory": "${workspaceFolder}/frontend"
    }
  ]
}
```

</details>

---

## Como funciona

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/readme/architecture-dark.svg">
    <img src="assets/readme/architecture-light.svg" width="100%" alt="Arquitetura em três camadas da Black Hole IDE: Desktop Shell em Rust, Core Platform modular e Providers plugáveis">
  </picture>
</p>

1. **Desktop Shell (Rust nativo):** cuida apenas da experiência visual — HUD, editor, splits, explorador, terminal, viewers e diagnósticos — sem acoplar lógica específica de linguagens ou manipulação direta de processos.
2. **Core Platform (Monólito Modular):** centraliza workspaces, Event Bus, Process Manager, Universal Task Runner, configurações, registro de *providers* e políticas de permissão.
3. **Providers substituíveis:** adaptam tecnologias externas (Eclipse JDT LS, JVM, Node.js, PowerShell/ConPTY, Git, Docker, bancos SQL, clientes HTTP e agentes de IA) ao contrato da plataforma.

---

## Roadmap

Proposta consolidada a partir dos documentos de arquitetura e módulos futuros do repositório:

| Fase | Módulo | Escopo principal | Status |
|---|---|---|---|
| **Base** | Shell Nativo & Workspace | Editor, 16× splits em árvore, clusters, viewers Markdown/mídia/binário, configurações e atalhos | Entregue (`v0.6.11`) |
| **Base** | Execução Java Direta | JDK 21, snapshots `.class` ocultos, modal `INV-04`, Terminal Nativo e aba Problemas | Entregue (`v0.6.11`) |
| **MVP Java** | Performance UI & Core | Mídia assíncrona, checkerboard GPU `O(1)`, pré-flight em memória, Terminal sem clones, workspace/árvore assíncronos e cache Markdown ([#1](https://github.com/vixus-dev/Black-Hole-IDE/issues/1)–[#6](https://github.com/vixus-dev/Black-Hole-IDE/issues/6)) | Entregue (`v0.6.12`–`v0.6.17`) |
| **Engenharia** | Modularidade & Governança WWAI | Limites por arquivo `.rs`, baseline descendente, verificador `check-modularity.ps1` e decomposição dos 6 maiores monolitos ([#21](https://github.com/vixus-dev/Black-Hole-IDE/issues/21)–[#22](https://github.com/vixus-dev/Black-Hole-IDE/issues/22)) | Entregue (`v0.6.18`–`v0.6.19`) |
| **MVP Java** | Criação Real de Projetos Java/Maven & Multi-JDK | Detector multi-JDK `1.8`–`26`, `.black-hole/project.dat`, `--release`/classpath por projeto, scaffolding Java/Maven, catálogo offline de módulos, `git init`/`mvnw` assíncronos, presets `.bhpreset`, Wizard e Propriedades (`epico-002`, [#12](https://github.com/vixus-dev/Black-Hole-IDE/issues/12)–[#20](https://github.com/vixus-dev/Black-Hole-IDE/issues/20)) | Entregue (`v0.7.0`–`v0.7.7`, `v0.7.12`) |
| **MVP Java** | Editor Virtualizado de Alta Performance | Motor de texto/undo, syntax highlighting incremental em background com checkpoints e widget `O(linhas visíveis)` (`epico-003`, [#37](https://github.com/vixus-dev/Black-Hole-IDE/issues/37)–[#39](https://github.com/vixus-dev/Black-Hole-IDE/issues/39)) + auto-expansão no Explorador ([#40](https://github.com/vixus-dev/Black-Hole-IDE/issues/40)) | Entregue (`v0.7.8`–`v0.7.11`) |
| **MVP Java** | Code Assistant, Eclipse JDT LS & Templates | Provisionamento em `src/tools/`, cliente LSP multi-root em `src/lsp/`, motor Prefix/Postfix em `src/templates/`, *Linked Edit*, **Code Assistant** (popup, Javadoc, auto-import e Postfix), diagnósticos em tempo real no editor + aba *Problemas* + HUD e abas **Assistente** e **Templates** nas Configurações (`epico-004`, [#47](https://github.com/vixus-dev/Black-Hole-IDE/issues/47)–[#53](https://github.com/vixus-dev/Black-Hole-IDE/issues/53)) | Entregue (`v0.8.7`) |
| **MVP Java** | Terminal Integrado (ConPTY) | Sessões interativas PowerShell (`pwsh`/`powershell`), `cmd` e WSL com ANSI/VT | Planejado |
| **Unificação** | Universal Task Runner & Multi-Runtime | Provedores **Node.js/TS**, **Python**, **Gradle**, Criador Unificado Multilinguagem, Marketplace de Dependências, tasks paralelas/sequenciais e grupos *Full Stack* | Planejado |
| **Dev Tools** | Git, SQL, HTTP & Web Preview | Git visual, Database Manager (JDBC+), API Client HTTP e Browser/Live Preview local | Planejado |
| **Infra** | Docker / Container Manager | Docker Engine/API, Compose, logs, `exec`, redes/volumes e suporte futuro a Podman | Visão futura |
| **Inteligência** | Project, Quality & Security | Grafo de módulos/símbolos, testes/cobertura (JaCoCo) e SAST (SonarQube, SpotBugs, Semgrep) | Visão futura |
| **IA** | Plataforma de IA & Agentes | Modelos locais e remotos, *tool calling*, memória de projeto, **MCP** e aprovação controlada | Visão futura |
| **Ecossistema** | Sync, Colaboração & Plugins | Settings/Workspace sync, edição colaborativa (CRDT/OT), *Remote Workspaces* e Plugin API | Visão futura |

---

## Executar no Windows

| Requisito | Detalhe |
|---|---|
| **Sistema** | Windows 64-bit com PowerShell e `tar.exe` |
| **Toolchain Rust** | Provisionada localmente em `.tools/` pelo script de bootstrap (`Rust 1.100.0` GNU, com validação SHA-256) |
| **Runtime Java** | **JDK 1.8 a 26** (recomendado **JDK 21 LTS**, obrigatório para o servidor Eclipse JDT LS, detectado automaticamente ou configurável em `Ctrl+,`) |
| **Gráficos** | Ambiente compatível com OpenGL / Glow |

Clone o repositório e execute na raiz:

```powershell
.\scripts\bootstrap-rust.ps1
.\scripts\cargo-local.ps1 run --locked
```

> Após o primeiro download da toolchain e das crates, adicione `--offline` aos comandos do Cargo. A IDE inicia com o projeto de exemplo `orbit-demo` pronto para compilar e executar com `F5`.

<details>
<summary>Comandos de verificação (build, testes, fmt, clippy e modularidade)</summary>

```powershell
.\scripts\cargo-local.ps1 build --locked
.\scripts\cargo-local.ps1 test --locked '--' --test-threads=1
.\scripts\cargo-local.ps1 fmt --check
.\scripts\cargo-local.ps1 clippy --locked --all-targets '--' -D warnings
powershell -NoProfile -ExecutionPolicy Bypass -File .\scripts\check-modularity.ps1
```

No PowerShell, mantenha as aspas em `'--'` para encaminhar argumentos ao `cargo test` e ao `clippy`.

</details>

<details>
<summary>Atalhos padrão (personalizáveis em Configurações → Atalhos / Ctrl+,)</summary>

| Atalho | Ação |
|---|---|
| `F5` | Compilar e executar código Java no Terminal Nativo |
| `Ctrl+O` | Abrir arquivo |
| `Ctrl+P` | Busca rápida na paleta |
| `Ctrl+Space` | Abrir Code Assistant (sugestões, Javadoc e templates) |
| `Ctrl+S` / `Ctrl+Shift+S` | Salvar / Salvar como |
| `Ctrl+W` | Fechar aba ou painel focado |
| `Ctrl+B` / `Ctrl+J` | Alternar Explorador / Alternar Terminal e Problemas |
| `Ctrl+\` / `Ctrl+Shift+\` | Dividir editor horizontalmente / verticalmente |
| `Ctrl+,` | Abrir Configurações e Changelog |
| `Esc` | Fechar paleta, modal pré-Run ou Configurações |

</details>

---

## O que há no repositório

| Diretório / Documento | O que contém |
|---|---|
| [`src/app/`](src/app/) | Interface nativa (`egui/eframe`), editor virtualizado (`code_editor/`), Code Assistant (`code_assist/`), ponte LSP (`lsp_bridge/`), diagnósticos (`diagnostics.rs`), HUD de ferramentas (`hud_tools_ui.rs`), splits em árvore, explorador (`explorer/`), console/Problemas (`console/`), busca rápida (`palette/`), workspace UI (`workspace_ui/`), configurações (`settings_ui/`), wizard de projetos (`project_wizard/`), propriedades do projeto (`project_props_ui/`), viewers e suíte modular (`tests/`) |
| [`src/icons/`](src/icons/) | Ícones vetoriais organizados por categoria (`nav`, `files`, `java`, `status`) para o explorador, Code Assistant, templates, wizard e HUD + suíte modular (`tests/`) |
| [`src/lsp/`](src/lsp/) | Cliente LSP JSON-RPC 2.0 (`protocol`, `transport`, `utf16`), configuração isolada JDT LS (`jdtls_classpath`, `jdtls_config`), coordenador multi-root (`spawner`, `session`, `coordinator`) e suíte modular (`tests/`) |
| [`src/projects/`](src/projects/) | Domínio de projetos: catálogo Java `1.8`–`26` (`model.rs`), metadados `.black-hole/project.dat` (`metadata.rs`), propriedades (`properties.rs`), scaffolding Java/Maven (`scaffold.rs`, `java_template.rs`, `maven_template.rs`), catálogo offline (`maven_catalog/`), pós-processamento `git`/`mvnw` (`post_create/`), presets `.bhpreset` (`presets/`), I/O seguro (`fs_io.rs`) e suíte modular (`tests/`) |
| [`src/runtime/`](src/runtime/) | Validação e descoberta assíncrona multi-JDK (`1.8`–`26`), compilação (`--release`/1.8) e execução Java/Maven por projeto (`project_config.rs`), snapshots `.class` ocultos, worker assíncrono, diagnósticos e controle de processos |
| [`src/templates/`](src/templates/) | Motor puro de templates de código Prefix/Postfix (`parser`, `builtins`), analisador de escopo Java por recência (`scope*`), catálogo e persistência global atômica (`store`, `fs_io`) e suíte modular (`tests/`) |
| [`src/tools/`](src/tools/) | Gerenciador assíncrono de ferramentas/dependências externas (`manager`, `registry`, `installer`, `sha256`, `curl_downloader`, `tar_extractor`), detecção e provisionamento do Eclipse JDT LS (`jdtls`, `jdtls_jdk`) e suíte modular (`tests/`) |
| [`src/workspace/`](src/workspace/) | Persistência assíncrona de workspaces (`workspace.dat`), clusters, preferências globais (`preferences.dat`), varredura de árvores em background, exportação `.zip` e suíte modular (`tests/`) |
| [`scripts/`](scripts/) | Bootstrap da toolchain Rust local (`bootstrap-rust.ps1`, `cargo-local.ps1`) e auditoria de modularidade (`check-modularity.ps1`, `modularity-baseline.json`) |
| [`docs/ideias IDE/`](docs/ideias%20IDE/00_LEIA-ME.md) | [Visão geral](docs/ideias%20IDE/01-visao-geral.md), [escopo](docs/ideias%20IDE/02-escopo-produto.md), [arquitetura](docs/ideias%20IDE/03-arquitetura-conceitual.md), [Universal Task Runner](docs/ideias%20IDE/05-execucao-e-task-runner.md) e [módulos futuros](docs/ideias%20IDE/06-modulos-futuros.md) |
| [`docs/prototipo 01/`](docs/prototipo%2001/00-LEIA-ME.md) | Especificações do [Épico 001](docs/prototipo%2001/05-epico-001.md), investigações técnicas (`INV-01`–`INV-05`) e registros de validação |
| [`docs/ai/knowledge/`](docs/ai/knowledge/index.md) | Índice de conhecimento técnico, [regras de modularidade](docs/ai/knowledge/code-modularity.md) e rastreabilidade de [épicos, issues e tarefas](docs/ai/knowledge/work-items.md) |

---

## Por que estamos construindo isso?

Ferramentas de desenvolvimento hoje vivem fragmentadas: uma IDE pesada para uma linguagem, outro editor para outra, um terminal à parte para rodar frontend/backend, outro app para bancos SQL, outro para testar APIs, outro para gerenciar containers e ferramentas desconectadas de IA.

A **Black Hole IDE** existe para explorar uma alternativa direta: um único ambiente nativo em Rust, rápido, *local-first* e profundamente personalizável — que não tenta substituir o ecossistema existente, mas **orquestrá-lo em um só lugar** sob controle total de quem desenvolve.

---

## Licença

Este projeto é distribuído sob a licença **[MIT + NO CLAUDE (`MITNC-1.0`)](LICENSE)** (`SPDX-License-Identifier: LicenseRef-MITNC-1.0`).

- **Permissiva para o público geral:** qualquer pessoa, equipe ou empresa (que não seja uma *Excluded Party*) tem direitos no estilo MIT para usar, copiar, modificar, distribuir, sublicenciar e comercializar o software.
- **Cláusula No Claude & Reserva de TDM:** todos os direitos — incluindo *opt-out* expresso de *text and data mining* (Diretiva UE 2019/790 Art. 4(3) e equivalentes) — são reservados contra a **Anthropic, PBC**, suas afiliadas e seus sistemas automatizados (incluindo Claude, Claude Code, ClaudeBot e pipelines de treinamento/avaliação).
- **Observação:** por conter cláusula de exclusão direcionada, a `MITNC-1.0` é uma licença ***source-available*** (e não certificada pela OSI). Consulte o texto completo em [LICENSE](LICENSE).
