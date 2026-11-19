# Especificação de Experiência e Layout — Terminal Nativo Java e Modal Pré-Run (`INV-04`)

Data: 2026-11-18. Autor: Da vinci, perfil `da-vinci-experience`, tarefa `PREP-UX-02`.
Vínculo: evolução da primeira fatia (`epico-001`) para compilação e execução Java real via JDK 21 (`javac` + `java`) com Terminal Nativo multi-instância.
Referências visuais e técnicas: [01-direcao-visual.md](01-direcao-visual.md), [05-revisao-visual.md](05-revisao-visual.md), `src/theme.rs`, `src/icons.rs` e `src/app.rs`.

---

## 1. Tokens e Ícones Necessários

Preservar integralmente a paleta `Obsidian / Glacier` em `src/theme.rs`, adicionando apenas o token semântico já previsto na direção visual e dois ícones vetoriais em `src/icons.rs`:

| Item | Definição em Rust (`egui 0.37`) | Uso e Contraste |
| --- | --- | --- |
| `theme::SUCCESS` | `pub const SUCCESS: Color32 = Color32::from_rgb(148, 215, 176);` (`#94D7B0`) | Indicador de JDK pronto, processo ativo e conclusão com código `0`. Contraste `10,9:1` sobre `EDITOR` (`#101720`) e `9,5:1` sobre `SURFACE` (`#19232E`). |
| `Icon::Play` | Triângulo vetorial: `line(&[(-3., -5.), (5., 0.), (-3., 5.), (-3., -5.)])` | Botão primário `Executar` na `toolbar` e indicador de execução. |
| `Icon::Stop` | Quadrado vetorial: `line(&[(-4., -4.), (4., -4.), (4., 4.), (-4., 4.), (-4., -4.)])` | Botão `Parar` na barra de ferramentas do Terminal Nativo. |

> **Regra estrita de contraste (RV-01 preservada)**: Nunca utilizar `MUTED` (`#7D90A3`) sobre `RAISED` (`#243240`), pois resulta em `3,98:1`. Todo texto funcional, rótulo de botão desabilitado ou mensagem de sistema deve usar no mínimo `SECONDARY` (`#A3B4C4`), que garante `5,7:1` sobre `RAISED`, `7,5:1` sobre `SURFACE` e `8,4:1` sobre `EDITOR`.

---

## 2. Barra Superior (`toolbar`) e Barra de Status (`status_ui`)

### 2.1. Botão `Executar` e Atalho `F5`

Na `toolbar` (`src/app.rs`), substituir o botão `Executar` fixo desabilitado por um controle neumórfico ativo conectado ao fluxo de execução:

- **Dimensões e geometria**: `min_size(Vec2::new(106., 34.))`, `corner_radius(7)`.
- **Estado Habilitado** (JDK válido disponível e projeto/arquivo Java selecionável, incluindo `orbit-demo`):
  - Preenchimento: `ACCENT` (`#66DDE8`).
  - Ícone `Icon::Play` + texto `"Executar"` (13 px strong) em `CANVAS` (`#0D1118`, contraste `11,8:1`).
  - Sombra neumórfica discreta: `Shadow { offset: [2, 3], blur: 8, spread: 0, color: Color32::from_black_alpha(110) }` e linha superior sutil de brilho.
  - Hover: preenchimento `Color32::from_rgb(124, 231, 240)` e borda `Stroke::new(1.0, TEXT)`.
  - Tooltip: `"Executar projeto ou arquivo Java · F5\nInicia uma nova instância no Terminal Nativo"`.
  - Comportamento com processos já em andamento: **permanece habilitado**. Clicar novamente ou pressionar `F5` cria uma nova instância de execução coexistente (`#2`, `#3`, …) sem encerrar as anteriores.
- **Estado Desabilitado** (JDK ausente/inválido ou nenhum alvo Java disponível):
  - Preenchimento: `RAISED` (`#243240`), borda `BORDER` (`#2B3C4B`), texto/ícone em `SECONDARY` (`#A3B4C4`).
  - Tooltip em `.on_disabled_hover_text(...)`:
    - Se JDK ausente: `"JDK 21 não encontrado. Configure o caminho do JDK em Configurações (Ctrl+,)."`
    - Se sem alvo Java: `"Abra ou selecione um arquivo/projeto Java para executar."`
- **Atalho de teclado**: registrar `F5` em `shortcuts(&ctx)` (quando `self.pending_close.is_none() && self.pre_run_modal.is_none() && self.error.is_none()`), disparando exatamente o mesmo método do botão `Executar`.

### 2.2. Barra de Status (`status_ui`)

Substituir o rótulo estático `"Java não conectado"` por telemetria real da sessão:

```text
[◉ Protótipo 01]   [● JDK 21.0.10]   [▶ 2 em execução]   [Notificação transitória…]        [UTF-8] [JAVA] [Ln 12, Col 5]
```

- **Indicador do JDK**:
  - Quando detectado/válido: símbolo `●` em `SUCCESS` (`#94D7B0`) + texto `"JDK 21.0.10"` (ou versão lida do JDK) em `SECONDARY` (`11 px`). Tooltip exibe o caminho absoluto resolvido do JDK.
  - Quando não encontrado/inválido: texto `"JDK não configurado (Ctrl+,)"` em `WARNING` (`#E9BA7C`, `11 px`); clique no rótulo abre `self.settings = true`.
- **Contador de Execuções Ativas**:
  - Exibido apenas quando `running_instances > 0`: texto `"· N em execução"` em `ACCENT` (`#66DDE8`, `11 px`). Clicar no indicador garante `self.console = true; self.problems = false;`.

---

## 3. Anatomia do Painel Inferior (`Terminal Nativo` + `Problemas`)

### 3.1. Dimensionamento e Responsividade (`1440×900` e `960×640`)

- **Container (`egui::Panel::bottom("console")`)**:
  - `default_size(210.)`, `min_size(160.)`, `max_size(400.)`, `resizable(true)`.
  - Em janelas compactas (`960×640`), restringir a altura máxima efetiva a `min(380., viewport_height * 0.36)` para que o editor central preserve pelo menos `340 px` de altura útil.
  - Quando uma execução é iniciada (`F5` ou botão `Executar`), abrir automaticamente o painel inferior (`self.console = true`), selecionar a aba `Terminal` (`self.problems = false`) e focar a nova instância criada.

```text
┌──────────────────────────────────────────────────────────────────────────────────────────────────────────────┐
│ [Terminal (2)] [Problemas (0)] │ [#1 Main · Em execução ×] [#2 Main · Concluído (0) ×] │ [■ Parar] [Limpar] [×] │ 34 px
├──────────────────────────────────────────────────────────────────────────────────────────────────────────────┤
│ orbit-demo (exemplo) · Main · Build #1 · PID 18420                                       [● Em execução]     │ 24 px
├──────────────────────────────────────────────────────────────────────────────────────────────────────────────┤
│ [sistema] Compilando 2 arquivos com javac 21.0.10 (Build #1)…                                                │
│ [sistema] Processo iniciado (PID 18420)                                                                      │ 110–
│ Sua próxima ideia começa em Black Hole.                                                                      │ 300 px
│ Como você se chama? ▋                                                                                        │ (flex)
├──────────────────────────────────────────────────────────────────────────────────────────────────────────────┤
│ > [ Digite a entrada (stdin) e pressione Enter…                                                   ] [Enviar] │ 32 px
└──────────────────────────────────────────────────────────────────────────────────────────────────────────────┘
```

### 3.2. Barra Superior do Painel (34 px)

Dividida em três zonas horizontais:

1. **Esquerda — Alternância de Visão**:
   - `selectable_label(!self.problems, "Terminal")` (ou `"Terminal (N)"` quando houver instâncias criadas).
   - `selectable_label(self.problems, "Problemas")` (ou `"Problemas (M)"` quando a última compilação produziu `M > 0` erros/avisos; se `M > 0`, exibir ponto ou contagem em `ERROR` `#F58D9B`).
2. **Centro — Abas Horizontais de Instâncias Coexistentes** (visível quando `!self.problems` e houver ao menos 1 instância):
   - Contida em `egui::ScrollArea::horizontal().id_salt("terminal_instances_bar").auto_shrink([false, true])` com largura máxima `ui.available_width() - 190.` para nunca empurrar os botões da direita para fora da tela em `960×640`.
   - Cada aba exibe: `<símbolo> #<id> <Classe> · <Estado Curto>` + botão compacto `×` (`18×18 px`).
   - Estados visuais e simbólicos da aba:
     - `Preparing`: `◌ #1 Main · Compilando` (cor `WARNING` `#E9BA7C`).
     - `Running`: `● #1 Main · Rodando` (símbolo em `SUCCESS` `#94D7B0`, texto `TEXT` `#E8F0F5`).
     - `Succeeded(0)`: `✓ #1 Main · Concluído (0)` (símbolo em `SUCCESS` `#94D7B0`, texto `SECONDARY` `#A3B4C4`).
     - `Failed(code)`: `✕ #1 Main · Falhou (code)` (símbolo e estado em `ERROR` `#F58D9B`).
     - `Stopped`: `■ #1 Main · Interrompido` (símbolo em `WARNING` `#E9BA7C`, texto `SECONDARY` `#A3B4C4`).
   - Aba ativa: fundo `RAISED` (`#243240`), linha inferior de `1.5 px` em `ACCENT` (`#66DDE8`).
   - Botão `×` da aba: se a instância já terminou, remove-a da lista; se estiver `Running`, encerra o processo filho (`stop_instance`) e remove a aba.
3. **Direita — Ações da Instância Ativa (`Layout::right_to_left`)**:
   - **Recolher (`Icon::Close`)**: tooltip `"Recolher painel · Ctrl+J"`, define `self.console = false` (sem encerrar processos em segundo plano).
   - **Botão `"Limpar"`**: habilitado quando a instância ativa possui linhas de saída; limpa `lines` e `partial_line` da instância selecionada.
   - **Botão `"Parar"` (`Icon::Stop` + `"Parar"`)**:
     - Habilitado **somente** quando a instância selecionada está em `Preparing` ou `Running`.
     - Quando habilitado: fundo `Color32::from_rgb(52, 28, 34)`, borda `Stroke::new(1.0, ERROR)`, texto/ícone em `ERROR` (`#F58D9B`).
     - Quando desabilitado: fundo `SURFACE`, texto `SECONDARY` (`#A3B4C4`), tooltip `"Este processo já foi finalizado."`.

### 3.3. Faixa de Metadados da Instância Selecionada (24 px)

Exibida logo abaixo da barra do painel quando há uma instância selecionada na aba `Terminal`:

- Fundo `SURFACE` (`#19232E`), margem interna simétrica `8×2 px`.
- **Esquerda** (com `.truncate()` para caber em `960×640`):
  - `<nome_do_projeto_ou_exemplo> · <classe_main> · Build #<n>` + (se `pid.is_some()`) `· PID <pid>` em `SECONDARY`.
- **Direita**:
  - Badge textual explícito:
    - `Preparando compilação…` (`WARNING` `#E9BA7C`)
    - `Em execução` (`SUCCESS` `#94D7B0`)
    - `Concluído (código 0)` (`SECONDARY` `#A3B4C4`)
    - `Falhou (código N)` ou `Erro de compilação` (`ERROR` `#F58D9B`)
    - `Interrompido pelo usuário` (`WARNING` `#E9BA7C`)

### 3.4. Área de Saída Monoespaçada e Linha Parcial (`partial_line`)

- **Container**: `egui::Frame::new().fill(EDITOR).inner_margin(egui::Margin::symmetric(10, 6))` contendo `egui::ScrollArea::vertical().id_salt(("term_out", instance.id)).auto_shrink([false, false]).stick_to_bottom(true)`.
- **Tipografia**: `FontId::monospace(14.0)` (Cascadia Code / Consolas), seleção de texto habilitada.
- **Cores e prefixos por canal (todos com contraste $\ge 4,5:1$ sobre `EDITOR` `#101720`)**:

| Tipo (`StreamKind`) | Cor (`theme.rs`) | Contraste sobre `#101720` | Prefixo / Formatação |
| --- | --- | --- | --- |
| `Stdout` | `TEXT` (`#E8F0F5`) | `15,2:1` | Sem prefixo; exibe exatamente o texto emitido pelo processo Java. |
| `Stderr` | `ERROR` (`#F58D9B`) | `8,3:1` | Sem prefixo artificial nas linhas do processo; cor rosada/coral distingue `stderr` e stacktraces. |
| `StdinEcho` | `ACCENT` (`#66DDE8`) | `11,1:1` | Prefixo `> ` seguido do texto enviado pelo usuário. |
| `System` | `SECONDARY` (`#A3B4C4`) | `8,4:1` | Prefixo `[sistema] ` para mensagens da IDE (`Compilando…`, `Processo iniciado`, `Processo encerrado com código N`). |

- **Renderização imediata de linha parcial sem `\n` (`partial_line`)**:
  - Leitores de `stdout`/`stderr` em bytes/UTF-8 (`read` incremental, não apenas `BufRead::lines`) atualizam `partial_line` assim que bytes chegam sem `\n` (ex.: `System.out.print("Como você se chama? ")`).
  - Ao final da `ScrollArea`, se `!instance.partial_line.is_empty()`, renderizar imediatamente `instance.partial_line` em `TEXT` seguido do cursor `▋` em `ACCENT` (quando `Running`), garantindo que prompts sem quebra de linha fiquem visíveis antes da digitação.
- **Estado Vazio (quando nenhuma execução foi iniciada na sessão)**:
  - Preservar o layout limpo com ícone `Icon::Console`, título `"Terminal Nativo Java pronto"` (`TEXT`, `13 px`) e subtítulo `"Pressione Executar (F5) para compilar com javac e iniciar uma instância isolada."` (`SECONDARY`, `12 px`).
  - Nota discreta no rodapé: `"Terminal Java nativo da IDE · Integração com PowerShell prevista no roadmap"` (`SECONDARY`, `11 px`).

### 3.5. Barra de Entrada `stdin` no Rodapé (32 px)

Visível na parte inferior da aba `Terminal` quando existe uma instância selecionada:

- **Layout horizontal (`32 px` de altura)**:
  1. **Prompt**: rótulo monoespaçado `">"` em `ACCENT` (`#66DDE8`, `14 px` strong).
  2. **Campo de texto (`TextEdit::singleline(&mut instance.stdin_buffer)`)**:
     - `font(FontId::monospace(14.0))`
     - `desired_width(ui.available_width() - 78.)`
     - Quando `instance.state == Running`:
       - Habilitado; `hint_text("Digite uma linha de entrada (stdin) e pressione Enter…")`.
       - Submissão ao pressionar `Enter` (`response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))`) ou clicar em **Enviar**:
         - Escreve `format!("{}\n", instance.stdin_buffer)` no `ChildStdin` e chama `flush()`.
         - Se `partial_line` estiver pendente, consolida `partial_line + input` ou adiciona `StdinEcho` (`> <input>`) na saída.
         - Limpa `instance.stdin_buffer` e chama `response.request_focus()` para manter o foco contínuo no `stdin`.
     - Quando `instance.state != Running`:
       - Desabilitado (`ui.add_enabled(false, ...)`), com `hint_text("Processo não está em execução — entrada (stdin) desabilitada")`.
  3. **Botão `"Enviar"`**:
     - `min_size(Vec2::new(68., 28.))`, habilitado apenas quando `instance.state == Running`.

---

## 4. Aba `Problemas`, Modal Pré-Run (`INV-04`) e Configurações (`Ctrl+,`)

### 4.1. Aba `Problemas` (Diagnósticos Honestos do `javac`)

- **Cabeçalho informativo honesto** (`24 px`, fundo `SURFACE`):
  - Esquerda: `"Diagnósticos da compilação Java (javac)"` em `TEXT` (`12 px`).
  - Direita: `"Análise em tempo real (JDT LS) não conectada nesta fatia"` em `SECONDARY` (`11 px`).
- **Lista de diagnósticos** (`ScrollArea::vertical()`):
  - Cada item parseado do `javac` exibe:
    - Badge `[ERRO]` em `ERROR` (`#F58D9B`) ou `[AVISO]` em `WARNING` (`#E9BA7C`).
    - Localização monoespaçada: `<nome_arquivo>:<linha>:<coluna>` em `ACCENT` (`#66DDE8`).
    - Mensagem do compilador em `TEXT` (`#E8F0F5`).
  - **Interação (clique / teclado)**:
    - Clicar na linha do diagnóstico abre/foca o documento correspondente no editor central (tanto arquivos em disco quanto os arquivos em memória do `orbit-demo`), atualiza `self.line` e `self.column` para a linha/coluna do diagnóstico e posiciona o cursor/scroll do editor.
- **Estados vazios honestos**:
  - Se nenhuma compilação foi executada na sessão: `"Nenhuma compilação realizada nesta sessão. Clique em Executar (F5) para validar o código com javac."` (`SECONDARY`).
  - Se a última compilação teve `0` erros: `"Nenhum problema reportado pelo javac na última compilação (Build #N)."` (`SUCCESS` para o ícone `✓` + `SECONDARY` para o texto).

### 4.2. Modal Pré-Run (`INV-04`)

Acionado ao clicar em `Executar` / pressionar `F5` quando `self.auto_save_run == false` e houver pelo menos um documento modificado (`is_dirty()`) associado ao projeto/alvo que será executado:

```text
┌──────────────────────────────────────────────────────────────┐
│ Alterações não salvas no projeto                             │
│                                                              │
│ Main.java, Greeter.java                                      │
│                                                              │
│ Existem alterações não salvas antes da execução.             │
│ Escolha como deseja prosseguir:                              │
│                                                              │
│ [Salvar e executar]  [Executar Build #2 anterior] [Cancelar] │
│                                                              │
│ Dica: ative o salvamento automático antes de executar em     │
│ Configurações (Ctrl+,).                                      │
└──────────────────────────────────────────────────────────────┘
```

- **Componente**: `egui::Modal::new(egui::Id::unique("pre-run-inv04-modal"))`, largura `460 px`.
- **Elementos**:
  - Título (`ui.heading`): `"Alterações não salvas no projeto"`.
  - Lista de arquivos modificados do projeto alvo em `ACCENT` (`#66DDE8`).
  - Texto explicativo em `TEXT` (`#E8F0F5`): `"Existem alterações não salvas antes da execução. Escolha como deseja prosseguir:"`.
  - **Botões de ação**:
    1. **Salvar e executar** (primário: preenchimento `ACCENT` `#66DDE8`, texto `CANVAS` `#0D1118`):
       - Para documentos em disco: salva os arquivos modificados do projeto alvo; se o salvamento tiver sucesso, compila e executa o novo `Build #(N+1)`. Se falhar ao salvar em disco, exibe o erro real e aborta a execução mantendo o ponto de modificado.
       - Para documentos do exemplo em memória (`orbit-demo`): compila/executa os buffers atuais do exemplo em cache temporário oculto da sessão.
    2. **Executar última compilação válida (`Build #N`)** (secundário, fundo `RAISED`, texto `TEXT`):
       - **Regra condicional estrita**: renderizado **somente** quando existir um diretório de classes compiladas válido anterior (`last_valid_snapshot`) preservado para aquele mesmo projeto/alvo.
       - Ao clicar: executa imediatamente os `.class` do `Build #N` preservado sem salvar e sem recompilar os arquivos sujos do editor.
    3. **Cancelar** (ou tecla `Esc`):
       - Fecha o modal sem salvar e sem iniciar execução.
  - Nota auxiliar no rodapé (`11 px`, `SECONDARY`): `"Dica: você pode ativar 'Salvar arquivos do projeto antes de executar' em Configurações (Ctrl+,)."`

### 4.3. Configurações de JDK em `settings_ui` (`Ctrl+,`)

Na seção `EXECUÇÃO JAVA` da janela `Seu espaço, seu ritmo` (`default_width(480.)`):

1. **Salvamento automático antes do Run**:
   - `ui.checkbox(&mut self.auto_save_run, "Salvar arquivos do projeto antes de executar")` (padrão: `false`).
   - Descrição em `SECONDARY` (`12 px`): `"Quando desligado, a IDE pergunta se você deseja salvar ou usar a última compilação válida."`
2. **Configuração e Detecção do JDK 21**:
   - Rótulo `"Caminho do JDK (JAVA_HOME)"` (`TEXT`, `13 px`).
   - Status de detecção em tempo real:
     - Válido: `"● Detectado: JDK 21.0.10 — C:\Program Files\Java\jdk-21.0.10"` (`SUCCESS` no marcador `●`, `SECONDARY` no caminho).
     - Inválido/ausente: `"▲ Nenhum javac/java válido encontrado no caminho informado"` (`WARNING`).
   - Linha de edição + botões:
     - `TextEdit::singleline(&mut self.jdk_custom_path).hint_text("Detecção automática (JAVA_HOME / Windows Java / PATH)")`
     - Botão `"Selecionar pasta…"` (abre `rfd::FileDialog::new().pick_folder()`, valida `bin/javac.exe` e `bin/java.exe`).
     - Botão `"Automático"` (limpa o caminho customizado e restaura a autodetecção).
3. **Política de artefatos ocultos**:
   - Nota informativa em `SECONDARY` (`11 px`): `"Artefatos .class e o diretório .black-hole permanecem ocultos no Explorador e na busca rápida."`

---

## 5. Fechamento da IDE e Ciclo de Vida dos Processos

- Quando o usuário solicita fechar a janela da IDE (`ViewportCommand::Close`):
  - Se houver documentos com alterações não salvas (`is_dirty()`), exibir apenas o modal de alterações não salvas (`close_modal`).
  - Se não houver documentos sujos (ou após o usuário escolher **Salvar** / **Descartar** no `close_modal`), **encerrar automaticamente todas as instâncias Java em execução** (`shutdown_all()`) e limpar diretórios temporários de sessão antes de concluir o fechamento da janela, sem exibir um segundo diálogo bloqueante para processos ativos.
