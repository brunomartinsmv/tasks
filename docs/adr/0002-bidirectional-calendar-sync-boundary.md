# Fronteira de sincronização bidirecional com calendários externos

Status: accepted

O app sincronizará bidirecionalmente com calendários externos via dois conectores nativos em Rust: CalDAV (Apple iCloud, Nextcloud, Fastmail) e Google Calendar API (OAuth 2.0). A sincronização mantém separação estrita entre Evento externo e Tarefa, espelhando para fora apenas Tarefas com Bloco de tempo em um calendário dedicado configurável.

## Opções consideradas

- **Somente leitura via `.ics`:** mais simples e sem OAuth, mas impede reorganizar blocos do dia pelo celular enquanto não existe cliente mobile.
- **Unificar eventos externos como Tarefas:** mistura reuniões e aulas na lista de pendências e na Matriz de Eisenhower, além de criar risco de exclusão acidental de tarefas quando um evento é removido na agenda externa.
- **Bidirecional com fronteira estrita (escolhida):** entrega edição no celular usando o calendário nativo do sistema e preserva a integridade das tarefas locais.

## Consequências

- Excluir no Google ou Apple Calendar um evento espelhado de um Bloco de tempo apenas desagenda o Bloco de tempo localmente, sem apagar a Tarefa.
- O modelo local precisa armazenar metadados de sincronização (UID externo, ETag/sync token e provedor) para resolução de conflitos offline-first.
- Como o projeto é open-source, a integração Google OAuth exigirá suporte a credenciais configuráveis pelo usuário (BYO client ID) ou fluxo desktop padrão sem segredo embutido.
