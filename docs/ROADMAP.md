# Roadmap do Tasks

Aplicativo desktop local-first e open-source (licença Apache-2.0), com núcleo em Rust, interface Tauri (React + TypeScript + Tailwind v4 com estética clássica de papel e tinta inspirada no Things 3) e servidor MCP standalone para integração com o T3 Code.

Referências de domínio e decisões arquiteturais:
- Glossário de domínio: `CONTEXT.md`
- ADRs: `docs/adr/0001-rust-core-with-tauri-ui.md` a `0004-standalone-mcp-over-shared-sqlite-wal.md`

## Estrutura prevista do workspace

- `crates/tasks-core`: modelo de domínio, persistência SQLite (modo WAL + soft-delete), regras de hierarquia, recorrência, hábitos, foco, countdowns e sync de calendário.
- `crates/tasks-nlp`: parser determinístico de linguagem natural (PT-BR e Inglês) com spans de tokens para highlight inline e escape literal.
- `crates/tasks-mcp`: binário standalone (`stdio`) compartilhando `tasks-core` e o mesmo SQLite local com o app desktop.
- `crates/tasks-calendar`: conectores bidirecionais CalDAV e Google Calendar API (Fase 3).
- `crates/tasks-ramble`: pipeline plugável de transcrição e extração estruturada para o Ramble (Fase 4).
- `apps/desktop`: shell Tauri v2 + interface React/TypeScript/Tailwind v4 (testado em Linux e macOS).

## Fases de entrega

### Fase 1: Núcleo utilizável + Hoje + NLP + Eisenhower + MCP
- Workspace Rust + licença Apache-2.0 + schema SQLite WAL com soft-delete (Lixeira).
- Entidades centrais: Inbox, Área, Projeto (até 1 nível de filho), Seção, Tag, Tarefa, Checklist, Data planejada, Bloco de tempo, Prazo, Qualquer hora, Algum dia, Regra de recorrência e Prioridade (P1-P4).
- Parser NLP determinístico (PT-BR + Inglês) com highlight inline e escape de tokens.
- UI desktop Tauri (papel/tinta, claro e escuro grafite): barra lateral limpa, Hoje, Inbox, Áreas/Projetos, Algum dia, Lixeira, Matriz de Eisenhower (drag-and-drop nos 4 quadrantes) e expansão inline de Tarefas.
- Binário `tasks-mcp` funcional no T3 Code com leitura/escrita completas, soft-delete e atualização ao vivo na UI aberta.

### Fase 2: Ritmo diário (Hábitos, Pomodoro e Countdown)
- Módulo de Hábitos (binários e quantitativos) com Check-ins diários, streaks e faixa compacta na tela Hoje.
- Sessões de foco (Pomodoro configurável + Cronômetro livre) com vínculo opcional a Tarefa ou Hábito (incremento automático em hábitos de tempo) e estatísticas por Área/Projeto.
- Countdowns (regressivo/progressivo, repetição anual opcional, solto ou espelhado de Prazo de Projeto/Tarefa) com destaques discretos no topo do Hoje.
- Expansão do `tasks-mcp` para Hábitos, Sessões de foco e Countdowns.

### Fase 3: Visão Calendário + Sync bidirecional
- Grade diária e semanal com drag-and-drop de Tarefas para criação e redimensionamento de Blocos de tempo.
- Conectores CalDAV (Apple iCloud, Nextcloud, Fastmail) e Google Calendar API (OAuth desktop / BYO client ID).
- Separação estrita entre Evento externo e Tarefa, espelhamento de Blocos de tempo em calendário dedicado e desagendamento não-destrutivo.

### Fase 4: Ramble (captura por voz)
- Gravação de áudio nativa em Rust (Linux e macOS).
- Pipeline plugável: transcrição (`whisper.cpp` local sob demanda ou API) + extração estruturada (endpoint OpenAI-compatible para Ollama/LM Studio/OpenAI/Groq + adaptador Gemini + fallback para `tasks-nlp`).
- Tela de Sessão de Ramble com revisão, edição rápida e confirmação de Propostas de captura.
