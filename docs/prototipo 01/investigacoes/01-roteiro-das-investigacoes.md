# Roteiro de investigações

**Este roteiro registra as hipóteses e os passos propostos antes da execução.** A rodada de 2026-11-12 e o estado atual de cada investigação estão em [02-resultados](02-resultados.md), com um documento por INV. O roteiro, por si, não adota solução.

## Preparação e ordem propostas

Ordem: **INV-05 → INV-02 → INV-03**. INV-01 pode avançar independentemente do build após conhecer o ambiente. INV-04 começa por decisão de produto e precisa resolvê-la antes de executar cenários de Run dependentes; não é preciso suspender leituras ou experiências independentes.

Fixture proposta: dois projetos Maven independentes em pastas distintas, um com dependência externa e uma aplicação com leitura de linhas/execução longa. Uma variante do mesmo projeto terá versões A/B. As fixtures usadas na rodada estão em [`fixtures/`](fixtures/).

Registrar SO/hardware, versões, caminhos, revisões, dependências e estado dos caches. Definir amostra/repetições e o que significa execução fria no experimento. Separar download/importação, compilação, lançamento e resposta observável; não apagar caches indiscriminadamente. Não há limites numéricos aprovados nem promessa de igualdade com Eclipse.

## INV-01 — Editor nativo e integração de diagnósticos

- **Pergunta/hipótese proposta:** um componente nativo permite editar/salvar e mostrar diagnósticos corretos com esforço compatível com o protótipo?
- **Entradas:** Windows/ambiente identificado; critérios mínimos de edição; selecionar no máximo dois candidatos para comparação, sem adotar toolkit antecipadamente. Definir o experimento permitido.
- **Passos mínimos propostos:** comparar documentação oficial/licença/integração dos candidatos; se autorizado, demonstrar árvore e arquivo, edição/salvamento, indicação de modificação e diagnóstico JDT LS. Usar acentos e emoji antes do erro para verificar posições/ranges; editar durante preparação Java para observar responsividade. Completion ao ponto é apenas ensaio opcional.
- **Resultado esperado:** comparação curta, limitações e recomendação fundamentada, com escolha final distinguida da recomendação.
- **Evidências/limites:** versões, código/snapshot do experimento se criado, comandos, capturas/logs, cenário Unicode e observação de falhas; não extrapolar um arquivo para grandes projetos.
- **Conclusão da investigação:** há evidência suficiente para escolher/rejeitar um candidato ou uma lacuna reproduzível com próximo passo. Não conclui UI completa nem CA-EP-04 por si.

## INV-02 — Compilação incremental e ponte de lançamento

- **Pergunta/hipótese proposta:** qual ponte Eclipse/JDT LS permite preparar e iniciar uma versão correta, reaproveitando trabalho incremental sem `clean` a cada Run?
- **Entradas:** INV-05; projeto/dependência de referência; versão JDT LS e opções de ponte delimitadas. INV-04 precisa estar resolvida apenas para cenários com alterações não salvas; os demais usam arquivos explicitamente salvos.
- **Passos mínimos propostos:** observar primeira preparação/importação, novo Run sem edição e Run após pequena edição salva; comparar saída esperada e metadados/artefatos/dependências. Registrar tempos separados e logs da ponte. Introduzir erro de build e verificar que não lança versão antiga silenciosamente. Distinguir diagnósticos do buffer, compilação incremental e lifecycle Maven/plugins/geração de código.
- **Resultado esperado:** mecanismo explicado, versão/classpath/JDK executados identificáveis, evidência do que foi reaproveitado e limites conhecidos. Maven CLI, java-debug ou adaptador próprio não são escolhas prévias.
- **Evidências/limites:** comandos/retornos, timestamps ou hashes pertinentes, logs, estado de cache, amostra de tempos e saída correta. Rapidez isolada não prova incrementalidade nem correção.
- **Conclusão da investigação:** uma alternativa tem fluxo reproduzível e restrições explícitas, ou falha delimitada com próximo experimento. Não aprova performance ou todos os plugins Maven.

## INV-03 — Versões coexistentes, fila e consoles

- **Pergunta/hipótese proposta:** artefatos/classpath podem preservar A e B simultaneamente sem mistura, inclusive no carregamento tardio?
- **Entradas:** lançamento reproduzível da INV-02; estratégia de isolamento como candidata; definir para o experimento o ponto de liberação da fila, ainda não decisão final de produto.
- **Passos mínimos propostos:** iniciar A e fazê-la aguardar uma linha antes de carregar uma classe-alvo; preparar e iniciar B alterando essa classe; só então enviar entrada para A e disparar a carga tardia, por exemplo com `Class.forName`. Verificar A permanece A e B permanece B. Conferir timestamps de lançamentos seriais enquanto processos coexistem, stdin/saída separados e Stop de apenas uma instância.
- **Resultado esperado:** identidade dos artefatos e saídas demonstra isolamento, ou reprodução mostra onde ele falha. Processo criado/console conectado não equivale a readiness universal.
- **Evidências/limites:** IDs/PIDs, classpaths, hashes/localização de artefatos, ordem temporal, entradas e saídas por instância, processos remanescentes após Stop. Evitar que a classe-alvo seja carregada antecipadamente no teste; marcar o ensaio inconclusivo se isso não puder ser garantido.
- **Conclusão da investigação:** A/B e controle de instâncias têm evidência reproduzível ou defeito isolado; não generalizar para toda forma de classloader nem concluir CA-EP-12 sem integração final.

## INV-04 — Arquivos modificados e salvamento antes de Run

- **Pergunta:** qual comportamento de produto o usuário adota quando o salvamento automático antes do Run está desligado e há mudanças?
- **Entradas/decisão necessária:** escolher bloquear/pedir salvar **ou** oferecer salvar e executar / última compilação válida disponível / cancelar. Confirmar também valor padrão e alcance dos arquivos salvos. Nenhuma escolha decorre de silêncio.
- **Passos mínimos propostos:** primeiro registrar decisão com data/origem; depois preparar matriz ligado/desligado × sem/com alterações × salvamento bem-sucedido/com falha. Incluir existência/ausência de compilação válida e build com erro. Executar somente a alternativa escolhida; não oferecer versão inexistente nem lançar código antigo silenciosamente.
- **Resultado esperado:** tabela de comportamento aprovada e, se testes autorizados depois, correspondência entre arquivo/buffer/versão executada. Falha de salvamento mantém mudanças e comunica a falha.
- **Evidências/limites:** resposta explícita do usuário, cenários esperados/observados e reprodução. Uma decisão registrada não comprova implementação; testes de uma alternativa não escolhem a política pelo usuário.
- **Conclusão da investigação:** decisão e matriz estão claras; validação técnica subsequente pode continuar não iniciada. Se não houver decisão, permanece pendente e os testes dependentes não começam.

## INV-05 — Ambiente e reprodutibilidade

- **Pergunta/hipótese proposta:** qual combinação de ferramentas reproduz a preparação e execução Java no Windows alvo?
- **Entradas:** identificar máquina e caminhos disponíveis; consultar requisitos da versão JDT LS pretendida; delimitar instalações/downloads eventualmente necessários antes de executá-los.
- **Passos mínimos propostos:** registrar Rust/toolchain, JDT LS, Maven/Wrapper se usado, runtime do servidor e JDKs de projeto. Verificar Java 21 padrão e alternativa instalada por caminho; exercitar caminho válido, inválido e com espaços. Separar recursos locais de downloads e documentar primeira preparação e repetição com cache existente.
- **Resultado esperado:** inventário e receita reproduzível, com runtime do servidor separado do projeto e erros de configuração compreensíveis.
- **Evidências/limites:** versões exatas, comandos/diretórios/exit codes, configuração sem segredos e requisitos consultados. Ferramenta não instalada é lacuna, não cenário aprovado; containers não validam a GUI Linux.
- **Conclusão da investigação:** receita repetível no ambiente observado ou bloqueio preciso com recurso necessário. Isso não certifica distribuição, outros sistemas ou todas as versões JDK.

## Fontes e registro

Pontos de partida oficiais: [JDT LS](https://github.com/eclipse-jdtls/eclipse.jdt.ls), [Java Debug](https://github.com/microsoft/java-debug) e [build no Eclipse](https://help.eclipse.org/latest/topic/org.eclipse.platform.doc.user/concepts/concepts-22.htm). Reconfirmar versão e conteúdo relevante na investigação; leitura de documentação não substitui execução.

Registrar resultados em [02-resultados](02-resultados.md), preservando IDs das investigações e critérios do [épico atual](../05-epico-001.md). Uma investigação pode concluir com uma alternativa descartada ou limite demonstrado; isso não aprova o épico.
