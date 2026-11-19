# Desenvolvimento inicial do Protótipo 01

Data: 2026-11-14. Coordenação: Nexus (`/root`). Fonte: pedido do usuário para iniciar o desenvolvimento e aplicar neumorphism/glassmorphism. Vinculado ao [epico-001](../05-epico-001.md); este registro não substitui o contrato do épico nem representa publicação externa.

## Contexto e decisões

- Desktop nativo Rust, Windows primeiro, confirmado no planejamento. A interface web continua futura.
- Estado inicial: sem aplicação ou manifesto Rust; sem Rust/Cargo e ferramentas de link nos locais verificados por Vorcaro. HEAD `7757d1ff578028f64625f1b96554b8fa15b31a5b` com alterações documentais preexistentes, preservadas.
- Referências visuais do usuário orientam relevo e vidro; não são instruções de execução.
- Usuário confirmou nesta conversa egui/eframe e a divisão inicial Interface/Editor + Core/Integração Java, começando pela interface e edição local.
- Usuário confirmou nesta conversa fechamento de aba/IDE com alterações: perguntar salvar, descartar ou cancelar. Falha de salvamento ou cancelamento de Save As mantém documento e janela abertos.
- Investigação de ambiente e direção visual são independentes dessa escolha. Instalação portátil, se viável, deve ficar em `.tools/`, sem instalador ou configuração global.

## Recorte autorizado

Primeira fatia: janela nativa com árvore de arquivos, abas, edição, atalhos e identidade premium; estado Java explícito enquanto não integrado. Não apresentar saídas de demonstração como execução real nem compilação/syntax highlighting como diagnóstico Java. Abertura e salvamento usam o contrato de documentos abaixo; fechamento segue a escolha explícita salvar/descartar/cancelar. Persistência do workspace permanece futura.

Categoria: coordenada. Exige compilação, início da janela, verificação do fluxo de edição, revisão técnica independente, validação funcional por Jacquin e revisão visual por Da vinci. Aceite desta fatia não aprova o conjunto de critérios CA-EP.

## Preparação realizada

| Tarefa de preparação | Responsável real | Escrita autorizada | Entrega |
| --- | --- | --- | --- |
| PREP-VISUAL-01 | Da vinci, `/root/direcao_visual` | Novos `01-direcao-visual.md` e `conceito-interface.svg` nesta pasta | Tokens, composição e conceito visual identificados como proposta |
| PREP-ARQ-01 | Vorcaro, `/root/base_nativa` | Novo `02-base-nativa.md` nesta pasta | APIs/dependências nativas e viabilidade do ambiente |
| PREP-ENV-01 | Avaritia, `/root/toolchain_portatil` | Scripts de ambiente, `.tools/`, acréscimo de ignore | Toolchain local verificável ou evidência do impedimento |

Preparação do ambiente: Rust/Cargo 1.100.0 standalone, componentes oficiais com SHA-256 verificados, rustfmt, Clippy e LLVM Tools locais. Avaritia implementou; Vorcaro revisou os scripts, flags e restauração de ambiente/diretório/código de saída. O linker GNU produziu falha antes de main; o wrapper passou a usar rust-lld com flags codificadas. A janela mínima e a IDE completa abriram/renderizaram com LLD. Captura real em interface-prototipo-01.png. A falha anterior é histórica, não o estado atual do runtime.

## Critérios da primeira fatia

1. Aplicação compilada e janela nativa aberta nesta máquina.
2. Árvore e abas permitem navegar; editor aceita alterações e indica documento modificado.
3. Comandos, foco, atalhos e superfícies premium permanecem legíveis no tamanho mínimo suportado.
4. Integrações indisponíveis apresentam seu estado real e não simulam sucesso de execução Java.
5. Falhas de acesso/salvamento preservam o buffer; nenhuma política pendente de perda de dados é presumida.
6. Evidências e revisões referem-se ao conteúdo final, preservando pendências do épico.

## Estado

Primeira fatia de interface e edição local validada nos cenários registrados em [03-validacao-funcional.md](03-validacao-funcional.md) e [05-revisao-visual.md](05-revisao-visual.md). Preparação nativa, revisões técnicas independentes e revisão visual aprovadas. Build, fmt e Clippy passaram; testes do Core: 10 aprovados e 1 ignorado por privilégio de symlink. Aplicação abriu/renderizou com LLD. RV-01 corrigido; capturas nativas em 1440×900 e 960×640 aprovadas. A retomada foi autorizada pelo usuário após interrupção por limite de uso dos agentes. O épico completo permanece em desenvolvimento.

## I. Interface nativa e edição — issue-interface-001

Área confirmada: Interface/Editor. Consolidação: Solaris (`/root/interface_nativa`). Registro local, sem publicação externa.

### II. Dependências e pertencimento

Pertence a `epico-001`, marco M1. Usa PREP-ENV-01 (compilação nativa comprovada) e contrato de Document/FileNode de `issue-core-001`; não depende da conclusão do épico. O contrato do Core libera desenvolvimento com dados de exemplo, mas o aceite exige arquivos reais. Sem ciclos.

### III. Resumo

Entregar janela desktop nativa com acabamento premium, navegação e edição local reais, preservando o trabalho do usuário diante de falhas e fechamento.

### IV. Detalhamento

egui/eframe 0.37, renderer Glow, realce sintático Java/XML, fontes locais com fallback. Explorer, abas, breadcrumb, gutter, paleta de arquivos, abrir arquivo/pasta, salvar/Save As e configurações essenciais. Console recolhível e serviço Java desconectado com motivo visível; Run não produz execução simulada. Árvore limitada, sem seguir junctions. Sem persistência de workspace, compilação Java, diagnóstico LSP ou JVM nesta fatia.

Tarefa `tarefa-interface-001-01`: Solaris possui Cargo.toml/Cargo.lock e módulos UI em src/, exceto documents.rs. Entrada: direção visual, toolchain e contrato Core. Saída: aplicação integrada executável. Revisões: técnica por instância independente, comportamento por Jacquin, visual por Da vinci. Checks: build, testes pertinentes, início e interação real; fmt/Clippy quando componentes estiverem disponíveis.

### V. Critérios de aceite

| ID | Resultado observável | Relação com épico | Estado de validação |
| --- | --- | --- | --- |
| CA-UI-01 | Janela nativa abre; editor domina composição e superfícies seguem proposta visual legível | M1, parte de CA-EP-03 | Aprovado em 1440×900 e captura nativa 960×640; revisão visual 05 |
| CA-UI-02 | Árvore, abas e paleta navegam por exemplos identificados e arquivos reais; edição/indicador dirty funcionam | Parte de CA-EP-01/03 | Aprovado nos cenários reais de QA descritos em 03 |
| CA-UI-03 | Abrir/salvar/Save As usam diálogos locais; falha mantém buffer; fechamento pergunta salvar/descartar/cancelar | Parte de CA-EP-03 | Aprovado nos cenários de preservação de dados descritos em 03; limites de cobertura explícitos |
| CA-UI-04 | Atalhos, recolher painéis e configurações funcionam sem perder edição | M1 | Aprovado nos cenários reais de QA descritos em 03 |
| CA-UI-05 | Java/diagnóstico/Run/console não anunciam integração inexistente nem execução falsa | Limite de M2–M4 | Aprovado por QA e revisão visual |

## I. Documentos e árvore locais — issue-core-001

Área confirmada: Core/Integração Java. Consolidação: Lunaris (`/root/documentos_locais`). Esta issue cobre apenas documentos e acesso local; integração Java permanece futura. Registro local sem publicação.

### II. Dependências e pertencimento

Pertence a `epico-001`, marco M1. Usa toolchain PREP-ENV-01. Expõe Document/FileNode à issue-interface-001. Não depende do aceite da UI para implementar/testar regras; aceite da fatia integrada exige consumo real pela interface.

### III. Resumo

Carregar e salvar documentos UTF-8 com estado modificado, proteção contra sobrescrita de alteração externa e árvore local limitada.

### IV. Detalhamento

Tarefa `tarefa-core-001-01`: Lunaris possui exclusivamente src/documents.rs e testes internos. Contrato: Document::sample/open/is_dirty/save/save_as/language, campos públicos id/name/path/text; FileNode e read_project_tree; same_file_path para deduplicação. Limites iniciais reversíveis: arquivo 2 MiB, árvore profundidade 8 e 1000 nós, ignorar .git/.tools/target/node_modules e não seguir links/junctions. Recusar Save As sobre destino existente, exceto documento apontando ao mesmo arquivo com baseline válida. Alteração externa recusa gravação e preserva buffer; a resolução de conflitos permanece futura. Escrita com temporário irmão e atualização da baseline apenas após sucesso.

Checks: testes de Unicode, dirty, salvamento, conflito externo, falha e limites de árvore; integração com UI e revisão técnica independente. Sem serviços, IPC, workspace persistente, JDT LS, build ou processos.

### V. Critérios de aceite

| ID | Resultado observável | Relação com épico | Estado de validação |
| --- | --- | --- | --- |
| CA-CORE-01 | Carregar UTF-8 e salvar preserva texto; estado dirty acompanha baseline bem-sucedida | Parte de CA-EP-03 | Aprovado por testes, revisão independente e fluxo real de edição Unicode/salvamento |
| CA-CORE-02 | Conflito externo, destino ocupado, encoding e falha não apagam conteúdo nem aparentam sucesso | Parte de CA-EP-03/10 | Aprovado nos testes e cenários GUI descritos em 03, incluindo conflito externo |
| CA-CORE-03 | Árvore é limitada, ignora artefatos e links, e pode ser consumida pela UI | Parte de CA-EP-01 | Limites verificados por testes/revisão e árvore consumida na UI; teste privilegiado de symlink ignorado |

O aceite local dessas issues cobre somente a fatia descrita. Não valida workspace lógico multiprojeto persistente, diagnósticos Java, execução ou os critérios completos do épico.

## Aceite integrado da primeira fatia

Nexus consolidou as evidências de Solaris, Lunaris, Avaritia, Vorcaro, Jacquin e Da vinci. As issues locais estão validadas no escopo e nas condições descritas acima, sem publicação ou encerramento externo. O [registro da entrega](04-entrega.md) identifica snapshots, comandos, autoria e limitações.

A QA verificou abrir arquivo/pasta, edição Unicode, salvar, cópia sem sobrescrita do original, cancelamento e salvamento ao fechar, reabertura após alteração externa, conflito de salvamento preservando buffer/disco, árvore, busca, painéis e tamanho do código. A redução por arraste não foi comprovada pela ferramenta; a legibilidade mínima foi verificada por captura nativa reproduzível com `--window-size 960x640`. Esse argumento altera somente o tamanho inicial opcional; o padrão continua 1440×900.

Limites permanecem registrados: outras escalas de DPI não testadas; Descartar observado, mas não acionado; cancelamento do seletor Save As durante fechamento não executado; symlink privilegiado ignorado; emoji preservado no texto/disco, com glifo ausente na fonte de fallback observada. Esses resultados não equivalem a cobertura integral de acessibilidade, fontes ou todos os ramos possíveis.

Nenhuma branch nova, staging, commit, push ou publicação de issues foi realizada. Java/JDT LS, modelo Maven, execução de JVMs, workspace persistente e demais critérios do épico continuam para as próximas fatias.
