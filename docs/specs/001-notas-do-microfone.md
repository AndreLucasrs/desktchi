# 001 - Notas do microfone

- **Status:** Em andamento
- **Autor:** AndreLucasrs
- **Data:** 2026-12-30
- **RFC relacionada:** [RFC 001](../rfc/001-notas-e-memoria-de-reunioes.md) ([PR #5](https://github.com/caramelotech/desktchi/pull/5)), fase 1
- **BDD:** [001-notas-do-microfone.feature](001-notas-do-microfone.feature)

## 1. Contexto e problema

O Desktchi já avisa antes da reunião. A fase 1 da RFC 001 usa esse aviso para perguntar "tomo notas?", gravar o microfone, transcrever no computador e salvar uma nota em Markdown.

A RFC ainda está em revisão. Esta spec separa o que não depende das perguntas em aberto e pode andar em paralelo:

| Parte | Depende de pergunta em aberto? | Nesta entrega |
| --- | --- | --- |
| Quando perguntar e o que lembrar da resposta (`reminders.js`) | Não | Sim |
| Nomes dos convidados no `.ics` | Não | Sim |
| Nome e texto da nota (`notes.rs`) | Não | Sim |
| Medir o Whisper em português | É a pergunta 2 | Spike à parte, `docs/spikes/001-transcricao-local.md` |
| Gravar, transcrever, indicador, configuração, demo | Pergunta 1 (Desktchi ou app irmão) e 2 (modelo) | Não |

## 2. Objetivos e não-objetivos

### Objetivos

- Perguntar uma vez por reunião, só com as notas ligadas.
- Oferecer "sempre" só para reunião recorrente, e nunca assumir.
- Ler os nomes dos convidados do `.ics`, sem os e-mails.
- Montar a nota com propriedades, título e transcrição com horário.
- Não sobrescrever nota de reunião com o mesmo título no mesmo dia.
- Impedir que título, nome ou fala quebrem a estrutura da nota.

### Não-objetivos

- Gravar o microfone, transcrever, baixar o modelo (próxima entrega desta spec).
- Áudio do sistema, prints, resumo (fase 2).
- Memória (fase 3).

## 3. Solução

```mermaid
flowchart LR
    ICS[ics.js<br/>+ convidados] --> AL[meetingAlerts<br/>+ uid, título, recorrente]
    AL --> OF{notesOffer}
    OF -- ask --> P[Pet pergunta]
    OF -- record --> R[Grava sozinho<br/>'sempre' escolhido antes]
    OF -- null --> X[Nada]
    P --> AN[answerNotes<br/>yes / no / always]
    R --> REC[start_recording<br/>próxima entrega]
    AN --> REC
    REC --> N[notes.rs<br/>note_path + render]
```

- **`ics.js`:** lê `ATTENDEE;CN=...` e guarda só o nome. Convidado sem `CN` fica de fora.
- **`reminders.js`:**
  - `meetingAlerts` passa a devolver `uid`, `title`, `start`, `recurring` e `attendees` em cada aviso;
  - `notesOffer` devolve `null`, `'ask'` ou `'record'`;
  - `notesAnswers` lista as respostas possíveis;
  - `answerNotes` guarda "sempre";
  - `stopAlwaysNotes` desfaz o "sempre".
- **`notes.rs`:** `slug`, `note_path` e `render`, sem microfone nem rede. Ainda não é chamado pelo app; entra com `stop_recording`.

## 4. Regras

| Situação | Resultado |
| --- | --- |
| Notas desligadas (`settings.notes` falso) | Não pergunta |
| Já gravando | Não pergunta |
| Aviso antes e aviso no início da mesma reunião | Pergunta só no primeiro |
| App aberto depois do aviso de antes | Pergunta no aviso do início |
| Reunião recorrente marcada como "sempre" | Grava sem perguntar |
| "Sempre" para reunião avulsa | Recusado |
| "Sim" ou "não" | Vale só para esta reunião |

A escolha "sempre" fica no `state` do pet (`state.notesAlways`, lista de `uid`), no `localStorage`, como o resto do estado.

## 5. Formato da nota

Caminho: `<pasta>/<AAAA-MM-DD>-<slug>.md`. Na colisão: `-2`, `-3`.

```markdown
---
data: 2026-12-29
inicio: "10:00"
participantes: ["Ana", "Silva, Bruno"]
avisei_participantes: true
tags: [reuniao]
origem: desktchi
---

# Planejamento

## Transcrição

- **00:00:05** Bom dia.
- **01:02:10** Fechado.
```

- O slug tira acento e símbolo e corta em 60 caracteres numa palavra. Título vazio vira `reuniao`.
- Título, nomes e falas viram uma linha só. Nomes vão entre aspas, com `"` e `\` escapados.
- Trecho vazio é ignorado. Sem nenhum trecho, a nota diz "_Nada foi transcrito._".
- As chaves seguem a seção 6.3 da RFC, que o Obsidian mostra como propriedades.

## 6. Testes

- `tests/reminders.test.js`: regras da seção 4.
- `tests/ics.test.js`: convidados com e sem `CN`, sem e-mail no resultado.
- `src-tauri/src/notes.rs`: slug, colisão, texto da nota, texto não confiável, transcrição vazia.

## 7. Próxima entrega desta spec

- Comandos `start_recording`, `stop_recording` e `recording_status` no `main.rs` e no `site/demo.js`.
- Configuração "ativar notas" e tamanho do modelo, com download só ao ativar.
- Indicador no pet e na bandeja; clicar no pet para.
- Áudio apagado depois da transcrição, a menos que a pessoa marque para guardar.
- Cenários marcados `@pendente` no `.feature`.
