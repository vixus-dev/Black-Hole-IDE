# Resultados das cinco investigações

**Rodada:** 2026-11-12, Windows local. **Base Git:** `5ee4621` mais alterações locais de planejamento anteriores e fixtures/documentos desta rodada. Não houve implementação da IDE, branch, staging, commit ou publicação. Testes executados nesta sessão pelo próprio agente; não houve revisão independente. O [roteiro](01-roteiro-das-investigacoes.md) continua como plano dos cenários, e cada investigação tem registro próprio.

> **Revisão documental posterior, 2026-11-12:** a [baseline fixada](03-baseline-java-fixada.md) conserva o par instalado JDT LS `1.63.0.202610161533` + Java Debug `0.53.2`, com servidor Java 25 e aplicação padrão Java 21 em caminhos distintos. O [lock de referência](java-toolchain.lock.json) ainda não é aplicado pelos scripts. A revisão estática identificou que o harness JDT LS também lança a aplicação com Java 25; a atribuição anterior a JDK 21 foi qualificada em INV-02. Esta revisão não repetiu testes; saídas e medições abaixo permanecem históricas, e o usuário fará o reteste.

| ID | Estado desta rodada | Resultado documentado |
| --- | --- | --- |
| INV-01 | Parcial | [Dois candidatos nativos comparados por documentação; LSP publicou diagnóstico UTF-16 correto de buffer não salvo. PoC Rust pendente.](INV-01-editor-e-diagnosticos.md) |
| INV-02 | Parcial | [JDT LS identificou classe principal e classpath Maven; build sem edição reaproveitou classe, edição salva executou versão nova. Build com erro gerou bytecode que lança `Error`, exigindo guarda explícita.](INV-02-build-e-lancamento.md) |
| INV-03 | Fixture validada; integração pendente | [Snapshots A/B mantiveram classe carregada tardiamente, stdin/saídas separados e Stop de A preservou B. Encoding do pipe exige política.](INV-03-versoes-e-consoles.md) |
| INV-04 | Decisão concluída; testes da IDE pendentes | [Usuário escolheu padrão desativado, alcance do projeto executado e menu salvar/última válida/cancelar. Matriz de implementação ainda não executada.](INV-04-salvamento-e-run.md) |
| INV-05 | Receita local comprovada | [Windows, JDK 21, JDK 25, Maven, JDT LS e Java Debug inventariados; ferramentas Java locais executadas. Rust ausente.](INV-05-ambiente.md) |

## Evidência reproduzível

As fontes e harnesses ficam em [`fixtures/`](fixtures/). Na raiz do repositório, os comandos executados foram:

```powershell
node 'docs/prototipo 01/investigacoes/fixtures/testar-build.cjs'
node 'docs/prototipo 01/investigacoes/fixtures/testar-versoes.cjs'
node 'docs/prototipo 01/investigacoes/fixtures/testar-encoding.cjs'
node 'docs/prototipo 01/investigacoes/fixtures/testar-jdtls.cjs'
```

Os quatro harnesses terminaram com **exit 0** na última execução. Cada documento registra retornos dos subprocessos, hashes, tempos ou saídas pertinentes. Os scripts escrevem somente sob `fixtures/target/`, ignorado pelo Git, e usam caches locais; os números não representam execução fria nem meta de desempenho. O teste JDT LS usa uma cópia do projeto e configurações graváveis. Nenhum teste executou a aplicação Black-Hole-IDE, que ainda não existe no repositório.

## Resumo portátil para a conversa de planejamento

- **Decisão explícita em 2026-11-12:** salvamento automático antes do Run desativado por padrão; quando ativado, salva arquivos modificados do projeto executado. Quando desativado e há modificações, oferecer salvar e executar, última compilação válida disponível ou cancelar. Fonte: resposta do usuário nesta conversa, [INV-04](INV-04-salvamento-e-run.md).
- **Ponte Java observada:** JDT LS 1.63.0 + Java Debug 0.53.2 resolveram `local.blackhole.Eco`, classpath com Commons Lang 3.18.0 e `buildWorkspace`. Repetição sem edição manteve hash/mtime; edição salva mudou o hash e executou `ECO=NOVO`. JDT LS retornou `WITH_ERROR` para erro salvo, mas deixou `.class` que lança `java.lang.Error`; o lançador deve rejeitar esse resultado. [INV-02](INV-02-build-e-lancamento.md).
- **Versões:** snapshots de classes separaram A/B mesmo com carga tardia; PIDs, hashes e saídas estão em [INV-03](INV-03-versoes-e-consoles.md). A técnica precisa ser integrada e estendida a dependências/processos filhos.
- **Editor:** egui e Slint seguem candidatos, sem escolha. Diagnóstico LSP Unicode correto foi observado; UI Rust não foi executada porque `rustc`/`cargo` não estão disponíveis. [INV-01](INV-01-editor-e-diagnosticos.md).
- **Ambiente:** JDK 21 Oracle e JDK 25 Temurin por caminho; Maven 3.9.16 offline; JDT LS precisa de configuração gravável neste executor. [INV-05](INV-05-ambiente.md).
- **Medições:** Maven `package` em cópia com cache existente, duas rodadas: primeira preparação 4.275/5.329 s; sem edição 3.578/4.353 s; após edição 4.089/4.215 s; com erro 3.359/3.339 s. Uma amostra por fase em cada rodada, sem `clean` ou download. Não há benchmark comparativo com Eclipse.
- **Próxima etapa:** PoC Rust de editor/supervisor, guarda de status de build, snapshot completo de classpath, integração DAP ou lançador próprio e testes da matriz de salvamento. As investigações não aprovam `epico-001` nem seus critérios CA-EP.
