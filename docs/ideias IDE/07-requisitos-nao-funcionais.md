# Requisitos não funcionais

Os requisitos abaixo orientam decisões técnicas e deverão ser convertidos em métricas e testes.

## 1. Performance
- Inicialização rápida da aplicação.
- Interface responsiva durante indexação e build.
- Serviços pesados iniciados sob demanda quando possível.
- Indexação incremental e assíncrona.
- Cache regenerável.
- Processos persistentes somente quando trouxerem benefício.
- Medição de memória e CPU por módulo/processo.

Métricas a definir após protótipo:
- Tempo de cold start.
- Tempo de abertura de workspace.
- Tempo até JDT LS ficar pronto.
- Tempo de resposta do autocomplete.
- Uso de memória em workspace de referência.

## 2. Confiabilidade
- Falha de um provider não deve derrubar toda a IDE.
- Processos filhos devem ser monitorados.
- Erros devem ser apresentados com contexto acionável.
- Estado essencial deve ser persistido com segurança.
- Caches devem poder ser reconstruídos.
- Atualizações de configuração devem ser resistentes a interrupções.
- Recuperação de sessão deve ser considerada.

## 3. Segurança
- Segredos em armazenamento apropriado ao sistema operacional.
- Não registrar credenciais em logs.
- Permissões explícitas para extensões e agentes.
- Confirmação para operações destrutivas ou externas.
- Isolamento de processos quando necessário.
- Controle de acesso a filesystem, rede, terminal e containers.
- Proteção contra execução acidental de scripts de projetos não confiáveis.

## 4. Privacidade e operação local
- Recursos centrais devem funcionar localmente.
- Envio de código a modelos remotos deve ser explícito e configurável.
- O usuário deve saber quais arquivos/contextos são enviados.
- Serviços cloud não devem ser obrigatórios para editar e executar projetos locais.

## 5. Manutenibilidade
- Módulos com responsabilidade clara.
- Contratos versionados.
- Testes unitários, integração e contrato.
- Logs estruturados.
- Documentação de decisões arquiteturais.
- Dependências externas avaliadas e atualizadas.
- Evitar abstrações genéricas sem caso de uso concreto.

## 6. Portabilidade
O primeiro alvo de desenvolvimento e uso ainda precisa ser confirmado. A arquitetura deve evitar acoplamento desnecessário ao Windows, mas não se deve prometer suporte multiplataforma antes de validar:
- Tauri e WebView.
- Instalação/descoberta de JDKs.
- Processos e sinais.
- Terminal.
- Paths e permissões.
- Drivers e ferramentas externas.

## 7. Experiência de usuário
- Ações frequentes acessíveis por botões e atalhos.
- Estado de build, indexação e execução visível.
- Erros com navegação até o arquivo/linha.
- Layout personalizável sem perder previsibilidade.
- Operações demoradas com feedback e possibilidade de cancelamento.
