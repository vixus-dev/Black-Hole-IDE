# Arquitetura conceitual

## 1. Direção

A direção preferida é uma aplicação desktop com interface independente e um Core responsável por coordenar workspaces, processos, configurações e integrações.

Hipótese tecnológica inicial:
- Core: Rust.
- Aplicação desktop: Tauri.
- Interface: React + TypeScript.
- Editor: Monaco ou CodeMirror (decisão pendente).
- Java: Eclipse JDT Language Server.
- Comunicação: IPC para frontend/Core; LSP para serviços de linguagem; APIs específicas para ferramentas externas.

Essas tecnologias são candidatas, não decisões irreversíveis. Devem ser validadas por protótipos e critérios de desempenho, integração e manutenção.

## 2. Camadas

### Desktop Shell / Frontend
Responsabilidades:
- HUD, painéis, menus e layouts.
- Editor e abas.
- Explorer.
- Terminal e consoles.
- Visualização de diagnósticos e sugestões.
- Interações do usuário.

O frontend não deve conter lógica específica de cada linguagem ou gerenciar processos diretamente quando isso puder ser responsabilidade do Core.

### Core Platform
Responsabilidades:
- Ciclo de vida da aplicação.
- Workspaces e projetos.
- Configurações globais e locais.
- Gerenciamento de processos.
- Universal Task Runner.
- Registro e ciclo de vida de providers/plugins.
- Event bus.
- Permissões e segurança.
- Logs e diagnóstico.
- Contratos estáveis entre interface e módulos.

### Providers e serviços
Responsabilidades especializadas:
- Java Language Provider.
- Runtime/Build Providers.
- Git Provider.
- Container Provider.
- Database Providers.
- Browser/Preview Provider.
- AI/Agent Provider.
- Outros providers futuros.

Um provider adapta uma tecnologia externa ao contrato da plataforma. A plataforma não deve assumir que todos os providers funcionam da mesma maneira.

## 3. Princípios arquiteturais

### Modular monolith primeiro
O Core pode começar como um monólito modular Rust. Não dividir cada módulo em um microserviço sem necessidade concreta.

Processos externos serão usados quando houver razão técnica:
- JDT LS.
- JVM de aplicações.
- Node.js.
- Docker Engine.
- Ferramentas de análise.
- Eventuais agentes isolados.

### Fronteiras explícitas
Cada módulo deve ter:
- Responsabilidade definida.
- API/contrato documentado.
- Dependências permitidas.
- Eventos que publica e consome.
- Configurações próprias.
- Estratégia de erro e logs.
- Testes de contrato quando aplicável.

### Providers substituíveis
A interface e o Core não devem depender diretamente de um único fornecedor de linguagem, banco, runtime ou IA.

### Offline-first e local-first
As funções essenciais de edição e desenvolvimento local devem funcionar sem conta ou serviço remoto. Sincronização, colaboração e modelos remotos são opcionais.

## 4. Comunicação

- Frontend ↔ Core: comandos e eventos por mecanismos suportados pelo Tauri.
- Core ↔ language server: LSP sobre transporte apropriado (por exemplo, stdio).
- Core ↔ processos: criação, monitoramento, captura de stdout/stderr, encerramento e sinalização.
- Core ↔ ferramentas externas: APIs ou CLI conforme a ferramenta.
- Plugins: contrato versionado e permissões explícitas.

Evitar que o frontend acesse diretamente processos arbitrários ou credenciais.

## 5. Event Bus

Um sistema de eventos interno permite que módulos reajam a mudanças sem depender diretamente uns dos outros.

Eventos candidatos:
- `workspace.opened`, `workspace.closed`
- `project.detected`, `project.configuration.changed`
- `file.created`, `file.changed`, `file.deleted`
- `editor.document.saved`
- `build.started`, `build.completed`, `build.failed`
- `task.started`, `task.output`, `task.completed`, `task.failed`
- `runtime.started`, `runtime.stopped`
- `git.status.changed`
- `container.state.changed`
- `agent.task.created`, `agent.task.completed`

Os nomes são ilustrativos. O esquema, versionamento, ordenação e política de entrega ainda precisam ser definidos.

## 6. Modelo de workspace

O workspace deverá ser uma unidade de contexto para:
- Pastas e projetos.
- Configurações específicas.
- Tarefas e configurações de execução.
- Providers ativos.
- Estado de interface.
- Índices e caches regeneráveis.
- Referências a conexões e ambientes.

Segredos não devem ser armazenados em texto simples no arquivo do workspace.

## 7. Extensões e segurança

A extensibilidade é uma meta, mas plugins executáveis representam risco.

Planejar:
- API versionada.
- Permissões por capacidade.
- Confirmação para operações sensíveis.
- Separação entre plugins confiáveis e não confiáveis.
- Logs de ações.
- Compatibilidade de versões.
- Possibilidade de executar extensões em processo isolado.

Não permitir que qualquer plugin receba acesso irrestrito ao filesystem, rede, terminal e credenciais por padrão.

## 8. Performance

A inicialização rápida depende do conjunto da arquitetura, não apenas da linguagem do Core.

Estratégias:
- Carregamento progressivo.
- Inicialização sob demanda de serviços pesados.
- Indexação assíncrona.
- Cache de índices e metadados regeneráveis.
- Processos persistentes apenas quando trouxerem benefício.
- Não bloquear a interface durante build, indexação ou comunicação LSP.
- Medir tempo de inicialização, uso de memória e tempo até recursos Java estarem prontos.

## 9. Diagrama de referência

```text
┌────────────────────────────────────────────────────┐
│                  DESKTOP SHELL                     │
│ HUD • Editor • Explorer • Terminal • Panels        │
└───────────────────────┬────────────────────────────┘
                        │ IPC / Commands / Events
┌───────────────────────▼────────────────────────────┐
│                    CORE PLATFORM                   │
│ Workspace • Event Bus • Process Manager             │
│ Task Runner • Settings • Plugin/Provider Registry   │
│ Permissions • Logging • Diagnostics                 │
└──────────┬────────────┬────────────┬────────────────┘
           │            │            │
       Language      Runtime      Tool Providers
       Providers     Providers
           │            │            │
       JDT LS         JVM/Java     Git / Docker
       (LSP)          Node         SQL / HTTP
                      Scripts      AI / Agents
```
