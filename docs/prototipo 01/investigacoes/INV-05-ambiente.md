# INV-05 — Ambiente e reprodutibilidade

**Execução:** 2026-11-12, Windows local. **Estado:** concluída para a receita local observada; distribuição e outras máquinas não verificadas. **Snapshot:** HEAD `5ee4621` com alterações documentais preexistentes; fixtures novas em `fixtures/`. Nenhum cache global foi apagado.

## Ambiente observado

| Item | Evidência |
| --- | --- |
| SO | Windows 11 25H2, build 26200, x64 (`node os`, registro e `mvn -version`); consultas CIM foram negadas neste executor |
| Hardware | AMD Ryzen 5 5625U, 12 processadores lógicos, 15,4 GiB RAM (`node os`) |
| PowerShell / Node | 7.6.9 / 25.7.0 |
| JDK dos projetos | Oracle JDK 21.0.10 em `C:/Program Files/Java/jdk-21.0.10` |
| JDK alternativo local | Temurin JDK 25.0.4.1 embutido na extensão Red Hat Java em `C:/Users/vixus/.vscode/extensions/redhat.java-1.58.0-win32-x64/jre/25.0.4.1-win32-x86_64` |
| Maven | 3.9.16 em `C:/Program Files/apache-maven-3.9.16`; repositório `.m2` já possuía plugins e Commons Lang 3.18.0 |
| JDT LS / Java Debug | JDT LS `1.63.0.202610161533` na extensão Red Hat Java 1.58.0; bundle Java Debug 0.53.2 na extensão VS Code 0.60.0 |
| Rust | `rustc` e `cargo` não encontrados em `PATH`; nenhuma PoC Rust foi executada |

O [README da tag JDT LS v1.63.0](https://github.com/eclipse-jdtls/eclipse.jdt.ls/blob/v1.63.0/README.md#requirements) informa Java 21 mínimo para essa fonte e documenta `-configuration` e `-data` separados. O servidor desta máquina foi iniciado com JDK 25; os projetos Maven foram compilados com JDK 21. A separação foi exercitada, não apenas presumida.

> **Revisão de 2026-11-12, sem nova execução:** os manifests da distribuição local incluem dependências essenciais com requisito JavaSE 25; a tag e o core isolado não comprovam compatibilidade do pacote instalado com servidor Java 21. A [baseline escolhida](03-baseline-java-fixada.md) mantém servidor Java 25 e aplicação padrão Java 21 separados, com inventário de hashes e reteste pendente. Além disso, o harness JDT LS atual reutiliza Java 25 no lançamento da aplicação; isso não altera a evidência dos ensaios Maven com JDK 21.

## Testes e resultados

1. `C:/Program Files/Java/jdk-21.0.10/bin/java.exe -version` e `javac.exe -version`, na raiz: ambos **exit 0**, versão 21.0.10. O caminho contém espaços e funcionou.
2. `.../jre/25.0.4.1-win32-x86_64/bin/java.exe -version` e `javac.exe -version`: **exit 0**, versão 25.0.4.1. `javac --release 21 -d fixtures/target/jdk25-classes` sobre a fixture de versões: **exit 0**; isto demonstra uso técnico do JDK alternativo por caminho, sem validar a configuração de uma IDE.
3. `mvn.cmd -version` pelo executor: retornou **“Acesso negado”** e precisou ser interrompido. A mesma instalação funcionou chamando diretamente `org.codehaus.plexus.classworlds.launcher.Launcher` pelo Java 21, com `-Dclassworlds.conf`, `-Dmaven.home` e `-Dmaven.multiModuleProjectDirectory`; **exit 0**, Maven 3.9.16. Os dois projetos foram empacotados offline com `-o -B package`, **exit 0**. Receita exata e argumentos estão em [`testar-build.cjs`](fixtures/testar-build.cjs) e [`testar-versoes.cjs`](fixtures/testar-versoes.cjs).
4. `C:/nenhum-jdk/bin/java.exe -version`: PowerShell comunicou caminho inexistente. Esse resultado é somente do shell; a mensagem de erro da IDE ainda precisa de implementação/teste.
5. JDT LS: primeira tentativa apontou `-configuration` para a extensão instalada e falhou ao gravar log/extração de DLL com **Acesso negado**. Copiar `config.ini` para `fixtures/target/jdtls-config` gravável e usar `-data fixtures/target/jdtls-workspace-build` permitiu `initialize`, diagnósticos e `shutdown` com **exit 0**, conforme [`testar-jdtls.cjs`](fixtures/testar-jdtls.cjs). A área de dados foi reaproveitada nas repetições; esta medição não é de cache frio.

## Receita local mínima

Na raiz do repositório, executar `node 'docs/prototipo 01/investigacoes/fixtures/testar-build.cjs'`, `node 'docs/prototipo 01/investigacoes/fixtures/testar-versoes.cjs'` e `node 'docs/prototipo 01/investigacoes/fixtures/testar-jdtls.cjs'`. Os dois primeiros usam Maven offline e o cache `.m2` existente; o último usa os pacotes VS Code locais. Saídas geradas ficam sob `fixtures/target/` e não são fonte do produto.

**Limites:** nenhuma instalação/download foi feita; a receita depende de caminhos e caches desta máquina. Não valida descoberta automática de JDK, distribuição, Linux, GUI ou compatibilidade de outros plugins. Relaciona-se a CA-EP-10 e CA-EP-14, ainda não validados na IDE.
