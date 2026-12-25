# Conhecimento do projeto

## Cache de AST/highlight no preview Markdown e redução de custo por frame no editor (`issue-interface-006` / GitHub #6) — 2026-12-25

- **Entrega local (`v0.6.14`, branch `fix/issue-06-markdown-editor-cache`, derivada de `develop` em `71c2c08`)**: implementada `tarefa-interface-006-01` cobrindo `CA-IS-01` a `CA-IS-03`.
- **Mudanças principais**:
  - `TextFingerprint` e `EditorMetricsCache` ([state.rs](../../../src/app/state.rs)): fingerprint 128-bit (`DefaultHasher` + FNV-1a-64 + tamanho) sem alocação e cache de `line_count` por `(doc_id, fingerprint)` e de `Ln`/`Col` por `(pane_id, doc_id, fingerprint, char_index)`, com evicção ao fechar abas/painéis e ao trocar de workspace ([workspace_ui.rs](../../../src/app/workspace_ui.rs)).
  - `MarkdownCache` ([markdown.rs](../../../src/app/markdown.rs)): cache separado de estatísticas da barra (`stats`), AST parseada (`Arc<Vec<MdBlock>>`) e galleys de highlight de blocos de código (`HashMap<usize, Arc<egui::Galley>>`, incluindo blocos dentro de citações) invalidado por `(doc_id, fingerprint, font_size, pixels_per_point)`, eliminando re-parsing por frame e o `text.clone()` em `Preview` e `Split` ([editor.rs](../../../src/app/editor.rs)).
  - Culling vertical da gutter em `render_text_editor_area` ([editor.rs](../../../src/app/editor.rs)): mantém contagem exata de `logical_line` e `is_start_of_logical_line`, pinta apenas linhas que interceptam `ui.clip_rect().y_range()` com `break` antecipado abaixo da viewport e usa a coordenada real da `galley` em `pending_jump` (`char_offset_and_line_col`).
  - Testes automatizados em [tests.rs](../../../src/app/tests.rs): `markdown_preview_caches_ast_and_code_highlights_and_invalidates_on_split_edit` (`CA-IS-01`) e `editor_gutter_culls_offscreen_lines_and_caches_cursor_line_col` (`CA-IS-02`, 2.500 linhas com UTF-8, salto à linha 1500, frames estáticos, teclado e edição).
- **Validação (gate único pré-MR Jacquin)**: aprovado em passada única sem achados (0 Crítico/Alto/Médio/Baixo), com `cargo fmt --check`, `cargo clippy --locked --all-targets -- -D warnings` e `cargo test --locked` (119 aprovados, 0 falhas, 1 ignorado).

## Otimização da grade de transparência `draw_checkerboard` (`issue-interface-004` / GitHub #2) — 2026-12-24

- **Entrega local (`v0.6.13`, branch `fix/issue-02-draw-checkerboard`, derivada de `fix/issue-01-async-image-cache`)**: implementada `tarefa-interface-004-01` cobrindo `CA-IS-01` a `CA-IS-03`.
- **Mudanças principais**:
  - `MediaViewerState` ([media.rs](../../../src/app/media.rs)) passa a cachear sob demanda a textura `"media:checkerboard"` (`2×2` `ColorImage` `[RAISED, SURFACE, SURFACE, RAISED]` com `TextureOptions::NEAREST_REPEAT`).
  - `draw_checkerboard` recorta `vis = rect.intersect(painter.clip_rect())` (com guarda para retângulos não finitos ou de área nula/negativa), calcula UVs ancorados em `rect.left_top()` com período `CHECKERBOARD_CELL_SIZE * 2.0` (`16.0` px) normalizados por `.floor()` e emite uma única chamada `painter.image(tex_id, vis, uv, Color32::WHITE)` em `O(1)`.
  - Testes automatizados em [tests.rs](../../../src/app/tests.rs): `draw_checkerboard_clips_to_visible_rect_and_preserves_uv_phase` (offscreen, 25 deslocamentos de scroll e recorte assimétrico) e `media_viewer_large_image_1600_zoom_checkerboard_is_o1_across_scroll_and_toggle` (PNG `1024×1024` a `1600%`, upload único da textura, `MouseWheel` e toggle off).
- **Validação e revisão independente**: revisão técnica independente aprovou sem achados Crítico/Alto/Médio (3 observações Baixo incorporadas na rodada final), revalidada com `cargo fmt --check`, `cargo clippy --locked --all-targets -- -D warnings` e `cargo test --locked`. A issue remota [#2](https://github.com/vixus-dev/Black-Hole-IDE/issues/2) permanece aberta até publicação/merge explícito.

## Carregamento assíncrono e cache LRU de imagens (`issue-interface-003` / GitHub #1) — 2026-12-24

- **Entrega local (`v0.6.12`, branch `fix/issue-01-async-image-cache`)**: implementada `tarefa-interface-003-01` cobrindo `CA-IS-01` a `CA-IS-04`, respeitando as exclusões de escopo (`draw_checkerboard` em `#2` e persistência de workspace em `#5`).
- **Mudanças principais**:
  - `MediaDecodeWorker` assíncrono sob demanda em [media.rs](../../../src/app/media.rs) com controle de geração (`epoch`), auto-recovery em desconexão de canal, limite `MAX_IMAGE_BYTES`, estado de carregamento não bloqueante e sincronização de dimensões de volta para `DocumentKind::Image` via `poll_and_sync` ([mod.rs](../../../src/app/mod.rs), [editor.rs](../../../src/app/editor.rs), [chrome_ui.rs](../../../src/app/chrome_ui.rs), [palette.rs](../../../src/app/palette.rs)).
  - Remoção de `image::image_dimensions(&path)` síncrono em `Document::open` ([documents.rs](../../../src/documents.rs)) e remoção de `fs::metadata(path)` / `candidate.exists()` por frame na thread de UI ([media.rs](../../../src/app/media.rs), [markdown.rs](../../../src/app/markdown.rs)).
  - Reaproveitamento zero-copy via `egui::ImageData::Color(Arc::clone(...))` ao alternar `Pixelado`/`Suave`, eliminação do duplo decode inicial em imagens `<= 256px`, limpeza de dimensões obsoletas quando `Recarregar` falha e limpeza de buffers de mídia ao trocar de workspace (`clear_panes` em [workspace_ui.rs](../../../src/app/workspace_ui.rs)).
  - Cache LRU com evicção unitária (`DEFAULT_MAX_INLINE_MD_IMAGES = 64`) e carga assíncrona sob demanda próxima à viewport para imagens inline de Markdown, sem poluição de recência por imagens offscreen (`touch_lru = near_viewport`).
- **Validação e revisão independente**: revisão técnica independente identificou 1 achado Alto (poluição de LRU offscreen), 3 Médios (zero-copy `Arc<ColorImage>`, limpeza de dimensões em erro de recarga, `clear_panes` na troca de workspace) e 2 Baixos (auto-recovery do worker e lacunas de testes), todos corrigidos e revalidados com `cargo fmt --check`, `cargo clippy --locked --all-targets -- -D warnings` e `cargo test --locked`. A issue remota [#1](https://github.com/vixus-dev/Black-Hole-IDE/issues/1) permanece aberta até publicação/merge explícito.

## Backlog e issues de desempenho (GitHub) — 2026-12-24

- Registro rastreável de áreas, épicos, issues e tarefas em [work-items.md](work-items.md).
- Após investigação de lentidão na `v0.6.11` (`005c7eb`), foram abertas 6 issues independentes no formato WWAI em `vixus-dev/Black-Hole-IDE`: [#1](https://github.com/vixus-dev/Black-Hole-IDE/issues/1) (`issue-interface-003`, carregamento assíncrono de imagens), [#2](https://github.com/vixus-dev/Black-Hole-IDE/issues/2) (`issue-interface-004`, `draw_checkerboard`), [#3](https://github.com/vixus-dev/Black-Hole-IDE/issues/3) (`issue-core-003`, pré-flight de execução sem varredura na UI), [#4](https://github.com/vixus-dev/Black-Hole-IDE/issues/4) (`issue-interface-005`, clonagem do buffer do Terminal), [#5](https://github.com/vixus-dev/Black-Hole-IDE/issues/5) (`issue-core-004`, persistência assíncrona do workspace e varredura da árvore) e [#6](https://github.com/vixus-dev/Black-Hole-IDE/issues/6) (`issue-interface-006`, cache Markdown e custo por frame no editor).

## Bug recorrente: expansão contínua de janelas redimensionáveis e seções expansíveis (egui) — 2026-12-24

- **Sintoma recorrente**: ao adicionar seções expansíveis/retráteis ou janelas `egui::Window` com `.resizable(true)`, o painel ou a janela cresce continuamente quadro a quadro até preencher toda a tela (ou estourar a largura), em vez de manter tamanho estático.
- **Ocorrências**:
  1. Explorador crescendo após redimensionar cluster (`2026-11-25`, ver registro abaixo em [panel_ui.rs](../../../src/app/explorer/panel_ui.rs)).
  2. Janela de Configurações (`v0.6.10`, `2026-12-24`) expandindo ao abrir até encher a tela ([settings_ui.rs](../../../src/app/settings_ui.rs)).
- **Causa raiz**: em `egui::Resize` (usado por `Window::resizable(true)`), todo quadro sem arraste executa `desired_size = desired_size.max(last_content_size)`. Quando um layout interno calcula tamanhos com `ui.available_width()` / `ui.available_height()` e soma `item_spacing`, `interact_size` (ex.: `30.0` em `ui.horizontal_centered`), `add_space`, `ui.separator()`, bordas/margens de `Frame` ou barra de rolagem sem descontar exatamente esses pixels, o conteúdo devolve `last_content_size > desired_size`. No quadro seguinte `desired_size` incorpora a sobra e amplia `available_size()`, criando um loop positivo até `max_size`.
- **Regra obrigatória de prevenção e teste**:
  - Particionar a área útil da janela/seção em sub-retângulos exatos (`Rect` com `ui.scope_builder(UiBuilder::new().max_rect(...))` e `item_spacing = Vec2::ZERO` no contêiner estrutural) e limitar larguras internas de `ScrollArea` para que nenhum filho ultrapasse seu sub-retângulo.
  - Em testes de regressão para janelas redimensionáveis ou seções expansíveis/retráteis, executar **20+ quadros consecutivos** sem interação e validar que `area_rect` permanece idêntico (`width` e `height` constantes após estabilização). [Teste de estabilidade das Configurações](../../../src/app/tests.rs)

## Menu Novo do Explorador — 2026-11-25

O menu mantém as opções Java e remove as demais linguagens de exemplo. “Nova pasta” aciona a simulação diretamente. “Novo arquivo” oferece Dockerfile, .dockerignore, .sql, .txt, .md e “Outra extensão...”. Nexus conferiu o diff e executou `./scripts/cargo-local.ps1 test --locked explorer`: os 13 testes selecionados passaram. [Menu do Explorador](../../../src/app/explorer/context_menu.rs)

## Largura do Explorador após redimensionar um cluster — 2026-11-25

Com a borda aplicada apenas depois do cálculo do layout, o Explorador cresceu de 213,5 para 246,5 pontos em 12 quadros após soltar a divisória. A tentativa anterior já reservava a borda de 1,25 ponto no início do quadro. Solaris manteve essa medida em um único lugar e passou a atualizar somente a cor conforme o estado do cluster. [Renderização do cluster](../../../src/app/explorer/panel_ui.rs)

Solaris verificou com eventos de ponteiro que a largura escolhida no arraste permaneceu estável nos 12 quadros após a soltura, tanto com o cluster aberto quanto fechado. Nexus confirmou que o executável aberto precedia a correção e recompilou a IDE. Registro de Paulo sobre `c8328df` com as alterações locais. [Teste de regressão do Explorador](../../../src/app/tests.rs)

## Segunda fatia: compilação/execução Java (.class ocultos), Terminal Nativo e Roadmap PowerShell — entrega de 2026-11-18

- [Especificação de UX do Terminal Nativo e modal pré-Run](../../prototipo%2001/implementacao/06-terminal-nativo-ux.md), [matriz e validação funcional de QA](../../prototipo%2001/implementacao/07-validacao-execucao-java.md), [revisão visual das capturas reais](../../prototipo%2001/implementacao/08-revisao-visual-terminal.md), [registro incremental da 2ª fatia](../../prototipo%2001/implementacao/09-entrega-execucao-java.md) e [roadmap com Terminal Integrado e PowerShell](../../ideias%20IDE/06-modulos-futuros.md). Fonte: decisões explícitas do usuário (`D1`, `D2`, `D3`, `INV-04` e evolução futura para PowerShell) e consolidação de Nexus nesta sessão.
- Implementação entregue (`issue-core-002` / `tarefa-core-002-01` por Lunaris `lunaris-rust` e `issue-interface-002` / `tarefa-interface-002-01` por Solaris `solaris-main`): compilação e execução direta com JDK 21 (`javac.exe`/`java.exe` em UTF-8 e `CREATE_NO_WINDOW`) em `src/runtime.rs`; geração de `.class` isolada em diretórios ocultos `.black-hole/build/snapshots/...` (`FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_NOT_CONTENT_INDEXED` e `.gitignore` `*`) e cache oculto de sessão para o exemplo `orbit-demo`; filtro case-insensitive de `.black-hole` e `*.class` em `src/documents.rs` (ocultando-os no Explorador e em `Ctrl+P`); isolamento de snapshots A/B e preservação de `last_valid_snapshot` após falha de compilação (`INV-04`); botão `Executar` ativo + atalho `F5`, modal pré-Run `INV-04`, Terminal Nativo multi-instância com leitura de prompts sem `\n` em chunks UTF-8, `stdin` por linha, `Parar` e `Limpar`, aba `Problemas` com diagnósticos clicáveis do `javac`, configuração de caminho do JDK 21 em `Ctrl+,` e encerramento automático de árvores de processos Java ao fechar a IDE (`D3`) via Win32 Job Object (`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`) + fallback `taskkill /PID /T /F`.
- Revisões técnicas e de segurança concluídas: Vorcaro (`vorcaro-main`, `REV-CORE-02` e `REV-UI-02`) aprovou Core e Interface com 0 achados pendentes; Gaster (`gaster-main`, `SEC-CORE-02`) aprovou com 4 endurecimentos aplicados e verificados (`SEC-CORE-02-F1` validação estrita de identificadores Java em `parse_package_name` / `write_staged_source`; `SEC-CORE-02-F2` rejeição de symlinks/reparse points `FILE_ATTRIBUTE_REPARSE_POINT` e limites de 2 MiB e 1000 arquivos em `collect_java_files_recursive` / `collect_project_sources`; `SEC-CORE-02-F3` coalescência de `RuntimeEvent::OutputUpdated` e rejeição de caracteres de controle; `SEC-CORE-02-F4` resolução canônica em `validate_jdk_home` e `taskkill.exe` via `%SystemRoot%`).
- Validação funcional e visual concluídas: Jacquin (`jacquin-main`, `PREP-QA-02` e `VAL-QA-02`) aprovou `CEN-CORE-01..07` e `CEN-UI-01..16` em [07-validacao-execucao-java.md](../../prototipo%2001/implementacao/07-validacao-execucao-java.md), com `fmt --check`, `clippy -D warnings`, `build --locked` e `test --locked` passando (19 aprovados, 0 falhas, 1 ignorado por privilégio de symlink Windows — erro 1314), distinguindo explicitamente os cenários validados na janela GUI real daqueles validados no controlador integrado com `javac.exe`/`java.exe` reais. Da vinci (`da-vinci-visual-review`, `REV-VISUAL-02`) aprovou em [08-revisao-visual-terminal.md](../../prototipo%2001/implementacao/08-revisao-visual-terminal.md) as capturas reais [1440 × 900](../../prototipo%2001/implementacao/interface-execucao-java-1440x900.png) e [960 × 640](../../prototipo%2001/implementacao/interface-execucao-java-960x640.png).
- Estado do épico e limites: `issue-core-002` e `issue-interface-002` estão concluídas e validadas localmente; o [epico-001](../../prototipo%2001/05-epico-001.md) permanece em desenvolvimento para integração com Eclipse JDT LS, resolução de dependências Maven externas (`pom.xml`) e persistência de workspace. O Terminal Integrado com sessão PowerShell/shell foi registrado no roadmap futuro.
- Snapshot: HEAD `7757d1ff578028f64625f1b96554b8fa15b31a5b`, branch `feature/protótipo-01-IDEIA`, mais alterações locais das fatias 1 e 2; hashes SHA-256 finais (`src/runtime.rs` `b38f5d92…`, `src/app.rs` `4579973c…`, `src/documents.rs` `9fe715d8…`, `src/main.rs` `862c7085…`, `src/icons.rs` `498fc0cb…`, `src/theme.rs` `f61d2be1…`, `black-hole-ide.exe` `9e8f4de8…`) documentados em [09-entrega-execucao-java.md](../../prototipo%2001/implementacao/09-entrega-execucao-java.md). Registro por Paulo (`paulo-main`, `DOC-ENTREGA-02`), sem staging, commit ou publicação externa.

## Primeira interface e edição local — entrega de 2026-11-14

- [Contrato da fatia, áreas, issues e tarefas](../../prototipo%2001/implementacao/00-plano-inicial.md), [registro de implementação e evidências](../../prototipo%2001/implementacao/04-entrega.md) e [uso local](../../../README.md). O usuário confirmou egui/eframe, Interface/Editor + Core/Integração Java e fechamento com salvar/descartar/cancelar; fonte: contrato de Nexus nesta conversa.
- Implementação presente: aplicação Rust nativa com editor, exemplos identificados, árvore/arquivos locais e salvamento protegido. Java/JDT LS, build/run Java, diagnósticos e workspace persistente ainda não estão integrados. A fatia não aprova os critérios completos de `epico-001`.
- Estado atual, segundo fontes e retorno de Nexus na retomada: falha inicial `0xC0000005` resolvida com LLD; janela abriu/renderizou e há [captura real](../../prototipo%2001/implementacao/interface-prototipo-01.png) em 1440 × 900. Wrapper final revisado por Vorcaro; fmt, testes (10 aprovados/1 ignorado), Clippy e build passaram antes da retomada. O teste ignorado requer privilégio de symlink Windows; não é cenário aprovado.
- Validação funcional: [Jacquin concluiu os fluxos reais](../../prototipo%2001/implementacao/03-validacao-funcional.md), sem falhas de produto nos cenários de abrir arquivo/pasta, Unicode/emoji, salvar/Salvar como, dirty, cancelamento de fechamento, salvar antes de fechar, reabrir do disco, árvore/paleta, painéis, fonte e conflito externo. Limites: Descartar apenas observado, cancelar Save As ao fechar não executado, truncamento GUI e DPI alternativos não testados; emoji preservado no disco com glifo ausente no fallback. O bloqueio inicial de runtime está resolvido.
- A [revisão visual final](../../prototipo%2001/implementacao/05-revisao-visual.md) aprovou as capturas reais de 1440 × 900 e [960 × 640](../../prototipo%2001/implementacao/interface-prototipo-01-960x640.png), sem sobreposição entre regiões; RV-01 encerrado com contraste de comentários de 5,483:1. A captura mínima substitui a tentativa de arraste inconclusiva. Fmt/Clippy/build finais e revisão independente do novo argumento de tamanho em `main.rs` aprovados. Primeira fatia local validada nos cenários documentados; outras escalas de DPI não foram testadas, e nenhum critério completo do épico Java foi aprovado por soma desses resultados.
- Snapshot: HEAD `7757d1ff578028f64625f1b96554b8fa15b31a5b`, branch existente `feature/protótipo-01-IDEIA`, mais aplicação/scripts/documentos novos e alterações locais. Inventário, atribuições e hashes de leitura em `04-entrega.md`. Alterações documentais e `.obsidian` preexistentes preservadas; sem atribuir todo o diff aos agentes.
- Registro por Paulo, `paulo-main`, `/root/registro_entrega`, a partir de fontes lidas e retornos identificados de Nexus. Atualização incremental; não revalida as investigações nem representa análise `maia-domain`, staging, commit ou publicação externa. Os registros abaixo mantêm seus snapshots históricos.

## Baseline Java escolhida — revisão documental de 2026-11-12

- [Decisão e roteiro de reteste](../../prototipo%2001/investigacoes/03-baseline-java-fixada.md) e [lock de referência](../../prototipo%2001/investigacoes/java-toolchain.lock.json): JDT LS `1.63.0.202610161533` + Java Debug `0.53.2`; servidor Java `25.0.4.1` e aplicação padrão Oracle Java `21.0.10`, em campos separados. Inventário de 112 arquivos JDT LS, um JAR Debug e três arquivos por JDK; não é fingerprint integral dos JDKs.
- Fonte: autorização do usuário para fixar o par; metadados/hashes dos arquivos instalados e leitura das fontes oficiais por Nexus/Paulo. Dependências essenciais locais exigem JavaSE 25, apesar de core/tag indicarem 21. A revisão estática do harness JDT LS mostra aplicação também lançada com 25; o reteste deverá comprovar aplicação 21. Resultados históricos não foram reexecutados ou substituídos.
- Snapshot: HEAD `7757d1f` mais esta documentação/inventário; alteração preexistente de `.obsidian/workspace.json` preservada. Registro por Paulo, `/root/registro_planejamento`. Não houve Java, harnesses, download, cópia binária ou código alterado nesta atualização.
- Estado: baseline escolhida; snapshot isolado, verificação automática do pin e reteste integrado pendentes. O usuário repetirá os experimentos. Opção 2 aceita: desenvolvimento inicial pelo usuário no Windows com revisões dirigidas; nenhum critério do épico foi aprovado.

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
