# Baseline Java fixada para o próximo ensaio

**Data:** 2026-11-12. **Estado:** versões escolhidas e inventário de referência gravado; aplicação do pin pelos scripts, snapshot isolado e reteste ainda pendentes. O usuário repetirá os experimentos após esta decisão. Esta atualização apenas leu arquivos/manifests e calculou hashes; não executou Java, harnesses ou testes de produto.

O usuário adotou a opção 2 de trabalho: desenvolvimento inicial com um responsável, o próprio usuário no Windows, usando a equipe para revisões dirigidas. Isso não autoriza implementação, criação de issues ou publicação nesta entrega.

## Escolha e justificativa

| Componente | Baseline |
| --- | --- |
| Distribuição JDT LS observada | Core `1.63.0.202610161533`, com o conjunto de arquivos inventariado |
| Bundle Java Debug instalado | `0.53.2`, identificado também pelo hash do JAR |
| Runtime do servidor | Java `25.0.4.1`, caminho separado abaixo |
| Runtime padrão das aplicações | Oracle JDK `21.0.10`, caminho separado abaixo |

Conservar o par JDT LS/Java Debug já observado reduz variáveis ao revisar lançamento e guardas de erro. Rebaixar apenas a versão nominal criaria outra combinação sem evidência. Uma alternativa de servidor Java 21 exigiria selecionar **outra distribuição completa** com dependências compatíveis, inventariá-la e repetir os ensaios; essa alternativa não foi escolhida.

O [README da tag JDT LS v1.63.0](https://github.com/eclipse-jdtls/eclipse.jdt.ls/blob/v1.63.0/README.md#requirements) informa Java 21 mínimo. Isso não descreve sozinho os binários instalados: a leitura de seus manifests mostra `JavaSE-25` em componentes essenciais, inclusive `core.resources` 3.25.0, `core.filesystem` 1.12.0, `jdt.core` 3.48.0, `jdt.launching` 3.25.0, `jdt.debug` 3.27.0 e `jdt.core.manipulation` 1.26.0. Não é apenas um plugin opcional; o pacote local não deve ser tratado como compatível com servidor Java 21.

O core JDT LS isolado declara JavaSE 21 e `Build-Jdk-Spec: 25`. O JDK usado no build não define, sozinho, o mínimo de execução. O [manifest de fonte Java Debug 0.53.2](https://github.com/microsoft/java-debug/blob/0.53.2/com.microsoft.java.debug.plugin/META-INF/MANIFEST.MF) declara JavaSE 11, enquanto o **JAR local** declara JavaSE 21 e build JDK 21. Por isso o pin identifica os arquivos reais, não apenas tags ou versões das extensões VS Code.

## Caminhos e escopo do inventário

- `serverJavaHome`: `C:/Users/vixus/.vscode/extensions/redhat.java-1.58.0-win32-x64/jre/25.0.4.1-win32-x86_64`.
- `applicationJavaHome`: `C:/Program Files/Java/jdk-21.0.10`.
- JDT LS de origem: `C:/Users/vixus/.vscode/extensions/redhat.java-1.58.0-win32-x64/server`.
- Java Debug de origem: `C:/Users/vixus/.vscode/extensions/vscjava.vscode-java-debug-0.60.0/server/com.microsoft.java.debug.plugin-0.53.2.jar`.

O [java-toolchain.lock.json](java-toolchain.lock.json) registra 112 arquivos do escopo JDT LS: todos os arquivos de `plugins/` e `features/` recursivamente, mais `config_win/config.ini`, ordenados por comparação ordinal de caminhos relativos com `/`. Inclui bibliotecas/arquivos nativos aninhados nesse escopo; inclui um arquivo de `features/`. Outros diretórios, wrappers, configurações de outras plataformas e dados/logs/caches de execução ficam fora desse inventário.

Também registra o JAR Java Debug e três arquivos de cada JDK (`bin/java.exe`, `bin/javac.exe`, `release`): **119 fingerprints ao todo**. Esses seis fingerprints dos JDKs não são hashes de suas distribuições completas. O `release` Oracle confirma fornecedor, versão e arquitetura; o `release` do Java 25 só informa a versão entre esses campos, e o nome Temurin vem do registro INV-05, não de inferência sobre esse arquivo.

| Arquivo principal | SHA-256 |
| --- | --- |
| Core JDT LS | `0bfe4a8642d5e973ed71d709534df91b1c9c9145fea6554790a9c699d82d911c` |
| Java Debug | `a1844dc833ef5237f03d68f794cc2eb879331c41dd7b5c27d1e0b0c616afc52e` |
| Java 25 `java.exe` | `7431e667156e3321360ef4a758442869ad4b3188239a9cc8e701ae15afee3ef3` |
| Java 21 `java.exe` | `8c6d49b508d222cda1e3765e66c74905dffa3312db4044a43547e5196a2e94c4` |

**O lock é referência, não mecanismo ativo:** os harnesses atuais não o consomem nem verificam os hashes. Os caminhos das extensões são proveniência mutável, não instalação isolada. No próximo experimento deverá ser preparado um snapshot da mesma distribuição Windows x64, com conferência que falhe antes de lançar se houver arquivo ausente, adicional no escopo ou hash divergente. Não houve cópia de binários para o repositório nesta etapa.

## Três condições necessárias

1. **Versões/arquivos corretos:** conferir o conjunto inventariado; o nome do bundle não basta.
2. **Caminhos de runtime corretos:** servidor e aplicação devem usar executáveis explicitamente distintos. Fixar JARs não corrige um lançador que reutiliza a variável errada.
3. **Repetição com evidência:** observar runtimes reais, resultados e falhas; o pin não substitui assertions nem transforma `exit 0` de um harness em aprovação dos cenários.

A revisão estática atual de [`testar-jdtls.cjs`](fixtures/testar-jdtls.cjs) mostra a variável `java` apontando para Java 25 tanto no servidor como no `spawn` da aplicação. A alegação anterior de lançamento JDK 21 em [INV-02](INV-02-build-e-lancamento.md) não fica comprovada por esse script. As saídas e tempos históricos são preservados; a próxima rodada precisa identificar o executável real da aplicação.

## Roteiro de reteste pelo usuário — não executado nesta atualização

1. Preservar a rodada anterior Java 25. Preparar novas áreas graváveis de configuração e `-data`; declarar caches reaproveitados versus novos, sem apagar caches globais indiscriminadamente.
2. Ajustar o harness em etapa própria para verificar o lock e usar `serverJava` 25 e `applicationJava` 21 explicitamente, sem fallback silencioso. Registrar caminhos/versões e, **dentro da aplicação**, `java.version` e `java.home`.
3. Verificar inicialização dos bundles, diagnósticos Unicode antes de salvar e status de build `SUCCEED`; comparar hashes/metadata das classes sem edição e após edição salva. Separar tempos de importação/preparação, compilação e lançamento, com ambiente/cache/amostra identificados.
4. Produzir `WITH_ERROR` e demonstrar bloqueio de lançamento, sem sobrescrever o último snapshot válido. O harness deve falhar com exit não zero se uma condição esperada não ocorrer; a falha de build esperada pode ser um cenário aprovado somente com assertions explícitas de status e bloqueio.
5. Incluir dependência externa no classpath isolado e repetir A/B com carga tardia, entrada/saída/Stop separados e lançamentos seriais. Não extrapolar snapshots de classes para dependências sem ensaio.
6. Registrar logs, comandos, diretórios, códigos de saída e resultados novos em [02-resultados](02-resultados.md), mantendo a evidência anterior. Se houver incompatibilidade, identificar bundle/metadados e causa; não remover bundles às cegas.

Uma sessão DAP não é necessária para registrar esta baseline. A ponte persistente definitiva continua aberta. O pin não resolve guardas de erro, encoding, ausência da UI/Rust ou desempenho; tampouco aprova `epico-001` ou CA-EP. A compatibilidade integrada da combinação escolhida permanece dependente do reteste.
