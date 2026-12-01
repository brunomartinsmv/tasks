# Núcleo em Rust com interface em Tauri

Status: accepted

Todo o domínio, persistência local, parser de linguagem natural, pipeline de voz (Ramble), motor de Pomodoro/hábitos e servidor MCP serão escritos em Rust. A interface desktop usará Tauri (WebView nativo do sistema operacional: WKWebView no macOS e WebKitGTK no Linux) em vez de um toolkit GUI puramente em Rust.

## Opções consideradas

- **GPUI (Rust puro):** renderização consistente entre Linux e macOS, mas API instável e falta de componentes prontos para calendário interativo, drag-and-drop e editor inline com tokens de linguagem natural.
- **Iced (Rust puro):** mais estável que GPUI, mas exige esforço desproporcional para atingir micro-interações e acabamento visual no nível do Things 3.
- **Tauri + núcleo em Rust (escolhida):** mantém o binário leve sem o overhead do Electron, concentra toda a lógica de negócio em crates Rust reutilizáveis pelo servidor MCP e acelera a construção de uma interface polida entre Linux e macOS.

## Consequências

- O código de interface fica isolado da lógica de negócio, que vive em crates Rust independentes da UI.
- Pequenas diferenças de renderização entre WKWebView (macOS) e WebKitGTK (Linux) precisarão ser testadas nos dois sistemas.
