//! Árvore do projeto: Peças, Rascunhos (de referência) e Origem, sob a barra de título
//! Projeto; cada peça → Corpos, Subpeças, Rascunhos, Planos e Origem (oculta por padrão). Os
//! nós têm visibilidade própria, gravada no documento e com desfazer; a efetiva combina a dos
//! nós acima, e um nó oculto por um ancestral aparece esmaecido. O lápis de uma peça entra na
//! edição dela.
//! Pastas vazias permanecem acessíveis para criar elementos pelo menu de contexto.
//!
//! Desenhar a árvore só colhe intenções; o editor as aplica depois (`Editor::tree`).
use super::{
    browser,
    icons::{self, Icon},
    *,
};
use nator_document::{Folder, Instance, SheetRecord, WorkPlaneId, WorkPlaneRecord};

/// Intenção escolhida na árvore neste quadro.
pub(super) enum Intent {
    Select(Selection),
    Command(Box<Command>),
    Menu(browser::MenuAction),
    /// Entra na edição da peça e abre o nó dela.
    /// Peça, nó da árvore e caminho de instâncias da ocorrência a editar.
    EditPart(PartId, egui::Id, Vec<InstanceId>),
    LeavePart,
    EditSketch(PartId, SketchId),
    /// Plano de trabalho clicado: vale como escolha quando um seletor de suporte está aberto.
    PickWorkPlane(WorkPlaneId),
    /// Reabre o plano de trabalho no painel do plano deslocado.
    EditWorkPlane(WorkPlaneId),
    EditReference(SketchId),
    DeleteSketch(SketchId),
    NewInFolder(Folder),
    EditImage(nator_document::ImageId),
    NewImage(Option<PartId>),
    ToggleSection,
    OpenSection,
    RemoveSection,
    OpenDrawing(Box<SheetRecord>),
    /// Peça ou subpeça solta numa pasta Referências (do projeto, `destination` vazio, ou de
    /// uma peça) ou referência solta sobre uma peça: caminhos das ocorrências na árvore.
    MoveToReferences {
        source: Vec<InstanceId>,
        destination: Option<Vec<InstanceId>>,
    },
}

/// O que está sendo arrastado na árvore; a peça sob o cursor recebe ao soltar. A instância
/// leva o caminho da ocorrência (da raiz até ela), pois a mesma subpeça pode aparecer sob
/// vários pais.
#[derive(Clone)]
enum Dragged {
    Body(BodyId),
    Instance(Vec<InstanceId>),
}

/// Rolagem da árvore enquanto um corpo ou componente é arrastado. O `ScrollArea` do egui
/// ignora a roda do mouse durante qualquer arrasto, o que impedia levar o item até um nó
/// fora da vista. Chamada dentro da área de rolagem: a roda continua valendo e o cursor
/// perto da borda de cima ou de baixo rola sozinho, mais rápido quanto mais perto.
pub(super) fn scroll_while_dragging(ui: &egui::Ui) {
    if !egui::DragAndDrop::has_payload_of_type::<Dragged>(ui.ctx()) {
        return;
    }
    let visible = ui.clip_rect();
    let Some(pointer) = ui
        .ctx()
        .pointer_latest_pos()
        .filter(|p| visible.x_range().contains(p.x))
    else {
        return;
    };
    let mut delta = 0.;
    if visible.contains(pointer) {
        delta += ui.input(|i| i.smooth_scroll_delta.y);
    }
    delta += edge_scroll(visible.y_range(), pointer.y);
    if delta != 0. {
        ui.scroll_with_delta(egui::vec2(0., delta));
        ui.ctx().request_repaint();
    }
}

/// Deslocamento por quadro da rolagem automática: positivo sobe o conteúdo visível (o
/// cursor perto do topo), negativo desce. Começa a 32 px da borda e continua além dela.
fn edge_scroll(range: egui::Rangef, y: f32) -> f32 {
    const ZONE: f32 = 32.;
    const FASTEST: f32 = 18.;
    let depth = if y < range.min + ZONE {
        (range.min + ZONE - y) / ZONE
    } else if y > range.max - ZONE {
        -(y - (range.max - ZONE)) / ZONE
    } else {
        return 0.;
    };
    depth.clamp(-1.5, 1.5) * FASTEST
}

pub(super) struct Tree<'a> {
    document: &'a Document,
    tab: &'a Tab,
    menu: &'a browser::MenuContext,
    busy: bool,
    /// Painel de corte em edição (realça a análise na árvore).
    section_open: bool,
    /// Caminho da peça cuja pasta Referências está sendo desenhada: o cabeçalho da pasta
    /// é desenhado logo após a definição, antes dos nós internos.
    references_owner: Option<Vec<InstanceId>>,
    /// Item selecionado a levar à vista neste quadro: a seleção mudou desde o último quadro
    /// desenhado, então os ancestrais foram abertos e a linha dele rola até aparecer.
    reveal: Option<Selection>,
    /// A linha de `reveal` já foi rolada para a vista neste quadro.
    scrolled: bool,
    /// Algum nó ainda anima a abertura: as linhas abaixo dele ainda não estão no lugar final.
    animating: bool,
    pub intents: Vec<Intent>,
}

/// Estado da revelação da seleção, por aba: a seleção já tratada e se a rolagem ainda está
/// pendente (a abertura dos nós é animada e move a linha por alguns quadros).
#[derive(Clone, Default)]
struct RevealState {
    handled: Vec<Selection>,
    pending: bool,
}

impl<'a> Tree<'a> {
    fn images(&mut self, ui: &mut egui::Ui, owner: Option<PartId>, path: &[u64]) {
        let images = self
            .document
            .images()
            .iter()
            .filter(|i| self.document.sketch_part(i.sketch) == owner)
            .collect::<Vec<_>>();
        if images.is_empty() {
            return;
        }
        self.node(
            ui,
            self.id(("images", owner.map(|p| p.0), path)),
            true,
            |tree, ui| {
                let response = icons::entry(
                    ui,
                    Icon::Image,
                    &format!("{} ({})", text(T::ImagesFolder), images.len()),
                    false,
                );
                response.context_menu(|ui| {
                    if ui
                        .add_enabled(!tree.busy, egui::Button::new(text(T::ImageLoad)))
                        .clicked()
                    {
                        tree.intents.push(Intent::NewImage(owner));
                        ui.close();
                    }
                });
                response.clicked()
            },
            |tree, ui| {
                for image in &images {
                    tree.leaf(ui, |tree, ui| {
                        if tree.eye(ui, image.visible, true) {
                            let mut image = (*image).clone();
                            image.visible = !image.visible;
                            tree.intents.push(Intent::Command(Box::new(
                                Command::UpdateReferenceImage { image },
                            )));
                        }
                        let response = icons::entry_styled(
                            ui,
                            Icon::Image,
                            &image.name,
                            false,
                            !image.visible,
                        );
                        if response.clicked() && !tree.busy {
                            tree.intents.push(Intent::EditImage(image.id));
                        }
                        response.context_menu(|ui| {
                            if ui
                                .add_enabled(
                                    !tree.busy,
                                    egui::Button::new(text(T::EditFeatureShort)),
                                )
                                .clicked()
                            {
                                tree.intents.push(Intent::EditImage(image.id));
                                ui.close();
                            }
                            if ui
                                .add_enabled(!tree.busy, egui::Button::new(text(T::DeleteFeature)))
                                .clicked()
                            {
                                tree.intents.push(Intent::Command(Box::new(
                                    Command::RemoveReferenceImage { id: image.id },
                                )));
                                ui.close();
                            }
                        });
                    });
                }
            },
        );
    }
    fn folder_menu(&mut self, response: &egui::Response, folder: Folder) {
        let label = match folder {
            Folder::Parts | Folder::Subparts(_) => T::NewPartMenu,
            Folder::ReferenceSketches | Folder::Sketches(_) => T::NewSketch,
            Folder::WorkPlanes(_) => T::OffsetPlane,
            Folder::Bodies(_) => T::Extrude,
            _ => return,
        };
        response.context_menu(|ui| {
            if ui
                .add_enabled(
                    !self.busy && self.tab.sketch_edit.is_none(),
                    egui::Button::new(text(label)),
                )
                .clicked()
            {
                self.intents.push(Intent::NewInFolder(folder));
                ui.close();
            }
        });
    }
    fn sketch_menu(&mut self, response: &egui::Response, record: &nator_document::SketchRecord) {
        response.context_menu(|ui| {
            ui.add_enabled_ui(!self.busy, |ui| {
                if ui.button(text(T::EditFeatureShort)).clicked() {
                    if let Some(part) = self.document.sketch_part(record.id) {
                        self.intents.push(Intent::EditSketch(part, record.id));
                    } else {
                        self.intents.push(Intent::EditReference(record.id));
                    }
                    ui.close();
                }
                if ui.button(text(T::RenameFeature)).clicked() {
                    self.intents.push(Intent::Menu(browser::MenuAction::Rename(
                        browser::RenameTarget::Sketch(record.id),
                        record.sketch.name.clone(),
                    )));
                    ui.close();
                }
                // Rascunhos antigos sobre faces ganham as linhas da face sob pedido.
                if self.document.sketch_part(record.id).is_some()
                    && ui.button(text(T::AddFaceLines)).clicked()
                {
                    self.intents
                        .push(Intent::Command(Box::new(Command::AddFaceLines {
                            id: record.id,
                        })));
                    ui.close();
                }
                if ui.button(text(T::DeleteFeature)).clicked() {
                    self.intents.push(Intent::DeleteSketch(record.id));
                    ui.close();
                }
            });
        });
    }
    pub fn new(
        document: &'a Document,
        tab: &'a Tab,
        menu: &'a browser::MenuContext,
        busy: bool,
        section_open: bool,
    ) -> Self {
        Self {
            document,
            tab,
            menu,
            busy,
            section_open,
            references_owner: None,
            reveal: None,
            scrolled: false,
            animating: false,
            intents: Vec::new(),
        }
    }

    /// Leva a seleção à vista: ao mudar, abre os nós que contêm o item selecionado; a linha
    /// dele rola até aparecer enquanto os nós terminam de abrir (`reveal_row`). Só o último
    /// item selecionado conduz a rolagem. O usuário continua livre para recolher nós depois.
    fn begin_reveal(&mut self, ui: &egui::Ui) {
        let key = self.id("reveal");
        let mut state = ui
            .ctx()
            .data_mut(|d| d.get_temp::<RevealState>(key))
            .unwrap_or_default();
        if state.handled != self.tab.selected {
            state.handled = self.tab.selected.clone();
            state.pending = self.tab.selection.is_some();
            if let Some(target) = self.tab.selection {
                for node in self.nodes_to_open(target) {
                    let mut collapsing =
                        egui::collapsing_header::CollapsingState::load_with_default_open(
                            ui.ctx(),
                            node,
                            false,
                        );
                    collapsing.set_open(true);
                    collapsing.store(ui.ctx());
                }
            }
        }
        if state.pending {
            self.reveal = self.tab.selection;
        }
        ui.ctx().data_mut(|d| d.insert_temp(key, state));
    }

    /// Fecha a revelação quando a abertura dos nós terminou (ou a linha não existe).
    fn end_reveal(&mut self, ui: &egui::Ui) {
        if self.reveal.is_none() || self.animating {
            return;
        }
        let key = self.id("reveal");
        ui.ctx().data_mut(|d| {
            if let Some(state) = d.get_temp::<RevealState>(key) {
                d.insert_temp(
                    key,
                    RevealState {
                        pending: false,
                        ..state
                    },
                );
            }
        });
    }

    /// Rola até a linha do item selecionado que está sendo revelado, uma vez por quadro.
    fn reveal_row(&mut self, response: &egui::Response, item: Selection) {
        if self.reveal == Some(item) && !self.scrolled {
            self.scrolled = true;
            response.scroll_to_me(None);
        }
    }

    /// Nós (peças e pastas) que precisam estar abertos para mostrar o item. Percorre todas
    /// as ocorrências da peça dona, pois uma subpeça pode aparecer sob vários pais.
    fn nodes_to_open(&self, target: Selection) -> Vec<egui::Id> {
        fn walk(
            tree: &Tree,
            target: Selection,
            path: &mut Vec<u64>,
            instance: &Instance,
            out: &mut Vec<egui::Id>,
        ) -> bool {
            let document = tree.document;
            let Some(part) = document.part(instance.part) else {
                return false;
            };
            if part.reference || path.len() > 64 {
                // Referência é linha sem filhos: só importa se ela mesma for o alvo.
                return target == Selection::Instance(instance.id);
            }
            let mut found = false;
            let mut inner = Vec::new();
            for child in document
                .instances()
                .iter()
                .filter(|i| i.parent == Some(part.id))
            {
                path.push(child.id.0);
                let mut below = Vec::new();
                if walk(tree, target, path, child, &mut below) {
                    let reference = document.part(child.part).is_some_and(|p| p.reference);
                    let folder = if reference {
                        "part-references"
                    } else {
                        "subparts"
                    };
                    below.push(tree.id((folder, &path[..path.len() - 1])));
                    inner.extend(below);
                    found = true;
                }
                path.pop();
            }
            match target {
                Selection::Body { part: owner, .. } if owner == part.id => {
                    inner.push(tree.id(("bodies", &*path)));
                    found = true;
                }
                Selection::Instance(id) if id == instance.id => found = true,
                _ => {}
            }
            if found {
                // O nó da própria peça só precisa abrir se o alvo estiver dentro dela.
                if target != Selection::Instance(instance.id) {
                    inner.push(tree.id(("part", &*path)));
                }
                out.extend(inner);
            }
            found
        }
        let document = self.document;
        let mut out = Vec::new();
        for root in document.instances().iter().filter(|i| i.parent.is_none()) {
            let mut below = Vec::new();
            if walk(self, target, &mut vec![root.id.0], root, &mut below) {
                let reference = document.part(root.part).is_some_and(|p| p.reference);
                below.push(self.id(if reference { "imported" } else { "parts" }));
                out.extend(below);
            }
        }
        out
    }

    fn id(&self, key: impl std::hash::Hash + std::fmt::Debug) -> egui::Id {
        egui::Id::new(("project_tree", self.tab.id, key))
    }

    /// Olho da visibilidade própria do nó.
    fn eye(&self, ui: &mut egui::Ui, visible: bool, enabled: bool) -> bool {
        ui.add_enabled_ui(enabled && !self.busy, |ui| {
            icons::tree_button(
                ui,
                if visible { Icon::Eye } else { Icon::EyeOff },
                text(T::Visibility),
                false,
            )
        })
        .inner
        .clicked()
    }

    /// Marca de isolamento na ponta direita da linha da instância isolada.
    fn isolation_badge(&self, ui: &egui::Ui, response: &egui::Response, instance: InstanceId) {
        if self
            .tab
            .view
            .isolated
            .as_ref()
            .is_some_and(|set| set.contains(&instance))
        {
            badge(ui, response, T::IsolatedBadge);
        }
    }

    /// Nó recolhível: a seta e o clique no rótulo (quando `header` devolve verdadeiro)
    /// abrem e fecham o corpo.
    fn node(
        &mut self,
        ui: &mut egui::Ui,
        id: egui::Id,
        default_open: bool,
        header: impl FnOnce(&mut Self, &mut egui::Ui) -> bool,
        body: impl FnOnce(&mut Self, &mut egui::Ui),
    ) {
        let state = egui::collapsing_header::CollapsingState::load_with_default_open(
            ui.ctx(),
            id,
            default_open,
        );
        let openness = state.openness(ui.ctx());
        if state.is_open() && openness < 1. {
            self.animating = true;
        }
        let mut toggle = false;
        let mut response = state.show_header(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 2.;
            toggle = header(self, ui);
        });
        if toggle {
            response.toggle();
        }
        response.body(|ui| body(self, ui));
    }

    /// Linha sem filhos, alinhada às que têm seta.
    fn leaf<R>(&mut self, ui: &mut egui::Ui, add: impl FnOnce(&mut Self, &mut egui::Ui) -> R) -> R {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.;
            ui.add_space(ui.spacing().indent);
            add(self, ui)
        })
        .inner
    }

    /// Pasta com visibilidade própria; o corpo recebe a visibilidade efetiva. Vazia, não é
    /// exibida.
    #[allow(clippy::too_many_arguments)]
    fn folder(
        &mut self,
        ui: &mut egui::Ui,
        id: egui::Id,
        folder: Folder,
        icon: Icon,
        label: String,
        parent_shown: bool,
        empty: bool,
        body: impl FnOnce(&mut Self, &mut egui::Ui, bool),
    ) {
        let visible = self.document.folder_visible(folder).unwrap_or(true);
        let shown = parent_shown && visible;
        // Pasta sem filhos não aparece: ela surge quando recebe o primeiro item.
        if empty {
            return;
        }
        self.node(
            ui,
            id,
            true,
            |tree, ui| {
                if tree.eye(ui, visible, true) {
                    tree.intents
                        .push(Intent::Command(Box::new(Command::SetFolderVisibility {
                            folder,
                            visible: !visible,
                        })));
                }
                let response = icons::entry_styled(ui, icon, &label, false, !shown);
                tree.references_drop(ui, &response, folder);
                tree.folder_menu(&response, folder);
                response.clicked()
            },
            |tree, ui| body(tree, ui, shown),
        );
    }

    /// As pastas Referências (do projeto e das peças) recebem peças, subpeças e referências
    /// arrastadas, que viram referência ali, na mesma posição no mundo.
    fn references_drop(&mut self, ui: &egui::Ui, response: &egui::Response, folder: Folder) {
        let destination = match folder {
            Folder::References => None,
            Folder::PartReferences(_) => match &self.references_owner {
                Some(path) => Some(path.clone()),
                None => return,
            },
            _ => return,
        };
        let response = response.clone().on_hover_text(text(T::ReferencesDropHint));
        if self.busy {
            return;
        }
        if matches!(
            response.dnd_hover_payload::<Dragged>().as_deref(),
            Some(Dragged::Instance(_))
        ) {
            ui.painter().rect_stroke(
                response.rect,
                3,
                egui::Stroke::new(1.5, theme::accent()),
                egui::StrokeKind::Outside,
            );
        }
        if let Some(dragged) = response.dnd_release_payload::<Dragged>()
            && let Dragged::Instance(path) = &*dragged
        {
            self.intents.push(Intent::MoveToReferences {
                source: path.clone(),
                destination,
            });
        }
    }

    fn origin(&mut self, ui: &mut egui::Ui, folder: Folder, parent_shown: bool) {
        let visible = self.document.folder_visible(folder).unwrap_or(false);
        self.leaf(ui, |tree, ui| {
            if tree.eye(ui, visible, true) {
                tree.intents
                    .push(Intent::Command(Box::new(Command::SetFolderVisibility {
                        folder,
                        visible: !visible,
                    })));
            }
            icons::entry_styled(
                ui,
                Icon::Origin,
                text(T::Origin),
                false,
                !(parent_shown && visible),
            )
        });
    }

    /// Conteúdo do projeto, seguido de grupos, análises e folhas técnicas. O título e o botão
    /// de recolher ficam na barra do painel (`views.rs`).
    pub fn show(&mut self, ui: &mut egui::Ui) {
        // Recuo curto: a hierarquia tem até quatro níveis antes dos elementos.
        ui.spacing_mut().indent = 14.;
        ui.spacing_mut().item_spacing.y = 0.;
        ui.spacing_mut().interact_size.y = 20.;
        self.begin_reveal(ui);
        self.project_body(ui, true);
        self.groups(ui);
        self.analyses(ui);
        self.sheets(ui);
        self.end_reveal(ui);
    }

    fn project_body(&mut self, ui: &mut egui::Ui, shown: bool) {
        let document = self.document;
        let is_reference = |i: &&Instance| document.part(i.part).is_some_and(|p| p.reference);
        let (imported, roots): (Vec<_>, Vec<_>) = document
            .instances()
            .iter()
            .filter(|i| i.parent.is_none())
            .partition(is_reference);
        if roots.is_empty() {
            // Sem peças não há pasta a mostrar: fica só a orientação para começar.
            self.leaf(ui, |_, ui| {
                ui.vertical(|ui| {
                    ui.label(egui::RichText::new(text(T::BrowserEmpty)).strong());
                    ui.label(
                        egui::RichText::new(text(T::StartSketch))
                            .small()
                            .color(theme::muted()),
                    );
                });
            });
        }
        self.folder(
            ui,
            self.id("parts"),
            Folder::Parts,
            Icon::Folder,
            format!("{} ({})", text(T::PartsFolder), roots.len()),
            shown,
            roots.is_empty(),
            |tree, ui, shown| {
                for instance in roots {
                    tree.part(ui, instance, vec![instance.id.0], shown, 0);
                }
            },
        );
        // Modelos importados só como referência: movidos e ocultados, nunca editados.
        self.folder(
            ui,
            self.id("imported"),
            Folder::References,
            Icon::Folder,
            format!("{} ({})", text(T::ReferencesFolder), imported.len()),
            shown,
            imported.is_empty(),
            |tree, ui, shown| {
                for instance in imported {
                    tree.reference_part(ui, instance, vec![instance.id], shown);
                }
            },
        );
        let references = document.reference_sketches();
        self.folder(
            ui,
            self.id("references"),
            Folder::ReferenceSketches,
            Icon::Folder,
            format!("{} ({})", text(T::SketchesGroup), references.len()),
            shown,
            references.is_empty(),
            |tree, ui, shown| {
                for record in references {
                    tree.reference_sketch(ui, record, shown);
                }
            },
        );
        self.origin(ui, Folder::Origin, shown);
        if self
            .document
            .images()
            .iter()
            .any(|i| self.document.is_reference_sketch(i.sketch))
        {
            self.images(ui, None, &[]);
        }
    }

    fn reference_sketch(
        &mut self,
        ui: &mut egui::Ui,
        record: &nator_document::SketchRecord,
        parent_shown: bool,
    ) {
        let editing = self
            .tab
            .sketch_edit
            .as_ref()
            .is_some_and(|w| w.id == record.id);
        self.leaf(ui, |tree, ui| {
            if tree.eye(ui, record.visible, !editing) {
                tree.intents
                    .push(Intent::Command(Box::new(Command::SetSketchVisibility {
                        id: record.id,
                        visible: !record.visible,
                    })));
            }
            let response = icons::entry_with_hint(
                ui,
                Icon::ReferenceSketch,
                &record.sketch.name,
                editing,
                !(parent_shown && record.visible),
                text(T::ReferenceSketchHint),
            );
            if response.clicked() && !tree.busy {
                tree.intents.push(Intent::EditReference(record.id));
            }
            tree.sketch_menu(&response, record);
        });
    }

    /// Modelo de referência: olho, nome, seleção e o menu com Criar peça. Sem pastas
    /// internas nem edição, porque nada nele pode ser alterado.
    fn reference_part(
        &mut self,
        ui: &mut egui::Ui,
        instance: &'a Instance,
        path: Vec<InstanceId>,
        parent_shown: bool,
    ) {
        let shown = parent_shown && instance.visible;
        self.leaf(ui, |tree, ui| {
            if tree.eye(ui, instance.visible, true) {
                tree.intents
                    .push(Intent::Command(Box::new(Command::SetInstanceVisibility {
                        id: instance.id,
                        visible: !instance.visible,
                    })));
            }
            let response = icons::entry_with_hint(
                ui,
                Icon::Import,
                &instance.name,
                tree.tab.is_selected(Selection::Instance(instance.id)),
                !shown,
                text(T::ReferenceModelHint),
            )
            .interact(egui::Sense::drag());
            tree.reveal_row(&response, Selection::Instance(instance.id));
            tree.isolation_badge(ui, &response, instance.id);
            // Arrastada até uma peça ou pasta Referências, muda de dono na mesma posição.
            if !tree.busy {
                response.dnd_set_drag_payload(Dragged::Instance(path));
            }
            if response.clicked() {
                tree.intents
                    .push(Intent::Select(Selection::Instance(instance.id)));
            }
            response.context_menu(|ui| {
                ui.add_enabled_ui(!tree.busy, |ui| {
                    if ui.button(text(T::CreatePartFromReference)).clicked() {
                        tree.intents
                            .push(Intent::Command(Box::new(Command::SetPartReference {
                                part: instance.part,
                                reference: false,
                            })));
                        ui.close();
                    }
                    if ui.button(text(T::ExportStep)).clicked() {
                        tree.intents
                            .push(Intent::Menu(browser::MenuAction::ExportStep(
                                nator_commands::export::StepScope::Part(instance.part),
                            )));
                        ui.close();
                    }
                    if let Some(action) = browser::independent_item(ui, tree.menu, instance) {
                        tree.intents.push(Intent::Menu(action));
                        ui.close();
                    }
                    if ui.button(text(T::DeleteFeature)).clicked() {
                        tree.intents
                            .push(Intent::Command(Box::new(Command::RemoveInstance {
                                id: instance.id,
                            })));
                        ui.close();
                    }
                });
            });
        });
    }

    /// Nó de uma peça (instância), com as pastas da definição. `path` distingue as
    /// ocorrências de uma subpeça quando o pai aparece mais de uma vez.
    fn part(
        &mut self,
        ui: &mut egui::Ui,
        instance: &'a Instance,
        path: Vec<u64>,
        parent_shown: bool,
        depth: usize,
    ) {
        let document = self.document;
        let Some(part) = document.part(instance.part) else {
            return;
        };
        if depth > 64 {
            return;
        }
        if part.reference {
            let path = path.iter().map(|&id| InstanceId(id)).collect();
            self.reference_part(ui, instance, path, parent_shown);
            return;
        }
        let shown = parent_shown && instance.visible;
        let occurrence = path.iter().map(|&id| InstanceId(id)).collect::<Vec<_>>();
        let active = self.tab.is_editing_occurrence(part.id, &occurrence);
        let id = self.id(("part", &path));
        self.node(
            ui,
            id,
            active,
            |tree, ui| {
                if tree.eye(ui, instance.visible, true) {
                    tree.intents
                        .push(Intent::Command(Box::new(Command::SetInstanceVisibility {
                            id: instance.id,
                            visible: !instance.visible,
                        })));
                }
                let edit = ui
                    .add_enabled_ui(!tree.busy, |ui| {
                        icons::tree_button(
                            ui,
                            Icon::Edit,
                            text(if active { T::StopEditPart } else { T::EditPart }),
                            active,
                        )
                    })
                    .inner;
                if edit.clicked() {
                    tree.intents.push(if active {
                        Intent::LeavePart
                    } else {
                        Intent::EditPart(part.id, id, occurrence.clone())
                    });
                }
                let response = icons::entry_with_hint(
                    ui,
                    Icon::Part,
                    &instance.name,
                    tree.tab.is_selected(Selection::Instance(instance.id)),
                    !shown,
                    &part.name,
                )
                .interact(egui::Sense::drag());
                tree.reveal_row(&response, Selection::Instance(instance.id));
                tree.isolation_badge(ui, &response, instance.id);
                if !tree.busy {
                    response.dnd_set_drag_payload(Dragged::Instance(
                        path.iter().map(|&id| InstanceId(id)).collect(),
                    ));
                }
                if response.dnd_hover_payload::<Dragged>().is_some() {
                    ui.painter().rect_stroke(
                        response.rect,
                        3,
                        egui::Stroke::new(1.5, theme::accent()),
                        egui::StrokeKind::Outside,
                    );
                }
                if let Some(dragged) = response.dnd_release_payload::<Dragged>() {
                    match &*dragged {
                        &Dragged::Body(id) if !part.bodies.iter().any(|b| b.id == id) => {
                            tree.intents
                                .push(Intent::Command(Box::new(Command::TransferBody {
                                    id,
                                    destination: part.id,
                                })));
                        }
                        Dragged::Instance(source)
                            if source.last().is_some_and(|id| {
                                document
                                    .instance(*id)
                                    .and_then(|i| document.part(i.part))
                                    .is_some_and(|p| p.reference)
                            }) =>
                        {
                            tree.intents.push(Intent::MoveToReferences {
                                source: source.clone(),
                                destination: Some(path.iter().map(|&id| InstanceId(id)).collect()),
                            });
                        }
                        Dragged::Instance(path) => {
                            if let Some(&id) = path.last()
                                && id != instance.id
                            {
                                tree.intents.push(Intent::Command(Box::new(
                                    Command::ReparentInstance {
                                        id,
                                        parent: Some(part.id),
                                    },
                                )));
                            }
                        }
                        _ => {}
                    }
                }
                if response.clicked() {
                    tree.intents
                        .push(Intent::Select(Selection::Instance(instance.id)));
                }
                if response.double_clicked() && !tree.busy {
                    tree.intents
                        .push(Intent::EditPart(part.id, id, occurrence.clone()));
                }
                response.context_menu(|ui| {
                    ui.add_enabled_ui(!tree.busy, |ui| {
                        if let Some(action) =
                            browser::instance_menu(ui, tree.menu, instance, &part.name, active)
                        {
                            let action = match action {
                                browser::MenuAction::ActivateInstance(part, _) => {
                                    browser::MenuAction::ActivateOccurrence(
                                        part,
                                        occurrence.clone(),
                                    )
                                }
                                other => other,
                            };
                            tree.intents.push(Intent::Menu(action));
                        }
                    });
                });
                false
            },
            |tree, ui| {
                // Resultados intermediários pertencem à linha do tempo. Listá-los aqui
                // fazia cada modificação parecer uma cópia nova do corpo anterior.
                let bodies = part.listed_bodies().collect::<Vec<_>>();
                {
                    tree.folder(
                        ui,
                        tree.id(("bodies", &path)),
                        Folder::Bodies(part.id),
                        Icon::Folder,
                        format!("{} ({})", text(T::SolidBodies), bodies.len()),
                        shown,
                        bodies.is_empty(),
                        |tree, ui, shown| {
                            for body in bodies {
                                tree.body(ui, part.id, body, shown);
                            }
                        },
                    );
                }
                // Referências filhas têm pasta própria, separada das subpeças.
                let (references, children): (Vec<_>, Vec<_>) = document
                    .instances()
                    .iter()
                    .filter(|i| i.parent == Some(part.id))
                    .partition(|i| document.part(i.part).is_some_and(|p| p.reference));
                {
                    tree.folder(
                        ui,
                        tree.id(("subparts", &path)),
                        Folder::Subparts(part.id),
                        Icon::Folder,
                        format!("{} ({})", text(T::SubpartsFolder), children.len()),
                        shown,
                        children.is_empty(),
                        |tree, ui, shown| {
                            for child in children {
                                let mut nested = path.clone();
                                nested.push(child.id.0);
                                tree.part(ui, child, nested, shown, depth + 1);
                            }
                        },
                    );
                }
                {
                    tree.references_owner = Some(path.iter().map(|&id| InstanceId(id)).collect());
                    tree.folder(
                        ui,
                        tree.id(("part-references", &path)),
                        Folder::PartReferences(part.id),
                        Icon::Folder,
                        format!("{} ({})", text(T::ReferencesFolder), references.len()),
                        shown,
                        references.is_empty(),
                        |tree, ui, shown| {
                            for reference in references {
                                let mut nested = path.clone();
                                nested.push(reference.id.0);
                                tree.part(ui, reference, nested, shown, depth + 1);
                            }
                        },
                    );
                    tree.references_owner = None;
                }
                {
                    tree.folder(
                        ui,
                        tree.id(("sketches", &path)),
                        Folder::Sketches(part.id),
                        Icon::Folder,
                        format!("{} ({})", text(T::SketchesGroup), part.sketches.len()),
                        shown,
                        part.sketches.is_empty(),
                        |tree, ui, shown| {
                            for record in &part.sketches {
                                tree.sketch(ui, part.id, record, shown);
                            }
                        },
                    );
                }
                {
                    tree.folder(
                        ui,
                        tree.id(("planes", &path)),
                        Folder::WorkPlanes(part.id),
                        Icon::Folder,
                        format!("{} ({})", text(T::WorkPlanesFolder), part.work_planes.len()),
                        shown,
                        part.work_planes.is_empty(),
                        |tree, ui, shown| {
                            for record in &part.work_planes {
                                tree.work_plane(ui, record, shown);
                            }
                        },
                    );
                }
                tree.origin(ui, Folder::PartOrigin(part.id), shown);
                tree.images(ui, Some(part.id), &path);
            },
        );
    }

    /// Plano de trabalho: o olho alterna a visibilidade; o duplo clique e o menu editam a
    /// distância, e o menu também cria um rascunho nele ou o exclui. Usado num rascunho, o
    /// plano fica oculto, mas continua listado aqui.
    fn work_plane(&mut self, ui: &mut egui::Ui, record: &WorkPlaneRecord, parent_shown: bool) {
        self.leaf(ui, |tree, ui| {
            if tree.eye(ui, record.visible, true) {
                tree.intents
                    .push(Intent::Command(Box::new(Command::SetWorkPlaneVisibility {
                        id: record.id,
                        visible: !record.visible,
                    })));
            }
            let response = icons::entry_with_hint(
                ui,
                Icon::WorkPlane,
                &record.name,
                false,
                !(parent_shown && record.visible),
                &format!(
                    "{}: {}",
                    text(T::OffsetField),
                    command_panel::settings(ui.ctx()).length_label(record.plane.offset)
                ),
            );
            let editable = !tree.busy && tree.tab.sketch_edit.is_none();
            if response.clicked() && !tree.busy {
                tree.intents.push(Intent::PickWorkPlane(record.id));
            }
            if response.double_clicked() && editable {
                tree.intents.push(Intent::EditWorkPlane(record.id));
            }
            response.context_menu(|ui| {
                ui.add_enabled_ui(!tree.busy, |ui| {
                    if ui
                        .add_enabled(editable, egui::Button::new(text(T::EditFeatureShort)))
                        .clicked()
                    {
                        tree.intents.push(Intent::EditWorkPlane(record.id));
                        ui.close();
                    }
                    if ui
                        .add_enabled(
                            tree.tab.sketch_edit.is_none(),
                            egui::Button::new(text(T::NewSketchOnPlane)),
                        )
                        .clicked()
                    {
                        tree.intents.push(Intent::Command(Box::new(
                            Command::AddSketchOnWorkPlane {
                                id: record.id,
                                name: text(T::Sketch).into(),
                            },
                        )));
                        ui.close();
                    }
                    if ui.button(text(T::DeleteFeature)).clicked() {
                        tree.intents
                            .push(Intent::Command(Box::new(Command::RemoveWorkPlane {
                                id: record.id,
                            })));
                        ui.close();
                    }
                });
            });
        });
    }

    fn body(
        &mut self,
        ui: &mut egui::Ui,
        part: PartId,
        body: &nator_document::Body,
        parent_shown: bool,
    ) {
        self.leaf(ui, |tree, ui| {
            if tree.eye(ui, body.visible, true) {
                tree.intents
                    .push(Intent::Command(Box::new(Command::SetBodyVisibility {
                        id: body.id,
                        visible: !body.visible,
                    })));
            }
            let target = Selection::Body { part, id: body.id };
            let response = icons::entry_styled(
                ui,
                Icon::Cube,
                &body.name,
                tree.tab.is_selected(target),
                !(parent_shown && body.visible),
            )
            .interact(egui::Sense::drag());
            tree.reveal_row(&response, target);
            if !tree.busy {
                response.dnd_set_drag_payload(Dragged::Body(body.id));
            }
            if response.clicked() {
                tree.intents.push(Intent::Select(target));
            }
            response.context_menu(|ui| {
                ui.add_enabled_ui(!tree.busy, |ui| {
                    if let Some(action) = browser::body_menu(ui, tree.menu, part, body) {
                        tree.intents.push(Intent::Menu(action));
                    }
                });
            });
        });
    }

    fn sketch(
        &mut self,
        ui: &mut egui::Ui,
        part: PartId,
        record: &nator_document::SketchRecord,
        parent_shown: bool,
    ) {
        let editing = self
            .tab
            .sketch_edit
            .as_ref()
            .is_some_and(|w| w.id == record.id);
        self.leaf(ui, |tree, ui| {
            if tree.eye(ui, record.visible, !editing) {
                tree.intents
                    .push(Intent::Command(Box::new(Command::SetSketchVisibility {
                        id: record.id,
                        visible: !record.visible,
                    })));
            }
            let response = icons::entry_styled(
                ui,
                Icon::Sketch,
                &record.sketch.name,
                editing,
                !(parent_shown && record.visible),
            );
            if response.clicked() && !tree.busy {
                tree.intents.push(Intent::EditSketch(part, record.id));
            }
            tree.sketch_menu(&response, record);
        });
    }

    /// Grupos organizacionais: o clique seleciona os membros.
    fn groups(&mut self, ui: &mut egui::Ui) {
        let groups = self.document.groups();
        if groups.is_empty() {
            return;
        }
        ui.separator();
        theme::section(ui, &format!("{} ({})", text(T::Groups), groups.len()));
        for group in groups {
            let members = group
                .members
                .iter()
                .map(|id| Selection::Instance(*id))
                .collect::<Vec<_>>();
            let chosen = !members.is_empty() && members.iter().all(|m| self.tab.is_selected(*m));
            // O grupo não tem visibilidade própria: aparece visível enquanto algum membro
            // estiver, e o olho mostra ou oculta todos de uma vez.
            let visible = group
                .members
                .iter()
                .any(|id| self.document.instance(*id).is_some_and(|i| i.visible));
            let response = ui
                .horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.;
                    let eye = ui
                        .add_enabled_ui(!self.busy && !group.members.is_empty(), |ui| {
                            icons::tree_button(
                                ui,
                                if visible { Icon::Eye } else { Icon::EyeOff },
                                text(T::GroupVisibility),
                                false,
                            )
                        })
                        .inner;
                    if eye.clicked() {
                        self.intents.push(Intent::Command(Box::new(group_visibility(
                            self.document,
                            group,
                            !visible,
                        ))));
                    }
                    let response = icons::entry_with_hint(
                        ui,
                        Icon::Group,
                        &group.name,
                        chosen,
                        !visible,
                        &format!("{} {}", group.members.len(), text(T::SelectedCount)),
                    );
                    if group.rigid {
                        badge(ui, &response, T::RigidBadge);
                    }
                    response
                })
                .inner;
            if response.clicked() {
                self.intents
                    .push(Intent::Menu(browser::MenuAction::Select(members)));
            }
            response.context_menu(|ui| {
                ui.add_enabled_ui(!self.busy, |ui| {
                    if let Some(action) = browser::group_menu(ui, group) {
                        self.intents.push(Intent::Menu(action));
                    }
                });
            });
        }
    }

    /// Análises da aba: corte de seção (controle visual, fora do documento).
    fn analyses(&mut self, ui: &mut egui::Ui) {
        let Some(cut) = self.tab.section else {
            return;
        };
        ui.separator();
        theme::section(ui, text(T::AnalysesGroup));
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.;
            if icons::tree_button(
                ui,
                if cut.visible { Icon::Eye } else { Icon::EyeOff },
                text(T::Visibility),
                false,
            )
            .clicked()
            {
                self.intents.push(Intent::ToggleSection);
            }
            let response = icons::entry(
                ui,
                Icon::Section,
                text(T::SectionAnalysis),
                self.section_open,
            );
            if response.double_clicked() {
                self.intents.push(Intent::OpenSection);
            }
            response.context_menu(|ui| {
                if ui.button(text(T::EditFeatureShort)).clicked() {
                    self.intents.push(Intent::OpenSection);
                    ui.close();
                }
                if ui.button(text(T::DeleteFeature)).clicked() {
                    self.intents.push(Intent::RemoveSection);
                    ui.close();
                }
            });
        });
    }

    fn sheets(&mut self, ui: &mut egui::Ui) {
        let sheets = self.document.sheets();
        if sheets.is_empty() {
            return;
        }
        ui.separator();
        theme::section(ui, text(T::DocumentGroup));
        for sheet in sheets {
            if icons::entry(ui, Icon::Drawing, &sheet.specification.title, false).clicked() {
                self.intents
                    .push(Intent::OpenDrawing(Box::new(sheet.clone())));
            }
        }
    }
}

/// Etiqueta em destaque na ponta direita de uma linha da árvore (isolado, rígido).
fn badge(ui: &egui::Ui, response: &egui::Response, label: T) {
    let galley = ui.painter().layout_no_wrap(
        text(label).to_owned(),
        egui::FontId::proportional(11.),
        theme::accent(),
    );
    let size = galley.size() + egui::vec2(10., 4.);
    let rect = egui::Rect::from_min_size(
        egui::pos2(
            response.rect.right() - size.x - 4.,
            response.rect.center().y - size.y / 2.,
        ),
        size,
    );
    ui.painter().rect_filled(rect, 6, theme::blue_fill());
    ui.painter().rect_stroke(
        rect,
        6,
        egui::Stroke::new(1., theme::accent()),
        egui::StrokeKind::Inside,
    );
    ui.painter()
        .galley(rect.min + egui::vec2(5., 2.), galley, theme::accent());
}

/// Mostra ou oculta todos os membros de um grupo numa só ação de desfazer. Membros que já
/// estão no estado pedido ficam de fora.
fn group_visibility(
    document: &Document,
    group: &nator_document::assembly::Group,
    visible: bool,
) -> Command {
    Command::Batch {
        label: "Alterar visibilidade do grupo",
        commands: group
            .members
            .iter()
            .filter(|id| {
                document
                    .instance(**id)
                    .is_some_and(|i| i.visible != visible)
            })
            .map(|&id| Command::SetInstanceVisibility { id, visible })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edge_scroll_grows_toward_each_border_and_stops_in_the_middle() {
        let range = egui::Rangef::new(100., 500.);
        assert_eq!(edge_scroll(range, 300.), 0.);
        // Perto do topo, o conteúdo desce (revela o que está acima); perto do fim, sobe.
        assert!(edge_scroll(range, 120.) > 0.);
        assert!(edge_scroll(range, 480.) < 0.);
        assert!(edge_scroll(range, 101.) > edge_scroll(range, 120.));
        // Além da borda continua rolando, com velocidade limitada.
        assert!(edge_scroll(range, 40.) >= edge_scroll(range, 101.));
        assert!(edge_scroll(range, -1000.).is_finite() && edge_scroll(range, -1000.) <= 27.);
    }
}
