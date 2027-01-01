# Especificação Funcional e Técnica — Versão 0.8 (Code Assistant, Eclipse JDT LS & Templates)

- **Projeto:** Black Hole IDE
- **Versão alvo:** série `0.8.x` (transição MINOR a partir da série `0.7.x`; base inicial `develop` @ `dcb6acd`, `v0.7.12`; `#47`–`#48` já entregues na camada core/infraestrutura em `v0.8.2` e `#49`–`#53` seguem em incremento PATCH sequencial: `0.8.3`, `0.8.4`, ...)
- **Estado:** Em andamento no `epico-004` (`2/7` issues `#47`–`#48` validadas; `#49`–`#53` planejadas)
- **Data:** 2026-12-29 (cabeçalho atualizado em 2027-01-01)

---

## 1. Objetivo da Versão 0.8

Dar inteligência de código ao editor nativo da Black Hole IDE por meio da integração com o **Eclipse JDT Language Server (JDT LS)** e de um motor nativo de **Templates de Código (Prefix e Postfix)** com **Edição Vinculada (*Linked Edit*)**, mantendo:

- A arquitetura modular e as fronteiras entre domínio/infraestrutura e interface (`egui`/`eframe`).
- A operação *local-first* e não bloqueante da HUD.
- A independência do executor `F5` atual (`javac` / `mvn` + snapshots `.class` isolados em `.black-hole/build/snapshots/`), sem poluir as pastas de projetos do usuário com `.project` ou `.classpath`.

---

## 2. Escopo Fechado da v0.8

### 2.1 Incluído na v0.8

1. **Gerenciador Automático de Dependências/Ferramentas (`src/tools/`)** com suporte inicial ao **Eclipse JDT LS**.
2. **Cliente LSP e ciclo de vida do Eclipse JDT LS (`src/lsp/`)** para workspaces multi-root (projetos Maven e Java simples).
3. **Diagnósticos em tempo real** no editor (sublinhados por severidade + tooltip) e na aba **Problemas**.
4. **Code Assistant no editor** (auto-ativação configurável com `.` como padrão, `Ctrl+Space`, popup com ícones por tipo, painel lateral de assinatura/Javadoc, filtros, ordenação, auto-import e inserção com placeholders).
5. **Modo de Edição Vinculada (*Linked Edit* / Tabstops)** no editor virtualizado, compartilhado entre argumentos de métodos e templates.
6. **Motor de Templates de Código — Prefix e Postfix (`src/templates/`)**, com catálogo inicial curado, sintaxe estilo Eclipse e sugestões contextuais de variáveis do escopo.
7. **Duas novas abas nas Configurações (`Ctrl+,`)**: **`Assistente`** e **`Templates`** (CRUD completo, editor com inserção assistida de variáveis e preview ao vivo).
8. **Atualização obrigatória do `README.md`** ao concluir a transição MINOR (`0.7.x` → `0.8.0`).

### 2.2 Explicitamente fora da v0.8 (etapas futuras)

- Exportação e importação de templates (`.bhtemplates` / XML do Eclipse).
- Hover de Javadoc fora do popup de completion, *Go to Definition*, *Find References*, *Rename* e *Quick Fixes*.
- Download automático de JDK/JRE 21 e de toolchains de outras linguagens (C, Python, Node.js), que reutilizarão o `src/tools/` criado na v0.8.
- Auto-inserção de proposta única, auto-inserção de prefixo comum, imports estáticos e gatilhos separados para Javadoc (`@#`).

---

## 3. Gerenciador Automático de Dependências/Ferramentas (`src/tools/`)

### 3.1 Propósito e extensibilidade

Criar um módulo de domínio genérico e extensível para provisionamento automático de ferramentas externas da IDE. Na v0.8, o primeiro provedor é o **Eclipse JDT LS**; em versões futuras, o mesmo fluxo atenderá compiladores e runtimes de outras linguagens (C, Python, Node.js, etc.).

### 3.2 Fluxo de detecção e instalação automática

1. **Ordem de busca do Eclipse JDT LS:**
   - Caminho manual configurado pelo usuário nas Configurações (aba `Assistente`).
   - Pasta gerenciada pela IDE (ex.: `%LOCALAPPDATA%\BlackHoleIDE\tools\jdtls` ou `.tools/jdtls`).
   - Instalações já existentes detectadas na máquina.
2. **Instalação automática em background:**
   - Caso nenhuma instalação válida seja encontrada ao iniciar a IDE/abrir workspace Java, o gerenciador inicia automaticamente o download e extração em background de uma versão fixa oficial do Eclipse JDT LS, validando integridade via **SHA-256**.
   - A interface permanece responsiva durante todo o processo.
3. **Feedback na HUD:**
   - Exibição de aviso/progresso não bloqueante na barra de status e painel de tarefas (ex.: *"Instalando dependências: Eclipse JDT LS (X%) — aguarde..."*).
   - Em caso de falha de rede ou erro de extração, informa o motivo e oferece ação de tentar novamente sem travar a edição ou a execução `F5`.

### 3.3 Política de JDK para o servidor JDT LS

- O servidor Eclipse JDT LS exige **JDK 21+** para executar o próprio processo Java, independentemente da versão Java alvo de cada projeto (`1.8`–`26`).
- A IDE reutiliza os JDKs 21+ detectados pelo `src/runtime/jdk.rs` (ou o JDK selecionado manualmente na aba `Assistente`).
- Se nenhum **JDK 21+** estiver disponível na máquina:
  - A IDE exibe um aviso claro na HUD e na aba `Assistente` informando o requisito.
  - O editor, os templates locais e a execução `F5` continuam funcionando normalmente sem degradação.

---

## 4. Cliente LSP e Integração com Eclipse JDT LS (`src/lsp/`)

### 4.1 Arquitetura e protocolo

- Módulo puro de domínio/infraestrutura em `src/lsp/` (sem dependência de `egui`/`eframe` ou `crate::app`), utilizando `serde` e `serde_json` para transporte **JSON-RPC 2.0** via `stdin`/`stdout` do processo filho.
- Processo vinculado a **Win32 Job Object** (padrão já adotado no runtime) para encerramento limpo ao fechar a IDE.

### 4.2 Modelo de workspace e isolamento

- **1 instância do JDT LS por workspace**, utilizando `workspaceFolders` multi-root para abranger todos os projetos montados no workspace ativo.
- **Diretório de dados isolado:** cache e metadados internos do Eclipse ficam exclusivamente em `%LOCALAPPDATA%\BlackHoleIDE\jdtls-data\<workspace-hash>`, sem criar `.project`, `.classpath` ou `.settings/` dentro das pastas dos projetos do usuário.
- **Projetos Maven:** reconhecidos nativamente pelo JDT LS via `pom.xml`.
- **Projetos Java simples:** alimentados via configurações LSP enviadas pela IDE (`java.project.sourcePaths`, `java.project.referencedLibraries` com `lib/*.jar` e `workspace_libs` lidos de `.black-hole/project.dat`, e `java.configuration.runtimes` mapeando os JDKs configurados).
- **Sincronização:** alterações em projetos (adição/remoção no workspace ou edição em *Propriedades do Projeto*) notificam o servidor LSP para atualizar classpath/sourcePaths.

### 4.3 Ciclo de vida de documentos e resiliência

- Conversão bidirecional exata entre offsets/linhas do `CodeEditorEngine` (UTF-8) e posições **LSP UTF-16** (`line`, `character`).
- Envio assíncrono de `textDocument/didOpen`, `textDocument/didChange`, `textDocument/didSave` e `textDocument/didClose`.
- Estado do servidor visível na barra de status (*Instalando*, *Inicializando*, *Indexando*, *Pronto*, *Indisponível*) com botão para reiniciar o servidor manualmente.
- Falhas ou reinícios do JDT LS não congelam a UI e não afetam buffers abertos no editor.

---

## 5. Diagnósticos em Tempo Real (Editor e Aba Problemas)

- **Editor virtualizado (`src/app/code_editor/`):**
  - Recebe `textDocument/publishDiagnostics` por URI de documento.
  - Renderiza sublinhado ondulado (*squiggle*) apenas nas linhas visíveis (`O(linhas visíveis)`), com cor diferenciada por severidade (erro, aviso, informação).
  - Exibe tooltip com a mensagem do diagnóstico ao passar o cursor sobre o trecho sublinhado.
- **Aba Problemas (`src/app/console/problems_ui.rs`):**
  - Apresenta diagnósticos em tempo real do JDT LS por projeto/arquivo, coexistindo com os diagnósticos de compilação emitidos pelo `F5` (`javac`).
  - Clique no item da lista salta diretamente para `(arquivo, linha, coluna)` no editor.

---

## 6. Code Assistant no Editor

### 6.1 Regras de ativação

- **Comportamento padrão:** ao digitar letras comuns no código, **nenhuma lista automática é exibida**. Ao digitar **`.`**, o assistente é ativado automaticamente.
- **Ativação manual:** atalho configurável (padrão **`Ctrl+Space`**) abre o assistente em qualquer ponto válido.
- **Auto-ativação configurável:**
  - Habilitar/desabilitar auto-ativação.
  - **Intervalo (delay em ms)** antes das recomendações aparecerem.
  - **Teclas de ativação (campo de texto):** qualquer caractere digitado presente nesse campo dispara o assistente (ex.: `.` por padrão, podendo o usuário adicionar letras, `_`, `:`, etc., no estilo Eclipse).

### 6.2 Popup flutuante e painel de detalhes

- Posicionado próximo ao cursor, respeitando os limites do viewport do editor.
- Lista virtualizada/rolável com navegação por setas, `PageUp`/`PageDown` e mouse:
  - Ícone vetorial por categoria (método, campo, variável local, parâmetro, classe, classe abstrata, interface, enum, pacote, template prefix, template postfix).
  - Rótulo principal, assinatura/parâmetros, tipo de retorno e origem (classe/pacote) ou descrição do template.
- **Painel lateral de documentação/assinatura:** exibe assinatura completa e Javadoc do item selecionado (carregado sob demanda via `completionItem/resolve`).

### 6.3 Filtragem, ordenação e inserção

- **Ordenação configurável:** por relevância ou alfabética.
- **Filtros configuráveis:**
  - Correspondência *camelCase* (ex.: `NPE` → `NullPointerException`).
  - Correspondência *subword*.
  - Ocultar referências `@Deprecated`.
  - Ocultar propostas não visíveis no contexto de invocação.
- **Inserção inteligente:**
  - **Tecla de confirmação configurável:** `Tab`, `Enter` ou `Tab ou Enter`.
  - **Modo Inserir vs. Sobrescrever:** configurável como padrão e alternável momentaneamente segurando `Ctrl` enquanto o popup está aberto.
  - **Auto-import automático:** ao aceitar um tipo de outro pacote, aplica os `additionalTextEdits` do JDT LS inserindo o `import` no topo do arquivo sem perder a posição de edição.
  - **Preenchimento de argumentos de método:** insere parênteses e placeholders navegáveis via `Tab` para cada parâmetro (com opção de inserir nomes dos parâmetros ou argumentos sugeridos pelo contexto).

---

## 7. Edição Vinculada (*Linked Edit* / Tabstops)

Motor integrado ao `CodeEditorEngine` (`src/app/code_editor/`), compartilhado entre argumentos de métodos e templates:

- **Visualização no editor:**
  - Caixas ao redor de cada campo editável; destaque diferenciado no campo ativo.
  - Marcador visual discreto para a posição final de saída (`${cursor}`).
- **Espelhamento em tempo real:**
  - Campos com o mesmo identificador (ex.: `${index}` no cabeçalho e condição do `for`) permanecem sincronizados enquanto o usuário digita.
- **Navegação e Undo/Redo:**
  - `Tab` avança para o próximo campo; `Shift+Tab` volta ao anterior.
  - Ao sair do último campo (ou pressionar `Enter`/`Esc`), encerra o modo vinculado e posiciona o cursor em `${cursor}`.
  - Toda a expansão e preenchimento ficam agrupados de forma consistente no histórico `Undo`/`Redo`.
- **Sugestões contextuais em placeholders:**
  - Em campos ligados a variáveis do escopo (ex.: `<variavel>` no `fori` ou `${iterable}` no `foreach`), o campo inicia preenchido com a **última variável compatível citada/declarada** no escopo e oferece um dropdown com as demais variáveis candidatas ordenadas por proximidade/recência para o usuário escolher.

---

## 8. Motor de Templates de Código (`src/templates/`)

### 8.1 Modos suportados: Prefix e Postfix

- **Templates Prefix:**
  - Aparecem no popup quando acionado por `Ctrl+Space` (ou durante digitação se o usuário incluir letras nos gatilhos de auto-ativação).
  - Podem expandir **diretamente ao pressionar `Tab`** logo após digitar o atalho (comportamento configurável).
- **Templates Postfix:**
  - Aparecem automaticamente no popup ao digitar **`.`** após uma expressão (ex.: `total.fori`, `lista.for`, `valor.sout`, `obj.ifn`, `texto.return`).
  - Filtrados conforme a compatibilidade da expressão alvo (ex.: array/`Iterable` para `.for`, numérico para `.fori`, qualquer expressão para `.sout`/`.var`).
  - Ao confirmar, **reescrevem a expressão anterior ao ponto para dentro do bloco**, substituindo `${expr}` e preservando a indentação da linha.

### 8.2 Sintaxe de variáveis (estilo Eclipse)

- `${cursor}`: posição final do cursor após concluir os campos navegáveis.
- `${expr}`: expressão capturada antes do ponto (exclusivo de templates *Postfix*).
- `${<nome>}`: campo livre espelhado por `<nome>` (ex.: `${index}` usado múltiplas vezes no `for`).
- `${<nome>:localVar}` / `${<nome>:var(Tipo)}`: campo preenchido com a última variável compatível citada/declarada, com dropdown de opções do escopo (ex.: `${limit:var(int,long)}`, `${iterable:var(Iterable,array)}`).
- `${element_type}` / `${iterable_element}`: inferência de tipo e nome de elemento para iterações (`foreach`).
- Preservação automática da indentação base da linha onde o template foi expandido.

### 8.3 Catálogo inicial curado (embutido e editável)

A IDE já acompanha um conjunto padrão pronto para uso (todos editáveis, desativáveis e restauráveis):

- **Prefix (exemplos principais):** `main` / `psvm`, `sysout` / `sout`, `syserr`, `soutv`, `fori` (crescente e inverso), `foreach` / `iter`, `formap`, `while`, `if`, `ifelse`, `ifn`, `inn`, `try`, `tryres`, `switch`, `psf`, `psfs`.
- **Postfix (exemplos principais):** `.for`, `.fori`, `.forr`, `.sout`, `.syserr`, `.if`, `.ifn`, `.inn`, `.var`, `.return`, `.try`, `.cast`, `.par`.

### 8.4 Persistência

- Configurações de override, estado ativo/inativo e templates criados pelo usuário persistidos em arquivo global de preferências da IDE (sem alterar pastas de projetos).

---

## 9. Configurações (`Ctrl+,`) — Novas Abas `Assistente` e `Templates`

### 9.1 Aba `Assistente`

Organizada em seções claras:

- **Eclipse JDT LS:**
  - Status atual do servidor e progresso de instalação/indexação.
  - Botão de *Instalar / Verificar* ou *Reiniciar servidor*.
  - Seleção de JDK 21+ para o processo do servidor.
  - Campo opcional de caminho manual da pasta do JDT LS.
- **Ativação:**
  - Checkbox *Ativar auto-ativação*.
  - Campo numérico *Intervalo de auto-ativação (ms)*.
  - Campo de texto *Teclas de ativação* (padrão `.`).
  - Seletor *Tecla de confirmação* (`Tab`, `Enter`, `Tab ou Enter`).
  - Checkbox *Expandir template prefix diretamente com Tab*.
- **Inserção:**
  - Rádio *Inserir* vs. *Sobrescrever* (com nota sobre alternância via `Ctrl`).
  - Checkbox *Adicionar import automaticamente em vez de nome qualificado*.
  - Checkbox *Preencher argumentos de método* + opção (*Nomes dos parâmetros* / *Melhores argumentos sugeridos*).
- **Ordenação e Filtros:**
  - Seletor *Ordenar propostas* (*Por relevância* / *Alfabética*).
  - Checkboxes: *Mostrar correspondências camelCase*, *Mostrar correspondências subword*, *Ocultar propostas não visíveis no contexto*, *Ocultar referências depreciadas (@Deprecated)*.

### 9.2 Aba `Templates`

- **Lista pesquisável:** busca por atalho/descrição, filtros (*Todos*, *Prefix*, *Postfix*, *Personalizados*) e checkbox rápido para ativar/desativar cada template.
- **Ações de gerenciamento (CRUD):** *Novo*, *Editar*, *Duplicar*, *Excluir* (para personalizados) e *Restaurar padrão* (individual ou catálogo completo).
- **Editor de template:**
  - Campos: *Atalho*, *Descrição*, *Modo (Prefix / Postfix)*, *Contexto/Filtro de tipo (quando Postfix)*.
  - Editor de corpo do template com botão **"Inserir variável..."** listando todas as variáveis suportadas (`${cursor}`, `${expr}`, `${index}`, `${var:localVar}`, `${iterable:var(Iterable)}`, etc.) com explicação inline.
  - **Preview ao vivo** da expansão resultante.

---

## 10. Diretrizes de Modularidade e Qualidade

- **Novos módulos de domínio/infra:** `src/tools/`, `src/lsp/` e `src/templates/` estruturados no padrão `<modulo>/mod.rs` + submódulos semânticos (`<= 600` linhas alvo, teto rígido `800` linhas), sem dependências de `eframe`/`egui` ou `crate::app`.
- **UI desacoplada:** componentes visuais do popup, linked edit e abas `Assistente`/`Templates` em `src/app/` sem I/O direto de disco, rede ou processo.
- **Monolitos legados:** nenhuma entrega pode aumentar a contagem de linhas dos arquivos congelados em `scripts/modularity-baseline.json`; novas responsabilidades devem ser extraídas para submódulos dedicados.
- **Checks obrigatórios por issue:** `cargo fmt --check`, `cargo clippy --locked --all-targets -- -D warnings`, `cargo test --locked` e `scripts/check-modularity.ps1`.
