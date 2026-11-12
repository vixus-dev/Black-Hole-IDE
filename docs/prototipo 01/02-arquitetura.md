# Arquitetura proposta

## Responsabilidades

| Componente | Responsabilidade proposta |
| --- | --- |
| Interface nativa Rust | Árvore, documentos, indicação de erros, seleção de projeto/configuração e consoles |
| Core Rust | Workspace, arquivos, configurações, coordenação de serviços e supervisão de processos |
| Integração Java | Sincronizar documentos e modelos de projeto com JDT LS; expor estados e falhas |
| Integração de build/lançamento | Preparar a versão executável, resolver JDK/classe principal/classpath e iniciar a aplicação |
| Coordenador de execuções | Serializar lançamentos; identificar e acompanhar cada instância e seus canais |

A separação é funcional e ainda não define crates, toolkit, componente de edição ou transporte interno. Um Core modular é proposta; a interface web futura deve poder reutilizar contratos sem exigir infraestrutura de rede neste protótipo.

```mermaid
flowchart TD
    UI[Interface nativa Rust] <--> CORE[Core Rust]
    CORE <-->|LSP| JDT[JDT LS]
    CORE --> LAUNCH[Integração de build e lançamento]
    LAUNCH --> A[JVM A]
    LAUNCH --> B[JVM B]
    CORE <-->|stdin / stdout / stderr| A
    CORE <-->|stdin / stdout / stderr| B
```

Diagrama proposto de responsabilidades; cada JVM possui sua instância e console. As relações internas não exigem IPC ou rede.

## Eclipse, JDT LS e JVM

O [JDT LS](https://github.com/eclipse-jdtls/eclipse.jdt.ls) oferece recursos de linguagem e suporte a modelos Maven. A aplicação do usuário executa em uma JVM distinta do processo do servidor. A integração de Run precisa ser projetada: conectar o editor ao protocolo de linguagem não especifica automaticamente preparação, lançamento, console e Stop.

Uma opção a investigar é uma ponte associada ao JDT LS, como [Java Debug](https://github.com/microsoft/java-debug); outra é um adaptador que aproveite o modelo Java para iniciar a JVM. Não há escolha adotada, nem obrigação confirmada de usar Maven CLI. Adotar uma ponte de lançamento não inclui automaticamente uma interface de debugger no escopo.

O runtime necessário para iniciar a versão fixada do JDT LS será configurado separadamente do JDK do projeto. Java 21 é o padrão dos **projetos**, não uma afirmação de compatibilidade do servidor com Java 21.

## Contratos a definir

- Documento: identidade, versão, conteúdo não salvo e tradução correta de posições/edições.
- Workspace: referências aos projetos, configurações persistentes e caches regeneráveis separados do código.
- Serviço Java: sessão, estados, falha e ressíncronia dos documentos após reinício.
- Execução: configuração reutilizável versus instância com ID, versão executada, processos e canais próprios.
- Lançamento: entrada/falha/liberação da fila e identidade do artefato/classpath recebido.

O mapeamento entre um workspace lógico com vários projetos e uma ou mais sessões JDT LS permanece pendente. Não se presume que cada projeto exija um servidor nem que um servidor único resolva todas as necessidades.

## Riscos que precisam de prova

Manter versões A e B simultâneas exige investigar isolamento dos artefatos e do classpath por execução. Sobrescrever classes compartilhadas pode afetar classes carregadas tardiamente por uma JVM já ativa. Snapshot ou cópia de artefatos é uma **proposta técnica a validar**, não uma solução comprovada.

A análise do texto em edição, a compilação incremental e o ciclo Maven com plugins/geração de código são responsabilidades relacionadas, mas não equivalentes. O plano deve determinar quando cada uma ocorre. Não se propõe executar `clean` a cada Run nem prometer desempenho igual ao Eclipse antes de medir.
