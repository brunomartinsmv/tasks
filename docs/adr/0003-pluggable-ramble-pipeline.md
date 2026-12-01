# Pipeline plugável de voz para o Ramble (Local + BYOK)

Status: accepted

O Ramble usará uma abstração plugável em Rust separando transcrição de áudio e extração estruturada de tarefas. O usuário poderá escolher entre execução local (whisper.cpp + LLM local via endpoint compatível com OpenAI, como Ollama ou LM Studio) e provedores BYOK na nuvem (OpenAI, Gemini, Groq ou compatíveis), com fallback para o parser determinístico quando nenhum LLM estiver configurado. Toda execução gera Propostas de captura revisáveis antes da persistência definitiva.

## Opções consideradas

- **Somente nuvem (BYOK):** mais rápido e leve em disco, mas quebra a promessa local-first e deixa de funcionar offline.
- **Somente local (Whisper + LLM local):** máxima privacidade, mas pode ser lento em hardware modesto e menos preciso em fala longa em português.
- **Pipeline plugável com revisão obrigatória (escolhida):** atende tanto quem prioriza privacidade offline quanto quem prefere velocidade e precisão de modelos em nuvem, sem acoplar o projeto open-source a um único fornecedor nem gravar alucinações diretamente na base de tarefas.

## Consequências

- O núcleo Rust expõe traits separados para transcrição e extração estruturada, reutilizando um único cliente HTTP OpenAI-compatible para provedores locais e remotos (além de adaptador nativo Gemini).
- Modelos locais de Whisper serão baixados sob demanda pelo usuário, nunca embutidos no instalador binário.
- A UI do Ramble sempre exibe cartões de Propostas de captura para confirmação, edição ou descarte antes de criar Tarefas.
