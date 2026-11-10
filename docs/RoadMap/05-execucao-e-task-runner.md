# Execução e Universal Task Runner

## 1. Objetivo

Oferecer uma forma unificada e configurável de executar projetos, comandos e stacks, sem impor uma única convenção de execução a todas as linguagens.

O botão Play não deve conter regras rígidas como “sempre execute Java”. Ele deve disparar uma configuração de execução ou tarefa definida pelo usuário, pelo projeto ou por um provider.

## 2. Conceitos

### Task
Uma unidade de trabalho executável: comando, script, build, teste ou ação fornecida por um provider.

### Run Configuration
Configuração reutilizável que define como iniciar uma aplicação ou tarefa:
- Nome.
- Tipo/provider.
- Comando ou ação.
- Argumentos.
- Diretório de trabalho.
- Variáveis de ambiente.
- Entradas e parâmetros.
- Política de execução.
- Ação de encerramento.

### Process
Instância em execução de uma tarefa que possui estado, identificador, saída, erros e ciclo de vida.

### Task Group / Stack
Conjunto de tarefas que podem ser iniciadas individualmente ou em conjunto.

## 3. Exemplos de uso

### Uma aplicação
```text
[▶ Run Java]
    └── Java Application: Main
```

### Duas stacks com execução independente
```text
[▶ Backend]       [▶ Frontend]
     │                  │
     ▼                  ▼
  Java/JVM            npm run dev
```

### Execução combinada
```text
[▶ Run Full Stack]
       ├── Backend (Java)
       └── Frontend (Node)
```

### Sequência com dependência
```text
Build → Tests → Package → Start Container
```

O usuário poderá ter vários botões/ações de execução visíveis. Um botão pode executar uma tarefa individual ou um grupo.

## 4. Modos de execução

- **Individual:** executa uma tarefa.
- **Paralelo:** inicia tarefas independentes simultaneamente.
- **Sequencial:** espera uma tarefa terminar antes de iniciar a próxima.
- **Condicional:** só avança se o resultado anterior cumprir a condição configurada.
- **Persistente:** mantém um processo ativo, como servidor ou watcher.
- **Pontual:** executa e encerra, como teste ou build.

## 5. Ciclo de vida e observabilidade

O Task Runner deverá:
- Retornar um identificador de execução.
- Exibir estado: queued, starting, running, succeeded, failed, stopping, stopped.
- Capturar stdout e stderr separadamente.
- Registrar código de saída.
- Permitir stop e restart.
- Controlar processos filhos.
- Lidar com encerramento da IDE.
- Registrar duração e timestamps.
- Exibir logs por tarefa.
- Evitar duplicar uma tarefa persistente sem política explícita.

## 6. Segurança e configuração

- Não executar comandos arbitrários silenciosamente.
- Exibir claramente o comando efetivo antes de executar quando necessário.
- Separar variáveis secretas de configurações versionáveis.
- Não gravar tokens/senhas em logs.
- Permitir definir variáveis por workspace e por ambiente.
- Tratar diretório de trabalho e argumentos de forma explícita.
- Evitar concatenar strings de comando de forma insegura; preferir executável e argumentos separados.
- Definir política para tarefas que executam scripts do projeto.

## 7. Contrato conceitual

Exemplo ilustrativo, não é um schema definitivo:

```json
{
  "name": "Frontend Dev Server",
  "kind": "process",
  "provider": "command",
  "executable": "npm",
  "args": ["run", "dev"],
  "workingDirectory": "${workspaceFolder}/frontend",
  "lifecycle": "persistent"
}
```

Exemplo ilustrativo de grupo:

```json
{
  "name": "Full Stack",
  "mode": "parallel",
  "tasks": ["backend", "frontend"]
}
```

## 8. Integração com linguagens

O Task Runner não deve precisar conhecer os detalhes de Java, Node ou Docker. Providers especializados podem resolver a tarefa e fornecer metadados de execução.

No MVP Java, a primeira configuração poderá ser criada pelo próprio Java provider. O Core continua responsável pelo ciclo de vida e pela apresentação do processo.

## 9. Decisões em aberto

- Formato e localização dos arquivos de configuração.
- Suporte a variáveis e interpolação.
- Política de concorrência e limite de processos.
- Como representar dependências e condições.
- Como lidar com terminais interativos.
- Se tarefas serão versionáveis no repositório.
- Como os providers contribuem com botões e ações na HUD.
