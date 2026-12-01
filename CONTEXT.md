# Tasks

Domínio central do Tasks, aplicativo local-first de organização pessoal, produtividade e captura rápida.

## Language

**Inbox**:
Ponto de entrada temporário para itens capturados que ainda não foram atribuídos a uma Área ou Projeto.
_Avoid_: Caixa de entrada, fila, rascunhos

**Área**:
Esfera contínua de responsabilidade que nunca é concluída nem possui progresso próprio.
_Avoid_: Pasta, categoria, grupo

**Projeto**:
Objetivo finito com progresso mensurável e estado de conclusão, que pode viver solto, dentro de uma Área ou como filho direto de outro Projeto.
_Avoid_: Lista, pasta, subpasta

**Seção**:
Divisor plano dentro de um Projeto usado para agrupar tarefas relacionadas sem criar subprojetos.
_Avoid_: Heading, subtítulo, subgrupo

**Tag**:
Rótulo transversal aplicável a tarefas e projetos independentemente da hierarquia.
_Avoid_: Etiqueta, label, categoria

**Tarefa**:
Unidade acionável de trabalho que pode ser concluída ou cancelada.
_Avoid_: Item, to-do, atividade

**Prioridade**:
Classificação explícita de uma Tarefa em um dos quatro quadrantes de Eisenhower (P1 urgente e importante, P2 importante e não urgente, P3 urgente e não importante, P4 nem urgente nem importante).
_Avoid_: Urgência automática, nível de importância solto

**Checklist**:
Lista ordenada de passos simples (texto e estado concluído) contida em uma Tarefa, sem data, prazo ou prioridade próprios.
_Avoid_: Subtarefa, subitem agendável

### Tempo e agendamento

**Data planejada**:
O dia (e opcionalmente um horário de início com duração) em que o usuário pretende trabalhar em uma Tarefa.
_Avoid_: Data de vencimento, due date

**Bloco de tempo**:
Intervalo com hora de início e duração vinculado à Data planejada de uma Tarefa para posicioná-la no Calendário e opcionalmente espelhá-la em um calendário externo.
_Avoid_: Evento, agendamento

**Evento externo**:
Compromisso originado em uma agenda externa sincronizada, editável em horário e título, mas sem estado de conclusão nem vínculo com Inbox, Projetos ou Prioridade.
_Avoid_: Tarefa de calendário, compromisso concluível

**Prazo**:
Data limite externa e dura até a qual uma Tarefa ou Projeto precisa estar concluído.
_Avoid_: Data planejada, deadline, vencimento

**Regra de recorrência**:
Padrão de repetição vinculado a uma Tarefa (fixo no calendário ou relativo à data de conclusão) que agenda a próxima ocorrência ao concluir a atual.
_Avoid_: Hábito, repetição solta

**Qualquer hora**:
Estado de uma Tarefa ou Projeto disponível para execução imediata, porém sem Data planejada definida.
_Avoid_: Backlog ativo, sem data

**Algum dia**:
Estado de uma Tarefa ou Projeto estacionado intencionalmente para revisão futura, fora do foco diário.
_Avoid_: Arquivo, pausado, lixo

**Countdown**:
Marco temporal que conta dias restantes até uma data futura ou dias decorridos desde uma data passada, podendo existir sozinho ou espelhar o Prazo de um Projeto ou Tarefa.
_Avoid_: Evento, lembrete, prazo duplicado

### Hábitos

**Hábito**:
Prática recorrente acompanhada por consistência e sequência, independente da lista de tarefas pendentes.
_Avoid_: Tarefa recorrente, rotina

**Check-in**:
Registro diário do progresso de um Hábito em uma data específica, podendo ser concluído, parcial (em metas quantitativas), pulado ou perdido.
_Avoid_: Conclusão de tarefa, log

### Foco

**Sessão de foco**:
Intervalo cronometrado de trabalho concentrado (em modo Pomodoro ou Cronômetro livre) que registra duração real e conclusão, opcionalmente vinculado a uma Tarefa ou a um Hábito.
_Avoid_: Timer solto, ciclo

### Captura

**Sessão de Ramble**:
Sessão efêmera de captura por fala livre que transforma um fluxo de voz em uma ou mais Propostas de captura para revisão antes de gravar no sistema.
_Avoid_: Gravação de áudio, nota de voz

**Proposta de captura**:
Rascunho estruturado de Tarefa (com título, Data planejada, Prazo, Prioridade, Projeto e Tags sugeridos) gerado por uma Sessão de Ramble que aguarda confirmação, edição ou descarte pelo usuário.
_Avoid_: Tarefa pendente, tarefa automática

**Lixeira**:
Área de retenção temporária para entidades excluídas antes da remoção definitiva, protegendo contra exclusões acidentais manuais ou via integrações externas.
_Avoid_: Arquivo, Algum dia

## Relationships

- Uma **Área** contém zero ou mais **Projetos** e zero ou mais **Tarefas** soltas
- Um **Projeto** pertence a no máximo uma **Área** ou a no máximo um **Projeto** pai (profundidade máxima de um nível de subprojeto)
- Um **Projeto** contém zero ou mais **Seções**, zero ou mais **Tarefas** e, se for de topo, zero ou mais **Projetos** filhos
- Uma **Seção** pertence a exatamente um **Projeto** e agrupa zero ou mais **Tarefas**
- Uma **Tarefa** vive no **Inbox**, em uma **Área** ou em um **Projeto** (opcionalmente dentro de uma **Seção**)
- Uma **Tarefa** contém zero ou um **Checklist** com zero ou mais passos internos
- Uma **Tarefa** tem zero ou uma **Data planejada** (com zero ou um **Bloco de tempo**), ou fica em **Qualquer hora** ou **Algum dia**
- Uma **Tarefa** pode ter zero ou uma **Regra de recorrência**, gerando a próxima ocorrência na conclusão sem se confundir com **Hábito**
- Uma **Tarefa** ou **Projeto** pode ter zero ou um **Prazo**, independente da **Data planejada**
- Uma **Tag** pode ser associada a muitas **Tarefas** e **Projetos** (muitos-para-muitos)
- Um **Hábito** possui zero ou muitos **Check-ins**, no máximo um por data civil
- Um **Hábito** não pertence a **Projetos** nem gera **Tarefas** atrasadas; pode opcionalmente ser associado a uma **Área**
- Um **Countdown** existe de forma independente ou vinculado ao **Prazo** de exatamente um **Projeto** ou uma **Tarefa**
- Uma **Sessão de foco** pode rodar solta ou vinculada a exatamente uma **Tarefa** ou a exatamente um **Hábito** (alimentando o **Check-in** diário quando o Hábito mede tempo)
- Um **Bloco de tempo** pode ser espelhado bidirecionalmente para um calendário externo dedicado; remover o espelho externo desagenda apenas o **Bloco de tempo** e preserva a **Tarefa**
- Um **Evento externo** existe apenas na visão de calendário e nunca se transforma em **Tarefa**
- Uma **Sessão de Ramble** produz zero ou mais **Propostas de captura**; somente propostas confirmadas pelo usuário se tornam **Tarefas** reais

## Example dialogue

> **Dev:** "Quero criar uma subpasta 'Mecânica dos Fluidos' dentro de 'Mestrado'. Isso é uma Seção ou uma Área?"
> **Domain expert:** "Nenhum dos dois. 'Mestrado' é um **Projeto** finito, e 'Mecânica dos Fluidos' é um **Projeto** filho dentro dele, com suas próprias **Seções** e **Tarefas**. Só não permitimos um terceiro nível abaixo da matéria."

> **Dev:** "O usuário arrastou um card do quadrante 'Importante e não urgente' para 'Urgente e importante' na matriz. Devemos puxar o Prazo dele para hoje?"
> **Domain expert:** "Não. Os quatro quadrantes são a **Prioridade** (P1 a P4) diretamente. Arrastar muda a **Prioridade** para P1 e nunca altera o **Prazo** nem a **Data planejada**."

> **Dev:** "Se o usuário apagar na agenda do celular um compromisso que veio de um Bloco de tempo, apagamos a Tarefa local?"
> **Domain expert:** "Não. Apenas desagendamos o **Bloco de tempo** e mantemos a **Tarefa** intacta. E compromissos criados fora do app são **Eventos externos**, nunca viram **Tarefas**."

> **Dev:** "Quando o usuário fala no Ramble, já criamos as Tarefas no Inbox?"
> **Domain expert:** "Não. A **Sessão de Ramble** gera **Propostas de captura** revisáveis. Só o que o usuário confirmar vira **Tarefa**."

## Flagged ambiguities

- "subpasta" foi usada para as matérias dentro de "Mestrado". Resolvido: não existe entidade Pasta; matérias são **Projetos** filhos (máximo de um nível abaixo de um **Projeto** de topo).
- "data" podia significar dia de execução ou data de entrega. Resolvido: **Data planejada** (com **Bloco de tempo** opcional) é separada de **Prazo**.
- "tarefa recorrente" e "hábito" se sobrepunham. Resolvido: **Tarefa** com **Regra de recorrência** acumula pendência se atrasar; **Hábito** registra **Check-ins** diários e consistência sem gerar atrasos.
