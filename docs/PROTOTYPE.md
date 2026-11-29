# Protótipo 0.37.0 — CAD paramétrico

A grade do rascunho mostra múltiplos da precisão do mouse (Configurações → Desenho) e acompanha o zoom. O cursor anda nessa precisão, a geometria existente mantém prioridade e Alt libera o cursor. O passo posiciona o ponto sem criar fixações ou vínculos permanentes.

**Mover** abre diretamente o painel com **Modo de movimento**: Livre, Face a face, Aresta a aresta ou Vértice a vértice. O modo Livre usa o manipulador e os campos de translação/rotação. Os demais pedem origem e destino na área 3D e preservam o elemento escolhido para mover; uma referência em uma subpeça pode alinhar o conjunto inteiro. Trocar de modo descarta a prévia anterior e mantém os alvos. Na Montagem, mover uma instância leva seus descendentes; selecionar simultaneamente pai e filho não duplica o movimento. O pivô considera os corpos da hierarquia, incluindo conjuntos sem corpo próprio. O menu Mover da árvore assume o contexto do elemento clicado. Entrar na aba Montagem encerra a edição da peça e converte a seleção de corpos em ocorrências quando a origem está identificada; se houver várias instâncias sem uma origem identificada, selecione a ocorrência na árvore.

Ao pressionar uma seta de medida, um campo flutuante acompanha o cursor. Digite durante o arraste ou depois de soltar; vírgula decimal e unidades são aceitas. A digitação suspende o ajuste pelo mouse. Enter fixa a medida na prévia, Esc restaura o início do gesto e OK conclui o comando. Valores inválidos permanecem visíveis e impedem a confirmação. Esse fluxo cobre extrusão (incluindo os dois lados), arredondamento/chanfro/casca de sólidos, setas de deslocamento/arredondamento/chanfro no rascunho, planos deslocados, seção e eixos/anéis de Mover/Copiar. Nos anéis, valores sem unidade são graus. Extrusões com início deslocado mostram no campo o comprimento desde o início; dois lados usam as posições assinadas de suas extremidades.

**Rótulo**, em Acabamento, adiciona texto à superfície selecionada, plana ou curva. O painel oferece fontes do sistema, negrito, itálico, sublinhado, tamanho, rotação, cor e posição. Arraste o marcador circular para reposicionar; Esc durante o arraste restaura a posição anterior. Superficial conserva o volume e divide a face para colorir as letras; Relevo acrescenta material; Gravação retira material, com profundidade configurável. A projeção segue a normal local e recorta o texto nos limites da face, incluindo furos; pontos singulares e geometrias incompatíveis são recusados. Os contornos ficam no projeto: reabrir, mover, redimensionar ou recolorir não exige a fonte original; mudar texto/fonte/estilo exige uma fonte disponível. O cartão na linha do tempo edita a operação, com prévia, desfazer/refazer. STEP conserva os contornos geométricos e as cores por face no mesmo sólido; texto não é uma anotação STEP editável. Pintura posterior pode substituir as cores do rótulo.

**Transição guiada (legado)** foi retirada da criação e da busca de ferramentas. Projetos existentes continuam abrindo, recalculando e permitindo editar essa operação, que liga duas áreas em planos diferentes. Trajetória Automática cria uma guia cúbica tangente aos planos; Eixo usa uma linha coplanar à entrada e requer centros no mesmo raio/altura, com opção do arco pelo lado oposto; Rascunho permite clicar numa linha/arco e captura a cadeia aberta conectada. A guia deve terminar nos planos das áreas e ser perpendicular a eles nas extremidades. Furos seguem a mesma correspondência da Transição entre perfis. Os rascunhos usados são ocultados ao criar a operação e podem ser mostrados novamente pela árvore.

**Transição entre perfis** usa geratrizes retas por padrão para duas seções. Círculos são repartidos em arcos nas direções dos vértices do outro perfil, evitando torção de costura; a opção de geratrizes permanece editável.

**Transição entre perfis**, na criação de peças, liga uma Área inicial e uma Área final em rascunhos de planos diferentes. Clique nas áreas pelo viewport; o segundo campo é ativado após a primeira escolha. Retângulo para círculo e perfis com furos são suportados. Furos precisam existir nos dois perfis e correspondem inicialmente por ordem de criação; a ligação fica salva por identidade. Se substituir um contorno, edite a operação e use Atualizar correspondência dos furos. Geratrizes retas oferece uma transição regrada. Prévia, desfazer/refazer, parâmetros, persistência e STEP usam o sólido exato.

**Revolução** tem os campos Áreas e Eixo. Ative Áreas e clique em uma ou mais células coplanares, inclusive de outros rascunhos da peça; clicar novamente retira a área. Depois ative Eixo e escolha uma linha coplanar, normal, de referência ou infinita. A linha e as áreas acompanham suas cotas. Os eixos fixos de projetos anteriores permanecem até serem substituídos por uma linha.

**Dividir** tem as entradas Corpo e Plano de divisão. Ative o campo Plano e clique numa face plana, num plano de trabalho visível/na árvore ou num plano da origem. O plano precisa atravessar o interior do corpo para produzir dois lados válidos. OK conserva ambos como corpos independentes e Desfazer desfaz a divisão inteira. Mover o plano de trabalho recalcula os dois lados; editar qualquer cartão da divisão abre seu plano comum.

Na aba Peça, **Casca** substitui a ferramenta Furo. Selecione as faces de entrada e ajuste espessura/direção. **Transpassar (criar duto)** acrescenta **Face de saída**: clique no campo e escolha outra face do mesmo corpo. Sem saída explícita, a ferramenta procura a primeira face oposta única de uma abertura plana; saídas ambíguas ou aberturas curvas exigem seleção explícita. Furos existentes continuam editáveis na linha do tempo.

Ao desenhar, capturar um vértice cria uma **junção forte**; capturar um cruzamento ou o interior de uma curva cria uma **junção fraca**. **F** alterna a força do próximo clique, indicada por um cadeado na prévia. A forte mantém a relação ao editar; a fraca somente conserva o posicionamento inicial. Junções fortes têm ponto/anel verde-azulado; fracas, círculo vazio.

Com Selecionar, clique no vértice: o cadeado **fechado** fortalece uma junção fraca e o **aberto** libera uma forte. A alteração não desloca o desenho e oferece desfazer/refazer. Abrir um canto compartilhado separa os apoios das entidades; uma tangência que exigia esse extremo comum também é liberada. Cotas e outras restrições continuam valendo, e nenhuma dessas ações fixa o vértice no espaço.

Na aba Rascunho, **Dimencionar** (D) substitui o nome Cota. Ao cotar dois elementos, a resolução prefere preservar o mais conectado; em empate, preserva o segundo escolhido e ajusta o primeiro. Ligações fracas não contam como apoio. Restrições já existentes prevalecem sobre essa preferência, que não cria travas permanentes. A ordem dos dois elementos é salva para futuras edições da cota.

Com Selecionar ou Dimencionar sem escolhas pendentes, clique no texto de uma cota existente para selecioná-la. Arraste o texto para reposicioná-lo, soltando para confirmar; a geometria e o valor são preservados. Duplo clique abre o valor, com expressões, unidades e parâmetros; Enter aplica e Esc cancela. Editar mantém o ID da cota. Cotas de referência somente medem a geometria; sua opção de referência pode ser alterada pelo painel de cotas.

**Espelhar** tem dois campos: **Entidades**, com seleção múltipla por cliques, e **Eixo de espelhamento**, com uma linha separada. Clique no campo para direcionar as próximas escolhas. O seletor **Traço** define Normal, Referência ou Infinita nas cópias; Infinita exige somente linhas. As cópias conservam os cantos compartilhados e coincidências internas, sem vínculo com os originais.

**Deslocamento** oferece Normal, Dupla e Simétrica, além do mesmo seletor de traço. Normal aceita distância assinada; Dupla recebe uma distância positiva para cada lado; Simétrica aplica a distância informada igualmente em cada lado. A opção Contorno conectado escolhe a cadeia inteira de linhas/arcos, parando em ramificações; desative-a para copiar somente uma aresta. Nos caminhos, o lado positivo é a esquerda da orientação ordenada; nos círculos/arcos isolados, aumenta o raio. Os cantos da cópia são unidos nos encontros dos suportes deslocados. Se algum lado produzir um raio inválido, nada é criado. OK publica toda a cópia em uma ação de desfazer; Cancelar não altera o documento.

Em Deslocamento, Arredondar e Chanfrar, pressione a ponta da seta e arraste para ajustar a medida. O valor aparece num campo flutuante e também aceita expressões. Mover o cursor sem pressionar não altera a distância; Enter ou OK confirma e Esc cancela. Dupla mostra duas setas, uma por lado. A extrusão usa o mesmo padrão visual e de arraste.

Arredondar e Chanfrar aceitam vários segmentos: todos os cantos entre eles recebem a mesma medida. Encontros colineares e cruzamentos interiores não são cantos. Ramificações ambíguas e cortes que consumiriam um segmento inteiro recusam a operação completa.

A movimentação ocorre na seleção livre: segure e arraste um vértice para deformar o contorno, ou uma aresta para transladá-la. Se a aresta pertence à seleção múltipla, todo o conjunto escolhido se move. A prévia respeita as restrições; apoios fixos impedem movimentos incompatíveis. Soltar confirma numa única ação de desfazer e Esc cancela. A ferramenta Mover e o atalho M foram retirados do rascunho.

Duplo clique em uma entidade seleciona os elementos ligados por apoios compartilhados e restrições dirigentes; ligações fracas e cruzamentos virtuais não ampliam a seleção. Del exclui os elementos selecionados ou a cota selecionada. X alterna Normal/Referência na seleção ou no traço da ferramenta ativa.

Modificar reúne Aparar, Deslocamento, Arredondar, Chanfrar, Espelhar e Dimencionar. Padrão e Restringir ficam temporariamente ocultos. As restrições dos projetos continuam sendo respeitadas e podem ser inspecionadas em Selecionar. Os atalhos só atuam no contexto do rascunho e fora da edição de texto:

| Tecla | Ferramenta |
| --- | --- |
| L / R / C / A | Linha / Retângulo / Círculo / Arco |
| P / G / S | Projetar / Aparar (apagar trecho) / Deslocamento |
| O / H / E | Arredondar / Chanfrar / Espelhar |
| D | Dimencionar |
| X / Del | Alternar Normal/Referência / Excluir seleção |

Fora do rascunho, S continua abrindo a busca. Na seleção livre, o símbolo de centro do círculo exige um vínculo efetivo ao centro; raio e tangência à borda, isoladamente, não o exibem. Durante o desenho, centros de círculos/arcos, centros de polígonos e pontos médios das linhas ganham um vértice imaginário em losango verde. Ele serve de orientação visual e não cria pontos/restrições no documento. As linhas auxiliares das cotas usam o vértice mais próximo do texto para evitar extensões longas.

F alterna a força da junção do vértice selecionado, com a mesma ação do cadeado. Ícones pequenos em preto e verde, visíveis durante o desenho ou no apoio selecionado, indicam perpendicularidade, tangência, ponto médio e centro, incluindo as capturas/prévias correspondentes. Passe o mouse sobre o símbolo para ver seu significado. Os indicadores não modificam as restrições e ficam separados dos cadeados das junções.

**Projetar**, no grupo Criar, captura faces, arestas, arcos e vértices dos componentes e de outros rascunhos visíveis. A origem pode estar em qualquer plano: o cursor seleciona sua posição no modelo e a prévia lilás aparece no plano do rascunho. O painel filtra o tipo e lista todas as escolhas. Clique na origem, na projeção selecionada ou na caixa da lista para retirar uma escolha; clique novamente para adicioná-la. **Finalizar** materializa toda a seleção numa única ação de desfazer; **Cancelar** ou Esc descarta as escolhas. A projeção aparece só como linhas e vértices, também durante a escolha, para não esconder o que está atrás. Contornos fechados, com furos preservados, formam perfis de extrusão ou delimitações de pintura. As referências ficam fixas e servem para captura e cotas, sem atualização associativa posterior ao componente. Círculos/arcos paralelos são exatos; curvas inclinadas usam polilinhas com desvio de 0,01 mm. Malhas oferecem áreas planas conectadas sem diagonais internas. O formato interno é 29, com leitura dos anteriores.

**Arco** escolhe o sentido pelo movimento após o segundo ponto. Percorra os quadrantes no sentido desejado para passar de 180°; mover ligeiramente abaixo do início produz um arco curto horário, sem saltar para uma volta quase completa. A abertura digitada segue esse mesmo sentido.

Na extrusão, a distância inicial é **0 mm**. A seta aparece mesmo sem sólido de prévia: segure sua ponta e arraste, ou digite a distância; Confirmar zero subdivide a face pelo perfil de rascunho, sem acrescentar volume. Exige apoio plano e uma divisão nova; perfis livres e faces inteiras sem contorno divisório mantêm a seta para arraste, mas não permitem confirmar zero. Só áreas podem ser escolhidas, e a área sob o cursor é realçada antes do clique: regiões do rascunho, partes de uma face plana delimitadas pelos rascunhos visíveis, inclusive o lado de fora de um contorno, e faces planas sem desenho. Clique para adicionar ou remover áreas do rascunho no plano de origem, inclusive projetadas. Uma parte de face é escolhida sozinha: ela substitui a seleção anterior, e clicar nela de novo a retira. Se um contorno atravessar a face e o lado de fora ficar dividido em pedaços, os pedaços são uma única área e o realce mostra todos. Traços abertos também delimitam: uma linha que vai de borda a borda divide a face em duas áreas, como se o contorno da face fizesse parte do rascunho. Clicar numa área de outro plano, numa face plana ou num plano de trabalho define o limite da extrusão, conservando os perfis de origem. O recorte usa o plano inteiro, inclusive quando inclinado; limites paralelos à direção são recusados. As referências de limite acompanham suas edições. Todos os perfis escolhidos ficam realçados e usam a mesma distância/operação; OK cria uma única etapa com os prismas unidos, inclusive quando separados. Ao unir uma saliência desenhada sobre uma face com furos, os furos dessa face continuam abertos na nova extrusão, sem impedir ampliar a borda externa.

**Imagem**, em Criar, carrega PNG/JPEG. Escolha dois cantos como num retângulo e confirme com OK. O painel oferece nome, largura/altura em mm, posição X/Y no plano, leitura da posição na peça e transparência de 0 a 100%, inicialmente 50%. Clique na imagem ou no nó **Imagens** para editar; arraste seu interior para mover e os quadrados dos cantos para redimensionar. O gesto funciona tanto no rascunho quanto diretamente na vista da peça, sem selecionar o nó ou a imagem antes; basta pegar um canto para redimensionar. Esses gestos são desfeitos/refeitos pelo histórico. Campos do painel têm prévia e são publicados com OK; Esc/Cancelar descarta a edição pendente. Pixels ficam incorporados no `.3dnator`; a imagem serve de referência visual e não participa de perfis. O carregamento aceita arquivos de até 32 MiB e até 64 MiB de pixels decodificados, com no máximo 8192 pixels por lado.

Na edição da **Peça**, com seleção de faces, passar o mouse sobre um rascunho visível destaca somente a área delimitada sob o cursor. O mesmo ocorre em **Pintar**, antes de clicar: furos ficam sem preenchimento e áreas de desenhos sobrepostos são recortadas em conjunto. No exterior dos contornos, o realce fica limitado ao restante da face. Ocultar o rascunho restaura o destaque normal da face; um corpo à frente impede realçar áreas escondidas. Perfis sem sólido também podem ser realçados na peça, como na Extrusão; Pintar precisa de uma superfície de apoio. O destaque permanece estável ao mover o ponteiro enquanto a consulta seguinte é calculada; sair do canvas ou mudar a vista/cena invalida o realce anterior. O realce é transitório e não modifica o projeto.

**Pintar**, no grupo Acabamento da aba **Peça**, usa o ícone de balde de tinta. O painel tem somente seleção de superfícies e cores, além de OK/Cancelar. Clique para adicionar ou retirar superfícies; duplo clique seleciona todas as faces do corpo. A lista permite retirar escolhas individualmente. Rascunhos visíveis sobre o plano da face delimitam automaticamente a região clicada, inclusive células projetadas, interseções de vários desenhos, furos e o exterior dos contornos. Não é preciso escolher rascunho/área num campo separado.

A paleta tem duas linhas de oito cores predefinidas, seletor RGB e hexadecimal `#RRGGBB`. A cor **Personalizada** conserva seu último valor ao escolher predefinições, cancelar/confirmar, trocar de projeto ou reabrir o aplicativo. A preferência é independente do projeto. A prévia não altera o documento; OK publica toda a seleção numa ação de desfazer/refazer. Pintar um corpo inteiro funciona também com muitas faces e prevalece sobre a cor de uma ocorrência importada.

Ao extrudar um corpo pintado, a cor uniforme continua no resultado. Pinturas localizadas acompanham as faces herdadas e a pintura do apoio se transfere às faces novas da extrusão. Faces que compartilham um nome no histórico podem ser pintadas: o clique identifica a face exata em vez de produzir referência ambígua. A geometria original continua usada nas medidas e no STL. O STEP exporta uma cópia com faces subdivididas nos contornos pintados, conservando cores, furos e volume no mesmo sólido.

O menu de contexto dos rascunhos oferece editar, renomear e excluir. A exclusão recusa perfis ainda usados pelo histórico. Pastas vazias ficam disponíveis para criar peças, rascunhos, corpos e planos pelo contexto; Imagens também oferece carregar referência. Novos nomes seguem o tipo e a sequência de criação: renomear Rascunho 1 para Principal ou excluí-lo não faz o próximo voltar a ser Rascunho 1. Os contadores ficam salvos no projeto.

Rascunhos agora são editados sobre o próprio modelo no viewport CAD, com alinhamento da câmera ao plano, seleção de origem/face e visibilidade na árvore. O refinamento atual organiza a interface por tarefas, com ícones vetoriais, busca por S e painéis padronizados abaixo do controle de vista. Veja [INTERFACE.md](INTERFACE.md) para navegar na nova disposição e gerar capturas de modelo/rascunho.

Este incremento oferece rascunhos com restrições e parâmetros, histórico paramétrico, montagem, folhas técnicas e exportação STEP/STL. Operações de sólidos exigem a feature `occt` e o SDK externo. O histórico paramétrico é salvo no projeto; desfazer/refazer registra as edições da sessão. Pendências conhecidas estão em [ROADMAP.md](../ROADMAP.md).

## Abrir a aplicação

Requer Rust 1.95 ou superior, compilador C/C++ para dependências e bibliotecas de janela/driver gráfico. A validação local usa Rust 1.99.1 em Linux x86_64.

```sh
cargo run -p nator-prototype --features occt --locked
```

A janela começa com um projeto vazio. Use **Inserir suporte em L** ou **Importar STL** para criar uma peça com um corpo. Na árvore, selecione a peça/corpo e use **Construir nesta peça**: importações seguintes acrescentam corpos à definição ativa. **Voltar à montagem** faz a próxima importação criar outra peça.

A árvore permite selecionar, mostrar/ocultar peças e corpos. O menu de contexto dos corpos oferece cor sólida, renomeação e exclusão. Os painéis Mover e Copiar oferecem translação em milímetros e rotação em graus; Medir seleção abre uma janela de medições e informações da malha. O painel lateral Propriedades foi removido. Posições de corpos são locais à peça; posições de instâncias são relativas à montagem. Corpos só podem ser editados na peça ativa em construção; instâncias são posicionadas na montagem. A área 3D permite selecionar geometria, medir e capturar referências de faces e arestas para operações.

Projetos abrem em abas. Cada aba mantém documento, seleção, câmera, contexto e sequência de desfazer/refazer próprios. Há um único conjunto de buffers GPU para a aba ativa. A representação da cena ainda combina malhas das instâncias, sem instanciamento gráfico otimizado.

## Navegação e comandos

- Scroll aproxima/afasta em direção ao cursor.
- Botão do meio arrasta a vista; Shift com botão do meio orbita.
- Botões oferecem vistas frontal, superior, lateral e isométrica, além de enquadramento.
- O seletor **Ortográfica / Perspectiva** muda a projeção da aba. A perspectiva tem campo vertical de 45°; o zoom e o movimento livre usam o plano do alvo. **Enquadrar** recentraliza o modelo. A vista ortográfica é o padrão.
- As sombras opcionais (desligadas por padrão) podem ser ativadas pela opção **Sombras**, aplicando sombreamento direcional nas faces opostas e projeção suave de contato no plano de apoio.
- O cubo de navegação possui faces, arestas e cantos clicáveis; X/Y/Z acompanham a câmera.
- Ctrl+S salva; Ctrl+Z desfaz; Ctrl+Shift+Z ou Ctrl+Y refazem. Campos de texto conservam seu próprio desfazer.
- As operações concluídas são atômicas e a sequência guarda até 100 ações, compartilhando as malhas entre snapshots.
- Ao fechar uma aba modificada ou encerrar a aplicação, o editor oferece Salvar, Descartar ou Cancelar.

A composição da cena e a preparação CPU dos buffers ocorrem em segundo plano. A interface só faz o upload para a GPU. Enquanto uma tarefa estiver ativa, as edições ficam desabilitadas; navegação e troca de abas continuam disponíveis. Resultados de importação e cena identificam a aba e a revisão que os originaram.

## Espelhamento de conjuntos

Selecione uma instância na árvore e use **Espelhar componente** no menu de contexto. Escolha o plano principal e seu deslocamento, em coordenadas do pai da instância, e confirme com **OK**. O comando cria uma cópia independente de todo o conjunto, incluindo subpeças aninhadas, corpos ocultos e grupos internos. Componentes que compartilhavam uma definição continuam compartilhando a definição nova dentro da cópia. Os grupos do nível externo conservam seus membros originais.

Sólidos recebem uma operação final de espelhamento no histórico de cada definição clonada e continuam editáveis por parâmetros; malhas são refletidas diretamente. A visibilidade dos resultados é preservada. Uma falha em qualquer subpeça cancela a operação inteira. Desfazer/refazer trata a criação do conjunto espelhado como uma única ação.

## Salvar e recuperar

As folhas técnicas de contextos exclusivamente sólidos usam remoção de linhas ocultas no B-rep, com oclusão conjunta entre corpos. Curvas projetadas são discretizadas a 0,01 mm; a malha de exibição não determina as linhas da vista. A legenda indica **HLR DO B-REP** ou **VISTAS DERIVADAS DA MALHA** para contextos com malhas. Cortes de sólidos vêm da interseção com o B-rep, usando o mesmo controle de desvio e preservando furos internos. Corpos distintos são hachurados separadamente; cortes de contextos com malhas continuam aproximados e identificados. O cálculo preciso limita a folha a vinte mil faces e quinhentos mil segmentos projetados. Cada folha aceita A–A e até sete cortes adicionais com identificadores estáveis; a origem e a normal do plano são editáveis. O layout distribui as vistas sem alterar a escala; se não couberem, reduza a escala ou use A3. Orientação retrato/paisagem e PNG de 72 a 300 DPI são configurações da folha.

**Salvar** e **Salvar como…** usam diálogos nativos. O arquivo `.3dnator` contém definições, corpos de malha e sólidos com B-rep, nomes de faces, rascunhos, parâmetros, histórico, montagem, grupos e folhas técnicas. O arquivo importado de origem pode ser movido ou apagado após o salvamento. A versão interna é 19, independente da versão do aplicativo, com migração de projetos anteriores.

A gravação temporária é validada antes de substituir o projeto anterior. A recuperação é gravada separadamente, após dois segundos de inatividade e disponibilidade da thread de trabalho, e é oferecida ao iniciar a aplicação. Uma cópia recuperada precisa ser salva explicitamente; cópias que não interessam podem ser excluídas na própria janela, com confirmação. `NATOR_RECOVERY_DIR` permite escolher o diretório das cópias.

Detalhes e limites estão em [PROJECT_FORMAT.md](PROJECT_FORMAT.md). O arquivo inclui uma miniatura isométrica, mostrada na janela de recuperação, e as casas decimais de exibição do documento. A câmera persistida ainda não faz parte do arquivo. A câmera, incluindo a projeção, é mantida por aba durante a sessão. Desfazer/refazer começa vazio ao reabrir.

## Importar e exportar STL

A importação aceita STL ASCII e binário, com até 128 MiB e dois milhões de triângulos; depois da leitura, o painel **Inserir malha STL** mostra as dimensões lidas e pede a unidade do arquivo (mm, cm, m, in ou fator personalizado) antes de inserir o corpo. Malhas abertas são aceitas como referência. Vértices não finitos, triângulos degenerados e arquivos incompletos são rejeitados, sem reparo automático.

O diálogo **Exportar STL** oferece corpo, corpos da peça, cada definição uma vez, montagem em um arquivo ou todas as ocorrências. Mostra dimensões, triângulos, arquivos e tamanho antes de gravar, com qualidade rascunho/padrão/alta ou tolerâncias personalizadas. Arquivos separados usam coordenadas locais da peça; exportações conjuntas e de ocorrências usam posições de montagem. Os nomes combinam peça e corpo, com sufixos para evitar sobrescrita. O menu de contexto de um corpo ou peça na árvore oferece **Exportar STL…** e já abre esse escopo; para peças, cada corpo visível da definição gera um arquivo próprio. STL não transporta cores.

O STL binário verifica a quantização f32, fechamento local de arestas, orientação e volume positivo. Não detecta todos os defeitos de impressão, como auto-interseções ou cascas sobrepostas. Sólidos são tessellados a partir do B-rep para exportação, independentemente da malha de exibição. Malhas importadas continuam sendo malhas, sem conversão automática para sólidos.

## Ensaios sem janela

```sh
cargo run -p nator-prototype --no-default-features --locked -- --validate-project target/project-check/run-001
cargo run -p nator-prototype --no-default-features --locked -- --inspect-project target/project-check/run-001/support.3dnator
```

O diretório deve ser novo. O ensaio cria uma peça com dois corpos, aplica posições locais/de montagem, salva o projeto, exercita desfazer/refazer, grava recuperação, remove o STL original, reabre e exporta um corpo. Gera `report.json`, `support.3dnator`, `recovery.3dnator` e `body.stl`.

A CLI anterior de STL continua disponível:

```sh
cargo run -p nator-prototype --no-default-features --locked -- --export-reference reference.stl
cargo run -p nator-prototype --no-default-features --locked -- --inspect reference.stl
```

Capturas reais usando o mesmo renderizador/composição da aplicação, sem servidor gráfico:

```sh
cargo run -p nator-prototype --locked -- --render-preview target/project-check/solid.png
cargo run -p nator-prototype --locked -- --render-perspective-preview target/project-check/perspective.png
cargo run -p nator-prototype --locked -- --render-project-preview target/project-check/run-001/support.3dnator target/project-check/editor.png
```

Os PNGs devem ter destinos novos. As capturas do renderizador verificam superfície, triangulação e transparência na projeção escolhida. A captura da interface carrega o projeto, seleciona seu primeiro corpo e acrescenta uma aba auxiliar vazia apenas para a visualização; a captura de modelo preserva os rascunhos visíveis sem abrir a edição. `--render-sketch-preview` abre o primeiro rascunho sobre o modelo no mesmo viewport, alinhando a câmera ao plano. Não modifica o projeto de origem nem grava recuperação. Essas capturas não substituem o teste interativo de teclado, mouse ou diálogos do sistema.

## Medições de leveza

```sh
cargo run --release -p nator-prototype --features occt -- --benchmark target/bench/run-001
NATOR_BENCH_GPU=high cargo run --release -p nator-prototype --features occt -- --benchmark target/bench/run-002
```

Mede abertura de projeto, preparação da cena, envio à GPU, tempo de quadro em órbita contínua e memória (RSS atual e pico, no Linux) nos cenários de peça simples, malha STL importada de 1 milhão de triângulos e 400 instâncias, além do recálculo paramétrico quando o OCCT está habilitado. Cada cenário roda em um processo filho, para que o pico de memória seja por cenário. A GPU integrada é preferida por padrão; `NATOR_BENCH_GPU=high` escolhe a dedicada. O relatório inclui CPU, memória total, adaptador, driver e perfil de compilação. Resultados em [VALIDATION.md](VALIDATION.md).

## OCCT e STEP

O SDK OCCT continua opcional e externo. A ponte usa CMake e bibliotecas compartilhadas OCCT 7.x ou 8.x (alvo 7.6 a 8.0), com API Rust própria. Configure `OpenCASCADE_DIR` para a pasta de `OpenCASCADEConfig.cmake`, ou `CMAKE_PREFIX_PATH` para o prefixo de instalação, além do caminho de bibliotecas do sistema. No Windows, a pasta dos DLLs precisa estar no PATH.

A ponte foi compilada e validada no Linux com OCCT 8.0.2 (SDK compilado a partir da tag oficial `V8_0_2`) e com OCCT 7.9.3 (pacote `opencascade` do Arch). Em Arch Linux, `sudo pacman -S opencascade` instala um SDK compatível. Sem acesso de administrador, o pacote oficial ou um build local pode ser instalado em uma pasta local e indicado por `OpenCASCADE_DIR` (`<prefixo>/lib/cmake/opencascade`) e `LD_LIBRARY_PATH` (`<prefixo>/lib`), desde que as dependências do pacote já estejam instaladas no sistema.

A receita prevista para Ubuntu 24.04 usa `cmake`, `libocct-data-exchange-dev` e `libocct-modeling-algorithms-dev` (OCCT 7.6). O workflow Windows usa conda-forge com `occt>=7.8,<9`, CMake e MSVC. A geração da pré-release `0.3.0-alpha.1` aprovou testes e ensaios CLI nas duas plataformas, além do pacote Flatpak no runtime e da instalação silenciosa do EXE. Evidências e limites em [VALIDATION.md](VALIDATION.md). A interação em janela nativa Windows permanece pendente.

```sh
cargo run -p nator-prototype --no-default-features --features occt --locked -- --validate validation-output/occt-run-001
cargo run -p nator-prototype --no-default-features --features occt --locked -- --validate-part validation-output/part-001
cargo test -p nator-kernel -p nator-commands --features occt --locked
```

`--validate` verifica volumes, cortes, chanfro/arredondamento e ida e volta STEP/STL com primitivas. `--validate-part` executa o critério de entrega da etapa 2 com comandos do documento: suporte em L cotado por parâmetros, extrusão, furo, arredondamento, alteração das cotas com recálculo, desfazer/refazer, salvar, reabrir e exportar STEP e STL, conferindo volume analítico, dimensões e topologia da malha. Os testes com `--features occt` cobrem a nomeação estável de faces e as referências do histórico.

A importação STEP usa XCAF para preservar nomes, hierarquia, definições compartilhadas, posições e cores sólidas por corpo ou ocorrência. Na construção, as raízes entram como subpeças independentes da peça ativa. O projeto guarda os B-reps e as malhas, sem vínculo com o arquivo STEP. Faces importadas recebem nomes posicionais estáveis, porque a importação não é recalculada. Sólidos reprovados pelo `BRepCheck_Analyzer` (como B-splines cujas curvas paramétricas só se cruzavam dentro da tolerância de origem, que o STEP não guarda) passam por um reparo `ShapeFix_Shape` aceito só se o sólido ficar válido com as mesmas faces, na mesma ordem, e o mesmo volume; senão entram como lidos, e a interface avisa quais corpos ficaram sem verificação. Operações sobre eles validam o próprio resultado; posicionar e espelhar, por serem isometrias, não repetem a verificação.

O diálogo de exportação oferece STEP por corpo, peça ou montagem visível. Os menus de contexto de corpos e peças também oferecem **Exportar STEP…**, sugerindo o nome do elemento clicado. A exportação usa B-reps precisos e mantém cores sRGB por face, regiões pintadas e definições compartilhadas. Contornos de pintura, incluindo furos e sobreposições, subdividem as superfícies numa cópia costurada do sólido, com validade, fechamento e volume conferidos; a geometria e as referências do projeto permanecem intactas. Pintura explícita prevalece sobre a cor da ocorrência; superfícies sem pintura conservam a herança da montagem. Corpos próprios de uma peça que também tem subpeças podem aparecer como componentes sólidos no STEP. Raízes posicionadas podem receber um contêiner para separar a transformação da definição. Malhas visíveis no escopo geram erro explícito: use STL ou selecione apenas sólidos. A importação no documento ainda conserva somente cores uniformes de corpo/ocorrência; cores por face são suportadas nesta etapa na exportação. Materiais, superfícies abertas e STEP com arquivos externos não são suportados.

```sh
cargo run -p nator-prototype --no-default-features --features occt --locked -- --validate-step target/step-check/run-001
```

Sem o SDK e a feature `occt`, CAD/STEP falham explicitamente; não há núcleo simulado.

## Verificações e plataformas

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

Resultados locais e limitações estão em [VALIDATION.md](VALIDATION.md). A CI inclui Rust e o ciclo de projeto em Linux/Windows, além dos jobs OCCT; os workflows estão preparados e ainda não foram executados remotamente. Não foi possível testar os diálogos nativos nem a janela interativa por falta de acesso ao compositor/servidor X. A captura real de interface usa renderização por software.

## Dependências

O código próprio usa MIT; as dependências mantêm suas licenças, listadas inicialmente em [THIRD_PARTY.md](../THIRD_PARTY.md). O SDK OCCT não está incorporado ao repositório. Os avisos/textos das dependências ainda precisam integrar o empacotamento de binários.

O lock mantém `clipboard-win` 5.4.1, marcado como yanked no índice do cache offline. Essa cadeia deve ser atualizada e validada antes de distribuir Windows. O terminal continua sem acesso de rede para obter novas versões ou instalar OCCT.

Copiar componentes usa prévia e confirmação: tipo compartilhado/independente e padrões linear/circular por ícones no painel; cópias simples preservam a hierarquia e a cor da ocorrência. Os modos de movimento também usam ícones. Pintar usa o mesmo seletor com contagem e limpeza da Extrusão.
