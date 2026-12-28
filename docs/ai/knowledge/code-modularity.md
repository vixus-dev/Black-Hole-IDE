# Modularidade de código e governança WWAI

- **Origem / referência:** `issue-core-011` (GitHub [#21](https://github.com/vixus-dev/Black-Hole-IDE/issues/21)) — decisões arquiteturais consolidadas por Vorcaro (`vorcaro-main`) sobre o snapshot `v0.6.17`.
- **Regras operacionais vinculadas:** [AGENTS.md](../../../AGENTS.md)
- **Baseline e verificação automatizada:** [scripts/modularity-baseline.json](../../../scripts/modularity-baseline.json) e [scripts/check-modularity.ps1](../../../scripts/check-modularity.ps1)

## 1. Orçamento de tamanho por arquivo `.rs`

| Faixa de linhas | Classificação | Regra |
| --- | --- | --- |
| `<= 600` (alvo recomendado: `250–600`) | `OK` | Faixa recomendada para módulos de implementação e suítes de teste. Fachadas `mod.rs` e módulos de tipos puros podem ter `< 250` linhas sem penalidade. |
| `601–800` | `WARN` | Zona de atenção: o arquivo é candidato prioritário a fatiamento antes de receber nova responsabilidade. |
| `> 800` | `VIOLATION` (teto rígido) | **Proibido** criar novos arquivos `.rs` com `> 800` linhas e **proibido** que arquivos existentes `<= 800` linhas ultrapassem `800` linhas. |

### Exceção nominal e plano de fatiamento conhecido

- **Exceção nominal explícita (`EXEMPT`):** apenas [src/changelog.rs](../../../src/changelog.rs) (atualmente `290` linhas, catálogo *append-only* `CHANGELOG_RELEASES`) possui exceção nominal até **`1.500` linhas**, **enquanto** permanecer puramente declarativo (tipos + tabela `const` + consultas simples). Caso receba lógica não declarativa ou ultrapasse `1.500` linhas, passa a violar o orçamento.
- **`src/icons.rs` (`714` linhas, `WARN`):** permanece na zona de atenção sem exceção de teto. Ao se aproximar de `800` linhas, deve ser fatiado em `src/icons/{mod,nav,files,java,status}.rs`.
- Demais arquivos atualmente em `WARN` no snapshot `v0.6.17`: `src/explorer_ops.rs` (`752` linhas) e `src/runtime/java_source.rs` (`675` linhas).

## 2. Arquitetura por responsabilidade (Rust 2024)

1. **Estrutura de diretórios e submódulos semânticos:**
   - Adotar `<modulo>/mod.rs` + submódulos semânticos por responsabilidade (`types`/`model`, `codec`/`store`/`archive`, `worker`/`coordinator`, `actions`/`ops`, `ui`/`dialogs`/`presentation`, `tests/`), alinhado à organização já adotada em [src/runtime/mod.rs](../../../src/runtime/mod.rs), [src/app/explorer/mod.rs](../../../src/app/explorer/mod.rs) e [src/app/console/mod.rs](../../../src/app/console/mod.rs).
   - **Proibido** misturar `<modulo>.rs` e `<modulo>/` no mesmo nível (convenção Rust 2024; detectado como violação de layout pelo script verificador).
2. **Fronteiras de dependência e visibilidade:**
   - Módulos de domínio e infraestrutura (`workspace`, `documents`, `runtime`, `settings`, `explorer_ops`, `changelog` e futuros módulos como `projects`) **não** podem depender de `eframe`/`egui` nem de `crate::app`.
   - Módulos `ui` não executam I/O direto de disco ou processo (delegam para trabalhadores/serviços de domínio ou operações dedicadas).
   - Usar visibilidade mínima (`pub(super)` / `pub(crate)` por padrão); evitar expor detalhes internos como `pub` sem necessidade contratual.
3. **Modularização de suítes de testes:**
   - Converter suítes extensas (`tests.rs`) no padrão `tests/mod.rs` (concentrando apenas harness e helpers compartilhados) + submódulos temáticos por domínio (`use super::*;`).
   - Essa estrutura preserva acesso a itens `pub(super)` e privados do módulo pai sem exigir que a API interna seja promovida a `pub`.

## 3. Regra anti-crescimento para monolitos legados (`> 800` linhas)

Os **21 arquivos legados** que já possuíam `> 800` linhas na `v0.6.17` ficam congelados no baseline [scripts/modularity-baseline.json](../../../scripts/modularity-baseline.json) sob regime de **catraca descendente**:

- **Proibido aumento líquido de linhas:** para qualquer arquivo em `legacy_frozen`, exige-se `linhas_atuais <= baseline_linhas` (e, em diffs de branch, `linhas_atuais <= linhas_merge_base`).
- **Como estender funcionalidade ligada a um monolito legado:** criar um submódulo dedicado (`<= 600` linhas) para a nova feature, modal, ação ou teste, ou extrair o trecho tocado para um submódulo novo, deixando no arquivo legado apenas a chamada mínima de delegação (com saldo líquido menor ou igual ao baseline).
- **Atualização obrigatória da catraca descendente:** quando uma entrega reduzir um monolito legado (ex.: `issue-core-012` / [#22](https://github.com/vixus-dev/Black-Hole-IDE/issues/22) ou entregas do `epico-002` `#12`–`#20`), atualizar `scripts/modularity-baseline.json` para baixo na mesma entrega. Ao atingir `<= 800` linhas, remover o arquivo da lista `legacy_frozen`.

### Inventário congelado na `v0.6.17` (21 arquivos)

| Arquivo | Linhas congeladas (`v0.6.17`) |
| --- | ---: |
| `src/app/tests.rs` | 5937 |
| `src/workspace.rs` | 4946 |
| `src/app/workspace_ui.rs` | 4790 |
| `src/app/palette.rs` | 3335 |
| `src/app/settings_ui.rs` | 2036 |
| `src/runtime/tests.rs` | 1939 |
| `src/runtime/snapshot_cache.rs` | 1871 |
| `src/app/editor.rs` | 1560 |
| `src/documents.rs` | 1557 |
| `src/runtime/coordinator.rs` | 1556 |
| `src/app/split.rs` | 1457 |
| `src/app/markdown.rs` | 1269 |
| `src/app/state.rs` | 1257 |
| `src/app/media.rs` | 1183 |
| `src/app/explorer/context_menu.rs` | 1172 |
| `src/app/overlays_ui.rs` | 1091 |
| `src/runtime/build.rs` | 1013 |
| `src/app/explorer/panel_ui.rs` | 994 |
| `src/app/explorer/actions.rs` | 976 |
| `src/app/console/terminal_ui.rs` | 878 |
| `src/app/explorer/tree.rs` | 802 |

### Baseline vigente na `develop` (`v0.7.11` @ `e480f8f`)

Auditoria via `powershell -NoProfile -ExecutionPolicy Bypass -File .\scripts\check-modularity.ps1 -Mode WorkingTree`: **`exit 0`** (`Total=170 | OK=148 | WARN=6 | EXEMPT=1 | LEGACY_FROZEN=15 | VIOLATION=0`).

- **6 arquivos removidos de `legacy_frozen` após `issue-core-012` / [#22](https://github.com/vixus-dev/Black-Hole-IDE/issues/22) (`v0.6.19`, PR #25):**
  - `src/app/tests.rs` (`5937`) → `src/app/tests/` (`21` submódulos atualmente)
  - `src/workspace.rs` (`4946`) → `src/workspace/` (inclui `tests/` com `2` submódulos)
  - `src/app/workspace_ui.rs` (`4790`) → `src/app/workspace_ui/`
  - `src/app/palette.rs` (`3335`) → `src/app/palette/`
  - `src/app/settings_ui.rs` (`2036`) → `src/app/settings_ui/`
  - `src/runtime/tests.rs` (`1939`) → `src/runtime/tests/` (`8` submódulos atualmente)
- **Exceção nominal (`EXEMPT`):** [src/changelog.rs](../../../src/changelog.rs) em **`526` linhas** (teto `1.500`, margem `-974`), mantido puramente declarativo.

#### 15 arquivos restantes em `legacy_frozen` ([scripts/modularity-baseline.json](../../../scripts/modularity-baseline.json))

| Arquivo | Linhas atuais / baseline (`v0.7.11`) |
| --- | ---: |
| `src/runtime/snapshot_cache.rs` | 1713 |
| `src/documents.rs` | 1550 |
| `src/app/split.rs` | 1455 |
| `src/app/editor.rs` | 1342 |
| `src/app/markdown.rs` | 1269 |
| `src/app/media.rs` | 1183 |
| `src/app/overlays_ui.rs` | 1088 |
| `src/app/explorer/context_menu.rs` | 1052 |
| `src/app/explorer/panel_ui.rs` | 994 |
| `src/app/state.rs` | 977 |
| `src/app/explorer/actions.rs` | 974 |
| `src/runtime/build.rs` | 921 |
| `src/runtime/coordinator.rs` | 887 |
| `src/app/console/terminal_ui.rs` | 878 |
| `src/app/explorer/tree.rs` | 802 |

#### 6 arquivos atuais em `WARN` (`601–800` linhas)

| Arquivo | Linhas atuais | Limite |
| --- | ---: | ---: |
| `src/app/tests/project_wizard.rs` | 788 | 800 |
| `src/explorer_ops.rs` | 752 | 800 |
| `src/icons.rs` | 714 | 800 |
| `src/runtime/java_source.rs` | 667 | 800 |
| `src/app/tests/maven_wizard_presets.rs` | 657 | 800 |
| `src/projects/maven_template.rs` | 618 | 800 |

## 4. Diretrizes de economia de tokens e formatação para agentes WWAI

- **Leitura direcionada:** evitar carregar monolitos inteiros na janela de contexto; localizar o símbolo desejado com busca direcionada e ler apenas as faixas `StartLine`/`EndLine` pertinentes (ou o submódulo específico após fatiamento).
- **Formatação padrão `rustfmt`:** manter compatibilidade integral com `cargo fmt --check` e `edition = "2024"`, **sem** criar `rustfmt.toml` incompatível com a toolchain local.

## 5. Verificação local e critérios objetivos no gate pré-MR do Jacquin

O utilitário [scripts/check-modularity.ps1](../../../scripts/check-modularity.ps1) é **somente leitura** e compatível com **Windows PowerShell 5.1**:

```powershell
# Audita todos os arquivos .rs sob src/ contra o baseline e os limites (WorkingTree)
powershell -NoProfile -ExecutionPolicy Bypass -File .\scripts\check-modularity.ps1

# Audita arquivos .rs modificados/adicionados em src/ relativos a develop + working tree local
powershell -NoProfile -ExecutionPolicy Bypass -File .\scripts\check-modularity.ps1 -Mode Diff -BaseRef develop
```

Opções úteis: `-ShowAll` (lista também arquivos `OK <= 600`) e `-StrictWarnings` (retorna `exit 1` se houver arquivos em `WARN`).

### Critérios objetivos obrigatórios no gate único pré-MR do Jacquin

1. Executar `powershell -NoProfile -ExecutionPolicy Bypass -File .\scripts\check-modularity.ps1 -Mode Diff -BaseRef develop` e `powershell -NoProfile -ExecutionPolicy Bypass -File .\scripts\check-modularity.ps1 -Mode WorkingTree`, exigindo **`exit 0`** em ambos (`0` violações de teto `> 800`, `0` crescimento líquido em `legacy_frozen` e `0` conflito `<modulo>.rs` + `<modulo>/`).
2. Verificar no `git diff develop...HEAD` conformidade com `<modulo>/mod.rs` + submódulos semânticos, visibilidade mínima (`pub(super)` / `pub(crate)`), ausência de dependências `eframe`/`egui`/`crate::app` nos módulos de domínio, ausência de I/O direto em módulos `ui` e atualização descendente de [scripts/modularity-baseline.json](../../../scripts/modularity-baseline.json) quando aplicável.
3. Em caso de qualquer violação: veredito **REPROVADO** imediato no gate, registrando comentário na issue com o arquivo violador, a contagem base vs. atual e o comando exato que falhou.
