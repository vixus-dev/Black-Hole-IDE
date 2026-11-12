# INV-03 — Versões coexistentes, fila e consoles

**Execução:** 2026-11-12. **Estado:** hipótese de isolamento por snapshot demonstrada em fixture; integração da IDE pendente. **Snapshot:** HEAD `5ee4621` mais [`fixtures/projeto-versoes`](fixtures/projeto-versoes/). Ambiente e ferramentas em [INV-05](INV-05-ambiente.md).

## Procedimento reproduzível

Na raiz, `node 'docs/prototipo 01/investigacoes/fixtures/testar-versoes.cjs'` (**exit 0**). O script copia a fixture, executa Maven offline com JDK 21, copia `target/classes` para `snapshot-A`, inicia A e aguarda `PRONTA`. Altera apenas `Alvo.VALOR` para `B`, recompila, copia `snapshot-B` e inicia B. Cada processo aguarda uma linha antes de executar `Class.forName("local.blackhole.Alvo")`; o código fonte mostra que a carga ocorre depois da primeira leitura. O harness envia linhas separadas, para A somente após B emitir sua versão, para A, encerra A e verifica B ainda ativa antes de terminar B.

| Verificação | Observado |
| --- | --- |
| Build A / B | Maven **exit 0** em ambos; recompilação registrada |
| Classe `Alvo.class` | SHA-256 A `42c38babfdfe630562557916d865ca41bdc4613cf19ccc2ddd7d58999d0c97fb`; B `72cc122b4ebfd578b12282209f9ea28a41740f00e42d4d3b8c9de41f4425b996` |
| Lançamentos | Rodada 1: A 14:32:14.720 UTC, PID 22352; B 14:32:19.048 UTC, PID 9640. Rodada 2: A 14:45:59.592 UTC, PID 18604; B 14:46:04.751 UTC, PID 3916. B iniciou enquanto A estava ativa nas duas rodadas |
| Console A | `ENTRADA=somente A`, `VERSAO=A`; stderr vazio |
| Console B | `ENTRADA=somente B`, `VERSAO=B`; stderr vazio |
| Stop | A terminou com `SIGTERM`; B permaneceu ativa e terminou com código 0 após sua segunda linha |

Cada JVM recebeu um diretório de classes próprio no `-cp`. O teste demonstra que esse snapshot preservou a classe carregada tardiamente neste cenário. A ordem de lançamento foi serial no harness, mas o ponto de liberação da fila ainda é decisão de produto; `PRONTA` é uma mensagem da fixture, não readiness universal.

O ensaio separado `node 'docs/prototipo 01/investigacoes/fixtures/testar-encoding.cjs'` (**exit 0**) mostrou que o Java 21 emitiu `CAFÉ` em Windows-1252 por padrão (`...c9`) no pipe; com `-Dstdout.encoding=UTF-8`, emitiu UTF-8 (`...c389`). O Core precisará definir charset ou detectar/decodificar a saída, pois tratá-la sempre como UTF-8 corrompe acentos neste ambiente.

**Limites:** uma classe, dois processos diretos e um JDK. Não testou árvore de subprocessos no Windows, classloaders customizados, dependências externas mutáveis, concorrência no Core Rust ou UI. CA-EP-07/11/12/13 permanecem não validados na IDE. A próxima PoC deve integrar snapshots e canais ao supervisor de processos e repetir o teste.
