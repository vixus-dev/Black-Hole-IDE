//! Registro estruturado do histórico de versões (Changelog) da Black Hole IDE.
//!
//! Novos lançamentos devem ser adicionados ao topo de [`CHANGELOG_RELEASES`]
//! para aparecerem automaticamente no banner de novidades e no pop-up de Changelog.

/// Versão atual da aplicação lida em tempo de compilação do `Cargo.toml`.
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Categoria de alterações dentro de uma versão do changelog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChangelogSection {
    pub title: &'static str,
    pub items: &'static [&'static str],
}

/// Entrada completa de uma versão lançada da IDE.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChangelogRelease {
    pub version: &'static str,
    pub date: &'static str,
    pub title: &'static str,
    pub summary: &'static str,
    pub banner_teaser: &'static str,
    pub sections: &'static [ChangelogSection],
}

/// Histórico de versões ordenado da mais recente para a mais antiga.
pub const CHANGELOG_RELEASES: &[ChangelogRelease] = &[
    ChangelogRelease {
        version: "0.8.7",
        date: "2027-01-02",
        title: "Abas Assistente e Templates em Configurações (Ctrl+,) e Conclusão do epico-004",
        summary: "Fechamento do epico-004 (7/7) com as novas abas Assistente e Templates nas Configurações (Ctrl+,): gerenciamento e persistência de caminhos manuais do Eclipse JDT LS e JDK 21+, editor CRUD completo de templates Prefix/Postfix com popover \"Inserir variável...\" e preview ao vivo, aplicação imediata sem reiniciar a IDE, refatoração modular de src/app/lsp_bridge/ e consolidação do README.md para v0.8.7.",
        banner_teaser: "Abas Assistente e Templates em Configurações (Ctrl+,), preview ao vivo e conclusão do epico-004 (#53)",
        sections: &[ChangelogSection {
            title: "Configurações, Assistente, Templates e Consolidação (#53)",
            items: &[
                "Nova aba Assistente (src/app/settings_ui/assistant.rs) com status/progresso do Eclipse JDT LS, ações Instalar/Verificar e Reiniciar, caminho manual do JDT LS e JDK 21+, ativação, confirmação e ordenação/filtros persistidos em IdePreferences (preferences.dat).",
                "Nova aba Templates (src/app/settings_ui/templates.rs e templates_preview.rs) com busca, filtros (Todos, Prefix, Postfix e Personalizados), toggle ativo/inativo, CRUD completo, restauração individual ou do catálogo, popover \"Inserir variável...\" e preview ao vivo.",
                "Aplicação imediata via apply_settings_draft sem reiniciar a IDE para caminhos manuais, parâmetros do Code Assistant e catálogo de templates, além da refatoração modular de src/app/lsp_bridge/ (mod.rs, tooling.rs e tests.rs).",
                "Consolidação final do epico-004 (#47–#53) no README.md atualizada para v0.8.7 e validada pelas suítes settings_assistant.rs e settings_templates.rs.",
            ],
        }],
    },
    ChangelogRelease {
        version: "0.8.6",
        date: "2027-01-02",
        title: "Diagnósticos em Tempo Real (Editor e Aba Problemas) e Feedback de Ferramentas na HUD",
        summary: "Integração de diagnósticos LSP ao editor virtualizado e à aba Problemas (6/7 do epico-004), com squiggles O(linhas visíveis), tooltip de erro/aviso, coexistência JDT LS + javac com salto para arquivo/linha/coluna e HUD não bloqueante para instalação/status do Eclipse JDT LS e JDK 21+.",
        banner_teaser: "Diagnósticos em tempo real no editor e aba Problemas + HUD do Eclipse JDT LS (#52)",
        sections: &[ChangelogSection {
            title: "Diagnósticos, Aba Problemas e HUD (#52)",
            items: &[
                "Criado repositório reativo src/app/diagnostics.rs (DiagnosticsStore) com substituição atômica por URI, filtro de versões obsoletas e limpeza em restart/troca de workspace/encerramento.",
                "Sublinhado ondulado (squiggles) virtualizado O(linhas visíveis) em src/app/code_editor/diagnostics_ui.rs com cores por severidade, mapeamento UTF-16 -> UTF-8 (incluindo preedit IME) e tooltip com metadados suprimido sob popups.",
                "Aba Problemas (src/app/console/problems_ui.rs) unificando seções ao vivo [JDT LS] e [javac] F5 com contadores resumidos e navegação por clique para arquivo, linha e coluna.",
                "HUD não bloqueante na barra de status (src/app/hud_tools_ui.rs e src/app/lsp_bridge.rs) exibindo progresso de download/extração do JDT LS (Cancelar/Tentar novamente), os 5 estados do servidor LSP com Reiniciar e badge de JDK 21+ ausente abrindo Configurações.",
            ],
        }],
    },
    ChangelogRelease {
        version: "0.8.5",
        date: "2027-01-02",
        title: "Code Assistant no Editor (Popup, Javadoc, Filtros, Auto-Import e Postfix)",
        summary: "Integração completa do Code Assistant ao editor virtualizado (5/7 do epico-004): ativação automática por '.' e manual via Ctrl+Space, popup glassmorphism com ícones vetoriais, painel lateral de Javadoc via completionItem/resolve, filtros e ordenação em tempo real, Inserir vs. Sobrescrever (Ctrl), auto-import atômico, placeholders de argumentos e templates Prefix/Postfix.",
        banner_teaser: "Code Assistant com popup, painel Javadoc, auto-import, argumentos navegáveis e templates Postfix (#51)",
        sections: &[ChangelogSection {
            title: "Editor, Code Assistant e LSP (#51)",
            items: &[
                "Criado módulo src/app/code_assist/ (mod, model, matching, lsp_convert, accept, state, ui, editor_hook) e ponte não bloqueante src/app/lsp_bridge.rs conectando LspCoordinator ao editor.",
                "Ativação padrão apenas ao digitar '.' (respeitando delay e bloqueio em comentários/strings) ou manual via Ctrl+Space (ShortcutAction::CodeAssist), com tecla de confirmação configurável (Tab, Enter, Tab ou Enter).",
                "Popup flutuante com ícones vetoriais por categoria (src/icons/ fatiado em mod/nav/files/java/status/tests), painel lateral de assinatura e Javadoc (completionItem/resolve) e filtros camelCase, subword, @Deprecated e visibilidade.",
                "Inserção inteligente com modo Inserir vs. Sobrescrever (Ctrl), auto-import atômico via additionalTextEdits, placeholders de argumentos de método via LinkedEditSession e templates Postfix reescrevendo ${expr}.",
            ],
        }],
    },
    ChangelogRelease {
        version: "0.8.4",
        date: "2027-01-02",
        title: "Edição Vinculada (Linked Edit / Tabstops) e expansão de Templates Prefix no Editor",
        summary: "Integração da Edição Vinculada (Linked Edit) ao editor virtualizado (4/7 do epico-004), com caixas visuais de placeholders, espelhamento em tempo real UTF-8 seguro, marcador ${cursor}, dropdown contextual de variáveis do escopo e expansão direta de templates Prefix via Tab.",
        banner_teaser: "Edição Vinculada (Linked Edit), dropdown contextual de variáveis e expansão de templates via Tab (#50)",
        sections: &[ChangelogSection {
            title: "Editor, Produtividade e Templates (#50)",
            items: &[
                "Criados os submódulos src/app/code_editor/{linked_edit_session,linked_edit,linked_edit_ui}.rs sem crescer arquivos congelados no baseline (src/app/editor.rs reduzido para 1.322 linhas).",
                "Sessão vinculada (LinkedEditSession) com espelhamento em tempo real seguro para UTF-8, navegação Tab/Shift+Tab/Enter/Esc até ${cursor} e histórico Undo/Redo agrupado atomicamente por sessão.",
                "Renderização virtualizada com caixas sutis nos placeholders, destaque no campo ativo/pares, marcador discreto em ${cursor} e dropdown contextual glassmorphism para sugestões ordenadas por recência.",
                "Expansão direta de templates Prefix ao pressionar Tab (preferência expand_prefix_with_tab persistida em IdePreferences / preferences.dat).",
            ],
        }],
    },
    ChangelogRelease {
        version: "0.8.3",
        date: "2027-01-02",
        title: "Motor de Templates de Código Prefix/Postfix, catálogo curado e persistência global (src/templates/)",
        summary: "Novo módulo de domínio src/templates/ desacoplado de UI implementando motor de templates Prefix e Postfix, sintaxe estilo Eclipse com tabstops espelhados, análise de escopo Java por recência, catálogo curado e persistência global (3/7 do epico-004).",
        banner_teaser: "Motor de Templates de Código Prefix/Postfix, catálogo Java curado e persistência global (#49)",
        sections: &[ChangelogSection {
            title: "Core, Templates e Produtividade Java (#49)",
            items: &[
                "Criado módulo puro src/templates/ (mod, model, parser, scope, scope_lexer, scope_java, scope_types, builtins, store, fs_io e tests/) sem dependências de eframe/egui ou crate::app.",
                "Expansor estilo Eclipse com suporte a ${cursor}, ${expr}, campos espelhados ${<nome>}, ${<nome>:localVar}, ${<nome>:var(Tipo)}, ${element_type}, ${iterable_element} e preservação de indentação/quebras de linha.",
                "Analisador de escopo Java por recência (última variável compatível citada/declarada em escopo, respeitando fechamento de blocos) e extrator Postfix com filtragem por compatibilidade da expressão.",
                "Catálogo embutido Prefix (main/psvm, sysout/sout, syserr, soutv, fori/forr, foreach/iter, formap, while, if/ifelse/ifn/inn, try/tryres, switch, psf/psfs) e Postfix (.for/.fori/.forr/.sout/.syserr/.if/.ifn/.inn/.var/.return/.try/.cast/.par) com persistência global atômica em catalog.json.",
            ],
        }],
    },
    ChangelogRelease {
        version: "0.8.2",
        date: "2026-12-31",
        title: "Cliente LSP e ciclo de vida do Eclipse JDT LS (src/lsp/)",
        summary: "Novo módulo de domínio src/lsp/ desacoplado de UI implementando cliente JSON-RPC 2.0 sobre stdin/stdout e gerenciador do ciclo de vida do Eclipse JDT LS (2/7 do epico-004), com suporte multi-root para Maven e Java simples, cache isolado e conversão exata UTF-8 <-> UTF-16.",
        banner_teaser: "Cliente LSP JSON-RPC 2.0 e ciclo de vida do Eclipse JDT LS em src/lsp/ (#48)",
        sections: &[ChangelogSection {
            title: "Core, LSP e Integração Java (#48)",
            items: &[
                "Criado módulo src/lsp/ (mod, protocol, transport, utf16, jdtls_classpath, jdtls_config, spawner, session, coordinator e tests/) com serde/serde_json e sem dependências de eframe/egui ou crate::app.",
                "Framing Content-Length JSON-RPC 2.0 assíncrono em threads dedicadas de leitura/escrita com despacho de requisições, respostas, notificações e chamadas servidor->cliente (workspace/configuration).",
                "Ciclo de vida único multi-root por workspace vinculado a Win32 Job Object, cache isolado em %LOCALAPPDATA%\\BlackHoleIDE\\jdtls-data\\<workspace-hash>, suporte a Maven e Java simples (sourcePaths, referencedLibraries e runtimes 1.8–26) sem gerar .project/.classpath/.settings/ nos projetos.",
                "Sincronização de documentos (didOpen/didChange/didSave/didClose), completion/resolve, publishDiagnostics, conversão exata UTF-8 <-> UTF-16 (ASCII, CRLF/LF, PT-BR e emojis 4-bytes) e recuperação limpa após queda ou reinício manual.",
            ],
        }],
    },
    ChangelogRelease {
        version: "0.7.13",
        date: "2026-12-31",
        title: "Gerenciador extensível de ferramentas (src/tools/) e provisionamento do Eclipse JDT LS",
        summary: "Novo módulo de domínio src/tools/ desacoplado de UI para gerenciamento e provisionamento de dependências externas da IDE (1/7 do epico-004), estreando com detecção ordenada e instalação assíncrona verificada por SHA-256 do Eclipse JDT LS compatível com JDK 21+.",
        banner_teaser: "Gerenciador src/tools/ e provisionamento automático do Eclipse JDT LS com SHA-256 (#47)",
        sections: &[ChangelogSection {
            title: "Core, Ferramentas e Integração Java (#47)",
            items: &[
                "Criado módulo src/tools/ (mod, registry, types, sha256, manifest, curl_downloader, tar_extractor, installer, manager, jdtls, jdtls_jdk e tests/) sem dependências de eframe/egui ou crate::app.",
                "Detecção ordenada do Eclipse JDT LS: caminho manual (erro explícito sem fallback), pasta gerenciada (%LOCALAPPDATA%\\BlackHoleIDE\\tools\\jdtls / fallback portátil .tools/jdtls) e instalações standalone na máquina (JDTLS_HOME, PATH e pastas padrão, excluindo extensões do VS Code), validando launcher JAR e config_<os>/config.ini.",
                "Pipeline assíncrono em background (ToolManager) com download via curl, SHA-256 em Rust puro, extração segura via tar com pré-validação anti-traversal/symlink, manifesto .blackhole-tool.dat, sinalização de update_available, cancelamento, retry e staging atômico com rollback.",
                "Política de JDK 21+ em src/tools/jdtls_jdk.rs reutilizando src/runtime/jdk.rs (priorizando JDK 21, maior LTS >= 21 e maior >= 21) com sinalização não-fatal quando ausente.",
            ],
        }],
    },
    ChangelogRelease {
        version: "0.7.12",
        date: "2026-12-28",
        title: "Polimento visual do Wizard de Projetos, alinhamento de abas e seletor de JDK por fornecedor",
        summary: "Alinhamento pixel-perfect das abas do editor e do Preview do Wizard, substituição de glifos Unicode quebrados por ícones vetoriais, stepper embutido no subheader do modo Avançado sem empurrar a janela, seletor de JDK listando cada fornecedor separadamente, cards de módulos Maven recolhíveis, revisão de copy e versão padrão Maven 0.0.1-SNAPSHOT.",
        banner_teaser: "Polimento visual do Wizard, abas alinhadas, seletor de JDK por fornecedor e módulos expansíveis (#41)",
        sections: &[ChangelogSection {
            title: "HUD, Abas e Wizard de Projetos (#41)",
            items: &[
                "Corrigido o alinhamento vertical da barra de abas abertas do editor (src/app/editor.rs, -10 linhas no baseline) e das abas Árvore/pom.xml do Preview em seletor segmentado limpo acima da borda do card.",
                "Adicionados ícones vetoriais Icon::ChevronDown e Icon::ChevronUp (src/icons.rs) e substituídos todos os glifos ▾/▴/›/✓/× no Wizard e em Propriedades por ícones vetoriais nítidos.",
                "Stepper do modo Avançado embutido no vão central do subheader (compactando para 1 › 2 › 3 abaixo de 760 px), mantendo alinhamento das colunas e altura estável da janela.",
                "Seletor de JDK no Wizard e em Propriedades exibe fornecedor e versão (<Fornecedor> · Java <major>) listando múltiplos JDKs da mesma versão separadamente; card de resumo enxuto (Runtime e Destino), módulos Maven compactos com expansão de detalhes (Dotenv), coordenada manual recolhível e versão padrão 0.0.1-SNAPSHOT.",
            ],
        }],
    },
    ChangelogRelease {
        version: "0.7.11",
        date: "2026-12-27",
        title: "Auto-expansão no Explorador para projetos recém-criados e arquivo ativo",
        summary: "Projetos Java e Maven recém-criados pelo Wizard (com ou sem Main.java/pom.xml), arquivos abertos ou restaurados no workspace, troca de abas, foco entre split panes e saltos agora expandem automaticamente o projeto e o cluster pai no Explorador de forma estritamente orientada a evento.",
        banner_teaser: "Auto-expansão orientada a evento no Explorador (Wizard, abas, splits e restauração)",
        sections: &[ChangelogSection {
            title: "Explorador e Navegação (#40)",
            items: &[
                "Novo módulo src/app/explorer/reveal.rs com reveal_path_in_explorer e wrappers orientados a evento para abrir/revelar ancestrais, raiz do projeto (inclusive Java Avançado sem Main.java) e cluster pai ativo.",
                "Sincronização pós-Wizard (src/app/project_wizard/actions.rs) e restauração de workspace (src/app/workspace_ui/activation.rs) propagam expand_after_scan para WorkspaceTreeWorker, revelando o projeto assim que o scan assíncrono termina.",
                "Troca de abas, foco entre split panes, drag-and-drop, fechamento de aba/divisão, Problemas e Command Palette revelam o projeto ativo apenas quando há mudança real de painel/documento, preservando o recolhimento manual entre quadros.",
            ],
        }],
    },
    ChangelogRelease {
        version: "0.7.10",
        date: "2026-12-27",
        title: "Widget virtualizado do editor de código integrado na IDE",
        summary: "Substituição do egui::TextEdit::multiline pelo novo editor virtualizado O(linhas visíveis) em src/app/code_editor/{render,input,metrics}.rs (3/3 do epico-003), com gutter fixo, paridade de teclado/IME PT-BR/clipboard/mouse com auto-scroll, preservação de cursor e scroll por aba, edição sincronizada multi-split, Markdown Split em tempo real e redução líquida dos monolitos legados editor.rs, state.rs e split.rs.",
        banner_teaser: "Editor virtualizado O(linhas visíveis), IME PT-BR, preservação por aba e multi-split (#39)",
        sections: &[ChangelogSection {
            title: "Widget Virtualizado e Integração na IDE (#39)",
            items: &[
                "Implementada renderização virtualizada O(linhas visíveis) em src/app/code_editor/render.rs via ScrollArea::both::show_viewport, com gutter sticky, destaque da linha ativa, seleção e cursor piscante com largura horizontal estável.",
                "Adicionado processador de entrada completo em src/app/code_editor/input.rs com navegação, Tab/Shift+Tab, IME/dead keys (Preedit + Commit PT-BR), clipboard (Copy/Cut/Paste), Undo/Redo, duplo/triplo clique, Shift+clique e arraste com auto-scroll sem bloquear atalhos globais.",
                "Integrado CodeEditorEngine ao ciclo da IDE (src/app/{editor,state,split,mod,workspace_ui/activation}.rs), preservando cursor/scroll ao alternar abas, jump_to centralizado, Markdown Split em tempo real e reduzindo src/app/editor.rs (-212 linhas) e src/app/state.rs (-161 linhas) no baseline.",
            ],
        }],
    },
    ChangelogRelease {
        version: "0.7.9",
        date: "2026-12-27",
        title: "Syntax highlighting incremental com checkpoints em background e cache persistente por aba",
        summary: "Nova camada de syntax highlighting do editor virtualizado (2/3 do epico-003) em src/app/code_editor/{highlight,highlight_worker}.rs fora do egui::FrameCache, com cache persistente por aba (LayoutJob e Arc<egui::Galley> por linha), worker em background com checkpoints a cada 64 linhas e cancelamento cooperativo, fallback de 0 ms para saltos distantes e invalidação cirúrgica por linha editada.",
        banner_teaser: "Syntax highlighting incremental, checkpoints multilinha e cache persistente por aba (#38)",
        sections: &[ChangelogSection {
            title: "Syntax Highlighting Incremental (#38)",
            items: &[
                "Implementado CodeEditorHighlightCache em src/app/code_editor/highlight.rs keyed por doc_id com política LRU, rastreando (revision, lang, font_size_bits, pixels_per_point_bits) e reutilizando Arc<egui::Galley> em troca de abas com zero re-tokenização.",
                "Adicionado HighlightWorker em src/app/code_editor/highlight_worker.rs com checkpoints ParseState + HighlightState a cada 64 linhas, cancelamento cooperativo por (doc_id, generation), wakeup via notify e fallback viewport-first de 0 ms.",
                "Integrada invalidação cirúrgica a partir da linha editada e ciclo de vida ao fechar abas, alterar escala ou trocar workspace (src/app/{state,mod,workspace_ui/activation}.rs).",
            ],
        }],
    },
    ChangelogRelease {
        version: "0.7.8",
        date: "2026-12-27",
        title: "Motor puro de texto, índice de linhas, cursor/seleção e Undo/Redo para o editor virtualizado",
        summary: "Nova base do editor virtualizado (1/3 do epico-003) em src/app/code_editor/{mod,buffer,cursor,history}.rs desacoplada de egui, com revision incremental em Document, índice de linhas em O(1) UTF-8 seguro, estado por (pane_id, doc_id), pilha Undo/Redo com coalescência temporal e sincronização segura multi-split.",
        banner_teaser: "Motor de texto, índice de linhas e Undo/Redo multi-split do editor virtualizado (#37)",
        sections: &[ChangelogSection {
            title: "Motor do Editor Virtualizado (#37)",
            items: &[
                "Adicionado contador monotônico revision: u64 e replace_text_range() em Document (src/documents.rs) com redução líquida do arquivo no baseline.",
                "Implementado LineIndex incremental em src/app/code_editor/buffer.rs com conversões bidirecionais (line, col) <-> byte_offset / char_idx seguras em fronteiras UTF-8, CRLF/LF, acentos PT-BR e emojis 4-bytes.",
                "Adicionados PaneEditorViewState por (pane_id, doc_id), navegação completa, DocumentHistory com coalescência temporal determinística e sincronização multi-split em src/app/code_editor/{cursor,history,mod}.rs.",
            ],
        }],
    },
    ChangelogRelease {
        version: "0.7.7",
        date: "2026-12-27",
        title: "Diálogo de Propriedades do Projeto pós-criação no menu de contexto do Explorador",
        summary: "Nova ação 'Propriedades do projeto...' no menu de contexto de projetos montados do Explorador e diálogo dedicado em src/app/project_props_ui/ para consultar identificação e editar descrição, versão Java (1.8–25), JDK específico ou padrão do Workspace e Classpath (Java) com persistência atômica e reflexo imediato no ExecutionCoordinator.",
        banner_teaser: "Propriedades do Projeto pós-criação no Explorador (Java/JDK, descrição e Classpath)",
        sections: &[ChangelogSection {
            title: "Propriedades do Projeto e Runtime (#20)",
            items: &[
                "Novo item 'Propriedades do projeto...' no menu de contexto de projetos montados em src/app/explorer/context_menu.rs e diálogo estável em src/app/project_props_ui/{mod,state}.rs reutilizando os widgets de versão Java, JDK manual e Classpath (src/app/java_project_widgets.rs).",
                "Camada de domínio em src/projects/properties.rs carregando/detectando projetos Java/Maven, salvando .black-hole/project.dat sem alterar pom.xml e copiando/limpando JARs CopyToLib em lib/ com segurança.",
                "Atualização imediata de WorkspaceProjectRef.jdk_home, persistência do workspace e invalidação/pré-aquecimento de snapshot no ExecutionCoordinator para refletir na próxima execução.",
            ],
        }],
    },
    ChangelogRelease {
        version: "0.7.6",
        date: "2026-12-27",
        title: "Fluxo Maven (Simples/Avançado), Catálogo de Módulos, Preview de pom.xml e Presets no Wizard",
        summary: "Integração completa do fluxo Maven no Wizard de Projetos (Simples/Avançado), catálogo curado offline de módulos (@Lombok, .env, Spring Boot, JUnit 5, Mockito, JSON, JDBC) + coordenadas manuais, preview ao vivo de Árvore/pom.xml, gerenciamento de Presets Globais (.bhpreset) e preferência 'Pasta padrão de projetos' em Configurações.",
        banner_teaser: "Fluxo Maven no Wizard, Catálogo de Módulos, Preview pom.xml e Presets Globais (.bhpreset)",
        sections: &[ChangelogSection {
            title: "Wizard Maven, Presets e Configurações (#19)",
            items: &[
                "Menu de contexto do Explorador (Novo -> Java -> Projeto Maven) integrado ao Wizard real (sem toast [Mock]), com alternador rápido Java/Maven e modos Simples e Avançado.",
                "Maven Avançado com sincronização automática de artifactId, version (1.0-SNAPSHOT), toggle 'Pertence a um grupo' com aviso explícito de subpastas para cada '.', descrição, catálogo agrupado de Módulos Maven com busca rápida, alerta de incompatibilidade Java com correção em 1 clique, coordenadas manuais e Maven Wrapper (mvnw) condicional.",
                "Preview ao vivo com alternância Árvore de arquivos / pom.xml, barra completa de Presets Globais (carregar, salvar, editar, duplicar, excluir e exportar/importar .bhpreset) e campo 'Pasta padrão de projetos' com botão 'Procurar...' em Configurações (Ctrl+,).",
            ],
        }],
    },
    ChangelogRelease {
        version: "0.7.5",
        date: "2026-12-27",
        title: "Wizard de Criação de Projetos Java (Simples/Avançado), Classpath e Preview ao vivo",
        summary: "Novo assistente gráfico em src/app/project_wizard/ substituindo o mock de Projeto Java no Explorador, com modos Simples/Avançado, seleção de Java 1.8–25 e JDK local/manual, Classpath (copiar para lib/, referenciar ou WorkspaceLib), pré-seleção de Cluster, preview em tempo real e montagem automática com abertura de Main.java.",
        banner_teaser: "Wizard real de Criação de Projetos Java (Simples/Avançado), Classpath e Preview ao vivo",
        sections: &[ChangelogSection {
            title: "Wizard de Projetos Java (#18)",
            items: &[
                "Novo módulo modular src/app/project_wizard/{mod,state,java_step,preview_panel}.rs com layout particionado via UiBuilder::new().max_rect garantindo estabilidade dimensional em janelas fixas.",
                "Menu de contexto do Explorador (Novo -> Java -> Projeto Java) integrado ao Wizard real (sem toast [Mock]), pré-selecionando o Cluster quando acionado sobre um Cluster.",
                "Seleção de versão Java 1.8–25 (badge LTS e destaque para JDKs detectados em background) + pasta JDK manual, gerenciamento de Classpath (CopyToLib padrão, Reference e WorkspaceLib), pacote base opcional, .gitignore, README.md, git init condicional em background e preview ao vivo da árvore.",
            ],
        }],
    },
    ChangelogRelease {
        version: "0.7.4",
        date: "2026-12-26",
        title: "Persistência global de Presets de Projeto, presets nativos e Exportar/Importar (.bhpreset)",
        summary: "Novo armazenamento global de Presets de Projeto em src/projects/presets/ (%LOCALAPPDATA%\\.blackhole\\presets/) com CRUD completo, 3 presets nativos de fábrica somente leitura e exportação/importação validada em .bhpreset com resolução automática de colisões.",
        banner_teaser: "Presets globais de projeto, presets nativos e Exportar/Importar (.bhpreset)",
        sections: &[ChangelogSection {
            title: "Presets de Projeto (#17)",
            items: &[
                "Novo módulo src/projects/presets/ (ProjectPreset e ProjectPresetStore) persistindo especificações completas de projetos Java e Maven (incluindo módulos, coordenadas manuais, classpath, flags de scaffolding, pasta-base e cluster opcionais) em <root>/presets/<id>.dat.",
                "Três presets nativos de fábrica somente leitura (Java 21 CLI (Simples), Maven Java 21 Padrão e Spring Boot Web API (Java 21)) protegidos contra exclusão/sobrescrita direta e duplicáveis para personalização.",
                "Exportação e importação em arquivo .bhpreset (export_preset_to_file / import_preset_from_file) com schema_version=1, limite de 512 KiB, validação defensiva contra dados corrompidos/path traversal e resolução automática de colisões de ID e nome.",
            ],
        }],
    },
    ChangelogRelease {
        version: "0.7.3",
        date: "2026-12-26",
        title: "Pós-processamento assíncrono na criação de projetos (git init e Maven Wrapper mvnw)",
        summary: "Nova sonda de disponibilidade de ferramentas (git e mvn) e worker assíncrono em background em src/projects/post_create/ para executar git init e mvn -B -N wrapper:wrapper via WakeCallback após a criação do projeto, com atualização automática do Explorador e preservação integral do projeto em falhas ou modo offline.",
        banner_teaser: "Sonda de ferramentas e execução em background de git init e mvnw na criação de projetos",
        sections: &[ChangelogSection {
            title: "Pós-processamento de Projetos (#16)",
            items: &[
                "Nova sonda em background em src/projects/post_create/probe.rs (probe_creation_tools / probe_creation_tools_async) que detecta disponibilidade e versão de git e mvn sem abrir janelas de console no Windows (CREATE_NO_WINDOW).",
                "Novo worker assíncrono PostCreateWorker (src/projects/post_create/worker.rs) com mpsc + WakeCallback executando git init e mvn -B -N wrapper:wrapper (reutilizando probe_system_maven e configure_child_command com JAVA_HOME do projeto).",
                "Eventos estruturados de progresso, conclusão e aviso para atualização do Explorador quando .git ou mvnw forem gerados, mantendo os arquivos do projeto intactos caso git/mvn falhem ou a máquina esteja offline.",
            ],
        }],
    },
    ChangelogRelease {
        version: "0.7.2",
        date: "2026-12-26",
        title: "Catálogo curado offline de módulos Maven e scaffolding Maven (Simples e Avançado)",
        summary: "Novo catálogo curado offline de módulos inteligentes Maven em src/projects/maven_catalog/ (Lombok, dotenv-java, Spring Boot 3.x, JUnit 5, Mockito, Jackson/Gson/SLF4J e drivers JDBC), validação de coordenadas manuais e compatibilidade Java, e gerador Maven Simples/Avançado com preview e geração completa de pom.xml.",
        banner_teaser: "Catálogo offline de módulos Maven, validação Java e scaffolding Maven (Simples/Avançado)",
        sections: &[ChangelogSection {
            title: "Scaffolding e Catálogo Maven (#15)",
            items: &[
                "Novo catálogo curado offline em src/projects/maven_catalog/ (MavenModuleCatalogProvider e OfflineMavenCatalog) cobrindo @Lombok, .env (dotenv-java), Spring Boot (Web, Data JPA, Security, Validation, DevTools), JUnit 5, Mockito, Jackson Databind, Gson, SLF4J + Logback e drivers JDBC (PostgreSQL, MySQL, SQLite, H2).",
                "Parser/validador de coordenadas manuais (groupId:artifactId:version com escopo opcional) e verificador de compatibilidade módulo × versão Java com mensagem acionável e versão recomendada (ex.: Spring Boot 3.x exigindo Java 17+).",
                "Gerador Maven Simples e Avançado em src/projects/maven_template.rs (MavenProjectConfig) gerando pom.xml com escape XML, <parent> e application.properties no Spring Boot, annotationProcessorPaths para Lombok, .env/.env.example + .env no .gitignore, src/test/java/<grupo>/ e suporte a Java 1.8 e 9–25.",
            ],
        }],
    },
    ChangelogRelease {
        version: "0.7.1",
        date: "2026-12-26",
        title: "Runtime Java por projeto e motor de scaffolding Java (Simples e Avançado)",
        summary: "Execução e compilação isoladas por projeto no ExecutionCoordinator (--release/1.8, JDK próprio e classpath) e novo motor de planejamento/materialização de projetos em src/projects/scaffold.rs e java_template.rs.",
        banner_teaser: "Runtime por projeto (--release/1.8, classpath) e scaffolding Java (Simples/Avançado)",
        sections: &[
            ChangelogSection {
                title: "Scaffolding de Projetos Java (#14)",
                items: &[
                    "Novo motor desacoplado por provedor em src/projects/scaffold.rs (ProjectScaffoldProvider, PlannedFile, plan_project_files sem I/O em disco e materialize_project/scaffold_project com rollback automático em falhas parciais).",
                    "Validações estritas de nome de projeto (Windows/POSIX e nomes reservados), pasta destino (anti path traversal, symlinks e pasta existente não vazia) e pacote base Java (identificadores Java válidos e segmentação em subpastas).",
                    "Gerador Java Simples e Avançado em src/projects/java_template.rs com Main.java compatível com Java 1.8–25, pacote base opcional, descrição, .gitignore, README.md, cópia segura de JARs para lib/ (CopyToLib) e preservação de Reference/WorkspaceLib em .black-hole/project.dat.",
                ],
            },
            ChangelogSection {
                title: "Runtime Java por Projeto (#13)",
                items: &[
                    "Precedência de JDK por projeto no ExecutionCoordinator (WorkspaceProjectRef.jdk_home -> .black-hole/project.dat -> workspace.jdk_home -> JDK padrão), mantendo o JDK do workspace e dos demais projetos isolados e segregando o launcher de stdin por versão major do JDK.",
                    "Compilação BaseJavac aplicando --release <N> (JDK 9+) ou -source 1.8 -target 1.8 (JDK 8), com validação prévia e erro acionável caso a versão alvo configurada seja superior à do JDK efetivo.",
                    "Resolução e sanitização de entradas de ProjectMetadata.classpath (.jar e diretórios com .jar/.class), descoberta automática de <projeto>/lib/*.jar e workspace_libs com deduplicação e rejeição de symlinks/reparse points.",
                    "Invalidação automática do cache de snapshots (SnapshotCacheMeta / PersistedSnapshotMeta) ao alterar JDK efetivo, java_release ou JARs/diretórios do classpath do projeto, mantendo prepare_run_preflight estritamente em memória.",
                ],
            },
        ],
    },
    ChangelogRelease {
        version: "0.7.0",
        date: "2026-12-26",
        title: "Início do ciclo v0.7.0 — Base multi-JDK (1.8–25), arquitetura modular e README atualizado",
        summary: "Transição para a série 0.7.x após o merge da fundação multi-JDK e metadados por projeto (#12), consolidando as otimizações de desempenho (#1–#6), a modularização da base de código (#21–#22) e a atualização integral do README.md.",
        banner_teaser: "Série v0.7.0 iniciada: fundação multi-JDK (1.8–25), desempenho assíncrono e arquitetura modular",
        sections: &[ChangelogSection {
            title: "Marco da Série 0.7.x",
            items: &[
                "Consolidada a transição para v0.7.0 com atualização completa do README.md (estado atual, roadmap, requisitos multi-JDK 1.8–25 e estrutura modular do repositório).",
                "Integradas na develop as entregas acumuladas desde v0.6.11: mídia/Markdown/árvore/workspace/pré-flight assíncronos (#1–#6), governança e refatoração modular (#21–#22) e detector multi-JDK + .black-hole/project.dat (#12).",
                "Próximas issues do epico-002 (#13–#20) seguem em incrementos PATCH (0.7.1, 0.7.2, ...).",
            ],
        }],
    },
    ChangelogRelease {
        version: "0.6.20",
        date: "2026-12-26",
        title: "Detector assíncrono multi-JDK (1.8–25) e metadados por projeto",
        summary: "Fundação do ciclo de criação real de projetos da v0.7.0: catálogo fixo de versões Java 1.8–25 com identificação de LTS, descoberta assíncrona de múltiplos JDKs sem bloquear a UI, persistência atômica de metadados em .black-hole/project.dat e preferência global de pasta padrão de projetos.",
        banner_teaser: "Suporte multi-JDK (1.8–25) com detecção assíncrona e metadados .black-hole/project.dat",
        sections: &[ChangelogSection {
            title: "Novidades (Base v0.7.0)",
            items: &[
                "Novo módulo src/projects/ (model, metadata, fs_io) com catálogo fixo JavaVersionSpec (1.8 a 25, LTS em 8/11/17/21/25), ProjectKind, ClasspathEntry e persistência atômica em <projeto>/.black-hole/project.dat com validação defensiva contra path traversal e symlinks.",
                "Validação generalizada de JDKs em src/runtime/jdk.rs para qualquer JDK completo de 1.8 a 25 (removendo restrições a JDK 21) e descoberta assíncrona em background (discover_installed_jdks_async) com deduplicação e prioridade para JDK 21 → maior LTS → mais recente.",
                "Nova preferência global default_projects_dir persistida em IdePreferences (preferences.dat).",
            ],
        }],
    },
    ChangelogRelease {
        version: "0.6.19",
        date: "2026-12-25",
        title: "Modularização dos monolitos em submódulos coesos",
        summary: "Decomposição estrutural dos seis maiores arquivos monolíticos da IDE em submódulos semânticos dentro do orçamento de linhas, preservando integralmente contratos públicos, fronteiras e suíte de testes.",
        banner_teaser: "Arquitetura modular em submódulos coesos com 100% da suíte preservada",
        sections: &[ChangelogSection {
            title: "Engenharia e Refatoração",
            items: &[
                "Decompostos src/workspace.rs em src/workspace/ (13 submódulos) e src/runtime/tests.rs em src/runtime/tests/ (6 submódulos), mantendo fronteiras sem dependência de egui/crate::app.",
                "Decompostos src/app/workspace_ui.rs (14 submódulos), src/app/palette.rs (10 submódulos), src/app/settings_ui.rs (6 submódulos) e src/app/tests.rs (15 submódulos), todos abaixo de 600 linhas.",
                "Atualizada a catraca descendente em scripts/modularity-baseline.json (legacy_frozen reduzido de 21 para 15 arquivos) com fmt, clippy e 130 testes preservados.",
            ],
        }],
    },
    ChangelogRelease {
        version: "0.6.18",
        date: "2026-12-25",
        title: "Regras de modularidade de código e governança WWAI",
        summary: "Estabelecidas diretrizes objetivas de tamanho por arquivo Rust, arquitetura por submódulos semânticos, baseline congelado para monolitos legados e auditoria automatizada em PowerShell.",
        banner_teaser: "Governança modular com limites por arquivo e verificação automática pré-MR",
        sections: &[ChangelogSection {
            title: "Engenharia e Governança",
            items: &[
                "Documentadas em AGENTS.md e docs/ai/knowledge/code-modularity.md a faixa alvo de 250–600 linhas, zona de atenção (601–800) e teto rígido de 800 linhas para arquivos .rs (com exceção nominal declarativa de src/changelog.rs até 1.500 linhas).",
                "Definida a convenção <modulo>/mod.rs + submódulos semânticos (incluindo tests/mod.rs + submódulos por domínio), fronteiras de dependência entre domínio e egui/crate::app e catraca descendente para os 21 monolitos legados congelados em scripts/modularity-baseline.json.",
                "Adicionado o verificador somente leitura scripts/check-modularity.ps1 (modos WorkingTree e Diff contra develop, compatível com Windows PowerShell 5.1) e os critérios objetivos do gate único pré-MR do Jacquin.",
            ],
        }],
    },
    ChangelogRelease {
        version: "0.6.17",
        date: "2026-12-25",
        title: "Cache de AST/highlight no Markdown e editor otimizado",
        summary: "Cache por documento para AST e blocos de código destacados no preview Markdown (sem re-parsing por frame e com atualização imediata no modo Dividido), além de cache de Ln/Col e culling vertical da gutter no editor de texto.",
        banner_teaser: "Preview de Markdown sem re-parsing por frame e rolagem fluida em arquivos extensos no editor",
        sections: &[ChangelogSection {
            title: "Melhorias de Desempenho",
            items: &[
                "Preview de Markdown agora cacheia estatísticas da barra, AST parseada (Arc<Vec<MdBlock>>) e galleys de highlight de blocos de código por (doc_id, fingerprint, font_size, DPI), eliminando re-parsing, re-highlight e clonagem do texto a cada frame estático e refletindo edições no modo Dividido no mesmo frame.",
                "Editor de texto agora cacheia contagem de linhas e posição Ln/Col do cursor por (pane_id, doc_id, fingerprint, char_index), recalculando apenas quando o cursor ou o texto mudam.",
                "Gutter do editor agora pinta apenas os números de linha lógicos que interceptam ui.clip_rect().y_range() (com parada antecipada após a área visível) e o salto por linha/coluna usa as coordenadas reais da galley.",
            ],
        }],
    },
    ChangelogRelease {
        version: "0.6.16",
        date: "2026-12-25",
        title: "Persistência assíncrona do workspace e árvore não bloqueante",
        summary: "Gravação do manifesto do workspace desacoplada da thread de UI com fila coalescida e flush garantido no fechamento, varredura de projetos em background com filtro configurável de pastas de build/IDE e expansão de ancestrais por prefixo.",
        banner_teaser: "Troca de abas sem travamentos de disco e atualização não bloqueante da árvore de projetos",
        sections: &[
            ChangelogSection {
                title: "Melhorias de Desempenho",
                items: &[
                    "Persistência de workspace.dat agora usa worker dedicado com debounce e coalescência por workspace, eliminando file.sync_all() na thread de UI ao abrir, trocar ou fechar abas e alternar painéis, com flush síncrono garantido ao fechar a janela.",
                    "Montagem e atualização da árvore de projetos (WorkspaceTreeWorker) agora rodam em background com cancelamento cooperativo por geração, mantendo a interface responsiva em repositórios grandes.",
                    "Expansão automática de ancestrais no Explorador (expand_ancestors_for_file) passou a podar subárvores fora do prefixo normalizado do arquivo sem percorrer projetos ou pastas não relacionadas.",
                ],
            },
            ChangelogSection {
                title: "Novidades",
                items: &[
                    "Nova opção em Configurações → Geral para esconder pastas de build e IDE (build, out, dist, .gradle, .idea) por padrão sem ocultar pacotes legítimos dentro de src/.",
                ],
            },
        ],
    },
    ChangelogRelease {
        version: "0.6.15",
        date: "2026-12-25",
        title: "Terminal Nativo sem clonagem de buffer por frame",
        summary: "Eliminada a clonagem completa do buffer de saída do Terminal Nativo a cada frame durante execuções ativas e adicionados caches de rótulos e galleys por revisão para reduzir alocações na thread de UI.",
        banner_teaser: "Terminal Nativo mais leve durante execuções com milhares de linhas de saída",
        sections: &[ChangelogSection {
            title: "Melhorias de Desempenho",
            items: &[
                "console_ui agora sincroniza cached_output uma única vez via instance_output_if_changed antes de avaliar o botão Limpar, removendo a chamada redundante a instance_output(id) por frame.",
                "Rótulos de abas e metadados das sessões do Terminal Nativo passam a ser pré-formatados em TerminalSession, com badges de status sem alocação para estados comuns.",
                "Linhas visíveis do Terminal reutilizam Arc<egui::Galley> por revisão e pixels_per_point sem realocar ou reformatar texto quando a saída não mudou.",
            ],
        }],
    },
    ChangelogRelease {
        version: "0.6.14",
        date: "2026-12-25",
        title: "Pré-flight de execução em memória sem varredura na UI",
        summary: "Eliminada a varredura síncrona de disco, leitura de arquivos .class e sondagem bloqueante de JDK na thread de UI durante o pré-flight de execução, movendo a descoberta de snapshots para o worker em segundo plano.",
        banner_teaser: "Botão Executar e modal pré-Run instantâneos mesmo em projetos Java/Maven grandes",
        sections: &[ChangelogSection {
            title: "Melhorias de Desempenho",
            items: &[
                "prepare_run_preflight agora opera estritamente em memória sobre o cache de snapshots e documentos abertos, eliminando varreduras recursivas em target/classes, bin e .black-hole na thread de UI.",
                "Descoberta de snapshots válidos em disco movida para a thread worker (black-hole-launcher) com evento reativo RuntimeEvent::SnapshotDiscovered para atualizar o modal INV-04 em segundo plano e pré-aquecimento ao abrir projetos.",
                "Status do JDK (cached_jdk_status) é sondado em background no worker sem disparar javac -version na thread de UI, e trigger_run evita chamada duplicada a prepare_run_preflight quando auto_save_run está ativo.",
                "Análise de package e método main em arquivos Java do disco consolidada em passagem única de remoção de comentários e strings (parse_package_and_has_main).",
            ],
        }],
    },
    ChangelogRelease {
        version: "0.6.13",
        date: "2026-12-24",
        title: "Grade de transparência em GPU (O(1)) no visualizador de mídia",
        summary: "Substituição do loop por célula em draw_checkerboard por textura 2×2 tiled em GPU recortada ao viewport visível, mantendo zoom até 1600% e scroll estáveis em O(1).",
        banner_teaser: "Zoom de até 1600% e scroll suaves no visualizador de imagens com grade de transparência em GPU",
        sections: &[ChangelogSection {
            title: "Melhorias de Desempenho",
            items: &[
                "Grade de transparência (draw_checkerboard) agora usa uma única textura 2×2 em GPU com TextureOptions::NEAREST_REPEAT e recorte pelo clip_rect visível, eliminando centenas de milhares de retângulos por frame em imagens grandes ou zoom de 1600%.",
                "Cálculo de UVs ancorado à origem da imagem e normalizado por período garante que a grade permaneça travada aos pixels sem deslocar ou piscar durante o scroll.",
            ],
        }],
    },
    ChangelogRelease {
        version: "0.6.12",
        date: "2026-12-24",
        title: "Carregamento assíncrono e cache LRU de imagens",
        summary: "Decodificação de imagens movida para background sem congelar a interface, troca instantânea entre Pixelado/Suave em memória e cache LRU assíncrono para imagens inline em Markdown.",
        banner_teaser: "Abertura instantânea de imagens em background, filtro Pixelado/Suave sem re-ler disco e cache LRU no Markdown",
        sections: &[
            ChangelogSection {
                title: "Melhorias de Desempenho",
                items: &[
                    "Visualizador de mídia agora decodifica imagens em thread worker assíncrona com controle de geração e estado de carregamento não bloqueante, eliminando travamentos ao abrir arquivos grandes.",
                    "Alternar entre filtros Pixelado e Suave reaproveita o buffer RGBA em memória (zero-copy) sem re-ler nem re-decodificar o disco, eliminando também a dupla decodificação inicial em imagens <= 256 px.",
                    "Imagens inline no preview de Markdown passam a ser carregadas de forma assíncrona sob demanda com cache LRU de evicção unitária, evitando limpeza total do cache em documentos com 24+ imagens.",
                ],
            },
            ChangelogSection {
                title: "Correções",
                items: &[
                    "Removidas chamadas síncronas de fs::metadata e exists() por frame na renderização de imagens e na abertura inicial de Document::open; o botão Recarregar atualiza sob demanda e limpa dimensões obsoletas em caso de erro.",
                ],
            },
        ],
    },
    ChangelogRelease {
        version: "0.6.11",
        date: "2026-12-24",
        title: "Janela com snap de tela cheia, filtros e atalhos multi-tecla",
        summary: "Configurações com comportamento de janela normal (arraste pela barra e snap no topo), opções para exibir/ocultar .class e .black-hole, atalhos com Ctrl+Enter/múltiplas teclas e ajuste visual no Changelog.",
        banner_teaser: "Snap no topo para tela cheia, opções de .class/.black-hole e atalhos como Ctrl+Enter",
        sections: &[
            ChangelogSection {
                title: "Novidades",
                items: &[
                    "Janela de Configurações com comportamento completo de janela: arraste pela barra superior, snap ao bater no topo para tela cheia e arraste para baixo para restaurar.",
                    "Novas opções em Geral para controlar se arquivos .class e a pasta .black-hole ficam ocultos no Explorador e na busca rápida.",
                    "Gravador de atalhos agora suporta Ctrl+Enter, combinações com modificadores e acordes com múltiplas teclas.",
                ],
            },
            ChangelogSection {
                title: "Correções",
                items: &[
                    "Corrigido o recorte da borda direita dos cards dentro do modal de Changelog ao exibir a barra de rolagem.",
                ],
            },
        ],
    },
    ChangelogRelease {
        version: "0.6.10",
        date: "2026-12-24",
        title: "Configurações ajustáveis, compactas e aviso dispensável",
        summary: "Janela de Configurações redimensionável e maximizável, espaçamento mais compacto, barra de categorias retrátil e aviso de versão dispensável.",
        banner_teaser: "Janela ajustável e maximizável, categorias retráteis e aviso de versão com fechar",
        sections: &[
            ChangelogSection {
                title: "Novidades",
                items: &[
                    "Janela de Configurações agora pode ser redimensionada livremente, maximizada e restaurada.",
                    "Painel lateral de Categorias ajustável por arraste no divisor e retrátil/expansível por botão.",
                    "Aviso de nova versão nas Configurações conta com botão 'X' para dispensar e some automaticamente após ser fechado ou visualizado.",
                ],
            },
            ChangelogSection {
                title: "Melhorias",
                items: &[
                    "Espaçamento interno, margens e cabeçalho das Configurações reduzidos para maior aproveitamento de tela.",
                    "Histórico completo de versões permanece acessível pelo card da versão na barra lateral.",
                ],
            },
        ],
    },
    ChangelogRelease {
        version: "0.6.9",
        date: "2026-12-24",
        title: "Configurações em abas, Atalhos personalizáveis e Changelog",
        summary: "Nova janela de Configurações organizada por abas, preview visual de tema, editor de atalhos e histórico integrado de versões.",
        banner_teaser: "Configurações em abas, preview de tema, atalhos editáveis e histórico de versões",
        sections: &[
            ChangelogSection {
                title: "Novidades",
                items: &[
                    "Nova janela de Configurações dividida em abas laterais (Geral, Editor, Temas e Atalhos).",
                    "Banner de nova versão no topo das Configurações com pop-up de Changelog para acompanhar cada atualização.",
                    "Aba Temas com card de preview visual do tema Obsidian / Glacier, paleta e prévias futuras.",
                    "Aba Atalhos permitindo gravar, personalizar, detectar conflitos e restaurar teclas (como Ctrl+S e F5/F11).",
                    "Botões 'Salvar' (mantém a janela aberta) e 'Salvar e aplicar' (salva e fecha as Configurações).",
                ],
            },
            ChangelogSection {
                title: "Melhorias",
                items: &[
                    "Removido o marcador numérico '06' da barra lateral esquerda; versão e novidades agora ficam nas Configurações.",
                    "Tooltips da barra superior, explorador, console e abas exibem dinamicamente os atalhos configurados.",
                ],
            },
        ],
    },
    ChangelogRelease {
        version: "0.6.8",
        date: "2026-12-24",
        title: "Identidade visual Black Hole IDE e visualizador ampliado",
        summary: "Nova identidade visual com logo oficial, suporte a Markdown, mídia/binários e múltiplos encodings.",
        banner_teaser: "Logo oficial da IDE, visualizador Markdown e suporte multi-encoding",
        sections: &[ChangelogSection {
            title: "Novidades",
            items: &[
                "Título oficial da janela atualizado para 'Black Hole IDE' com ícone e logo vetorial SVG.",
                "Visualizador integrado de arquivos Markdown, imagens/mídia e inspeção segura de binários.",
                "Detecção e preservação de múltiplos encodings de texto e caminhos relativos no explorador.",
            ],
        }],
    },
    ChangelogRelease {
        version: "0.6.7",
        date: "2026-12-24",
        title: "Arraste de abas estilo VS Code e atualização do Explorador",
        summary: "Melhorias no fluxo de divisão de painéis por arraste e sincronização manual da árvore de arquivos.",
        banner_teaser: "Overlay de drag-and-drop para splits e refresh do Explorador",
        sections: &[ChangelogSection {
            title: "Novidades",
            items: &[
                "Overlay visual de arraste de abas no estilo VS Code para dividir ou mover painéis.",
                "Ação de atualização (refresh) da árvore de projetos no Explorador.",
            ],
        }],
    },
    ChangelogRelease {
        version: "0.6.6",
        date: "2026-12-23",
        title: "Split em árvore (16 divisões), Workspaces e Clusters",
        summary: "Gerenciamento completo de workspaces locais, clusters de projetos e divisão flexível do editor.",
        banner_teaser: "Até 16 divisões no editor, Workspaces e Clusters",
        sections: &[ChangelogSection {
            title: "Novidades",
            items: &[
                "Layout em árvore no editor com suporte a até 16 painéis divididos horizontal e verticalmente.",
                "Workspaces locais com restauração automática de arquivos, preferências e clusters coloridos.",
            ],
        }],
    },
];

/// Retorna a entrada do changelog correspondente à versão atual da IDE (ou a mais recente).
pub fn latest_release() -> &'static ChangelogRelease {
    CHANGELOG_RELEASES
        .iter()
        .find(|entry| entry.version == APP_VERSION)
        .unwrap_or(&CHANGELOG_RELEASES[0])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn latest_release_matches_cargo_version() {
        let latest = latest_release();
        assert_eq!(latest.version, APP_VERSION);
        assert!(!latest.sections.is_empty());
        assert!(
            latest
                .sections
                .iter()
                .all(|section| !section.items.is_empty())
        );
    }

    #[test]
    fn changelog_versions_are_unique_and_non_empty() {
        let mut seen = std::collections::HashSet::new();
        for release in CHANGELOG_RELEASES {
            assert!(!release.version.trim().is_empty());
            assert!(
                seen.insert(release.version),
                "versão duplicada no changelog: {}",
                release.version
            );
        }
    }
}
