# 006 - Ajuda durante o dia

- **Status:** Em andamento
- **Autor:** AndreLucasrs
- **Data:** 2026-12-30
- **RFC relacionada:** [RFC 001](../rfc/001-notas-e-memoria-de-reunioes.md), seção 6.4 ("antes da reunião seguinte"), adiantada sem a memória
- **Specs relacionadas:** [001](001-notas-do-microfone.md), [002](002-resumo-e-esboco.md)
- **BDD:** [006-ajuda-durante-o-dia.feature](006-ajuda-durante-o-dia.feature)

## 1. Contexto e problema

O pet já fala por conta própria em três momentos: pausa, aviso de reunião e "tomo notas?". Ele não usa o que já sabe: as notas, com tarefas abertas, e o calendário do dia. A fase 3 da RFC prevê mostrar "o que ficou aberto" antes da reunião seguinte, a partir da memória. Esta spec entrega isso antes, lendo direto as notas, e acrescenta um resumo do dia.

Os números 003 a 005 ficam para as specs que a RFC já reservou.

## 2. Objetivos e não-objetivos

### Objetivos

- Três níveis, escolhidos pela pessoa: só pausas e avisos; também o que ficou aberto antes da reunião (padrão); também um resumo do dia.
- Antes da reunião: tarefas `- [ ]` da última nota de uma reunião com o mesmo título.
- Resumo do dia: uma vez, a partir das 7 h, com reuniões que faltam, primeira hora livre até as 18 h e, com o nome preenchido, tarefas abertas com o nome da pessoa.
- "Não mostrar mais isto" em cada tipo de ajuda.
- Nada sai do computador e nenhum modelo é chamado.

### Não-objetivos

- Busca na memória (fase 3); quando ela existir, `proactive.js` passa a ler dela.
- Lembrete de tarefa esquecida, fim do dia, intervalo entre reuniões: ficam para depois.
- Horário de trabalho configurável: 7 h e 18 h são fixos nesta versão.

## 3. Solução

```mermaid
flowchart LR
    ICS[ics.js<br/>+ duração] --> P[proactive.js]
    N[(Pasta das notas)] --> D[digest.rs<br/>notes_digest]
    D --> P
    P -->|meetingContext| A[Aviso de reunião<br/>e pergunta das notas]
    P -->|dailyBrief| B[Resumo do dia<br/>OK / Não mostrar mais]
```

- **`ics.js`** lê `DTEND` e `DURATION`. Sem fim, a reunião conta como 30 minutos. Cada ocorrência de uma reunião recorrente tem a duração da primeira.
- **`digest.rs`** lê as 200 notas mais novas da pasta (por nome, que começa com a data), ignora arquivos acima de 1 MB e as cópias `-resumo.md`, e devolve título, data e tarefas abertas com dono. Só lê, só da pasta das notas.
- **`proactive.js`** decide o que dizer, sem DOM nem Tauri. `pet.js` só mostra, com `textContent`.
- **Leitura das notas:** no máximo a cada 5 minutos, e de novo logo depois de salvar uma nota. Com o nível desligado, as notas nem são lidas.
- **Quando o resumo não aparece:** gravando, andando pela tela, com aviso na tela, com o calendário com erro, ainda ovo, ou com a pessoa ausente há mais de 1 minuto.
- **Novo ovo** mantém as escolhas da pessoa: "sempre tomar notas" e "não mostrar mais isto".

## 4. Testes

- `tests/proactive.test.js`: contexto da última reunião, nada a dizer, desligar um tipo, hora livre, resumo uma vez por dia e a partir das 7 h, sem nome.
- `tests/pet.test.js`: contexto no aviso, nível desligado não lê notas, resumo com "não mostrar mais", novo ovo mantém as escolhas.
- `tests/ics.test.js`: `DTEND`, `DURATION` e o padrão de 30 minutos.
- `src-tauri/src/digest.rs`: título, data, tarefas, data pelo nome do arquivo, pasta.
