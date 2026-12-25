# Revisão visual da primeira janela nativa

Data: 2026-11-14. Responsável: Da vinci, perfil `da-vinci-visual-review`, instância `/root/direcao_visual`.

Vínculo: `epico-001`, primeira fatia de Interface/Editor, revisão solicitada por Nexus. O toolkit egui/eframe e o recorte da fatia já foram confirmados pelo usuário.

## Parecer

A primeira fatia está **aprovada visualmente nas capturas de 1440 × 900 e 960 × 640 identificadas neste registro**: editor dominante, boa legibilidade geral, árvore e console proporcionais, seleção clara e identidade consistente com a proposta. O achado RV-01 foi corrigido por Solaris e revalidado por esta instância em nova captura real. Não há bloqueantes visuais identificados nesses cenários.

Esta revisão avalia a imagem da aplicação real, não o SVG conceitual. Não aprova a integração Java, o comportamento de edição/salvamento ou o épico completo.

## Evidência e snapshot

- Imagem inspecionada com `view_image`: [interface-prototipo-01.png](interface-prototipo-01.png), captura da área cliente da aplicação nativa em 1440 × 900. A ausência da barra nativa de título na imagem não é um defeito: a captura contém somente a área cliente, conforme informado por Nexus.
- SHA-256 da imagem atual aprovada: `A46928C76B01863E62E2E6DCAFFFBCF37B4AA69360C36647A7287AC12CBC60CB`.
- SHA-256 da primeira captura, anterior ao ajuste, preservado como histórico: `654A86A4F5B081B49EB10CA482BB8CA6594CE02300850B3CF5F19896599220BC`.
- HEAD observado: `7757d1ff578028f64625f1b96554b8fa15b31a5b` mais a implementação local ainda não commitada.
- SHA-256 de `src/app.rs` após o ajuste aprovado: `AF0B06E2A5C93BEA168388D920D36F2202A4C8947BBA60DD68B1053E409FF4C3`.
- SHA-256 de `src/app.rs` na primeira revisão, como histórico: `876CB3F5DC128911DE14AB24F28237A6A3B1E2F9A0D64BCC3E6B499FBB6C23D3`.
- SHA-256 de `src/theme.rs`: `01A2A3151B1348D0EC2A21F6EF48269AA582E33DD5334954C621B32C4822B7B1`.
- Referência: [direção visual](01-direcao-visual.md) e [conceito estático](conceito-interface.svg). A presente revisão sucede a nota histórica de revisão renderizada pendente no início da proposta.

O revisor não implementou a interface. Produziu a especificação visual e o conceito, e avaliou a implementação de Solaris por captura real. Nenhuma interação foi realizada nesta etapa, para preservar a sessão usada por Jacquin na validação funcional paralela.

## Avaliação por dimensão

| Dimensão | Resultado observado |
| --- | --- |
| Proporções | Rail estreito, explorer de aproximadamente 255 px e editor com cerca de 79% da largura cliente. Console ocupa pouco mais de 20% da altura; o editor mantém prioridade. |
| Hierarquia | Identidade e busca na toolbar; navegação à esquerda; abas, breadcrumb e código no centro. A separação entre editor, explorer e console é visível sem bordas excessivas. |
| Leitura | Código de 15 px e conteúdo principal legíveis. A numeração de linhas é distinta do texto. Comentários corrigidos para contraste de 5,483:1, conforme revalidação de RV-01. |
| Vidro e relevo | Toolbar fria com transição de luz, bordas contidas e relevo de busca/ações. O efeito de vidro é discreto e preserva leitura. Blur real não era requisito. |
| Seleção | Arquivo ativo marcado por fundo ciano e texto claro; aba ativa tem superfície própria. A seleção permanece identificável sem depender apenas da sombra. |
| Ícones | Marca orbital e ícones por traços coerentes. São reconhecíveis na captura; disponibilidade e tooltips pertencem ao QA funcional. |
| Truncamento | Não há texto cortado relevante ou sobreposição visível em 1440 × 900. Os nomes curtos da captura cabem nas abas e na árvore. |
| Estados honestos | `EXEMPLO · EM MEMÓRIA`, `EXEMPLO`, `Integração pendente` e `Java não conectado` distinguem os exemplos e a integração ausente. Run aparece desabilitado. Não há saída de JVM fictícia ou contagem falsa de diagnósticos. |

## RV-01 — contraste de comentários Java

**Prioridade original: P2. Estado atual: corrigido e revalidado.** O relato abaixo preserva a primeira constatação; a correção está registrada na subseção seguinte.

Cenário: arquivo de exemplo `Main.java` aberto, comentários nas linhas 5–8. O realce usa um marrom de baixa luminosidade, que se aproxima demais do fundo do editor. A cor dominante renderizada no trecho é `#7E705A` sobre `#101720`, com contraste calculado de **3,73:1**, abaixo de 4,5:1 para texto desse tamanho.

Evidência: leitura dos pixels da imagem com `System.Drawing.Bitmap`, região x=374–980, y=245–305; `#7E705A` apareceu 659 vezes como cor de texto dominante. A razão foi calculada pela luminância relativa sRGB. `src/app.rs` utiliza `egui_extras::syntax_highlighting::CodeTheme::dark(font_size)` no editor; a paleta geral de `src/theme.rs` não define o comentário desse tema.

Resultado esperado para Solaris: ajustar o highlighter para um tom de comentário com pelo menos 4,5:1 sobre o editor. O token proposto `MUTED #7D90A3` alcança aproximadamente 5,48:1 nesse fundo. Outra cor adequada preservando a direção também atende. Verificar o texto renderizado após a alteração; não basta alterar um token que o highlighter não consome.

Não houve correção de fonte pelo revisor. Na primeira revisão, a aprovação deste critério ficou condicionada à nova evidência após o ajuste.

### Revalidação de RV-01 — 2026-11-14

Solaris ajustou a cor das seções de comentário do highlighter para o token `MUTED`, preservando o restante da composição. A nova captura foi inspecionada novamente com `view_image`, sem interação no desktop e sem depender apenas do relato do implementador.

A leitura independente dos pixels com `System.Drawing.Bitmap` na mesma região x=374–980, y=245–305 encontrou **579 pixels `#7D90A3` e zero pixels `#7E705A`**. O cálculo independente de luminância relativa sRGB para `#7D90A3` sobre `#101720` resultou em **5,483:1**, acima do alvo de 4,5:1. O código-fonte lido confirma a remarcação de `Color32::from_rgb(126, 112, 90)` para `MUTED` nas seções produzidas pelo highlighter.

O comentário agora está legível e coerente com os demais textos auxiliares, sem competir com o código. Toolbar, árvore, editor, console e estados de integração preservam a composição revisada. **RV-01 encerrado nesta revisão visual.** Os hashes da captura e de `src/app.rs` foram conferidos por `Get-FileHash -Algorithm SHA256` e estão identificados no snapshot atual acima.

## Refinamentos opcionais

- A sensação de vidro é bem mais discreta que no conceito. Em iteração posterior, a luz de borda e a separação de profundidade da toolbar podem ser refinadas, preservando a opacidade do editor. Isso é preferência de acabamento e não um bloqueio desta fatia.
- O marcador `J` do arquivo fica muito próximo de `Main.java` na aba. Um pequeno espaço adicional pode melhorar a leitura de nomes em abas, sem alterar o layout global.
- A composição usa rótulos auxiliares menores e alguns em caixa alta. A leitura é aceitável na captura; futuras revisões podem reduzir esses rótulos quando não acrescentarem contexto.

## Limites e próxima verificação

Esta revisão cobre capturas estáticas de 1440 × 900 e 960 × 640. Não foram verificados por esta instância foco por teclado, hover, diálogos, estados de erro, nomes longos, fontes alternativas, tamanhos inferiores a 960 × 640 ou escalas de DPI diferentes. Jacquin valida os fluxos interativos separadamente. A interface não deve ser declarada integralmente acessível ou responsiva com base somente nessas imagens.

RV-01 foi revalidado na captura atual. Mudanças posteriores de UI ou paleta exigem avaliar quais evidências ficaram desatualizadas. Implementação de UI, contratos e correções continuam com Solaris sob coordenação de Nexus. Nesta tarefa de revisão, somente este registro foi escrito; não foram alterados código ou identidade adotada.

## Verificação adicional — janela de 960 × 640

Data: 2026-11-14. **Parecer: aprovada visualmente no tamanho mínimo observado.**

Evidência: [interface-prototipo-01-960x640.png](interface-prototipo-01-960x640.png), captura real da aplicação nativa entregue por Solaris e inspecionada independentemente com `view_image`. As dimensões físicas de **960 × 640 pixels** foram conferidas pela leitura do arquivo com `System.Drawing.Bitmap`; não se trata de redução da captura maior.

SHA-256 conferidos por `Get-FileHash -Algorithm SHA256`:

| Artefato | Hash |
| --- | --- |
| Captura 960 × 640 | `7A0A90AA2556429797C22F8175948410EB672E9FED81583FDA2BAF3078577256` |
| Captura 1440 × 900 preservada | `A46928C76B01863E62E2E6DCAFFFBCF37B4AA69360C36647A7287AC12CBC60CB` |
| `src/main.rs` com parâmetro de tamanho de janela | `C6055030E22BBD10752E685272E596C65345DB4435496C33F198BAB699636D97` |
| `src/app.rs` preservado | `AF0B06E2A5C93BEA168388D920D36F2202A4C8947BBA60DD68B1053E409FF4C3` |
| `src/theme.rs` preservado | `01A2A3151B1348D0EC2A21F6EF48269AA582E33DD5334954C621B32C4822B7B1` |

O HEAD permanece `7757d1ff578028f64625f1b96554b8fa15b31a5b`, mais as alterações locais. A comparação dos hashes confirma que a interface e o tema revisados não mudaram; o entrypoint foi alterado para permitir o tamanho de captura informado.

Observações concretas:

- A toolbar inteira cabe na largura, incluindo marca, busca, abrir/salvar, Run e configurações. A busca reduz sua largura preservando rótulo e atalho.
- A árvore mantém nomes e seleção legíveis. O cartão de orientação e sua ação de adicionar pasta cabem no painel, sem colisão com o rodapé.
- As abas, o breadcrumb e o editor permanecem alinhados. A fonte do código continua legível; a redução da altura limita quantas linhas aparecem de uma vez, como esperado para uma área de edição rolável. O recorte inferior do viewport não representa sobreposição do console sobre o texto.
- Console, tabs e estado de integração ocupam seu próprio painel e permanecem legíveis. A mensagem sobre a integração Java cabe na largura observada.
- A barra de status mantém estado Java, encoding, linguagem e posição visíveis. Não há controles cortados ou sobreposição entre regiões nessa captura.
- O contraste corrigido dos comentários permanece visualmente coerente com a captura maior, com o mesmo código-fonte e tema já revalidados em RV-01.

Nenhuma automação ou interação no desktop foi usada nesta revisão adicional. O funcionamento da rolagem e dos controles pertence à validação interativa separada de Jacquin. Escalas de DPI alternativas continuam **não testadas por esta revisão**; a aprovação se limita aos dois tamanhos capturados.
