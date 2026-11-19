# Registro incremental — execução Java (`.class` ocultos), Terminal Nativo e Roadmap PowerShell

- **Registro**: `entrega-prototipo-01-fatia-02-2026-11-18`, consolidação da segunda fatia local em 2026-11-18.
- **Pedido**: permitir executar código Java na IDE ocultando os arquivos `.class` gerados da visualização do usuário, disponibilizar um terminal funcional nativo da IDE para interação com a aplicação (`stdout`/`stderr`/`stdin`) e registrar a evolução futura com PowerShell no roadmap.
- **Vínculo com o épico e issues**: pertence a [epico-001](../05-epico-001.md) — Primeiro ciclo Java Maven na IDE nativa Rust. Cobre integralmente as issues locais `issue-core-002` (área confirmada: `Core/Integração Java`, tarefa `tarefa-core-002-01`) e `issue-interface-002` (área confirmada: `Interface/Editor`, tarefa `tarefa-interface-002-01`), sob coordenação de Nexus (`/root`). O `epico-001` mantém critérios próprios mais amplos e permanece em desenvolvimento para JDT LS, dependências Maven externas e workspace persistente.
- **Documentação**: Paulo, perfil `paulo-main`, tarefa `DOC-ENTREGA-02`; execução direta sem delegação a subagentes. Atualização incremental pós-entrega vinculada ao [registro da 1ª fatia](04-entrega.md), sem novo mapeamento integral ou análise `maia-domain` nesta etapa.
- **Vínculos externos**: as issues `issue-core-002` e `issue-interface-002` são itens locais sem publicação externa. Nenhuma consulta, criação, atualização ou fechamento de issue remota foi executado nesta sessão.

**Estado atual**: segunda fatia local implementada, revisada e validada. A aplicação compila e executa código Java diretamente com o JDK 21 (`javac.exe` e `java.exe` com UTF-8 e `CREATE_NO_WINDOW`), isola os `.class` em diretórios ocultos (`.black-hole/build/snapshots/...` com `FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_NOT_CONTENT_INDEXED` e `.gitignore` `*`, além de cache oculto de sessão para o exemplo `orbit-demo`), filtra `.class` e `.black-hole` de forma case-insensitive na árvore e na paleta `Ctrl+P`, aplica a matriz completa de 8 casos do `INV-04`, oferece o Terminal Nativo multi-instância com leitura de prompts parciais sem `\n` e envio de `stdin` por linha, apresenta diagnósticos clicáveis do `javac` na aba `Problemas` e encerra árvores de processos Java via Win32 Job Object (`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`) + fallback `taskkill /PID /T /F`. As revisões técnicas (Vorcaro), de segurança (Gaster), funcional (Jacquin: 19 testes automatizados aprovados, 0 falhas, 1 ignorado por privilégio de symlink Windows; cenários `CEN-CORE-01..07` e `CEN-UI-01..16` aprovados) e visual (Da vinci nas capturas reais de [1440 × 900](interface-execucao-java-1440x900.png) e [960 × 640](interface-execucao-java-960x640.png)) estão concluídas e aprovadas no snapshot final abaixo.

---

## 1. Snapshot e cobertura

Base Git consultada: HEAD `7757d1ff578028f64625f1b96554b8fa15b31a5b`, branch `feature/protótipo-01-IDEIA`. Como a 1ª fatia permanece na árvore de trabalho local sem novo commit intermediário, o snapshot atual soma a base da 1ª fatia ([04-entrega.md](04-entrega.md)) e os módulos, testes, capturas e documentos da 2ª fatia.

Fontes consultadas para este registro:
- Código e manifesto: `Cargo.toml`, `Cargo.lock`, `src/main.rs`, `src/app.rs`, `src/documents.rs`, `src/runtime.rs`, `src/icons.rs`, `src/theme.rs`.
- Documentação de projeto e implementação: [README.md](../../../README.md), [docs/ai/knowledge/index.md](../../ai/knowledge/index.md), [06-modulos-futuros.md](../../ideias%20IDE/06-modulos-futuros.md), [01-escopo.md](../01-escopo.md), [06-decisoes-e-pendencias.md](../06-decisoes-e-pendencias.md), [00-plano-inicial.md](00-plano-inicial.md), [04-entrega.md](04-entrega.md), [06-terminal-nativo-ux.md](06-terminal-nativo-ux.md), [07-validacao-execucao-java.md](07-validacao-execucao-java.md) e [08-revisao-visual-terminal.md](08-revisao-visual-terminal.md).

Identificadores SHA-256 finais do snapshot validado nesta 2ª fatia:

| Fonte / Artefato | SHA-256 | Cobertura no snapshot |
| --- | --- | --- |
| `Cargo.toml` | `3ecf2c79d9ed71159f04b9d3161e7c37b7faf2e3d00c5ae075428a4ede2a17ec` | Inalterado em relação à 1ª fatia (`egui`/`eframe 0.37.0`, `rfd`) |
| `Cargo.lock` | `4b803ebdc88e618c8c0cd6f746769b3ff203080b3bc054f39b54e040e4a41281` | Inalterado em relação à 1ª fatia |
| `src/main.rs` | `862c7085b12408b58cbf4248d8b46a64a2e5fce3feb65f2cb8e8eec9967a54d2` | Declaração de `mod runtime;` e flags de automação/captura (`--run-on-start`, `--stdin-line`) |
| `src/app.rs` | `4579973cd895ac0476511eed1d1bcf6bd65332cb60accebaee1e1c0d6cc52295` | Botão `Executar`/`F5`, modal `INV-04`, Terminal Nativo, aba `Problemas`, config JDK 21, política `D3` e testes integrados |
| `src/documents.rs` | `9fe715d8c3583e0e466ef78ca0d6b57f54a6551d02b812487fb559b4fc69049f` | Filtro case-insensitive de `.black-hole` e `*.class` em `read_project_tree` + teste unitário |
| `src/runtime.rs` | `b38f5d92ec498d48574b6f9cde489cc5064501eb736297ff0b688847e29eecda` | Compilação/execução JDK 21, snapshots ocultos `.black-hole/build`, streams UTF-8 sem `\n`, Win32 Job Objects e testes reais |
| `src/icons.rs` | `498fc0cb9cc4a2fb8c1c194c626f67b1d689daa2e9684be7648147868694a563` | Adição dos ícones vetoriais `Icon::Play` e `Icon::Stop` |
| `src/theme.rs` | `f61d2be1dc3cc4fdce115e4ca30842d18558a344d792df9ad169adf8ec380e52` | Adição do token semântico `theme::SUCCESS` (`#94D7B0`) mantendo paleta `Obsidian / Glacier` e `RV-01` |
| `target/debug/black-hole-ide.exe` | `9e8f4de83dd8a5a6d723666a1ceb0eefd435293d98bf7648a2c8a229e241d53c` | Binário compilado e exercitado por Jacquin em `VAL-QA-02` e nas capturas reais |
| `interface-execucao-java-1440x900.png` | `e3feba952341cec3544d5fc6c297747da7d29d1ccf6c2a132117b0df803f69d1` | Captura nativa real em `1440 × 900` com execução de `orbit-demo` e `stdin` (`Vixus`), aprovada por Da vinci |
| `interface-execucao-java-960x640.png` | `75c6e313da46a2018508ff6488f70958e1c277f751355504b23b90c60ced8418` | Captura nativa real no tamanho mínimo `960 × 640`, aprovada por Da vinci |

Alterações preexistentes em documentos de planejamento anteriores e em `.obsidian/` permanecem preservadas sem atribuição a esta entrega. Diretórios gerados (`.tools/`, `target/` e `.black-hole/`) não integram a entrega versionada.

---

## 2. Decisões confirmadas e escopo da 2ª fatia

As decisões abaixo foram confirmadas pelo usuário com Nexus em 2026-11-18 e orientaram os contratos do Core e da Interface:

- **D1 — Compilação e execução direta via JDK 21**: uso direto de `javac.exe` e `java.exe` do JDK 21 instalado (`C:\Program Files\Java\jdk-21.0.10`, com autodetecção via instalação padrão do Windows e `JAVA_HOME`, ou configuração manual em `Ctrl+,`). Compilação com `-encoding UTF-8` e execução com `-Dfile.encoding=UTF-8`, `-Dstdout.encoding=UTF-8`, `-Dstderr.encoding=UTF-8`, `-Dstdin.encoding=UTF-8` e `CREATE_NO_WINDOW`. A integração com Eclipse JDT LS e a resolução de dependências Maven externas permanecem para a próxima fatia do `epico-001`.
- **D2 — Ocultação de `.class` e diretório `.black-hole/build` gerenciado**: nenhum arquivo `.class` é gravado ao lado dos `.java` do usuário. Os bytecodes são gerados em snapshots isolados sob `<raiz-do-projeto>/.black-hole/build/snapshots/snap-<id>/classes` (ou em cache temporário oculto da sessão para o exemplo em memória `orbit-demo`). No Windows, `.black-hole` recebe `FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_NOT_CONTENT_INDEXED` e um arquivo `.gitignore` contendo `*`. Além disso, `read_project_tree` em `src/documents.rs` filtra `.black-hole` e qualquer arquivo `*.class` (case-insensitive), impedindo sua exibição tanto no Explorador quanto na busca rápida `Ctrl+P`.
- **D3 — Encerramento automático de JVMs ao fechar a IDE**: ao fechar a janela da IDE, se houver documentos modificados (`is_dirty()`), exibe-se apenas o modal de confirmação de salvamento já existente; confirmado o fechamento (ou sem documentos sujos), `runtime.shutdown_all()` encerra imediatamente todas as árvores de processos Java filhas via Win32 Job Object (`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` / `TerminateJobObject`) e fallback `taskkill /PID <pid> /T /F`, sem deixar processos `java.exe` órfãos.
- **INV-04 — Salvamento antes do Run e isolamento de snapshots**: a preferência `auto_save_run` inicia **desligada por padrão** e considera apenas documentos modificados pertencentes ao escopo do projeto/alvo executado. Quando desligada e existirem alterações não salvas no alvo, o modal pré-Run oferece `Salvar e executar`, `Executar última compilação válida` (exibido exclusivamente quando `last_valid_snapshot.is_some()`) ou `Cancelar`. Se o usuário escolher `Salvar e executar` e a compilação falhar no `javac`, nenhuma JVM é iniciada e o snapshot anterior não é executado silenciosamente naquela tentativa, mas permanece preservado para escolhas futuras.
- **Terminal Nativo da IDE e Roadmap PowerShell**: esta fatia entrega o Terminal Nativo integrado ao ciclo de execução Java da IDE (multi-instância, `stdout`/`stderr` em tempo real incluindo linhas parciais sem `\n`, `stdin` por linha, `Parar` e `Limpar`), e registra a evolução para um Terminal Integrado com sessão PowerShell/shell do sistema no roadmap de módulos futuros ([06-modulos-futuros.md](../../ideias%20IDE/06-modulos-futuros.md)).

---

## 3. Trabalho realizado e agentes efetivamente utilizados

| Tarefa / Item / Área | Agente, perfil e instância reais | Alterações e entregas atribuídas |
| --- | --- | --- |
| `PREP-UX-02` | Da vinci, `da-vinci-experience` | Especificação de experiência, tokens (`theme::SUCCESS`), ícones (`Icon::Play`, `Icon::Stop`), anatomia do Terminal Nativo, aba `Problemas`, modal `INV-04` e configurações em [06-terminal-nativo-ux.md](06-terminal-nativo-ux.md). |
| `PREP-QA-02` | Jacquin, `jacquin-main` | Plano e matriz de cenários reproduzíveis (`CEN-CORE-01..07` e `CEN-UI-01..16`, cobrindo `D1`–`D3` e os 8 casos `INV-04`) em [07-validacao-execucao-java.md](07-validacao-execucao-java.md). |
| `tarefa-core-002-01` / `issue-core-002` / `Core/Integração Java` | Lunaris, `lunaris-rust` (materializada sob coordenação de Nexus) | Novo módulo `src/runtime.rs`, filtro case-insensitive de `.black-hole` e `.class` em `src/documents.rs`, compilação/execução JDK 21 em UTF-8, snapshots ocultos A/B, leitura em chunks UTF-8 para prompts sem `\n`, Win32 Job Objects + fallback `taskkill` e testes unitários/integrados do Core. |
| `REV-CORE-02` | Vorcaro, `vorcaro-main` | Revisão técnica independente de `src/runtime.rs` e `src/documents.rs`: aprovado com 0 achados bloqueantes. |
| `SEC-CORE-02` | Gaster, `gaster-main` | Revisão de segurança de processos, caminhos e argumentos: aprovado com 4 endurecimentos aplicados e verificados (`SEC-CORE-02-F1` validação estrita de identificadores Java em `parse_package_name` / `write_staged_source`; `SEC-CORE-02-F2` rejeição de symlinks/reparse points `FILE_ATTRIBUTE_REPARSE_POINT` e limites de 2 MiB e 1000 arquivos em `collect_java_files_recursive` / `collect_project_sources`; `SEC-CORE-02-F3` coalescência de `RuntimeEvent::OutputUpdated` e rejeição de caracteres de controle; `SEC-CORE-02-F4` resolução canônica em `validate_jdk_home` e `taskkill.exe` via `%SystemRoot%`). |
| `tarefa-interface-002-01` / `issue-interface-002` / `Interface/Editor` | Solaris, `solaris-main` (materializada sob coordenação de Nexus) | Atualização de `src/app.rs`, `src/main.rs`, `src/icons.rs` e `src/theme.rs`: botão `Executar` ativo + atalho `F5`, modal pré-Run `INV-04`, Terminal Nativo multi-instância (`stdin`/`stdout`/`stderr`/`Parar`/`Limpar`), aba `Problemas` com diagnósticos clicáveis do `javac`, configuração de caminho do JDK 21 em `Ctrl+,`, encerramento automático `D3` e testes integrados dos 8 casos `INV-04`. |
| `REV-UI-02` | Vorcaro, `vorcaro-main` | Revisão técnica independente da integração UI + Core e confirmação dos endurecimentos de `REV-CORE-02` e `SEC-CORE-02`: aprovado (0 achados pendentes). |
| `VAL-QA-02` | Jacquin, `jacquin-main` | Validação funcional completa (`CEN-CORE-01..07` e `CEN-UI-01..16`, 19 testes automatizados aprovados / 0 falhas / 1 ignorado + execução GUI real em `1440 × 900` e `960 × 640`), consolidada em [07-validacao-execucao-java.md](07-validacao-execucao-java.md). |
| `REV-VISUAL-02` | Da vinci, `da-vinci-visual-review` | Inspeção visual independente das capturas reais [1440 × 900](interface-execucao-java-1440x900.png) e [960 × 640](interface-execucao-java-960x640.png), registrada e aprovada em [08-revisao-visual-terminal.md](08-revisao-visual-terminal.md). |
| `DOC-ENTREGA-02` | Paulo, `paulo-main` | Consolidação deste registro (`09-entrega-execucao-java.md`), atualização de topo do [índice de conhecimento](../../ai/knowledge/index.md) e acréscimo do módulo futuro de Terminal Integrado e PowerShell em [06-modulos-futuros.md](../../ideias%20IDE/06-modulos-futuros.md). |

---

## 4. Critérios de aceite e evidências por nível

Os comandos de verificação abaixo foram executados na raiz `c:\Users\vixus\Desktop\Black-Hole-IDE` e reportados nos retornos validados de Jacquin (`VAL-QA-02`), Vorcaro (`REV-UI-02`) e Da vinci (`REV-VISUAL-02`):

- `.\scripts\cargo-local.ps1 fmt --check` → código de saída `0`.
- `.\scripts\cargo-local.ps1 clippy --locked --all-targets '--' -D warnings` → código de saída `0` (`0` warnings).
- `.\scripts\cargo-local.ps1 build --locked` → código de saída `0` (`target/debug/black-hole-ide.exe`, SHA-256 `9e8f4de8...`).
- `.\scripts\cargo-local.ps1 test --locked '--' --test-threads=1` → código de saída `0` (**19 testes aprovados, 0 falhas, 1 ignorado** por privilégio de symlink no Windows).

| Nível / Critério | Item / Área / Tarefa | Evidência verificada e fonte | Resultado e cobertura |
| --- | --- | --- | --- |
| Issue / `CA-CORE-04` | `issue-core-002` / `Core/Integração Java` / `tarefa-core-002-01` | Compilação multi-classe (`Main.java` + `Greeter.java` / `LazyHelper.java`) e execução com `javac.exe`/`java.exe` do JDK `21.0.10` em UTF-8 (`CEN-CORE-01`, `CEN-CORE-04` em [07-validacao-execucao-java.md](07-validacao-execucao-java.md)); revisões `REV-CORE-02` e `SEC-CORE-02`. | **Aprovado** (testes reais com JDK 21 + janela GUI real). |
| Issue / `CA-CORE-05` (`D2`) | `issue-core-002` / `Core/Integração Java` / `tarefa-core-002-01` | Geração de `.class` isolada em `.black-hole/build/snapshots/.../classes`; atributos NTFS `Hidden, Directory, NotContentIndexed` e `.gitignore` (`*`) conferidos no Windows; filtro case-insensitive em `documents::tests::tree_hides_black_hole_cache_and_class_files_case_insensitively` (`CEN-CORE-02`). | **Aprovado** (testes unitários/integrados + auditoria NTFS + GUI real). |
| Issue / `CA-CORE-06` | `issue-core-002` / `Core/Integração Java` / `tarefa-core-002-01` | Preservação de `last_valid_snapshot` após erro de compilação no `javac`, bloqueio de início automático de JVM em build falho e isolamento de snapshots A/B sob classloading tardio via `Class.forName` (`CEN-CORE-03`, `CEN-CORE-04`). | **Aprovado** (`runtime::tests` com `javac.exe` e `java.exe` reais). |
| Issue / `CA-CORE-07` | `issue-core-002` / `Core/Integração Java` / `tarefa-core-002-01` | Leitura de `stdout`/`stderr` em chunks UTF-8 (`read_stream_chunks`) entregando prompt sem `\n` (`"Como você se chama? "`) antes do envio de `stdin`, seguida de leitura de linha acentuada e diagnóstico em `stderr` (`CEN-CORE-05`). | **Aprovado** (`runtime::tests` + janela GUI real). |
| Issue / `CA-CORE-08` | `issue-core-002` / `Core/Integração Java` / `tarefa-core-002-01` | Coexistência de múltiplas JVMs, parada isolada de uma instância (`stop_instance`) sem afetar outra e encerramento de árvores de processos via Win32 Job Object (`TerminateJobObject`) + fallback `taskkill` (`CEN-CORE-06`). | **Aprovado** (`runtime::tests` e `app::tests` com processos `java.exe` reais). |
| Issue / `CA-CORE-09` | `issue-core-002` / `Core/Integração Java` / `tarefa-core-002-01` | Caminho de JDK inexistente ou sem `bin/javac.exe` e `bin/java.exe` retorna erro acionável sem `panic` ou bloqueio da UI (`CEN-CORE-07`, `runtime::tests::invalid_jdk_home_returns_clear_actionable_error`). | **Aprovado**. |
| Issue / `CA-UI-06` (`D1`, `D2`) | `issue-interface-002` / `Interface/Editor` / `tarefa-interface-002-01` | Botão `Executar` e atalho `F5` compilam e executam imediatamente o exemplo inicial `orbit-demo` (na GUI real em `1440×900` e `960×640`) e projetos em disco, ocultando `.class` e `.black-hole` no Explorador e em `Ctrl+P` (`CEN-UI-01`, `CEN-UI-02`). | **Aprovado** (Janela GUI Real + Controlador Integrado). |
| Issue / `CA-UI-07` (`INV-04`) | `issue-interface-002` / `Interface/Editor` / `tarefa-interface-002-01` | Matriz completa de 8 casos `INV-04` (`CEN-UI-03` a `CEN-UI-10` em `app::tests::inv04_matrix_all_eight_cases_and_ui_flows`), validando `auto_save_run` desligado/ligado, opções condicionais do modal pré-Run, execução do snapshot `V1` preservando buffer `dirty`, falha de salvamento externo e falha de `javac`. | **Aprovado** (Caso 4 na Janela GUI Real + todos os 8 casos no Controlador Integrado com JDK 21 real). |
| Issue / `CA-UI-08` | `issue-interface-002` / `Interface/Editor` / `tarefa-interface-002-01` | Terminal Nativo exibe prompt sem `\n`, ecoa `stdin` (`> Vixus`), renderiza resposta UTF-8 e código de saída `0`, e mantém sessões/buffers isolados por `RunInstanceId` (`CEN-UI-11`, `CEN-UI-12`). | **Aprovado** (Janela GUI Real em `1440×900` e `960×640` + Controlador Integrado). |
| Issue / `CA-UI-09` | `issue-interface-002` / `Interface/Editor` / `tarefa-interface-002-01` | Erros do `javac` abrem o painel inferior, registram a saída diagnóstica e populam a aba `Problemas` com itens clicáveis que navegam para arquivo/linha/coluna; botão `Parar` interrompe apenas a instância selecionada (`CEN-UI-13`, `CEN-UI-14`). | **Aprovado** (Controlador Integrado com `javac.exe`/`java.exe` reais + revisão `REV-UI-02`). |
| Issue / `CA-UI-10` (`D3`) | `issue-interface-002` / `Interface/Editor` / `tarefa-interface-002-01` | Cancelar o fechamento com documento `dirty` preserva a IDE e as JVMs ativas; confirmar o fechamento (ou fechar sem buffers `dirty`) aciona `shutdown_all()` e encerra todas as JVMs filhas, deixando `0` processos `java.exe` órfãos no Windows (`CEN-UI-15`). | **Aprovado** (`app::tests::window_close_d3_terminates_active_java_processes` + auditoria de processos pós-GUI). |
| Issue / `CA-UI-11` | `issue-interface-002` / `Interface/Editor` / `tarefa-interface-002-01` | Composição, legibilidade, contraste (`RV-01` preservado), ícones vetoriais e responsividade do Terminal Nativo e da barra de status em `1440 × 900` e `960 × 640` (`CEN-UI-16` e parecer [08-revisao-visual-terminal.md](08-revisao-visual-terminal.md)). | **Aprovado** por Da vinci e Jacquin nas capturas nativas reais. |
| Épico / `CA-EP-01` a `CA-EP-16` | `epico-001` | As fatias 1 e 2 comprovam edição local, política `INV-04`, compilação/execução Java 21 com isolamento de snapshots A/B, ocultação de `.class` e Terminal Nativo multi-instância, mas JDT LS, resolução Maven externa e workspace multiprojeto persistente ainda não estão integrados. | **Em desenvolvimento** (conclusão das issues das fatias 1 e 2 não aprova o épico completo). |

---

## 5. Estado, limites e passagem

- **Tarefas (`PREP-UX-02`, `PREP-QA-02`, `tarefa-core-002-01`, `REV-CORE-02`, `SEC-CORE-02`, `tarefa-interface-002-01`, `REV-UI-02`, `VAL-QA-02`, `REV-VISUAL-02`, `DOC-ENTREGA-02`)**: concluídas e verificadas no snapshot final.
- **Issues (`issue-core-002` e `issue-interface-002`)**: concluídas e validadas localmente em todos os seus critérios de aceite (`CA-CORE-04` a `CA-CORE-09` e `CA-UI-06` a `CA-UI-11`), sem publicação ou encerramento remoto presumido.
- **Épico (`epico-001`)**: permanece **em desenvolvimento** para as próximas fatias (integração com Eclipse JDT LS, resolução de dependências Maven externas via `pom.xml` e persistência do arquivo lógico de workspace).
- **Limites explícitos preservados**:
  1. Distinção transparente de cobertura entre o que foi exercitado diretamente na janela GUI real (`orbit-demo`, prompt sem `\n`, `stdin`, ocultação visual de `.class`, layout em `1440×900` e `960×640`, encerramento sem processos órfãos) e o que foi exercitado via testes integrados do controlador `BlackHoleApp` / `ExecutionCoordinator` com `javac.exe` e `java.exe` reais (matriz de 8 casos `INV-04`, concorrência A/B com `Class.forName` tardio e parada isolada), conforme detalhado em [07-validacao-execucao-java.md](07-validacao-execucao-java.md).
  2. O teste unitário `documents::tests::tree_does_not_follow_directory_links` permanece `#[ignore]` no Windows por ausência de privilégio elevado (`SeCreateSymbolicLinkPrivilege`, erro 1314); a guarda contra symlinks/reparse points (`FILE_ATTRIBUTE_REPARSE_POINT`) está ativa em `src/documents.rs` e `src/runtime.rs`.
  3. Escalas de DPI alternativas e emulação completa de terminal PowerShell/shell não fazem parte desta fatia (o módulo de Terminal Integrado e PowerShell foi registrado no roadmap futuro).

---

## 6. Agrupamento de commit proposto

Seguindo a convenção `feat(prototipo): ...` estabelecida no repositório, recomenda-se manter as alterações de código, testes e documentação da entrega juntas para preservar a integridade dos contratos entre `src/runtime.rs`, `src/documents.rs` e `src/app.rs`:

- **Intenção e mensagem sugerida**:
  - Opção consolidada (1ª + 2ª fatias, caso a 1ª fatia ainda não tenha sido commitada): `feat(prototipo): implementa interface nativa, edicao local, execucao java e terminal nativo`
  - Opção incremental (caso a 1ª fatia seja commitada primeiro conforme [04-entrega.md](04-entrega.md)): `feat(prototipo): implementa execucao java, ocultacao de .class e terminal nativo`
- **Escopo e cobertura**: `epico-001` (parcial), `issue-core-002` (`tarefa-core-002-01`), `issue-interface-002` (`tarefa-interface-002-01`), preparações/revisões/validações da 2ª fatia e documentação associada. Não encerra `epico-001` nem issues externas.
- **Arquivos da 2ª fatia a incluir**:
  - Código e testes: `src/runtime.rs`, `src/documents.rs`, `src/app.rs`, `src/main.rs`, `src/icons.rs`, `src/theme.rs` (junto a `Cargo.toml`, `Cargo.lock` e scripts de `scripts/` se commitado de forma consolidada com a 1ª fatia).
  - Documentação e evidências: `docs/prototipo 01/implementacao/06-terminal-nativo-ux.md`, `docs/prototipo 01/implementacao/07-validacao-execucao-java.md`, `docs/prototipo 01/implementacao/08-revisao-visual-terminal.md`, `docs/prototipo 01/implementacao/09-entrega-execucao-java.md`, `docs/prototipo 01/implementacao/interface-execucao-java-1440x900.png`, `docs/prototipo 01/implementacao/interface-execucao-java-960x640.png`, `README.md`, a nova seção de topo em `docs/ai/knowledge/index.md` e o item 11 em `docs/ideias IDE/06-modulos-futuros.md`.
- **Exclusões obrigatórias**: diretórios gerados `.tools/`, `target/` e `.black-hole/`, bem como `.obsidian/` e deltas documentais preexistentes fora do escopo das entregas.
