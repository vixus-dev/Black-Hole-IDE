# Validação funcional — primeira fatia nativa

Data: 2026-11-14. Responsável: Jacquin, perfil `jacquin-main`, instância `/root/qa_prototipo`. Referência: `epico-001`, `issue-interface-001` / `tarefa-interface-001-01` e `issue-core-001` / `tarefa-core-001-01`. Critérios em [00-plano-inicial.md](00-plano-inicial.md).

Este registro cobre somente interface e edição local. Não aprova workspace persistente, JDT LS, compilação Maven, execução Java ou o épico completo. Correções pertencem aos implementadores; esta instância altera apenas evidências e dados sintéticos de QA.

## Ambiente e dados

- Windows, aplicação Rust/egui nativa; toolchain isolada em `.tools/`.
- Fixture exclusiva: `.tools/qa-prototipo01/case-bf25ac86526f41999d14aa7ee295f586/`, com `QALocal.java` e `pom.xml` sintéticos.
- `QALocal.java` inicial: UTF-8, CRLF, texto `Olá, órbita!`. SHA-256 inicial `DF7D6C981858D1799BF7F2A053F4EA8426832AB18908A2D56CCA118652A63EA3`.
- Nenhum arquivo documental ou código do usuário é usado como destino de salvamento nos testes gráficos.

## Matriz de cenários

| Cenário | Critério | Resultado esperado | Estado |
| --- | --- | --- | --- |
| Abrir janela e ler estados Java/Run/console | CA-UI-01/05 | Janela real, sem execução ou diagnóstico fictícios | Aprovado no runtime real |
| Navegar abas, árvore e paleta | CA-UI-02 | Seleção e conteúdo correspondentes, sem perda de buffer | Aprovado |
| Abrir arquivo local, editar Unicode e salvar | CA-UI-02/03; CA-CORE-01 | Indicador dirty coerente, arquivo salvo corresponde ao editor | Aprovado, UI e disco |
| Ctrl+Shift+S em arquivo existente | CA-UI-03; CA-CORE-02 | Salvar cópia não sobrescreve original | Aprovado, hashes distintos |
| Fechar aba modificada e cancelar | CA-UI-03 | Aba e edição preservadas | Aprovado |
| Fechar IDE modificada e cancelar | CA-UI-03 | IDE e edição preservadas | Aprovado via Alt+F4 |
| Fechar aba modificada e salvar | CA-UI-03 | Salva antes de fechar somente a aba alvo | Aprovado, disco conferido |
| Fechar arquivo limpo, alterar fixture externamente e reabrir | CA-UI-02/03 | Reabertura lê conteúdo atual do disco | Aprovado pela árvore real |
| Ctrl+B, Ctrl+J, Ctrl+P e configurações | CA-UI-04 | Painéis, busca e tamanho do código respondem sem perder edição | Aprovado; fonte 15 → 18 → 15 px |
| Falha de salvamento por conflito externo | CA-UI-03; CA-CORE-02 | Mensagem clara e buffer preservado | Aprovado, UI e disco |
| Árvore real e limites | CA-UI-02; CA-CORE-03 | Árvore consumida pela UI e cortes sinalizados | Árvore real aprovada; limites testados no Core, truncamento não induzido na UI |
| Janela no mínimo de 960 × 640 lógicos | Critério 3 da fatia / CA-UI-01 | Controles e editor continuam utilizáveis | Não verificado: uma tentativa de drag não alterou o tamanho; captura específica encaminhada a Solaris |

## Evidências executadas

Preparação inicial: leitura dos contratos, fonte afetada e skill Computer Use. Fixture criada com saída 0; inicialização do runtime `@oai/sky` concluída. Naquela etapa ainda não havia teste gráfico próprio. Os testes interativos posteriores estão registrados abaixo. Nenhum comando Cargo foi executado por esta instância.

Execução própria de Jacquin: `& ./target/review-documents.exe --test-threads=1`, na raiz do projeto, saída 0: dez testes aprovados, nenhum reprovado e um ignorado (symlink Windows). Usei o binário de testes previamente compilado, sem rebuild concorrente. Cobertura executada: dirty/baseline, Unicode/CRLF, salvar e Save As, destino ocupado/criado durante publicação, readonly, erro de encoding/NUL/tamanho, conflito externo e limites de árvore.

- SHA-256 do binário executado: `9E740FE324DB849A5B81BDA8C7989A0CA1AC2C766B00177547C13AC6549CF5EC`.
- SHA-256 de `src/documents.rs` observado nesta revisão: `10E1CA7611A688907AAD98DCCD64DA38E19B500C2E931D8DD2A7B5D1431FDEC0`.
- A execução do binário comprova seus testes; compilação da versão final e consumo na UI permanecem checks separados. Não foram executados os testes ignorados com privilégios extras.

## Histórico do bloqueio inicial de runtime

Nexus informou build concluído com saída 0, seguido de abortamento `0xC0000005` antes da janela/PNG. Esse resultado de runtime foi recebido, não reproduzido por Jacquin: por orientação de Nexus, não iniciei o executável nem controlei a GUI durante o diagnóstico. Naquela etapa CA-UI-01–05 e integração gráfica de CA-CORE-01–03 estavam bloqueados. O ambiente foi corrigido antes dos testes gráficos abaixo; esse impedimento não permanece ativo.

## Retomada após correção do runtime

O bloqueio anterior foi corrigido pelo ambiente com LLD, segundo Nexus. Snapshot recebido da fonte `src/app.rs` com ajuste de contraste: SHA-256 `AF0B06E2A5C93BEA168388D920D36F2202A4C8947BBA60DD68B1053E409FF4C3`; PNG real `interface-prototipo-01.png` com SHA-256 `A46928C76B01863E62E2E6DCAFFFBCF37B4AA69360C36647A7287AC12CBC60CB`. A distinção entre hash de fonte e de executável foi conferida após os testes e está no snapshot final abaixo.

Execução gráfica própria: `sky.launch_app` concluiu com sucesso. `sky.list_windows` retornou uma única IDE, título `Black Hole — Protótipo 01`, identificador 67998. Capturei a janela e sua árvore acessível. Confirmei:

- Editor Java, duas abas de exemplo, explorador, consoles e realce legíveis na janela efetivamente renderizada.
- `Executar` desabilitado, `Java não conectado`, arquivos marcados `EXEMPLO · EM MEMÓRIA`, console sem execução e texto sobre integração pendente. CA-UI-05 aprovado no estado inicial observado.
- Botão `Abrir arquivo · Ctrl+O` abriu o diálogo nativo `Abrir arquivo na Black Hole`, identificador 199144. `sky.set_value` no campo `Nome` inseriu o caminho da fixture e o valor foi confirmado pela árvore acessível.

O controle de foco sofreu interferência de entrada do usuário: `press_key` e depois `activate_window` retornaram `user input was detected in this window; call get_window_state before continuing`. Após cada falha, reobservei; não repeti ações às cegas. O diálogo apareceu parcialmente fora da tela; `click` no campo `Nome` retornou `coordinate input geometry is unavailable`, contornado com SetValue. Ainda não confirmei abertura do documento: o foco observado permaneceu na caixa de pesquisa do diálogo. Inputs pausados e Nexus informado para evitar conflito com o usuário no desktop.

Estado dessa primeira retomada: janela/runtime e estado inicial observados; edição/salvamento/atalhos aguardavam desktop estável. Em seguida, o usuário confirmou que aguardaria sem usar teclado/mouse, liberando os testes seguintes.

## Execução gráfica concluída

Ferramenta: skill Computer Use, APIs `@oai/sky` por `node_repl`; nenhum terminal ou código de UI Automation foi operado pela interface. Não houve automação de outro aplicativo. Usei observação de foco e capturas atuais antes de agir; os diálogos nativos foram selecionados pelas janelas retornadas pelo helper. Quando uma captura incluiu um overlay de 16 × 16, usei a captura principal do diálogo para coordenadas. As rejeições de entrada foram respeitadas e o trabalho foi retomado após autorização explícita de disponibilidade do desktop.

1. Abri `QALocal.java` pelo diálogo nativo. O editor exibiu o conteúdo real. Digitei `// QA ação, órbita e emoji 😀`, observei o ponto de modificação e usei Ctrl+S. A indicação sumiu; leitura independente do arquivo confirmou os caracteres, com SHA-256 `860E57030A782CB4FCA3B5564D2244EF70E792BED1F27371AE368207F8565C0C`.
2. Acrescentei `— cópia exclusiva` ao buffer e acionei Ctrl+Shift+S. O diálogo `Salvar arquivo como` apareceu; gravei `QACopy.java`. A cópia continha o marcador, e o original não; o hash do original permaneceu `860E5703…`. Hash da primeira cópia: `8F401149097E01350B334CB1D3E2D5B935A682AD4E79BC85B2C407CE8B73AB44`.
3. Modifiquei a cópia, acionei Ctrl+W e observei Salvar/Descartar/Cancelar. Cancelar preservou aba, texto e dirty. Alt+F4 com a edição ainda não salva também exibiu confirmação; Cancelar preservou a IDE. Novo Ctrl+W → Salvar gravou o marcador `fechar com proteção` e fechou somente a aba. Hash conferido no disco: `C0A74B77DAEEC2494B0C7A6E57F9D2AB438882A4C672FD9CD4C6B827761FF695`.
4. Com a cópia fechada e limpa, acrescentei externamente à fixture `// alteração externa após fechar`. Adicionei sua pasta pelo diálogo nativo e abri a cópia na árvore. O editor exibiu a alteração externa, confirmando nova leitura do disco após fechar. Hash da versão externa: `399C49DB98426B1A28ABE121FEE1177C39E5CCD7E68E01445E8123B921A59406`.
5. Ctrl+B e Ctrl+J recolheram e reabriram os respectivos painéis; o conteúdo continuou intacto. Ctrl+P recebeu `QALocal`, filtrou resultados e navegou ao arquivo selecionado. Configurações alteraram a fonte de 15 para 18 px, com efeito visível no código; restaurei 15 px e fechei com Escape. A preferência de salvamento antes do Run foi observada desativada.
6. Para o conflito real de salvamento, mantive `| buffer local preservado` não salvo em `QALocal.java` e alterei o arquivo externamente na fixture. Ctrl+S exibiu erro explicando que o arquivo fora alterado e nada seria sobrescrito. O buffer e o ponto dirty permaneceram; o arquivo externo manteve SHA-256 `BBCE3E3143EA0E5907B5C37CE0E2C669567A59E9BD2817DBB6B52E0D08723E6C`. Salvei o buffer em `QABuffer.java`, preservando ambas as versões; hash da cópia do buffer `A44205745CBFAE0F6F0B2B03CB144101B0BDDC93C6F5D1C26A908D07DFB473FB`.
7. Maximizei a janela, com captura de 1920 × 1080, e a restaurei completamente visível, com captura de 1441 × 930. Uma tentativa de arrastar o canto inferior direito para reduzir a janela não teve efeito: os metadados permaneceram 1441 × 930. Não infiro defeito do produto nem aprovação de 960 × 640 por esse resultado. Nexus encaminhou uma captura específica ao implementador; não alterei DPI ou sistema.
8. Fechei as abas sintéticas já salvas. Reiniciei a sessão, confirmei o exemplo Java limpo, ausência da pasta de QA na sessão e ausência de dirty. Por solicitação de Nexus, encerrei essa instância para liberar o executável; `sky.list_windows` confirmou zero janelas da IDE. O desktop foi liberado antes da escrita desta conclusão.

## Snapshot e limites finais desta rodada

Hashes conferidos diretamente após os testes, antes de qualquer compilação adicional da captura mínima:

| Artefato | SHA-256 |
| --- | --- |
| `target/debug/black-hole-ide.exe` | `20ACE57E01CA1CD7750FAFE20D173F770EBFDAE78989A9B79DD18426EAF72DF0` |
| `src/app.rs` | `AF0B06E2A5C93BEA168388D920D36F2202A4C8947BBA60DD68B1053E409FF4C3` |
| `src/documents.rs` | `10E1CA7611A688907AAD98DCCD64DA38E19B500C2E931D8DD2A7B5D1431FDEC0` |

Não encontrei falha de produto nos fluxos executados. CA-UI-02–05 e a integração local dos documentos têm evidência gráfica e de disco nos cenários acima; CA-UI-01 possui abertura/renderização real, com a verificação mínima de 960 × 640 ainda separada. A aprovação se refere ao snapshot e aos cenários observados; não é aceite do épico completo.

Limites explícitos: não testei DPI alternativos; o teste de symlink do Core permanece ignorado; truncamento da árvore foi testado no Core e não induzido na GUI; a opção Descartar foi observada, sem descartar dados persistentes; não executei cancelamento do seletor Save As durante fechamento. A verificação Unicode confirmou texto e bytes: o emoji foi preservado, mas o fallback de fonte mostrou glifo ausente na captura. JDT LS, Maven/Run, JVMs e workspace persistente continuam fora desta fatia.
