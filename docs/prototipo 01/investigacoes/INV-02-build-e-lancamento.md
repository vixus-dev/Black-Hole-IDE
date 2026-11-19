# INV-02 — Compilação incremental e ponte de lançamento

**Execução:** 2026-11-12. **Estado:** mecanismo candidato parcialmente reproduzido; ponte completa até Run e serviço incremental persistente ainda não demonstrados. **Snapshot:** HEAD `5ee4621` mais [`fixtures/projeto-eco`](fixtures/projeto-eco/). Ambiente em [INV-05](INV-05-ambiente.md).

## Maven offline e execução Java

Na raiz, `node 'docs/prototipo 01/investigacoes/fixtures/testar-build.cjs'` (**exit 0** para o harness; ele registra a falha esperada do último build). O script usa cópia isolada do projeto, JDK 21, Maven 3.9.16 invocado pelo Classworlds, cache `.m2` existente e dependência externa Commons Lang 3.18.0. Houve **duas rodadas**, cada uma com uma amostra por fase, medida por relógio de parede do Node; não houve download nem limpeza do cache global.

| Fase | Tempos das rodadas 1/2 / retorno | Evidência |
| --- | --- | --- |
| Primeiro `package` da cópia | 4.275 / 5.329 s; exit 0 | Compilou 1 fonte; classe SHA-256 `047961ef97cb6a20e9d9a8fa13c17fff64b5ee5c88dd4a5b5e4a2be341316a41` |
| Mesmo `package`, sem edição | 3.578 / 4.353 s; exit 0 | `Nothing to compile`; hash e mtime da classe idênticos |
| Pequena edição salva | 4.089 / 4.215 s; exit 0 | Maven recompilou; hash mudou para `57a5b493afcf66de9bf47d149822847b4edc0f95423baabb2bffda98b6c31d6a` |
| Fonte com método inexistente | 3.359 / 3.339 s; exit 1 | `COMPILATION ERROR`, `cannot find symbol`; `target/classes/Eco.class` ausente após falha |

Execução por `java -cp <target/classes>;<commons-lang3.jar> local.blackhole.Eco` retornou **exit 0** antes e após a edição. O texto com acentos apareceu corrompido quando o harness tratou a saída Windows-1252 como UTF-8; o ensaio de bytes e correção explícita estão em [INV-03](INV-03-versoes-e-consoles.md). O harness não lançou nada depois do build com erro. O resultado demonstra reuso de classes pelo Maven sem `clean`, mas cada chamada inicia Maven/JVM novamente e não prova a meta de serviço persistente.

## Ponte JDT LS / Java Debug

O [JDT LS](https://github.com/eclipse-jdtls/eclipse.jdt.ls) e o [Java Debug](https://github.com/microsoft/java-debug) documentam a extensão por bundle e comando de sessão DAP. Com [`testar-jdtls.cjs`](fixtures/testar-jdtls.cjs), o servidor JDT LS 1.63.0 iniciou com o bundle Java Debug 0.53.2 e respondeu:

- `vscode.java.resolveMainClass`: `local.blackhole.Eco` no projeto `projeto-eco`.
- `java.project.getClasspaths` com URI do arquivo e `{scope:"runtime"}`: `target/classes` e o JAR Commons Lang 3.18.0, sem modulepath.
- `vscode.java.buildWorkspace` com objeto JSON serializado contendo projeto, classe e `isFullBuild:false`: resultado **1**. No enum `BuildWorkspaceStatus` presente no JAR local, ordinal 1 corresponde a `SUCCEED` (verificado por `javap`).

Na cópia isolada, dois builds sem edição retornaram **1** com hash e mtime idênticos da classe (`88dda289…`, 14:42:58.649 UTC). Após `didChange` e `didSave` de `"café"` para `"novo"`, outro build retornou **1**; o hash mudou para `d5556605…`, mtime 14:43:25.632 UTC. Iniciar o JDK 21 com o classpath retornado pelo JDT LS produziu `ECO=NOVO`, **exit 0**. A atualização pode ter sido causada pelo autobuild entre o salvamento e o comando explícito; portanto, o ensaio prova a sequência observável e o reaproveitamento sem edição, não a causa exata nem uma meta de latência.

> **Nota de revisão documental, 2026-11-12:** a atribuição a JDK 21 na frase acima não está comprovada pelo script atual. A leitura de `testar-jdtls.cjs` mostra que `java` aponta para `.../jre/25.0.4.1-win32-x86_64/bin/java.exe` e é reutilizado no `spawn` da aplicação. Preservam-se a saída, hashes e tempos históricos; a [baseline fixada](03-baseline-java-fixada.md) exige separar servidor Java 25 e aplicação Java 21 e registrar `java.version`/`java.home` da aplicação no reteste. Nenhum experimento foi repetido nesta revisão.

Depois, a mesma cópia recebeu uma edição salva com `StringUtils.metodoInexistente`. O diagnóstico apontou o método indefinido, e `buildWorkspace` retornou **2**, que o enum local identifica como `WITH_ERROR`. Mesmo assim, `Eco.class` mudou de hash para `bf196f11…`. `javap -c` mostrou que seu `main` lança `java.lang.Error` com o problema de compilação; a execução direta desse bytecode terminou com **exit 1**. **Existência ou mtime de `.class` não são condição suficiente para lançar.** O coordenador deve barrar Run quando o status é `WITH_ERROR` e preservar/identificar separadamente uma última versão válida, se o usuário a escolher.

Tentativas iniciais com argumentos incompletos geraram erros de contrato (`Index 1 out of bounds` e conversão de booleano/string); o harness final usa a forma que respondeu. Não houve sessão DAP nem lançamento controlado por JDT LS/Java Debug. O lançamento Java observado foi externo, usando o classpath informado pelo servidor.

## Conclusão e próximo teste

O JDT LS reconheceu classe principal/classpath e, na fixture, a sequência de edição salva, build e JVM executou a versão nova. O retorno `WITH_ERROR` coexistiu com bytecode gerado que falha em execução. A ligação com **snapshot por Run, guarda de erro e supervisor da IDE** continua aberta. Próxima PoC: integrar um lançador que só aceite status válido e artefato identificado, depois comparar sessão DAP com adaptador próprio. CA-EP-05/06/16 permanecem não validados na IDE.
