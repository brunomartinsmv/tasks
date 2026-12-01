# Tasks

Aplicativo desktop local-first de organização pessoal em Rust + Tauri (licença Apache-2.0), combinando captura em linguagem natural (PT-BR e Inglês), hierarquia calma inspirada no Things 3, Matriz de Eisenhower, Hábitos, Sessões de foco (Pomodoro e Cronômetro), Countdowns e servidor MCP standalone para integração com o T3 Code.

Documentação de domínio e arquitetura:
- Glossário: `CONTEXT.md`
- Roadmap das 4 fases: `docs/ROADMAP.md`
- ADRs: `docs/adr/`

## Estrutura do workspace

- `crates/tasks-core`: modelo de domínio, persistência SQLite em modo WAL com soft-delete (Lixeira), recorrência, hábitos, sessões de foco e countdowns.
- `crates/tasks-nlp`: parser determinístico de linguagem natural (PT-BR + Inglês) com spans de tokens (UTF-8 e UTF-16) e escape literal.
- `crates/tasks-mcp`: binário MCP standalone via `stdio`, compartilhando o mesmo SQLite local com o app desktop.
- `crates/tasks-preview`: servidor HTTP leve para testar a interface pelo navegador (ex: via Tailscale/LAN) contra o mesmo núcleo Rust e banco SQLite.
- `apps/desktop`: shell Tauri v2 + interface React/TypeScript/Tailwind v4 (tema papel/tinta claro e grafite escuro).

## Instalação no macOS (Apple Silicon)

Os binários pré-compilados para macOS são gerados automaticamente pelo GitHub Actions (`macos-latest`) em cada release:

1. Baixe `Tasks_vX.Y.Z_aarch64.dmg` na aba **Releases**, abra e arraste `Tasks.app` para `Aplicativos`.
2. Como o build open-source usa assinatura ad-hoc (sem certificado pago de Developer ID), remova a quarentena do Gatekeeper na primeira abertura:

```bash
xattr -dr com.apple.quarantine /Applications/Tasks.app
```

3. Para usar o servidor MCP no T3 Code no macOS, baixe `tasks-mcp_vX.Y.Z_aarch64-apple-darwin.tar.gz`:

```bash
mkdir -p ~/.local/bin
tar -xzf tasks-mcp_vX.Y.Z_aarch64-apple-darwin.tar.gz -C ~/.local/bin
xattr -dr com.apple.quarantine ~/.local/bin/tasks-mcp
```

Configure `~/.local/bin/tasks-mcp` como servidor MCP via `stdio` no T3 Code.

## Como compilar localmente

### 1. Verificação e testes do workspace Rust

```bash
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

### 2. Interface desktop (Tauri)

Build do bundle nativo (`.app` / `.dmg` no macOS):

```bash
cd apps/desktop
npm ci
npm run tauri build
```

Ou execução standalone via Cargo embutindo `dist/`:

```bash
cd apps/desktop && npm run build && cd ../..
cargo run --release -p tasks-desktop --features custom-protocol
```

Para desenvolvimento com hot-reload (em dois terminais):

```bash
# Terminal 1
cd apps/desktop && npm run dev

# Terminal 2
cargo run -p tasks-desktop
```

### 3. Servidor de preview web (`tasks-preview`)

Para acessar a interface pelo navegador de outra máquina na rede local ou Tailscale:

```bash
cd apps/desktop && npm run build && cd ../..
cargo run --bin tasks-preview -- --bind 0.0.0.0:1421 --allow-host <SEU_IP_LAN_OU_TAILSCALE>
```

Também é possível configurar via variáveis de ambiente (`TASKS_PREVIEW_BIND` e `TASKS_PREVIEW_ALLOWED_HOSTS`). Em modo de rede (bind fora de `127.0.0.1`), o servidor exibe no terminal o link com `#token=...` e valida cabeçalhos `Host`, `Origin` e `X-Tasks-Token` com um pool fixo de workers. A purga permanente da Lixeira fica desabilitada por padrão no preview (habilitável explicitamente com `TASKS_PREVIEW_ALLOW_PURGE=1`).

### 4. Conectar o servidor MCP local no T3 Code

```bash
cargo build --release --bin tasks-mcp
```

Configure o servidor MCP apontando para `./target/release/tasks-mcp` via `stdio`. Por padrão, tanto o app desktop quanto o `tasks-mcp` compartilham o mesmo banco SQLite local (sobrescrevível via `TASKS_DB_PATH`):

- macOS: `~/Library/Application Support/dev.tasks.tasks/tasks.db`
- Linux: `~/.local/share/tasks/tasks.db`

Alterações feitas via MCP atualizam a janela do app desktop aberta em tempo real. Toda exclusão via MCP move o item para a Lixeira (soft-delete).
