# Registro incremental — primeira interface e edição local

- Registro: `entrega-prototipo-01-2026-11-14`, consolidação da primeira fatia local em 2026-11-14.
- Pedido: iniciar o desenvolvimento do Protótipo 01 com acabamento em neumorphism/glassmorphism.
- Contrato vigente desta fatia: [plano, áreas, issues e tarefas](00-plano-inicial.md), sob coordenação de Nexus (`/root`). Pertence a [epico-001](../05-epico-001.md), marco M1; o épico mantém critérios próprios mais amplos.
- Documentação: Paulo, perfil `paulo-main`, instância `/root/registro_entrega`; execução direta, sem delegação. Modo incremental, sem novo mapeamento integral ou análise `maia-domain` nesta etapa.
- Vínculos externos: o plano registra issues locais sem publicação externa. Nenhuma consulta, criação ou atualização de issue externa foi executada por este registro.

Estado atual: primeira fatia de interface e edição local validada nos cenários documentados. A falha inicial foi resolvida com LLD; a IDE abriu/renderizou e tem capturas reais em [1440 × 900](interface-prototipo-01.png) e [960 × 640](interface-prototipo-01-960x640.png), aprovadas por Da vinci. Ambiente, revisão técnica e delta final de inicialização aprovados; fmt, testes, Clippy e build passaram no escopo relatado. Jacquin validou os fluxos reais de edição local sem falhas de produto nos cenários executados. O épico Java permanece em desenvolvimento, sem aprovação de seus critérios completos.

## Snapshot e cobertura

Base Git consultada: HEAD `7757d1ff578028f64625f1b96554b8fa15b31a5b`, branch existente `feature/protótipo-01-IDEIA`. Não havia conteúdo staged na consulta. O snapshot inclui alterações locais e arquivos novos; HEAD sozinho não identifica a implementação.

Fontes lidas: `Cargo.toml`, `src/main.rs`, `src/app.rs`, `src/documents.rs`, referências a `src/theme.rs`, scripts `bootstrap-rust.ps1`/`cargo-local.ps1`, [direção visual](01-direcao-visual.md), [base nativa](02-base-nativa.md), [validação funcional](03-validacao-funcional.md), [revisão visual](05-revisao-visual.md) e o plano. A revisão é dirigida a uso, limites e registro de evidências; não certifica integralmente cada documento anterior.

Arquivos novos da implementação observados: `Cargo.toml`, `Cargo.lock`, `src/main.rs`, `src/app.rs`, `src/documents.rs`, `src/theme.rs`, `src/icons.rs` e os dois scripts. `.gitignore` contém o acréscimo de `/.tools/`. A documentação de implementação também é nova. Arquivos gerados em `.tools/` e `target/` não integram a entrega versionada.

Alterações documentais anteriores no índice de conhecimento, nas investigações e em `06-decisoes-e-pendencias.md`, além dos arquivos `.obsidian`, foram preservadas. A autoria desses deltas preexistentes não é atribuída aos agentes desta entrega. O índice foi ampliado sem substituir seu histórico; o README anterior continha apenas o título.

Identificadores SHA-256 do snapshot inicial documentado, preservados como histórico:

| Fonte | SHA-256 |
| --- | --- |
| `Cargo.toml` | `3ecf2c79d9ed71159f04b9d3161e7c37b7faf2e3d00c5ae075428a4ede2a17ec` |
| `Cargo.lock` | `4b803ebdc88e618c8c0cd6f746769b3ff203080b3bc054f39b54e040e4a41281` |
| `src/app.rs` | `876cb3f5dc128911de14ab24f28237a6a3b1e2f9a0d64bcc3e6b499fbb6c23d3` |
| `src/documents.rs` | `10e1ca7611a688907aad98dccd64da38e19b500c2e931d8dd2a7b5d1431fdec0` |
| `scripts/bootstrap-rust.ps1` | `255a65d768758b3469292778b61b645b4a04c70ddd945ec263a8960063c8036d` |
| `scripts/cargo-local.ps1` | `b042a562df1d53b8de5957a690120f910fa3edddab1751b17325d4e340140056` |

Na retomada, os hashes de `Cargo.toml`, `Cargo.lock`, `src/documents.rs` e do bootstrap permanecem iguais. `src/main.rs`, sem as impressões temporárias de diagnóstico, tinha SHA-256 `2e93e6264808e1ee7dd307993238d92cbef08f6c5890a1e9b423bb8f9f27e674` antes da utilidade de captura mínima. O delta final e seus checks estão identificados abaixo. O binário auxiliar `src/bin/native-smoke` foi removido, conforme Nexus e inventário atual. `cargo-local.ps1 run --locked` seleciona a IDE sem `--bin`.

| Fonte atual observada na retomada | SHA-256 | Cobertura |
| --- | --- | --- |
| `scripts/cargo-local.ps1` | `3a9f2705ed37279d8977a018d45448ae1273914fec930e36d1e90e3f0349780e` | Wrapper LLD; revisão final de Vorcaro informada por Nexus |
| `src/main.rs` final | `c6055030e22bbd10752e685272e596c65345db4435496c33f198bab699636d97` | Novo `--window-size`, com padrão/mínimo preservados; revisão final de Vorcaro aprovada |
| `src/app.rs` | `af0b06e2a5c93bea168388d920d36f2202a4c8947bba60dd68b1053e409ff4c3` | Remapeamento de comentários RV-01 presente e revalidado na captura final |
| `interface-prototipo-01.png` | `a46928c76b01863e62e2e6dcafffbcf37b4aa69360c36647a7287ac12cbc60cb` | Arquivo PNG atual, dimensões 1440 × 900 conferidas por Paulo; sua geração não foi executada por Paulo |
| `interface-prototipo-01-960x640.png` | `7a0a90aa2556429797c22f8175948410eb672e9fed81583fda2baf3078577256` | Captura nativa mínima, 960 × 640 conferidos por Paulo; revisão independente de Da vinci aprovada |
| Executável usado por Jacquin, antes do delta de captura mínima | `20ace57e01ca1cd7750fafe20d173f770ebfdae78989a9b79dd18426eaf72df0` | `target/debug/black-hole-ide.exe`, hash conferido pelo QA após os fluxos e registrado em `03-validacao-funcional.md`; difere do hash da fonte `src/app.rs` |
| Executável observado após o build/captura mínimos | `bf20b2b57769836b02c32ef6939daefe2c9ceffd0b76a569f9d2f9b007d0b354` | Hash lido por Paulo depois do delta final; não é uma nova execução dos fluxos de Jacquin |

O parecer visual inicial examinou a imagem `654a86a4f5b081b49eb10ca482bb8ca6594ce02300850b3cf5f19896599220bc`, com `src/app.rs` no hash inicial acima. A imagem atual tem outro hash e foi inspecionada em re-review independente por Da vinci, que encerrou RV-01 em [05-revisao-visual.md](05-revisao-visual.md). A verificação adicional aprovou a captura nativa de 960 × 640; a aprovação estática cobre os dois tamanhos, sem extensão automática a diálogos, foco ou outras escalas de DPI.

Esses hashes delimitam as fontes observadas, sem aprovação do conjunto. Mudanças posteriores exigem reconfirmar as evidências afetadas. README, este registro e o acréscimo no índice foram escritos depois dos checks de implementação; as verificações documentais são registradas separadamente.

## Histórico da inicialização e retomada

Na primeira tentativa, o build passou, mas o executável encerrou com `0xC0000005` antes da janela ou PNG. Esse foi o estado registrado na atualização inicial e na primeira matriz de Jacquin. Segundo o diagnóstico encaminhado por Nexus, o linker GNU produzia a falha antes de `main`; Avaritia passou a selecionar `rust-lld` no wrapper, com flags codificadas para preservar caminhos com espaços. A janela mínima e a IDE completa então abriram/renderizaram, com captura real produzida. A falha inicial está resolvida e não descreve o runtime atual.

A interrupção posterior por limite de uso dos agentes deixou a validação gráfica pendente. O usuário autorizou continuar, e Nexus retomou a validação funcional e o ajuste visual RV-01. Os resultados iniciais permanecem históricos; verificações da versão final serão acrescentadas após os retornos reais.

## Validação dos fluxos no desktop

Fontes: retorno final de `/root/qa_prototipo` encaminhado por Nexus e [registro final de Jacquin](03-validacao-funcional.md), consultado em 2026-11-14. Paulo não executou o desktop. A validação real usou fixtures de QA, sem destinos de salvamento em arquivos do usuário:

- Janela, controles acessíveis, abrir arquivo e adicionar pasta foram observados na IDE real. Árvore e paleta `Ctrl+P` navegaram nos arquivos.
- Texto com `ação`, `órbita` e `emoji😀` foi editado e salvo por `Ctrl+S`; disco e indicador dirty ficaram coerentes. `Ctrl+Shift+S` criou cópia sem alterar o hash do original.
- `Ctrl+W` com alterações ofereceu salvar/descartar/cancelar; cancelar preservou aba e buffer. `Alt+F4` com alterações e cancelar preservou IDE e buffer. A opção salvar gravou antes de fechar a aba.
- Fechar arquivo limpo, alterá-lo externamente e reabri-lo leu o conteúdo atual do disco. `Ctrl+B`/`Ctrl+J` preservaram a edição, e o tamanho da fonte mudou de 15 para 18 e de volta para 15 no editor renderizado.
- Conflito externo exibiu erro na GUI e preservou buffer, dirty e hash do arquivo externo. Salvar o buffer em `QABuffer.java` preservou o original.
- Jacquin encerrou a sessão limpa e confirmou nenhum processo da IDE ativo. Não foi usado fluxo gráfico de apagar arquivos persistentes.

Cobertura delimitada: a opção Descartar foi observada, sem ser acionada sobre dados persistentes; cancelar o seletor Save As durante o fechamento não foi executado. Truncamento da árvore foi testado no Core, sem indução na GUI, e DPI alternativos não foram testados. O teste de symlink continua ignorado por privilégio indisponível. Unicode/emoji foram preservados como UTF-8 no disco; o fallback de fonte exibiu glifo ausente para emoji, limitação visual sem perda de dados. Esses limites não devem ser convertidos em cenários aprovados.

Histórico da verificação mínima: a tentativa de arraste não reduziu a janela observada de 1441 × 930 e não demonstrou defeito do produto. Solaris produziu então captura nativa em 960 × 640 com novo argumento `--window-size`, mantendo padrão 1440 × 900 e mínimo 960 × 640. Da vinci inspecionou a imagem real e confirmou toolbar, árvore, editor, console e status legíveis, sem regiões sobrepostas. App, Core, wrapper e captura principal mantêm os hashes já testados/revisados.

Vorcaro aprovou o delta final de `main.rs` sem achados, conforme retorno de Nexus: parsing seguro com fallback, padrão e mínimo preservados, janela inativa apenas em `--screenshot` e argumentos `--open`/`--screenshot` do app preservados. Solaris executou fmt, Clippy e build finais com saída 0, segundo Nexus. O binário mudou por causa do entrypoint; os fluxos de edição foram executados no binário anterior, com `src/app.rs` e `src/documents.rs` idênticos aos atuais. Essa distinção conserva a evidência de comportamento e a revisão/captura próprias do startup, sem alegar repetição integral do QA.

Comando reproduzível para gerar outra captura, na raiz, sem substituir as imagens revisadas:

```powershell
.\scripts\cargo-local.ps1 run --locked '--' --window-size 960x640 --screenshot target/captura-960x640.png
```

O comando acima foi conferido na fonte; não foi executado por Paulo.

## Decisões e trabalho realizado

Segundo o contrato de Nexus, o usuário confirmou egui/eframe, as áreas Interface/Editor e Core/Integração Java e o início pela interface com edição local. Confirmou também salvar/descartar/cancelar no fechamento com modificações. Essas decisões sucedem as pendências históricas dos documentos anteriores; não representam aceite do épico completo.

| Item / área | Responsável e instância reais, informados por Nexus | Alteração atribuída e fonte |
| --- | --- | --- |
| PREP-VISUAL-01 | Da vinci, `da-vinci-design`, `/root/direcao_visual` | Proposta de tokens/composição e conceito; [direção visual](01-direcao-visual.md). A proposta inicial não é revisão da janela real |
| PREP-ARQ-01 | Vorcaro, `/root/base_nativa` | [Base nativa](02-base-nativa.md), revisão técnica independente do Core e da interface, conforme retornos recebidos por Nexus |
| PREP-ENV-01 | Avaritia, `/root/toolchain_portatil` | Scripts locais, componentes Rust GNU fixados por SHA-256 e ignore de `.tools/`; sem instalação ou configuração global |
| `tarefa-core-001-01` / Core/Integração Java / `issue-core-001` | Lunaris, `/root/documentos_locais` | `src/documents.rs`: UTF-8, dirty, salvamento, conflito externo e árvore limitada; não integra Java |
| `tarefa-interface-001-01` / Interface/Editor / `issue-interface-001` | Solaris, `/root/interface_nativa` | Manifesto/lock e módulos gráficos: janela, exemplos identificados, abas, editor, árvore, diálogos, paleta, atalhos e estados indisponíveis |
| Validação de `issue-interface-001` e `issue-core-001` | Jacquin, `jacquin-main`, `/root/qa_prototipo` | [Matriz, testes do Core e fluxos reais](03-validacao-funcional.md); cenários de edição local sem falhas de produto, com limites explícitos |
| Revisão da interface renderizada | Da vinci, `da-vinci-visual-review`, `/root/direcao_visual` | [Parecer final sobre as capturas reais](05-revisao-visual.md): composição/contraste em 1440 × 900 e composição mínima 960 × 640 aprovados; RV-01 encerrado |
| Registro desta entrega | Paulo, `paulo-main`, `/root/registro_entrega` | README, acréscimo no índice de conhecimento e este registro; autoverificação documental |

Perfis executores não explicitados nos retornos permanecem sem confirmação neste registro; os nomes de papel e instâncias acima são os informados por Nexus ou pelos documentos identificados. A aprovação visual cobre os dois tamanhos capturados; não substitui a validação funcional separada nem testes de DPI alternativos.

O manifesto fixa egui/eframe `0.37.0`, renderer Glow e diálogos locais `rfd`. A janela é configurada para 1440 × 900, mínimo 960 × 640. Os exemplos `Main.java`, `pom.xml` e `Greeter.java` são buffers demonstrativos; o código também abre arquivos e pastas locais. O editor tem realce sintático local, sem diagnósticos Java.

O Core aceita UTF-8 sem NUL até 2 MiB, mantém uma versão de referência após leitura/salvamento bem-sucedido e recusa alteração externa ao salvar. Salvar como recusa destino existente, salvo o próprio documento com referência válida. Preparação de escrita usa temporário irmão; falhas não atualizam a referência. A árvore limita profundidade a 8, nós a 1000 e entradas examinadas a 4000; ignora artefatos e links/pontos de junção. Esses limites são iniciais, conforme contrato.

O bootstrap fixa Rust/Cargo `1.100.0` para `x86_64-pc-windows-gnu`, com rustfmt, Clippy e ferramentas LLVM, em `.tools/`. O wrapper seleciona LLD e altera o ambiente somente durante o comando. O driver nativo LLVM é disponibilizado como `dlltool.exe` para o build GNU. Vorcaro aprovou a revisão final do bootstrap e do wrapper nos hashes atuais: flags codificadas preservadas e ambiente/diretório restaurados; casos de sucesso com saída 0 e de falha com saída 101, conforme retorno identificável de Nexus.

RV-01: Da vinci mediu comentários `#7E705A` sobre `#101720` em 3,73:1. Solaris remapeou essa cor do highlighter para `MUTED #7D90A3`, conforme fonte lida no editor. fmt, Clippy e build passaram com saída 0 após o ajuste, segundo Nexus. Da vinci inspecionou a nova captura e mediu independentemente 579 pixels `#7D90A3`, nenhum `#7E705A`, e contraste de 5,483:1. RV-01 foi corrigido e revalidado, com aprovação visual sem achados bloqueantes em 1440 × 900.

Não há workspace persistente, JDT LS, importação Maven, build Java, lançamento de JVM, diagnósticos ou consoles por instância. Run permanece desabilitado. A preferência de salvar antes de executar é apenas estado de sessão e não habilita execução.

## Critérios e evidências recebidas

Fontes dos resultados de execução abaixo: contrato/mensagens de Nexus nesta sessão em 2026-11-14, com instâncias identificadas, e registro funcional de Jacquin. Paulo conferiu os arquivos, mas não reexecutou os comandos da aplicação. Códigos de saída não fornecidos permanecem sem registro; os resultados representam as execuções dessas instâncias, sem nova execução documental própria.

| Nível / critério | Item e tarefa | Evidência disponível | Resultado e limite |
| --- | --- | --- | --- |
| Tarefa / contrato do ambiente | PREP-ENV-01 | Avaritia: componentes oficiais fixados por SHA-256; LLD permitiu abrir/renderizar a janela mínima e a IDE. Vorcaro aprovou bootstrap `255a65d7…` e wrapper `3a9f2705…`, flags e restauração de ambiente/diretório; sucesso 0 e falha 101, segundo Nexus | Preparação e revisão final aprovadas nos hashes atuais. A abertura da janela não substitui os fluxos de edição |
| Issue / CA-CORE-01 | `issue-core-001` / `tarefa-core-001-01` | Lunaris: 10 testes aprovados, 1 ignorado; Vorcaro repetiu 10/1 e informou revisão sem achados. Jacquin executou `& ./target/review-documents.exe --test-threads=1`, saída 0, 10/1; [fonte e hash do binário](03-validacao-funcional.md). GUI validou Unicode/emoji, salvar e dirty com conferência do disco | Regras unitárias e fluxo integrado de edição/salvamento aprovados nos cenários executados; `src/documents.rs` intocado |
| Issue / CA-CORE-02 | Mesmos item/tarefa | Testes de conflito, destino ocupado, UTF-8/NUL, tamanho, readonly e falhas; revisão independente. Jacquin validou conflito externo na GUI, erro, buffer/dirty preservados, Save As e cancelamento de fechamento | Aprovado na cobertura unitária e interativa relatada; não estende a cenários não executados |
| Issue / CA-CORE-03 | Mesmos item/tarefa | Testes dos limites e consumo da árvore real pela UI. Symlink ignorado por privilégio indisponível, erro 1314 | Limites do Core e consumo real comprovados; truncamento não induzido na GUI e teste ignorado permanecem limites, sem aprovação desses cenários |
| Issue / CA-UI-01 | `issue-interface-001` / `tarefa-interface-001-01` | IDE abriu/renderizou com LLD; [Da vinci aprovou capturas reais](05-revisao-visual.md) em 1440 × 900 e 960 × 640, RV-01 encerrado; Jacquin operou a janela real | Aprovado nos tamanhos/cenários observados; DPI alternativos fora da cobertura |
| Issue / CA-UI-02 e CA-UI-03 | Mesmo item/tarefa | Revisão técnica das correções de Save As e releitura do disco; Jacquin validou árvore/paleta/abas, abrir arquivo/pasta, editar/salvar/Save As, fechar/cancelar/salvar, reabrir disco e conflito externo | Aprovado nos cenários interativos relatados; sessão concluída sem falhas de produto |
| Issue / CA-UI-04 | Mesmo item/tarefa | Fmt, `test --locked` (10 aprovados/1 ignorado), Clippy/build com saída 0 no escopo relatado; fmt/Clippy/build finais e revisão do delta `main.rs` aprovados. Jacquin validou Ctrl+P/B/J/W/S/Shift+S e fonte 15→18→15 preservando edição | Aprovado nos fluxos e checks executados, com distinção de snapshots de QA e startup |
| Issue / CA-UI-05 | Mesmo item/tarefa | Da vinci confirmou estados honestos; Jacquin observou Run desabilitado, Java desconectado, exemplos identificados e console sem execução | Aprovado no estado inicial executado, sem alegar integração Java |
| Épico / CA-EP-01 a CA-EP-16 | `epico-001` | Fatia M1 fornece parte da base de edição; integração Java e workspace persistente ausentes | Nenhum critério completo do épico aprovado por este registro |

## Estado e passagem

- Trabalho: Core e interface locais implementados; ambiente/revisão técnica, startup final e composição/contraste aprovados; fluxos reais de edição local validados por Jacquin sem falhas de produto nos cenários executados. Documentação de uso atualizada.
- Tarefas: evidências de `tarefa-core-001-01`, `tarefa-interface-001-01` e PREP-ENV-01 consolidadas para o recorte local, incluindo mínimo e delta final. Cenários não executados continuam explicitados; o estado formal dos itens é mantido por Nexus no plano.
- Issues: a primeira fatia local de `issue-core-001` e `issue-interface-001` está validada na cobertura registrada; critérios/estado próprios são consolidados no [plano](00-plano-inicial.md), sem concluir o épico automaticamente.
- Épico: em desenvolvimento, sem aprovação de seus critérios agregados; nenhuma conclusão ou publicação externa.
- Limites vigentes: cenários não executados e glifo ausente do fallback estão explicitados acima. Integração Java, execução e persistência de workspace permanecem ausentes. Não há pendência de revisão de runtime, RV-01 ou captura mínima no snapshot final identificado.
- Continuidade independente: uso documentado, conferência de links e preservação do histórico podem prosseguir enquanto os responsáveis validam a aplicação. A edição documental não substitui esses resultados.
- Commits: proposta abaixo, sem staging, commit ou push executados.

## Agrupamento de commit proposto

Intenção única, seguindo as mensagens `feat` observadas no histórico: `feat(prototipo): implementa interface e edição local`. Cobertura: PREP-ENV-01, `tarefa-core-001-01`, `tarefa-interface-001-01`, critérios locais das duas issues e documentação desta fatia; não fecha o épico nem item externo.

Composição proposta: `Cargo.toml`/`Cargo.lock`, os cinco módulos em `src/`, os dois scripts, acréscimo `/.tools/` no `.gitignore`, README e documentos/artefatos de `implementacao/`. Incluir somente a seção nova desta entrega no índice e as notas datadas do épico/direção visual, preservando e excluindo da seleção os deltas documentais anteriores e `.obsidian`. Código, contrato de documentos, interface e evidências permanecem no mesmo grupo por dependência; não há certificação de commits intermediários separados. `.tools/` e `target/` são gerados e ficam fora.

Estado da recomendação: **pendente de reconferência da seleção exata do diff**, pois arquivos documentais misturam alterações desta entrega e trabalho anterior. As evidências acima validam a fatia nos snapshots descritos; não atribuem os deltas preexistentes nem aprovam uma seleção de trechos ainda não conferida. O usuário deve reconferir composição, dependências e evidências antes de preparar o commit. Essa pendência da recomendação não altera o aceite local registrado por Nexus.

## Documentação e verificações próprias

O [README](../../../README.md) documenta bootstrap, comandos, atalhos e limites conferidos nas fontes. O [índice de conhecimento](../../ai/knowledge/index.md) aponta a este registro e ao contrato. Notas datadas no topo do épico e da direção visual indicam a atualização vigente, preservando o texto histórico.

Autoverificação inicial por Paulo na raiz, em 2026-11-14: 46 links locais dos cinco documentos afetados conferidos, nenhum destino ausente. Remover somente o acréscimo desta sessão do índice reproduziu exatamente seu SHA-256 anterior, `dba63b2559e2f68a79af2b814641fb5f80ef1bcd4dc1db47e63375fce8e6cfa7`, confirmando a preservação integral do conteúdo preexistente. A checagem de diff não apontou erros de whitespace; avisos de conversão LF/CRLF do Git permanecem informativos. A retomada reconfirma as referências afetadas separadamente. Essas verificações documentais não validam a aplicação.

Na retomada e consolidação final, as referências dos cinco documentos foram reconferidas, sem destinos ausentes; a reconstrução do índice anterior manteve o mesmo SHA-256, e `git diff --check` dos arquivos versionados afetados saiu 0. PNGs conferidas como 1440 × 900 e 960 × 640 por leitura de metadados, sem geração ou avaliação visual executada por Paulo. O plano final de Nexus mantém o aceite integrado local e o épico em desenvolvimento. Nenhum comando Cargo foi executado por esta instância documental.
