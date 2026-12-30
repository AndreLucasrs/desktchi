# language: pt
@spec-006
Funcionalidade: Ajuda durante o dia
  Para a pessoa que usa o Desktchi
  Quero que o pet lembre o que ficou aberto e como está o meu dia
  Para chegar nas reuniões sabendo o que falta

  @006-01
  Cenário: O que ficou aberto antes da reunião
    Dado o nível "também o que ficou aberto"
    E a nota de "Planejamento" de 22/12 com "preparar o roteiro" para Carlos em aberto
    Quando chega o aviso do "Planejamento" de hoje
    Então o pet mostra "Still open from Dec 22: Carlos: roteiro"

  @006-02
  Cenário: Nível desligado não lê as notas
    Dado o nível "só pausas e avisos"
    Quando chega o aviso de uma reunião
    Então as notas não são lidas

  @006-03
  Cenário: Resumo do dia uma vez
    Dado o nível "também um resumo do dia" e o nome "Carlos"
    Quando a pessoa usa o computador pela primeira vez depois das 7 h
    Então o pet mostra as reuniões que faltam, a primeira hora livre e as tarefas de Carlos
    E não mostra de novo no mesmo dia

  @006-04
  Cenário: Não mostrar mais
    Dado o resumo do dia na tela
    Quando a pessoa escolhe "Don't show this again"
    Então o resumo do dia não aparece nos dias seguintes
    E um novo ovo não desfaz essa escolha
