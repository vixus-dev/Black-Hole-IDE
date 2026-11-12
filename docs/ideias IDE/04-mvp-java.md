# MVP — IDE Java

## 1. Objetivo

Validar a arquitetura e entregar uma IDE Java realmente utilizável, com HUD própria e recursos inteligentes fornecidos pelo Eclipse JDT.

O MVP deve ser pequeno o suficiente para ser concluído e amplo o suficiente para provar os fundamentos da plataforma.

Direção confirmada em 2026-11-11: desktop com interface e Core nativos em Rust; abrir projetos Maven existentes e criar novos. A interface web, Java sem ferramenta de build e Gradle ficam para etapas posteriores. O [épico inicial](11-epico-0001-base-ide-java.md) aprofunda esse recorte como rascunho, ainda sem implementação ou aceite validado.

## 2. Escopo incluído

### Aplicação e interface
- Aplicação desktop com interface nativa em Rust; toolkit e editor a definir.
- Janela principal e sistema de painéis.
- Layout inicial personalizável em nível básico.
- Editor com abas.
- Abrir, editar e salvar arquivos.
- Explorer de arquivos.
- Busca em arquivos/projeto.
- Terminal integrado ou painel de saída, conforme avaliação do MVP.
- Configurações básicas.

### Java e JDT
- Inicializar e encerrar o Eclipse JDT Language Server.
- Comunicar usando LSP.
- Abrir workspace/projeto Java.
- Diagnósticos de erros e avisos.
- Autocomplete.
- Hover/Javadoc quando disponível.
- Go to Definition e referências, conforme suporte.
- Organização de imports e code actions suportadas.
- Abertura e reconhecimento de projetos Maven existentes.
- Criação de aplicações Java com `main` e estrutura Maven padrão; campos e método de geração a detalhar.
- Exibir estado de inicialização/indexação do servidor.

**Terminologia:** a tecnologia correta é Eclipse JDT (Java Development Tools). O componente de linguagem independente da interface é o Eclipse JDT Language Server, também conhecido como JDT LS.

### Execução Java
- Configuração de execução.
- Seleção/identificação da classe principal.
- Diretório de trabalho.
- Argumentos da aplicação e da JVM, quando aplicável.
- Classpath e dependências resolvidos pelo mecanismo apropriado.
- Build e execução.
- Captura de stdout e stderr.
- Botões Run e Stop.
- Estado do processo.
- Exibição de erros de compilação/execução.

A estratégia exata de build/run deverá ser validada com JDT LS e com os mecanismos de build do projeto. Não presumir que manter o JDT LS ativo equivale a manter a JVM da aplicação ativa.

### Universal Task Runner — versão mínima
O MVP pode introduzir uma primeira abstração de tarefas, mesmo que inicialmente só exista uma tarefa Java.

Requisitos mínimos:
- Representar uma tarefa de execução.
- Iniciar e acompanhar um processo.
- Capturar saída e erros.
- Parar o processo.
- Associar a tarefa ao workspace.
- Permitir que o botão Run invoque uma configuração, em vez de conter lógica fixa na interface.

A interface completa de múltiplos botões, grupos de stacks e execução paralela pode ficar para uma fase posterior. Porém, o desenho inicial não deve impedir essas capacidades.

## 3. Fora do MVP

- Interface web.
- Projetos Java sem ferramenta de build e projetos Gradle, previstos para depois.
- Banco de dados e editor SQL.
- API Client.
- Browser integrado e Live Server.
- Node.js, Python e outras linguagens.
- Docker Manager.
- Git visual avançado.
- Spring Tools completo.
- IA e agentes.
- Memória e autoaperfeiçoamento de agentes.
- Code coverage e dashboard de segurança.
- Sincronização entre dispositivos.
- Live Collaboration.
- Marketplace e SDK público de plugins.
- Sistema avançado de templates postfix/contextuais.

Recursos simples de snippets podem ser considerados se não atrasarem a validação do editor e do JDT LS.

## 4. Critérios de aceite preliminares

O MVP será considerado funcional quando:

1. A aplicação inicia e apresenta a interface própria.
2. Um projeto Maven existente pode ser aberto e um novo projeto Maven pode ser criado.
3. O JDT LS inicia e seu estado pode ser observado.
4. Um arquivo Java pode ser editado e salvo.
5. Diagnósticos e autocomplete aparecem no editor.
6. É possível navegar para uma definição, quando suportado pelo projeto.
7. Uma aplicação Java pode ser compilada e executada por uma configuração.
8. A saída e os erros aparecem na IDE.
9. Uma execução pode ser interrompida.
10. Falhas do JDT LS ou do processo Java não congelam a interface.
11. A IDE pode ser fechada e reaberta sem corromper o workspace.

Os critérios de desempenho — por exemplo, tempo de abertura, tempo até autocomplete e uso de memória — devem ser definidos após medir um protótipo em hardware real.

## 5. Estratégia de implementação

Ordem sugerida para validação:
1. Prova de conceito da interface nativa Rust integrada ao Core Rust.
2. Prova de conceito do editor escolhido.
3. Inicialização do JDT LS por processo e comunicação LSP.
4. Exibição de diagnósticos e completion.
5. Modelo de workspace.
6. Execução Java de um projeto de exemplo.
7. Integração com um projeto Maven real e fluxo de criação de novo projeto Maven.
8. Persistência de configurações.
9. Polimento de UX e testes de estabilidade.

## 6. Riscos específicos

- JDT LS pode consumir recursos e levar tempo para indexar projetos.
- A inicialização do servidor não deve bloquear a interface.
- O fluxo Maven precisa ser validado; o suporte futuro a Gradle e Java sem ferramenta de build poderá exigir adaptações próprias.
- Resolução de classpath e dependências precisa ser correta.
- LSP cobre muitas funções, mas não necessariamente todos os recursos exclusivos do Eclipse.
- O editor precisa converter posições, ranges e edições do LSP de forma correta.
- A distribuição deverá considerar versões compatíveis de Java e JDT LS.
