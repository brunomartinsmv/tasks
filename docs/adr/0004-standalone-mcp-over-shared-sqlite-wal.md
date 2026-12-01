# Servidor MCP standalone sobre SQLite compartilhado em modo WAL

Status: accepted

O servidor MCP será um binário Rust independente executado sob demanda via `stdio` (por exemplo pelo T3 Code), compartilhando o mesmo crate de domínio e o mesmo banco SQLite local (em modo WAL com `busy_timeout`) usado pelo aplicativo desktop Tauri. Alterações feitas pelo MCP disparam atualização ao vivo na interface quando ela estiver aberta, e toda exclusão via MCP aplica soft-delete enviando o item para a Lixeira.

## Opções consideradas

- **MCP embutido no app desktop (HTTP/SSE local):** elimina acesso concorrente de dois processos ao SQLite, mas o MCP deixa de funcionar sempre que a janela desktop estiver fechada.
- **Daemon intermediário separado para UI e MCP:** centraliza escritas, mas adiciona gerenciamento de ciclo de vida de serviço em segundo plano entre Linux e macOS sem necessidade imediata.
- **Binário `stdio` standalone sobre SQLite WAL (escolhida):** funciona com a janela fechada, garante zero divergência de regras de negócio por reutilizar o mesmo crate Rust e mantém a instalação simples.

## Consequências

- O schema SQLite precisa suportar `deleted_at` (soft-delete para a Lixeira) em todas as entidades mutáveis via MCP.
- A interface Tauri observará eventos de mudança local (notificação no arquivo ou tabela de versão) para recarregar visões afetadas sem exigir refresh manual.
- O servidor MCP só pode disparar sincronização de calendário ou notificações de desktop quando aplicável; ações exclusivas de UI (como tocar som de Pomodoro) permanecem sob responsabilidade do app desktop.
