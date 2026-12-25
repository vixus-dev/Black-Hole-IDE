<p align="center">
  <img src="assets/logo.svg" alt="Black Hole IDE" width="128" height="128" />
</p>

<h1 align="center">Black Hole IDE</h1>

<p align="center">
  <strong>Uma futura IDE desktop nativa em Rust, modular e <em>local-first</em>, projetada para unificar executores, linguagens, containers, ferramentas de desenvolvimento e agentes de IA em um único ambiente personalizável.</strong>
</p>

<p align="center">
  <img alt="Versão atual" src="https://img.shields.io/badge/versão-0.6.11-48b8cc?style=flat-square" />
  <img alt="Rust 2024" src="https://img.shields.io/badge/Rust-2024%20(egui%2Feframe)-1f2937?style=flat-square&logo=rust" />
  <img alt="Status" src="https://img.shields.io/badge/status-protótipo%20ativo-0ea5e9?style=flat-square" />
  <img alt="Plataforma" src="https://img.shields.io/badge/alvo%20inicial-Windows%2064--bit-334155?style=flat-square" />
</p>

---

## Visão do Projeto

A **Black Hole IDE** nasce como uma **plataforma de desenvolvimento de software** construída do zero em **Rust nativo**, começando por um fluxo sólido para **Java** e evoluindo de forma incremental para unificar em um único workspace ferramentas que hoje ficam espalhadas entre IDE, terminal, cliente SQL, cliente HTTP, navegador, Git, Docker e assistentes de IA.

Em vez de reimplementar compiladores, navegadores ou engines já maduras, a Black Hole IDE aposta em **interface própria, núcleo de orquestração desacoplado e provedores substituíveis** — conectando-se a motores consolidados como Eclipse JDT LS, JVM, Node.js, Docker Engine e modelos de IA locais ou remotos.

### Pilares da proposta

- **Nativa, leve e *local-first***: edição, workspaces e execução funcionam localmente sem exigir conta ou nuvem.
- **HUD e fluxos personalizáveis**: painéis, divisões em árvore, temas, workspaces, clusters e atalhos adaptados ao jeito de trabalhar de cada dev.
- **Executores unificados**: uma única camada de execução capaz de orquestrar **Java, Node.js, Python, scripts e containers** — individualmente ou em stacks completas.
- **Extensível e segura por design**: fronteiras explícitas entre interface, núcleo e *providers*, com permissões controladas para plugins e agentes de IA.

> **O que a Black Hole IDE não é:** não é um fork do Eclipse, não é um tema sobre o VS Code, não tenta reinventar compiladores ou um motor de navegador próprio e não concede acesso irrestrito a agentes autônomos.

---

## Unificação de Executores & Universal Task Runner

Um dos conceitos centrais da Black Hole IDE é o **Universal Task Runner**: o botão **Executar** não fica preso a uma única linguagem. O Core gerencia o ciclo de vida dos processos, logs, dependências e encerramento seguro, enquanto cada linguagem ou ferramenta se conecta via *provider* ou configuração de tarefa.

```text
[▶ Run Java]           → Backend JVM (javac / Maven / JDT LS)
[▶ Frontend]           → Node.js (npm run dev / Vite / Next.js)
[▶ Run Full Stack]     → Backend (Java) + Frontend (Node.js) em paralelo
[▶ Pipeline Local]     → Build → Tests → Package → Start Container (Docker)
```

Capacidades planejadas para o motor unificado de execução:

- **Múltiplos runtimes sob o mesmo teto**: Java (JVM/Maven/Gradle), JavaScript/TypeScript (Node.js), Python, scripts personalizados e comandos dentro de containers.
- **Modos de execução flexíveis**: tarefas pontuais (build, testes), processos persistentes (servidores de desenvolvimento, watchers), execução paralela, sequencial ou condicional.
- **Observabilidade por instância**: estado em tempo real, saída `stdout`/`stderr` separada, entrada interativa (`stdin`), controle de processos filhos e encerramento limpo ao fechar a IDE.

---

## Arquitetura Conceitual

A plataforma adota um **monólito modular em Rust** no Core, mantendo o *Desktop Shell* desacoplado de regras específicas de linguagens e processos externos:

```text
┌──────────────────────────────────────────────────────────┐
│                     DESKTOP SHELL                        │
│   HUD • Editor • Splits • Explorer • Terminal • Panels   │
└────────────────────────────┬─────────────────────────────┘
                             │ Commands / Events
┌────────────────────────────▼─────────────────────────────┐
│                      CORE PLATFORM                       │
│   Workspaces • Event Bus • Process Manager               │
│   Universal Task Runner • Settings • Provider Registry   │
│   Permissions • Logging • Diagnostics                    │
└───────────┬────────────────┬────────────────┬────────────┘
            │                │                │
        Language          Runtime           Tool
        Providers        Providers        Providers
            │                │                │
         JDT LS           JVM / Java     Git / Docker
        (LSP / ...)       Node.js        SQL / HTTP Client
                          Python / CLI   Web Preview / IA
```

---

## Estado Atual (`v0.6.11` — Protótipo Ativo)

A IDE já possui uma base nativa funcional em desenvolvimento contínuo no Windows, com foco inicial no editor, workspaces e ciclo direto de compilação/execução Java:

![Interface nativa da Black Hole IDE executando Java no Terminal Nativo](docs/prototipo%2001/implementacao/interface-execucao-java-1440x900.png)

### O que já está implementado

- **Interface nativa em Rust (`egui`/`eframe` + Glow)** com identidade visual própria (**Obsidian / Glacier**) e logo oficial em SVG.
- **Editor multi-abas com Split em Árvore**: até **16 divisões** horizontais/verticais, arraste de abas no estilo VS Code e detecção/preservação de múltiplos encodings de texto.
- **Workspaces locais e Clusters**: restauração automática de sessão, preferências por workspace e agrupamento visual em clusters coloridos.
- **Explorador e Visualizadores integrados**: busca rápida (`Ctrl+P`), refresh manual, filtros configuráveis para `.class` e `.black-hole`, preview integrado de **Markdown**, visualizador de **imagens/mídia** e inspeção segura de **binários**.
- **Execução Java direta (JDK 21)** com exemplo embutido `orbit-demo` (`Main.java`, `Greeter.java`, `pom.xml`):
  - **Artefatos `.class` ocultos**: compilação isolada em snapshots dentro de `.black-hole/build/snapshots/` (com atributo oculto no Windows e `.gitignore` automático).
  - **Salvaguarda pré-Run (`INV-04`)**: ao executar com alterações não salvas, permite escolher entre *Salvar e executar*, *Executar última compilação válida* ou *Cancelar*.
  - **Terminal Nativo multi-instância & aba Problemas**: streaming UTF-8 em tempo real (incluindo prompts sem quebra de linha), envio de `stdin`, encerramento automático da árvore de processos Java ao fechar a IDE e diagnósticos clicáveis do `javac`.
- **Configurações completas e Changelog integrado**: janela em abas (*Geral, Editor, Temas, Atalhos*) com redimensionamento livre, snap no topo para tela cheia, gravador de atalhos personalizáveis (com acordes multi-tecla e detecção de conflitos) e histórico de versões embutido.

---

## Roadmap

O roadmap abaixo consolida as propostas documentadas em [`docs/ideias IDE/`](docs/ideias%20IDE/00_LEIA-ME.md) e [`docs/prototipo 01/`](docs/prototipo%2001/00-LEIA-ME.md). A ordem entre módulos futuros pode evoluir conforme a validação de cada etapa.

### Fase 1 — Base Sólida & MVP Java *(em andamento)*
- [x] Shell nativo em Rust (`egui`/`eframe`), editor multi-abas, splits em árvore (até 16 painéis), workspaces e clusters.
- [x] Compilação e execução direta Java (JDK 21) com snapshots `.class` ocultos, Terminal Nativo multi-instância e aba Problemas.
- [x] Configurações em abas, temas, atalhos personalizáveis e Changelog integrado.
- [ ] **Otimizações de desempenho da UI e do Core** (issues [#1](https://github.com/vixus-dev/Black-Hole-IDE/issues/1)–[#6](https://github.com/vixus-dev/Black-Hole-IDE/issues/6): carregamento assíncrono de mídia, cache Markdown, pré-flight e persistência não bloqueantes).
- [ ] **Eclipse JDT Language Server (LSP)**: autocomplete, diagnósticos em tempo real, hover/Javadoc, *Go to Definition*, organização de imports e ciclo completo de projetos Maven (abrir e criar).
- [ ] **Terminal Integrado com PowerShell (Win32 ConPTY)**: sessões interativas de shell (`pwsh`, `powershell`, `cmd`, WSL) com suporte ANSI/VT e injeção controlada de ambiente do projeto.

### Fase 2 — Unificação de Executores & Ferramentas do Dia a Dia
- [ ] **Universal Task Runner completo**: configurações versionáveis por projeto/workspace, botões customizáveis na HUD, execução paralela/sequencial e grupos *Full Stack*.
- [ ] **Multi-runtime**: provedores para **Node.js / JavaScript / TypeScript**, **Python**, **Gradle** e scripts personalizados.
- [ ] **Browser / Web Preview integrado**: servidor local com *live/hot reload*, visualização responsiva e inspeção vinculada às tarefas Node.js.
- [ ] **Git Manager visual**: status, stage/unstage, diff visual, commits, branches, histórico gráfico, merge/rebase e blame.
- [ ] **Database Manager**: múltiplas conexões e perfis de ambiente, explorador de schemas, editor SQL com autocomplete e grades de resultado (iniciando por JDBC e extensível a outros drivers).
- [ ] **API Client integrado**: editor de requisições HTTP, variáveis de ambiente, autenticação, coleções, histórico e integração com o Task Runner.

### Fase 3 — Containers, Inteligência de Projeto, IA & Ecossistema
- [ ] **Docker / Container Manager**: integração com Docker Engine/API e Docker Compose (containers, imagens, volumes, redes, logs, `exec`) com suporte futuro a Podman.
- [ ] **Project Intelligence**: índice incremental de arquivos, símbolos, grafo de módulos e dependências para navegação arquitetural e contexto estruturado.
- [ ] **Quality & Security Intelligence**: consolidação de testes, cobertura (ex.: JaCoCo), análise estática e segurança (SonarQube, SpotBugs, Semgrep, OWASP Dependency-Check).
- [ ] **Plataforma de IA & Agentes**: provedores locais e remotos, *tool calling*, agentes especializados, memória de projeto, suporte a **MCP** e aprovação explícita para ações sensíveis.
- [ ] **Sync, Colaboração & Extensibilidade**: sincronização de configurações/workspaces, colaboração em tempo real (CRDT/OT), *Remote Workspaces* e **Plugin API versionada** com permissões granulares.

---

## Como Executar no Windows

Na raiz do repositório, use **PowerShell 64 bits** com `tar.exe` disponível. O bootstrap baixa a toolchain Rust local (`1.100.0`, alvo GNU) para `.tools/` com verificação de SHA-256, sem alterar o `PATH` do sistema. Para compilar e executar projetos Java, tenha o **JDK 21** instalado (via `JAVA_HOME`, caminho padrão ou configurável em `Ctrl+,`).

```powershell
.\scripts\bootstrap-rust.ps1
.\scripts\cargo-local.ps1 run --locked
```

> O bootstrap e o primeiro download de crates exigem conexão com a internet. Depois de baixados, adicione `--offline` aos comandos do Cargo. A janela requer ambiente gráfico compatível com OpenGL/Glow.

### Verificar build, testes e qualidade

```powershell
.\scripts\cargo-local.ps1 build --locked
.\scripts\cargo-local.ps1 test --locked '--' --test-threads=1
.\scripts\cargo-local.ps1 fmt --check
.\scripts\cargo-local.ps1 clippy --locked --all-targets '--' -D warnings
```

> No PowerShell, mantenha as aspas em `'--'` para repassar os argumentos ao `cargo test` e ao `clippy`.

---

## Atalhos Padrão

Todos os atalhos abaixo podem ser regravados e personalizados em **Configurações → Atalhos** (`Ctrl+,`):

| Atalho | Ação |
| --- | --- |
| `F5` | Compilar e executar projeto/arquivo Java no Terminal Nativo |
| `Ctrl+O` | Abrir arquivo |
| `Ctrl+P` | Busca rápida na paleta |
| `Ctrl+S` | Salvar arquivo ativo |
| `Ctrl+Shift+S` | Salvar como |
| `Ctrl+W` | Fechar aba ou painel focado |
| `Ctrl+B` | Recolher ou abrir o Explorador |
| `Ctrl+J` | Recolher ou abrir o painel de Terminal e Problemas |
| `Ctrl+\` | Dividir editor horizontalmente |
| `Ctrl+Shift+\` | Dividir editor verticalmente |
| `Ctrl+,` | Abrir Configurações (Geral, Editor, Temas, Atalhos e Changelog) |
| `Esc` | Fechar paleta, modal pré-Run ou Configurações |

---

## Documentação de Referência

Toda a base conceitual, decisões arquiteturais e registros de validação vivem no próprio repositório:

- **Visão e Propostas**: [`01-visao-geral.md`](docs/ideias%20IDE/01-visao-geral.md) • [`02-escopo-produto.md`](docs/ideias%20IDE/02-escopo-produto.md) • [`03-arquitetura-conceitual.md`](docs/ideias%20IDE/03-arquitetura-conceitual.md) • [`05-execucao-e-task-runner.md`](docs/ideias%20IDE/05-execucao-e-task-runner.md) • [`06-modulos-futuros.md`](docs/ideias%20IDE/06-modulos-futuros.md) • [`07-requisitos-nao-funcionais.md`](docs/ideias%20IDE/07-requisitos-nao-funcionais.md)
- **Protótipo 01 & MVP Java**: [`docs/prototipo 01/00-LEIA-ME.md`](docs/prototipo%2001/00-LEIA-ME.md) • [`05-epico-001.md`](docs/prototipo%2001/05-epico-001.md) • [`09-entrega-execucao-java.md`](docs/prototipo%2001/implementacao/09-entrega-execucao-java.md)
- **Rastreabilidade & Backlog**: [`docs/ai/knowledge/index.md`](docs/ai/knowledge/index.md) • [`docs/ai/knowledge/work-items.md`](docs/ai/knowledge/work-items.md)
