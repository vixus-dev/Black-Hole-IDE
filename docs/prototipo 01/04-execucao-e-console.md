# Execuções e console

## Modelo confirmado

Uma configuração descreve o que iniciar; cada acionamento cria uma instância identificável. Várias JVMs podem permanecer ativas, inclusive do mesmo projeto em versões diferentes. Uma nova execução não substitui nem encerra automaticamente as anteriores.

Os lançamentos são seriais: iniciar uma aplicação por vez. Isso não serializa toda a duração das aplicações; uma execução longa não precisa terminar para outra começar.

**Proposta pendente de validação:** liberar a próxima solicitação quando o processo for criado e seus canais estiverem associados ao console. Esse momento não comprova que um servidor está pronto para receber requisições e não é uma definição universal de readiness. Falha/cancelamento durante o lançamento também precisa liberar ou atualizar a fila de forma explícita.

## Preparação e versões

O comportamento desejado é compilação incremental automática com serviço persistente para tornar o ciclo editar/Run rápido. A escolha técnica, os gatilhos e a relação com Maven ainda estão em investigação.

Cada execução deverá identificar o projeto, a configuração, o JDK e a versão preparada que usa. A solução para manter artefatos/classpath estáveis enquanto novas versões são compiladas está pendente. O teste de versões A/B precisa acessar também uma classe somente depois de B ter sido preparada, cobrindo carregamento tardio; imprimir apenas um valor no início seria evidência insuficiente.

Uma falha de preparação/build deve ser visível e não lançar código antigo silenciosamente. A política de Run com conteúdo modificado depende da escolha em [workspace e editor](03-workspace-e-editor.md). O plano não exige Maven `clean` a cada execução.

## Console por execução

- Cada instância possui aba de console, stdout/stderr, entrada e ação Stop próprios.
- A entrada é uma linha enviada por Enter ao stdin da instância selecionada.
- O cursor de entrada fica disponível quando o console está em foco; não depende de detectar automaticamente uma chamada a `Scanner`.
- Saída e entrada de duas instâncias não devem se misturar. A apresentação deve permitir identificar qual execução está selecionada.

Uma leitura como `Scanner.nextLine()` pode aguardar entrada; isso não implica bloquear todas as threads da aplicação. A IDE não precisa inferir esse estado para oferecer o campo de entrada. Ver referência de [Scanner](https://docs.oracle.com/en/java/javase/25/docs/api/java.base/java/util/Scanner.html).

**Pendências:** encoding, comportamento de entrada após término, EOF, cancelamento de linha, limite/retenção de saída, identificação visual de stdout/stderr e tratamento de aplicações que leem entradas fora do modelo por linhas. Não se promete ordem total entre stdout e stderr ou emulação de terminal completo.

## Parar, falhar e fechar

Stop deve atingir somente a execução selecionada e seus processos associados; outras instâncias permanecem ativas. Os estados precisam distinguir término normal, falha e parada solicitada, com resultado observável. O mecanismo de controle da árvore de processos no Windows precisa de validação própria.

A política ao fechar a IDE com aplicações ativas está pendente. Também devem ser definidos o comportamento da fila, a preservação dos consoles e as opções para arquivos modificados. Queda do JDT LS deve preservar os buffers do editor; a recuperação do serviço e o efeito sobre novos lançamentos serão verificados separadamente das aplicações já iniciadas.
