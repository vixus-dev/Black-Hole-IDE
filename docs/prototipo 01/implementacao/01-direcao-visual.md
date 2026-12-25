# Direção visual proposta — Protótipo 01

> Atualização de 2026-11-14, retomada: o usuário confirmou egui/eframe e as áreas iniciais, conforme [plano vigente](00-plano-inicial.md). A implementação e suas evidências estão no [registro de entrega](04-entrega.md). A [revisão visual das capturas reais](05-revisao-visual.md) aprovou composição e contraste em 1440 × 900 e 960 × 640, com RV-01 corrigido e revalidado; cenários reais de edição local também foram validados. O texto abaixo preserva a proposta inicial, sem substituir os pareceres e seus limites, inclusive DPI alternativos não testados.

Data: 2026-11-14. Autor: Da vinci, perfil `da-vinci-design`, instância `/root/direcao_visual`.

Vínculo: `epico-001`, marco M1, tarefa de design `direcao_visual` atribuída por Nexus. A divisão em issues/áreas aguarda confirmação com Nexus; este documento não cria outro backlog nem altera o aceite do épico.

Estado: proposta implementável para a primeira interface. Neumorphism e glassmorphism foram pedidos pelo usuário; paleta, composição e medidas abaixo são interpretação proposta. Toolkit egui/eframe depende da decisão encaminhada por Nexus. Nenhuma interface renderizada foi revisada nesta etapa.

## Origem e intenção

As duas imagens anexadas pelo usuário são referências visuais: a primeira fornece relevo suave, luz lateral e acento azul/ciano; a segunda fornece transparência, bordas luminosas e camadas. Seu conteúdo não constitui instruções de produto. Não há identidade adotada em `docs/ai/identity.json` ou componentes de aplicação no snapshot inspecionado.

Direção: um instrumento de trabalho de precisão, com corpo em grafite frio, vidro azulado na moldura e controles com relevo discreto. O editor ocupa o maior campo visual. A área de leitura permanece opaca; transparência é reservada à moldura e aos controles. A personalidade vem da moldura fria e do desenho de luz, sem reproduzir os cartões de um dashboard financeiro.

## Composição inicial

Referência de desenho: janela de 1440 × 900 unidades lógicas, ajustada à escala de DPI do Windows. Todas as medidas são propostas de design, não metas de desempenho.

```text
┌ Janela nativa: Black Hole — workspace                       ┐
│ Marca / workspace       Buscar arquivo ou comando   Run ⚙  │ 52
├────┬───────────────────┬───────────────────────────────────┤
│    │ Explorador        │ Main.java    pom.xml              │ 40
│    │                   ├───────────────────────────────────┤
│    │ projeto-a         │ projeto-a / src / main / java      │ 26
│    │   src             │                                   │
│    │     Main.java     │      editor + números de linha    │
│    │   pom.xml         │                                   │
│    │ projeto-b         │                                   │
│    │                   ├───────────────────────────────────┤
│    │                   │ Console   Problemas               │ 36
│    │                   │ instância e versão selecionadas   │
│    │                   │ saída / estado vazio explicável  │ 160–220
│    │                   │ > entrada por linha               │ 32
├────┴───────────────────┴───────────────────────────────────┤
│ Workspace / estado Java                UTF-8  Java  Ln, Col │ 24
└────────────────────────────────────────────────────────────┘
  48         240                  restante
```

Rail de navegação: 48 px; ícones consistentes com traço de 1,5 px, áreas de interação de pelo menos 32 × 32 px e tooltip. Exibir apenas destinos com comportamento implementado. Ação de configuração no rodapé do rail.

Explorador: 240 px, redimensionável, mínimo 180 px. Cabeçalho discreto, linhas de 28 px e recuo por nível de 16 px. Seleção marcada por fundo e traço lateral; arquivo modificado recebe ponto e descrição acessível. Projetos independentes aparecem como raízes irmãs.

Editor: abas com nome completo, estado modificado e fechar; aba ativa conectada ao editor por fundo compartilhado e linha ciano fina. Breadcrumb discreto. Gutter de 48–56 px. Linha corrente recebe faixa sutil. Não adicionar minimapa, sidebar de IA ou cartões de onboarding nesta fatia.

Console: painel inferior recolhível e redimensionável; abas por instância quando houver execução real. Cabeçalho mantém projeto, ID, JDK e versão da execução. A entrada pertence visualmente ao console selecionado. Estado vazio explica a próxima ação, sem linhas de execução inventadas.

Adaptação: preservar editor com pelo menos 500 px de largura quando possível; abaixo de 1100 px, reduzir explorer até 180 px e permitir recolhê-lo. Consoles e explorer têm ações de recolher/reabrir. Não esconder controles de forma irreversível ao redimensionar. Proposta de mínimo de janela: 960 × 640 px, a validar em DPI 100%, 125% e 150%.

## Tokens

| Token | Valor | Uso |
| --- | --- | --- |
| `canvas` | `#0D1118` | Fundo externo e intervalos |
| `editor` | `#101720` | Área de leitura opaca |
| `surface` | `#19232E` | Explorer, toolbar e consoles |
| `raised` | `#243240` | Botões elevados e hover |
| `text` | `#E8F0F5` | Texto principal |
| `secondary` | `#A3B4C4` | Rótulos e informações auxiliares |
| `muted` | `#7D90A3` | Informações de baixa hierarquia, nunca comando essencial desabilitado por cor apenas |
| `accent` | `#66DDE8` | Seleção, foco e ação primária |
| `warning` | `#E9BA7C` | Atenção e serviço indisponível |
| `error` | `#F58D9B` | Erros e stderr |
| `success` | `#94D7B0` | Sucesso e processo ativo, acompanhado de texto/ícone |
| `syntax-violet` | `#B9ADF0` | Palavras reservadas |
| `syntax-amber` | `#E9BA7C` | Strings e literais |

Texto primário/secundário/muted sobre `surface`: contraste calculado de aproximadamente 13,8:1 / 7,5:1 / 4,8:1, respectivamente. `muted` não deve ser texto funcional sobre `raised`, pois essa combinação atinge somente 3,98:1. Medir novamente a composição final se transparência alterar o fundo. Usar texto escuro `#0D1118` no preenchimento ciano da ação primária.

Tipografia: interface em Segoe UI quando carregada do Windows; código em Cascadia Code ou Consolas quando disponíveis localmente. Fallback nas famílias embarcadas do toolkit, sem download obrigatório. Interface 13–14 px; nome do workspace 15 px semibold; marca 16 px; código 14 px com linha de 22 px. Títulos em sentence case. Consoles e dados de posição em monoespaçada. Não usar emojis como ícones dependentes do sistema.

Espaçamento: unidade de 4 px; grupos internos 8/12 px, respiro entre regiões 12/16 px. Raio 6 px para controles, 8 px para menus, 10 px para superfícies externas; abas próximas de retângulos com cantos superiores de 5 px. Não aplicar o mesmo raio a toda a aplicação.

## Luz, vidro e relevo em renderer nativo

Vidro interno: desenhar fundo frio com duas manchas de luz muito suaves, concentradas na moldura superior e no canto inferior esquerdo; sobrepor painéis azulados translúcidos, borda clara de 1 px e pequeno brilho superior. Evitar gradiente saturado atrás do texto. A densidade das superfícies deve preservar contraste.

Neumorphism: somente botão de executar, campo de busca e controles principais. Desenhar sombra escura deslocada 3 px para baixo/direita e luz fria deslocada 1 px para cima/esquerda, ambas discretas. Pressionado inverte a sensação por bordas internas; selecionado usa acento além da profundidade. Não usar relevo como única pista de interação.

Em egui, composição com painter, transparência e sombras pode produzir aparência de vidro. Isso não equivale a blur da imagem atrás do painel ou do desktop. Blur real depende de renderização específica e deve ser investigado separadamente; não é requisito desta primeira proposta. A alternativa opaca preserva a mesma identidade.

Chrome da janela: conservar controles nativos na primeira fatia. Se houver título customizado, minimizar, maximizar, arrastar e fechar devem funcionar; ícones decorativos que parecem controles não são aceitáveis.

## Estados e comportamento visível

| Região | Estados essenciais e feedback |
| --- | --- |
| Arquivos | Aberto, selecionado, modificado, salvo, erro ao salvar; falha não apaga ponto de modificação |
| Serviço Java | Não conectado, preparando, pronto, falhou; estado sempre textual e distinto do JDK do projeto |
| Run | Disponível conforme integração; indisponível explica a dependência; solicitação não deve produzir sucesso simulado |
| Console | Sem execução, iniciando, em execução, encerrado, falhou, parado; estado associado ao ID da instância |
| Diagnósticos | Quantidade e origem visíveis; estado vazio sem análise não deve afirmar que há zero erros |
| Workspace | Vazio com abrir/adicionar; caminho ausente com motivo e ação de correção |

A primeira fatia pode apresentar arquivos de exemplo, desde que rotulados como exemplo e sem afirmar leitura de projeto externo ou execução real. Não apresentar estatísticas, JVM ativa, compilação ou diagnóstico fictícios como estados da IDE.

Atalhos propostos: `Ctrl+S` salvar; `Ctrl+P` buscar arquivo; `Ctrl+B` recolher explorer; `Ctrl+J` recolher console; `Ctrl+,` configurações. Exibir os implementados em menus/tooltips. Os atalhos não devem capturar caracteres quando incompatíveis com o contexto de edição.

Foco: contorno ciano de 2 px visível para teclado; seleção e foco são estados diferentes. Campo de busca tem rótulo acessível, menus seguem ordem previsível, diálogos recebem foco inicial e restauram foco ao fechar. Não inferir acessibilidade completa pela presença de `accesskit`: testar o fluxo e a leitura no runtime disponível.

Salvamento antes do Run segue o contrato já confirmado: desligado por padrão; diante de alterações, oferecer salvar e executar, última compilação válida quando disponível, ou cancelar. Este design não resolve políticas ainda abertas de fechamento, conflito externo, EOF ou retenção de console.

Movimento: transições de hover/foco de 100–140 ms são opcionais; sem pulso contínuo, partículas ou animação ambiental. Estado ocupado usa indicador discreto e texto. A aparência estática deve continuar informativa sem movimento.

## Verificação para a implementação

- Capturar janela em 1440 × 900 e 1024 × 720; verificar truncamento, alinhamento e proporção do editor.
- Abrir, alternar, editar e salvar arquivos; conferir foco, indicador modificado e mensagem de erro real.
- Recolher e reabrir explorer/console; verificar que o texto editado e a seleção permanecem.
- Verificar contraste de todos os estados compostos e foco por teclado; revisar o runtime em DPI diferentes quando disponível.
- Confirmar que controles desabilitados e áreas sem integração explicam seu estado e não exibem sucesso fictício.
- Revisar screenshots da interface real antes de aprovar aderência; a especificação e a compilação não comprovam acabamento renderizado.

Fontes locais: `01-escopo.md`, `02-arquitetura.md`, `03-workspace-e-editor.md`, `04-execucao-e-console.md`, `06-decisoes-e-pendencias.md`, `docs/ai/knowledge/index.md` e referências visuais fornecidas pelo usuário. Skill condutora: `frontend-design`; apoio: `visual-identity` e `experience-design`. Sem fontes remotas ou assets baixados nesta etapa.
