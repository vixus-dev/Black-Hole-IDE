# Registro de planejamento e rastreabilidade

- **Projeto / fonte de verdade do backlog:** Black-Hole-IDE / GitHub (`https://github.com/vixus-dev/Black-Hole-IDE/issues`) + documentos locais em [docs/prototipo 01](../../prototipo%2001/00-LEIA-ME.md)
- **Atualização / responsável / snapshot das fontes:** 2026-12-25 / Nexus (integração PR #10 / `issue-core-004` / `v0.6.16` na `develop`)
- **Convenção de IDs:** `epico-NNN`, `issue-core-NNN`, `issue-interface-NNN`, `tarefa-core-NNN-NN`, `tarefa-interface-NNN-NN`

## Divisão por áreas do projeto

| ID da área | Nome e escopo | Fonte da organização atual / recomendação de Maia | Decisão adotada e origem | Ferramenta e repositório/projeto externos |
| --- | --- | --- | --- | --- |
| `Interface/Editor` | Janela nativa `egui/eframe`, explorador, abas, editor, markdown, visualizador de mídia e terminal UI (`src/app/**`, `src/icons.rs`, `src/theme.rs`) | [00-plano-inicial.md](../../prototipo%2001/implementacao/00-plano-inicial.md) | Confirmada pelo usuário em 2026-11-14 (`00-plano-inicial.md`) | GitHub (`vixus-dev/Black-Hole-IDE`) |
| `Core/Integração Java` | Documentos, árvore de arquivos, persistência de workspace, runtime JDK/Maven/javac, snapshots e processos (`src/documents.rs`, `src/workspace.rs`, `src/runtime/**`) | [00-plano-inicial.md](../../prototipo%2001/implementacao/00-plano-inicial.md) | Confirmada pelo usuário em 2026-11-14 (`00-plano-inicial.md`) | GitHub (`vixus-dev/Black-Hole-IDE`) |

## Épicos

| ID local estável / aliases | Título / contrato | Dependências com fonte e condição | Estado e evidência de aceite | Referência externa real |
| --- | --- | --- | --- | --- |
| `epico-001` | Primeiro ciclo Java Maven na IDE nativa Rust ([05-epico-001.md](../../prototipo%2001/05-epico-001.md)) | Sem dependências bloqueantes identificadas | Em desenvolvimento (`issue-core-001/002` e `issue-interface-001/002` validadas localmente; JDT LS/critérios completos pendentes) | Rascunho local (sem issue externa) |

## Issues ou fatias

| ID local estável / aliases | Área | Épico principal / contrato da issue | Dependências com fonte e condição | Estado / evidências | Vínculo externo: fonte, número/ID, link e confirmação |
| --- | --- | --- | --- | --- | --- |
| `issue-core-001` | `Core/Integração Java` | `epico-001` / Documentos e árvore locais ([00-plano-inicial.md](../../prototipo%2001/implementacao/00-plano-inicial.md)) | `PREP-ENV-01` | Validada localmente ([04-entrega.md](../../prototipo%2001/implementacao/04-entrega.md)) | Rascunho local |
| `issue-interface-001` | `Interface/Editor` | `epico-001` / Interface nativa e edição ([00-plano-inicial.md](../../prototipo%2001/implementacao/00-plano-inicial.md)) | `PREP-ENV-01` e `issue-core-001` | Validada localmente ([04-entrega.md](../../prototipo%2001/implementacao/04-entrega.md)) | Rascunho local |
| `issue-core-002` | `Core/Integração Java` | `epico-001` / Compilação/execução Java e `.class` ocultos ([09-entrega-execucao-java.md](../../prototipo%2001/implementacao/09-entrega-execucao-java.md)) | `issue-core-001` | Validada localmente ([07-validacao-execucao-java.md](../../prototipo%2001/implementacao/07-validacao-execucao-java.md)) | Rascunho local |
| `issue-interface-002` | `Interface/Editor` | `epico-001` / Terminal Nativo, modal `INV-04` e aba Problemas ([09-entrega-execucao-java.md](../../prototipo%2001/implementacao/09-entrega-execucao-java.md)) | `issue-core-002` | Validada localmente ([07-validacao-execucao-java.md](../../prototipo%2001/implementacao/07-validacao-execucao-java.md)) | Rascunho local |
| `issue-interface-003` | `Interface/Editor` | Sem épico pai / Carregamento assíncrono e cache de imagens no visualizador de mídia e Markdown (`src/app/media.rs`, `src/documents.rs`) | Sem dependências bloqueantes | Validada e integrada na `develop` (`v0.6.12`, PR #7) | GitHub `vixus-dev/Black-Hole-IDE` [#1](https://github.com/vixus-dev/Black-Hole-IDE/issues/1) |
| `issue-interface-004` | `Interface/Editor` | Sem épico pai / Otimização da grade de transparência `draw_checkerboard` (`src/app/media.rs`) | Sem dependências bloqueantes | Validada e integrada na `develop` (`v0.6.13`, PR #7) | GitHub `vixus-dev/Black-Hole-IDE` [#2](https://github.com/vixus-dev/Black-Hole-IDE/issues/2) |
| `issue-core-003` | `Core/Integração Java` | Relacionada pós-entrega a `epico-001` / Eliminar varredura síncrona de disco e leitura de `.class` na UI durante pré-flight de execução (`src/runtime/coordinator.rs`, `src/runtime/snapshot_cache.rs`, `src/runtime/java_source.rs`, `src/app/execution.rs`) | Sem dependências bloqueantes | Validada e integrada na `develop` (`v0.6.14`, PR #8; `CA-IS-01` a `CA-IS-04`) | GitHub `vixus-dev/Black-Hole-IDE` [#3](https://github.com/vixus-dev/Black-Hole-IDE/issues/3) |
| `issue-interface-005` | `Interface/Editor` | Relacionada pós-entrega a `epico-001` / Evitar clonagem por frame do buffer de saída do Terminal Nativo (`src/app/console/terminal_ui.rs`) | Sem dependências bloqueantes | Validada e integrada na `develop` (`v0.6.15`, PR #9; `CA-IS-01` a `CA-IS-03`) | GitHub `vixus-dev/Black-Hole-IDE` [#4](https://github.com/vixus-dev/Black-Hole-IDE/issues/4) |
| `issue-core-004` | `Core/Integração Java` | Sem épico pai / Persistência assíncrona do workspace (`sync_all`) e varredura não bloqueante da árvore de projetos (`src/workspace.rs`, `src/documents.rs`, `src/app/workspace_ui.rs`, `src/app/explorer/tree.rs`) | Sem dependências bloqueantes | Validada e integrada na `develop` (`v0.6.16`, PR #10; `CA-IS-01` a `CA-IS-04`) | GitHub `vixus-dev/Black-Hole-IDE` [#5](https://github.com/vixus-dev/Black-Hole-IDE/issues/5) |
| `issue-interface-006` | `Interface/Editor` | Sem épico pai / Cache de AST/highlight no preview Markdown e redução de custo por frame no editor (`src/app/markdown.rs`, `src/app/editor.rs`) | Sem dependências bloqueantes | Planejada (publicada no GitHub em 2026-12-24) | GitHub `vixus-dev/Black-Hole-IDE` [#6](https://github.com/vixus-dev/Black-Hole-IDE/issues/6) (confirmado via `gh issue create`) |

## Tarefas previstas para as issues abertas

| ID estável | Issue / área / épico | Responsável / perfil sugerido | Dependências e escrita autorizada | Critérios da issue | Resultado / evidências / snapshot |
| --- | --- | --- | --- | --- | --- |
| `tarefa-interface-003-01` | `issue-interface-003` / `Interface/Editor` / — | `solaris-main` | Sem dependências; `src/app/media.rs`, `src/app/markdown.rs`, `src/documents.rs`, `src/app/editor.rs`, `src/app/chrome_ui.rs`, `src/app/palette.rs`, `src/app/workspace_ui.rs`, `src/app/mod.rs`, `src/app/tests.rs` | `CA-IS-01` a `CA-IS-04` | Concluída e integrada na `develop` (`fmt`, `clippy -D warnings`, `test --locked`; `v0.6.12`) |
| `tarefa-interface-004-01` | `issue-interface-004` / `Interface/Editor` / — | `solaris-main` | Sem dependências; `src/app/media.rs`, testes em `src/app/` | `CA-IS-01` a `CA-IS-03` | Concluída e integrada na `develop` (`fmt`, `clippy -D warnings`, `test --locked`; `v0.6.13`) |
| `tarefa-core-003-01` | `issue-core-003` / `Core/Integração Java` / pós-`epico-001` | `lunaris-rust` | Sem dependências; `src/runtime/coordinator.rs`, `src/runtime/snapshot_cache.rs`, `src/runtime/java_source.rs`, `src/runtime/types.rs`, `src/runtime/tests.rs` | `CA-IS-01`, `CA-IS-02`, `CA-IS-04` | Concluída e integrada na `develop` (`fmt`, `clippy -D warnings`, `test --locked`; `v0.6.14`) |
| `tarefa-core-003-02` | `issue-core-003` / `Interface/Editor` / pós-`epico-001` | `solaris-main` | Depende de `tarefa-core-003-01`; `src/app/execution.rs`, `src/app/chrome_ui.rs`, `src/app/settings_ui.rs`, `src/app/workspace_ui.rs`, `src/app/explorer/actions.rs`, `src/app/tests.rs` | `CA-IS-03`, `CA-IS-04` | Concluída e integrada na `develop` (`fmt`, `clippy -D warnings`, `test --locked`; `v0.6.14`) |
| `tarefa-interface-005-01` | `issue-interface-005` / `Interface/Editor` / pós-`epico-001` | `solaris-main` | Sem dependências; `src/app/console/terminal_ui.rs`, `src/app/state.rs`, `src/app/execution.rs`, `src/runtime/coordinator.rs`, `src/app/tests.rs` | `CA-IS-01` a `CA-IS-03` | Concluída e integrada na `develop` (`fmt`, `clippy -D warnings`, `test --locked`; `v0.6.15`) |
| `tarefa-core-004-01` | `issue-core-004` / `Core/Integração Java` / — | `lunaris-rust` | Sem dependências; `src/workspace.rs`, `src/documents.rs`, `src/settings.rs` | `CA-IS-01` a `CA-IS-04` | Concluída e integrada na `develop` (`fmt`, `clippy -D warnings`, `test --locked`; `v0.6.16`) |
| `tarefa-core-004-02` | `issue-core-004` / `Interface/Editor` / — | `solaris-main` | Depende de `tarefa-core-004-01`; `src/app/workspace_ui.rs`, `src/app/explorer/actions.rs`, `src/app/explorer/tree.rs`, `src/app/explorer/panel_ui.rs`, `src/app/state.rs`, `src/app/settings_ui.rs`, `src/app/overlays_ui.rs`, `src/app/mod.rs`, `src/app/tests.rs` | `CA-IS-01` a `CA-IS-04` | Concluída e integrada na `develop` (`fmt`, `clippy -D warnings`, `test --locked`; `v0.6.16`) |
| `tarefa-interface-006-01` | `issue-interface-006` / `Interface/Editor` / — | `solaris-main` | Sem dependências; `src/app/markdown.rs`, `src/app/editor.rs`, `src/app/state.rs`, `src/app/tests.rs` | `CA-IS-01` a `CA-IS-03` | Pendente |
