mod activity_timeline;
mod assembly_tools;
mod axis_indicator;
mod browser;
mod calibration;
pub(crate) mod capture;
mod cell_hover;
mod command_panel;
mod distance_arrow;
mod drawing_editor;
mod export_editor;
mod feature_editor;
mod fit_check;
// A ajuda saiu das configurações por ora; o conteúdo fica para voltar noutro lugar.
#[allow(dead_code)]
mod help;
mod highlight;
mod history;
mod icons;
mod image_editor;
mod insert_part;
mod live_preview;
mod measure_tool;
mod mesh_import;
mod navigation;
mod notifications;
mod paint_editor;
mod parameter_editor;
mod point_snap;
mod preferences;
mod print_check;
mod print_profile;
mod profile_pick;
mod project_tree;
mod section;
mod selection_tools;
mod settings;
mod shell;
mod shortcuts;
mod sketch_editor;
mod sketch_repair;
mod sketch_scene;
mod sketch_text;
mod slicer;
mod theme;
mod timeline;
mod tool_cursor;
mod view_cube;
mod view_modes;
mod views;
mod window_frame;
mod work_plane;
use crate::i18n::{Text as T, text};
use eframe::{egui, egui_wgpu};
use nator_commands::{Command, Effect, PreparedCommand, Session};
use nator_document::{BodyId, Document, InstanceId, MeshAsset, PartId, SketchId};
use nator_geometry::{Mesh, Placement, Point3, reference_bracket};
use nator_project_io::{read_project, recovery_directory, recovery_files, write_project};
use nator_renderer::{Camera, PreparedMesh, Viewport, wgpu};
use std::{
    collections::HashSet,
    path::PathBuf,
    sync::{
        Arc,
        mpsc::{self, Receiver},
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

/// Quantidade de projetos recentes exibida no menu Abrir.
const RECENT_PROJECTS: usize = 8;

/// Fundo da vista 3D, na cor do canvas do tema ativo.
fn canvas_color() -> nator_geometry::RgbColor {
    let [r, g, b, _] = theme::canvas().to_array();
    nator_geometry::RgbColor::new([r, g, b])
}

fn recent_projects_path() -> Option<PathBuf> {
    recovery_directory()
        .parent()
        .map(|path| path.join("recent-projects.json"))
}

fn load_recent_projects() -> Vec<PathBuf> {
    let Some(path) = recent_projects_path() else {
        return Vec::new();
    };
    let Ok(bytes) = std::fs::read(path) else {
        return Vec::new();
    };
    serde_json::from_slice::<Vec<PathBuf>>(&bytes)
        .unwrap_or_default()
        .into_iter()
        .filter(|path| path.is_file())
        .take(RECENT_PROJECTS)
        .collect()
}

fn store_recent_projects(projects: &[PathBuf]) {
    let Some(path) = recent_projects_path() else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(bytes) = serde_json::to_vec(projects) {
        let _ = std::fs::write(path, bytes);
    }
}

pub fn run() -> Result<(), eframe::Error> {
    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        viewport: egui::ViewportBuilder::default()
            .with_decorations(false)
            .with_inner_size([1280., 820.])
            .with_min_inner_size([900., 600.]),
        ..Default::default()
    };
    eframe::run_native(
        text(T::Title),
        options,
        Box::new(|context| Ok(Box::new(Editor::new(context)?))),
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Selection {
    Instance(InstanceId),
    Body { part: PartId, id: BodyId },
}

/// Isolamento, transparência e bloqueio de seleção por instância. Cada mudança incrementa
/// `version`, que faz parte da chave da cena exibida.
#[derive(Debug, Clone, Default)]
pub(super) struct ViewState {
    isolated: Option<HashSet<InstanceId>>,
    transparent: HashSet<InstanceId>,
    locked: HashSet<InstanceId>,
    /// Seleção destacada na cena: ocorrências que passam por uma instância selecionada e
    /// corpos selecionados na peça em construção.
    selected_instances: HashSet<InstanceId>,
    selected_bodies: HashSet<BodyId>,
    /// Corpo escolhido por uma face ou aresta na peça em construção: só o elemento fica
    /// realçado, não o corpo inteiro.
    topology_only: Option<BodyId>,
    /// Ocorrência (caminho de instâncias) da peça em construção. Uma peça com várias
    /// ocorrências é editada em uma só; as outras ficam esmaecidas, como as demais peças.
    /// Sem caminho válido, todas as ocorrências da peça valem.
    edit_occurrence: Option<Vec<InstanceId>>,
    /// Cores de Verificar para impressão, enquanto o painel está aberto.
    inspection: Option<Arc<nator_document::Inspection>>,
    version: u64,
}
impl ViewState {
    fn touched(&mut self) {
        self.version = self.version.wrapping_add(1);
    }
    /// Caminho da ocorrência em edição, se ainda for uma ocorrência da peça ativa.
    fn edit_path(&self, document: &Document, active: PartId) -> Option<&[InstanceId]> {
        let path = self.edit_occurrence.as_deref()?;
        let leaf = document.instance(*path.last()?)?;
        (leaf.part == active && path.iter().all(|id| document.instance(*id).is_some()))
            .then_some(path)
    }
    fn set_edit_occurrence(&mut self, path: Option<Vec<InstanceId>>) {
        if self.edit_occurrence != path {
            self.edit_occurrence = path;
            self.touched();
        }
    }
    fn in_isolation(&self, occurrence: &nator_document::assembly::Occurrence) -> bool {
        self.isolated
            .as_ref()
            .is_none_or(|set| occurrence.path.iter().any(|i| set.contains(i)))
    }
    /// Estilo de uma ocorrência. Na construção de uma peça, as demais ficam esmaecidas,
    /// salvo as subpeças dela (alguma instância do caminho é da peça ativa).
    fn style(
        &self,
        document: &Document,
        occurrence: &nator_document::assembly::Occurrence,
        part: PartId,
        active: Option<PartId>,
    ) -> Option<nator_document::Style> {
        use nator_document::Style;
        if !self.in_isolation(occurrence) {
            return None;
        }
        if occurrence.path.iter().any(|i| self.transparent.contains(i)) {
            return Some(Style::Transparent);
        }
        let inside = |active: PartId| {
            if let Some(path) = self.edit_path(document, active) {
                return occurrence.path.starts_with(path);
            }
            part == active
                || occurrence
                    .path
                    .iter()
                    .any(|i| document.instance(*i).is_some_and(|i| i.part == active))
        };
        Some(match active {
            Some(active) if !inside(active) => Style::Dimmed,
            _ => Style::Normal,
        })
    }
    /// Destaque de seleção sobre o estilo base; elementos translúcidos continuam translúcidos.
    fn highlight(
        &self,
        occurrence: &nator_document::assembly::Occurrence,
        body: BodyId,
        style: nator_document::Style,
    ) -> nator_document::Style {
        let chosen = (self.selected_bodies.contains(&body)
            && self.topology_only != Some(body)
            && (self
                .edit_occurrence
                .as_ref()
                .is_none_or(|path| occurrence.path == *path)
                || style != nator_document::Style::Dimmed))
            || (self.topology_only.is_none()
                && occurrence
                    .path
                    .iter()
                    .any(|i| self.selected_instances.contains(i)));
        if chosen && !style.is_translucent() {
            nator_document::Style::Selected
        } else {
            style
        }
    }
    /// Realce só da face/aresta escolhida no corpo, ou do corpo inteiro (`None`).
    fn set_topology_only(&mut self, body: Option<BodyId>) {
        if self.topology_only != body {
            self.topology_only = body;
            self.touched();
        }
    }
    /// Atualiza o destaque a partir da seleção da aba; só invalida a cena se mudar.
    fn set_selection(&mut self, selected: &[Selection]) {
        let mut instances = HashSet::new();
        let mut bodies = HashSet::new();
        for item in selected {
            match *item {
                Selection::Instance(id) => {
                    instances.insert(id);
                }
                Selection::Body { id, .. } => {
                    bodies.insert(id);
                }
            }
        }
        if instances != self.selected_instances || bodies != self.selected_bodies {
            self.selected_instances = instances;
            self.selected_bodies = bodies;
            self.touched();
        }
    }
    /// Ocorrências bloqueadas ou fora do isolamento não podem ser selecionadas na área 3D.
    fn pickable(&self, occurrence: &nator_document::assembly::Occurrence) -> bool {
        self.in_isolation(occurrence) && !occurrence.path.iter().any(|i| self.locked.contains(i))
    }
}

/// Identifica a cena exibida: muda com a revisão, o estado visual e a peça em construção.
#[derive(Debug, Clone, Copy, PartialEq)]
struct SceneKey {
    tab: u64,
    revision: u64,
    view: u64,
    active: Option<PartId>,
    /// Geração da pré-visualização exibida; zero para a cena do documento.
    preview: u64,
}

struct Tab {
    id: u64,
    session: Session,
    path: Option<PathBuf>,
    camera: Camera,
    scene_bounds: Option<nator_geometry::Bounds>,
    /// Elemento principal da seleção, usado pelas ferramentas e pelos menus da árvore.
    selection: Option<Selection>,
    /// Todos os elementos selecionados (Ctrl+clique, seleção por janela), incluindo o principal.
    selected: Vec<Selection>,
    active_part: Option<PartId>,
    sketch_edit: Option<sketch_editor::Workspace>,
    plane_pick: Option<sketch_scene::PlanePicker>,
    camera_transition: Option<sketch_scene::CameraTransition>,
    changed_at: Instant,
    recovery_path: PathBuf,
    recovery_source: Option<PathBuf>,
    recovery_state: Option<u64>,
    picked: Option<nator_document::assembly::Pick>,
    /// Clique de referência para ângulo entre faces e distância entre corpos.
    /// Controles visuais da aba: não entram no documento nem no desfazer.
    view: ViewState,
    /// Corte de seção da área 3D, também apenas visual.
    section: Option<section::Section>,
    drag_start: Option<egui::Pos2>,
}
impl Tab {
    fn modified(&self) -> bool {
        self.session.is_dirty()
            || self
                .sketch_edit
                .as_ref()
                .is_some_and(|w| w.pending.is_some())
    }
    fn new(
        id: u64,
        document: Document,
        path: Option<PathBuf>,
        recovered: Option<PathBuf>,
    ) -> Result<Self, String> {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let recovery_path =
            recovery_directory().join(format!("{}-{nonce}-{id}.3dnator", document.id()));
        let mut session = Session::new(document).map_err(|e| e.to_string())?;
        if recovered.is_some() {
            session.mark_unsaved();
        }
        Ok(Self {
            id,
            session,
            path,
            camera: Camera::default(),
            scene_bounds: None,
            selection: None,
            selected: Vec::new(),
            active_part: None,
            sketch_edit: None,
            plane_pick: None,
            camera_transition: None,
            changed_at: Instant::now(),
            recovery_path,
            recovery_source: recovered,
            recovery_state: None,
            picked: None,
            view: ViewState::default(),
            section: None,
            drag_start: None,
        })
    }
    fn select(&mut self, selection: Option<Selection>) {
        self.selected = selection.into_iter().collect();
        self.selection = selection;
        self.view.set_topology_only(None);
        self.refresh_selection();
    }
    /// Ctrl+clique: acrescenta ou retira um elemento, que passa a ser o principal.
    fn toggle(&mut self, item: Selection) {
        if let Some(index) = self.selected.iter().position(|s| *s == item) {
            self.selected.remove(index);
            self.selection = self.selected.last().copied();
        } else {
            self.selected.push(item);
            self.selection = Some(item);
        }
        self.view.set_topology_only(None);
        self.refresh_selection();
    }
    /// Seleção por janela: substitui ou, com Ctrl, acrescenta.
    fn select_many(&mut self, items: Vec<Selection>, additive: bool) {
        if !additive {
            self.selected.clear();
        }
        for item in items {
            if !self.selected.contains(&item) {
                self.selected.push(item);
            }
        }
        self.selection = self.selected.last().copied();
        self.view.set_topology_only(None);
        self.refresh_selection();
    }
    fn is_selected(&self, item: Selection) -> bool {
        self.selected.contains(&item)
    }
    /// Descarta elementos que deixaram de existir e atualiza campos e destaque.
    fn refresh_selection(&mut self) {
        let document = self.session.document();
        self.selected.retain(|item| match *item {
            Selection::Instance(id) => document.instance(id).is_some(),
            Selection::Body { id, .. } => document.body(id).is_some(),
        });
        if self.selection.is_some_and(|s| !self.selected.contains(&s)) {
            self.selection = self.selected.last().copied();
        }
        self.view.set_selection(&self.selected);
    }
    fn changed(&mut self) {
        self.picked = None;
        self.changed_at = Instant::now();
        self.recovery_state = None;
        if !self.session.is_dirty() {
            let _ = nator_project_io::remove_recovery(&self.recovery_path);
        }
        if self.active_part.is_some_and(|p| {
            self.session
                .document()
                .part(p)
                .is_none_or(|part| part.reference)
        }) {
            self.active_part = None;
        }
        self.refresh_selection();
        if self
            .sketch_edit
            .as_ref()
            .is_some_and(|w| self.session.document().sketch(w.id).is_none())
        {
            self.sketch_edit = None;
        }
    }
}

enum Outcome {
    ImageLoaded {
        tab: u64,
        revision: u64,
        sketch: SketchId,
        asset: Arc<nator_document::RasterAsset>,
    },
    Picked {
        tab: u64,
        revision: u64,
        pick: Option<nator_document::assembly::Pick>,
        mode: navigation::PickMode,
        /// 0: geometria, 1: corpo (duplo clique), 2: ocorrência (triplo clique).
        level: u8,
        /// Ctrl pressionado no clique: alterna o elemento na seleção.
        additive: bool,
        /// Referência escolhida para o diálogo de operações, quando ele esperava um clique.
        topology: Option<Result<feature_editor::Kept, String>>,
    },
    Drawing {
        tab: u64,
        revision: u64,
        sheet: nator_drawing::Sheet,
    },
    DrawingReference {
        tab: u64,
        revision: u64,
        first: bool,
        reference: nator_document::drawing::DrawingTopologyRef,
    },
    Prepared {
        tab: u64,
        command: PreparedCommand,
    },
    /// Face escolhida como plano-base do plano deslocado, nas coordenadas da peça, com o
    /// nome exibido no painel; ou o motivo de não servir de suporte.
    PlaneChosen {
        tab: u64,
        revision: u64,
        plane: Result<(nator_sketch::Plane, String), String>,
    },
    /// Edição recusada por uma falha de recálculo atribuída a uma operação.
    Rejected {
        tab: u64,
        command: Command,
        error: nator_commands::CommandError,
    },
    SketchCanceled {
        tab: u64,
        id: SketchId,
        command: PreparedCommand,
    },
    SketchSolved {
        tab: u64,
        revision: u64,
        id: SketchId,
        report: Box<nator_sketch::solver::Report>,
        prepared: Result<PreparedCommand, nator_commands::CommandError>,
        chain_closed: bool,
    },
    Imported {
        tab: u64,
        revision: u64,
        destination: Option<PartId>,
        name: String,
        geometry: Arc<MeshAsset>,
    },
    /// STL lido sem escala, aguardando a confirmação da unidade.
    MeshRead {
        tab: u64,
        revision: u64,
        destination: Option<PartId>,
        name: String,
        mesh: Mesh,
    },
    Opened {
        document: Document,
        path: Option<PathBuf>,
        recovery: Option<PathBuf>,
    },
    Saved {
        tab: u64,
        state: u64,
        path: PathBuf,
        close_after: bool,
    },
    Exported,
    /// Exportação concluída com um aviso para o usuário.
    ExportedWith(String),
    /// Texto confirmado na mesma revisão e no mesmo painel que preparou a candidata.
    SketchTextPrepared {
        tab: u64,
        revision: u64,
        token: u64,
        command: PreparedCommand,
    },
    SketchTextRejected {
        tab: u64,
        revision: u64,
        token: u64,
        command: Command,
        error: nator_commands::CommandError,
    },
    /// Alvo do Medir sob o clique; `None` quando o clique não atingiu nada.
    MeasureTarget {
        tab: u64,
        revision: u64,
        target: Option<Result<nator_commands::measure::Target, String>>,
    },
    ExportSummary {
        tab: u64,
        revision: u64,
        text: String,
    },
    FitChecked {
        tab: u64,
        revision: u64,
        report: Result<nator_commands::fit_check::Report, String>,
    },
    PrintChecked {
        tab: u64,
        revision: u64,
        body: BodyId,
        report: Result<nator_commands::print_check::Report, String>,
    },
    SolidChecked {
        tab: u64,
        revision: u64,
        body: BodyId,
        report: Result<nator_commands::solid_check::Report, String>,
    },
    Cancelled,
}
struct Worker {
    receiver: Receiver<Result<Outcome, String>>,
    recovery: Option<(u64, u64)>,
}

/// Cena pronta produzida em thread dedicada, sem bloquear `busy()` nem novos comandos.
struct SceneReady {
    key: SceneKey,
    bounds: nator_geometry::Bounds,
    mesh: Option<Mesh>,
    prepared: Option<PreparedMesh>,
}

/// Gravação de recuperação em thread dedicada: nunca bloqueia `busy()` nem a interface.
struct RecoveryWorker {
    tab: u64,
    state: u64,
    path: PathBuf,
    receiver: Receiver<Result<(), String>>,
}

pub struct Editor {
    gpu: egui_wgpu::RenderState,
    viewport: Viewport,
    texture: egui::TextureId,
    tabs: Vec<Tab>,
    active: usize,
    next_tab: u64,
    worker: Option<Worker>,
    scene_worker: Option<Receiver<Result<SceneReady, String>>>,
    recovery_worker: Option<RecoveryWorker>,
    status: notifications::Status,
    scene: Option<Mesh>,
    rendered: Option<SceneKey>,
    /// Chave da preparação de cena; liberada ao receber a cena calculada.
    requested: Option<SceneKey>,
    import_scale: f64,
    /// A importação em curso é só de referência (menu Importar).
    import_reference: bool,
    /// Tema, idioma e atalhos do usuário. Sem caminho (ensaios), nada é gravado.
    preferences: preferences::AppPreferences,
    preferences_path: Option<PathBuf>,
    pending_close: Option<u64>,
    want_exit: bool,
    allow_exit: bool,
    recoveries: Vec<PathBuf>,
    show_recovery: bool,
    /// Cópia de recuperação aguardando a confirmação de exclusão no painel.
    recovery_delete: Option<PathBuf>,
    parameters_edit: Option<parameter_editor::Draft>,
    print_profile_edit: Option<print_profile::Draft>,
    print_check: Option<print_check::Draft>,
    fit_check: Option<fit_check::Draft>,
    calibration: Option<calibration::Draft>,
    feature_edit: Option<feature_editor::Draft>,
    image_edit: Option<image_editor::Draft>,
    sketch_text: Option<sketch_text::Draft>,
    paint_edit: Option<paint_editor::Draft>,
    paint_palette: paint_editor::Palette,
    label_fonts: feature_editor::label::Fonts,
    /// Busca de faces dependentes do Remover faces, numa thread própria: pode levar segundos
    /// num sólido grande e não ocupa o trabalhador do projeto (cliques, prévias, comandos).
    dependents_job: Option<feature_editor::DependentsJob>,
    image_cache: image_editor::Cache,
    drawing_edit: Option<drawing_editor::Draft>,
    export_edit: Option<export_editor::Draft>,
    pick_mode: navigation::PickMode,
    selection_filter: navigation::SelectionFilter,
    /// Região de rascunho candidata sob o cursor, no quadro atual.
    profile_hovered: bool,
    /// Linhas do último relatório de medição, já formatadas para exibição.
    measure_tool: measure_tool::State,
    /// Disposição da interface; não modifica o documento nem o histórico.
    shell: shell::ShellState,
    timeline: timeline::TimelineState,
    /// Edição rejeitada por falha de recálculo, aguardando correção, supressão ou cancelamento.
    pending_failure: Option<timeline::PendingFailure>,
    /// Aba cuja falha pendente está sendo resolvida pelo comando em preparação.
    resolving: Option<u64>,
    preview: live_preview::LivePreview,
    /// Área 3D do último quadro, para ancorar os painéis de comando.
    canvas_rect: egui::Rect,
    /// Pré-seleção sob o cursor e dados de realce por geometria.
    hover: Option<highlight::Hover>,
    cell_hover: cell_hover::Cache,
    /// Camada de face escolhida com ↑/↓ nas ferramentas que esperam uma face.
    face_layers: navigation::FaceLayers,
    highlight_cache: highlight::Cache,
    profile_cache: profile_pick::Cache,
    point_cache: point_snap::Cache,
    /// Janela de seleção, pressão longa e lista de sobrepostos.
    gestures: selection_tools::SelectionGestures,
    /// Painel de montagem ou posicionamento aberto.
    assembly_panel: Option<assembly_tools::Panel>,
    /// Renomeação pela árvore e ação escolhida num menu de subnível.
    rename: Option<browser::RenameDraft>,
    /// Painel do corte de seção aberto.
    section_edit: Option<section::SectionDraft>,
    /// Plano deslocado em edição.
    work_plane_edit: Option<work_plane::Draft>,
    /// Reparo do rascunho em edição.
    sketch_repair: Option<sketch_repair::RepairDraft>,
    /// Painel de configurações da aplicação.
    settings_panel: settings::Panel,
    /// Miniaturas de projetos em disco (recuperação), por caminho.
    thumbnails: std::collections::HashMap<PathBuf, Option<egui::TextureHandle>>,
    /// Inserção de peça de outra aba.
    insert_part: Option<insert_part::InsertDraft>,
    /// Confirmação de unidade e escala de um STL lido.
    mesh_import: Option<mesh_import::MeshImportDraft>,
    /// Projetos abertos recentemente, do mais novo ao mais antigo.
    recent: Vec<PathBuf>,
}

/// Origem de uma importação pelo diálogo de arquivos (ou o suporte de referência embutido).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ImportSource {
    Reference,
    Any,
}

/// Cena estilizada e dados de GPU. As arestas vivas já foram analisadas uma vez por geometria.
fn prepare_scene(
    document: &Document,
    view: &ViewState,
    active: Option<PartId>,
) -> Result<Option<(Mesh, PreparedMesh)>, String> {
    prepare_scene_with_removal(document, view, active, None)
}

/// Volume destacado na prévia de uma extrusão combinada com um corpo.
enum PreviewVolume {
    Removed,
    Added,
}

fn prepare_scene_with_removal(
    document: &Document,
    view: &ViewState,
    active: Option<PartId>,
    volume: Option<(PreviewVolume, PartId, Mesh)>,
) -> Result<Option<(Mesh, PreparedMesh)>, String> {
    use nator_document::Style;
    let inspection = view.inspection.as_deref();
    let Some(mut scene) = document
        .scene_inspected(
            |occurrence, part, body| {
                view.style(document, occurrence, part, active).map(|style| {
                    // O tom de seleção esconderia as cores da análise.
                    if inspection.is_some_and(|i| i.body == body) {
                        style
                    } else {
                        view.highlight(occurrence, body, style)
                    }
                })
            },
            inspection,
        )
        .map_err(|e| e.to_string())?
    else {
        return Ok(None);
    };
    let mut styles = scene
        .styles
        .iter()
        .map(|style| match style {
            Style::Normal => nator_renderer::STYLE_NORMAL,
            Style::Dimmed => nator_renderer::STYLE_DIMMED,
            Style::Transparent => nator_renderer::STYLE_TRANSPARENT,
            Style::Selected => nator_renderer::STYLE_SELECTED,
        })
        .collect::<Vec<_>>();
    if let Some((kind, part_id, removed)) = volume {
        let (style, color) = match kind {
            PreviewVolume::Removed => (nator_renderer::STYLE_REMOVAL, [224, 50, 58]),
            PreviewVolume::Added => (nator_renderer::STYLE_NORMAL, live_preview::PREVIEW_COLOR),
        };
        let mut vertices = scene.mesh.vertices().to_vec();
        let mut triangles = scene.mesh.triangles().to_vec();
        let (_, creases) = removed.edge_analysis(Some(std::f64::consts::FRAC_PI_6));
        for occurrence in document
            .occurrences()
            .map_err(|e| e.to_string())?
            .into_iter()
            .filter(|o| {
                document
                    .instance(o.instance)
                    .is_some_and(|i| i.part == part_id)
            })
        {
            let Some(part) = document.part(part_id) else {
                continue;
            };
            if view.style(document, &occurrence, part.id, active).is_none() {
                continue;
            }
            let offset =
                u32::try_from(vertices.len()).map_err(|_| "Prévia excede o limite de vértices.")?;
            vertices.extend(
                removed
                    .vertices()
                    .iter()
                    .map(|p| occurrence.placement.apply(*p)),
            );
            triangles.extend(removed.triangles().iter().map(|t| t.map(|i| i + offset)));
            scene.creases.extend_from_slice(&creases);
            styles.extend(std::iter::repeat_n(style, removed.triangles().len()));
            scene.colors.extend(std::iter::repeat_n(
                nator_geometry::RgbColor::new(color),
                removed.triangles().len(),
            ));
        }
        scene.mesh = Mesh::new(vertices, triangles).map_err(|e| e.to_string())?;
    }
    let mut prepared = PreparedMesh::with_appearance(
        &scene.mesh,
        &scene.creases,
        &styles,
        scene.opaque_triangles,
        &scene.colors,
    )?;
    prepared.set_section_groups(scene.body_ranges);
    Ok(Some((scene.mesh, prepared)))
}

impl Editor {
    fn new(
        context: &eframe::CreationContext<'_>,
    ) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        let gpu = context
            .wgpu_render_state
            .clone()
            .ok_or("Renderizador wgpu indisponível.")?;
        let mut editor = Self::from_gpu(gpu, &context.egui_ctx, Document::new(text(T::Untitled))?)?;
        let path = recovery_directory()
            .parent()
            .map(|p| p.join("paint-color.json"));
        if let Some(path) = path {
            editor.paint_palette = paint_editor::Palette::load(path);
        }
        if let Some(path) = preferences::path() {
            editor.preferences = preferences::AppPreferences::load(&path);
            editor.preferences_path = Some(path);
        }
        editor.apply_preferences(&context.egui_ctx);
        Ok(editor)
    }

    fn from_gpu(
        gpu: egui_wgpu::RenderState,
        context: &egui::Context,
        document: Document,
    ) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        // Os ensaios de janela medem gestos em milímetros inteiros. A precisão padrão
        // tem teste próprio no documento e os ensaios de precisão escolhem a sua.
        #[cfg(test)]
        let document = {
            let mut document = document;
            let mut settings = document.settings();
            if settings == nator_document::Settings::default() {
                settings.mouse_step_mm = 1.;
                document.set_settings(settings)?;
            }
            document
        };
        let mut viewport = Viewport::new(&gpu.device, &reference_bracket()?)?;
        viewport.clear(&gpu.device);
        let texture = gpu.renderer.write().register_native_texture(
            &gpu.device,
            viewport.view(),
            wgpu::FilterMode::Linear,
        );
        let tab = Tab::new(1, document, None, None)?;
        // Os ensaios usam sempre o tema claro; o editor real aplica a preferência em `new`.
        theme::apply(context, theme::Choice::Light);
        viewport.set_background(canvas_color());
        let recoveries = recovery_files(&recovery_directory()).unwrap_or_default();
        Ok(Self {
            gpu,
            viewport,
            texture,
            tabs: vec![tab],
            active: 0,
            next_tab: 2,
            worker: None,
            scene_worker: None,
            recovery_worker: None,
            status: notifications::Status::default(),
            scene: None,
            rendered: None,
            requested: None,
            import_scale: 1.,
            import_reference: false,
            // Os ensaios usam o tema claro; o editor real lê a preferência gravada.
            preferences: preferences::AppPreferences {
                theme: theme::Choice::Light,
                ..Default::default()
            },
            preferences_path: None,
            pending_close: None,
            want_exit: false,
            allow_exit: false,
            show_recovery: !recoveries.is_empty(),
            recoveries,
            recovery_delete: None,
            parameters_edit: None,
            print_profile_edit: None,
            print_check: None,
            fit_check: None,
            calibration: None,
            feature_edit: None,
            image_edit: None,
            sketch_text: None,
            paint_edit: None,
            paint_palette: Default::default(),
            label_fonts: Default::default(),
            dependents_job: None,
            image_cache: image_editor::Cache::default(),
            drawing_edit: None,
            export_edit: None,
            pick_mode: navigation::PickMode::Face,
            selection_filter: navigation::SelectionFilter::Automatic,
            profile_hovered: false,
            measure_tool: measure_tool::State::default(),
            shell: shell::ShellState::new(),
            timeline: timeline::TimelineState::default(),
            pending_failure: None,
            resolving: None,
            preview: live_preview::LivePreview::default(),
            canvas_rect: egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280., 820.)),
            hover: None,
            cell_hover: Default::default(),
            face_layers: Default::default(),
            highlight_cache: highlight::Cache::default(),
            point_cache: point_snap::Cache::default(),
            profile_cache: profile_pick::Cache::default(),
            gestures: selection_tools::SelectionGestures::default(),
            assembly_panel: None,
            rename: None,
            section_edit: None,
            work_plane_edit: None,
            sketch_repair: None,
            settings_panel: settings::Panel::default(),
            thumbnails: std::collections::HashMap::new(),
            insert_part: None,
            mesh_import: None,
            recent: load_recent_projects(),
        })
    }
    fn busy(&self) -> bool {
        self.worker.is_some()
    }
    fn current(&self) -> &Tab {
        &self.tabs[self.active]
    }
    fn current_mut(&mut self) -> &mut Tab {
        &mut self.tabs[self.active]
    }
    fn find_tab(&mut self, id: u64) -> Option<&mut Tab> {
        self.tabs.iter_mut().find(|t| t.id == id)
    }
    fn remember_recent(&mut self, path: PathBuf) {
        self.recent.retain(|known| known != &path);
        self.recent.insert(0, path);
        self.recent.truncate(RECENT_PROJECTS);
        store_recent_projects(&self.recent);
    }
    fn invalidate_scene(&mut self) {
        // Manter a última cena válida enquanto a revisão nova é preparada evita
        // apagar o modelo a cada segmento editado no rascunho.
        self.rendered = None;
        self.requested = None;
    }
    fn switch(&mut self, index: usize) {
        if index >= self.tabs.len() || index == self.active {
            return;
        }
        self.current_mut().camera = self.viewport.camera.clone();
        self.active = index;
        self.shell.measure_open = false;
        self.viewport.clear(&self.gpu.device);
        self.scene = None;
        self.viewport.camera = self.current().camera.clone();
        self.invalidate_scene();
    }
    fn add_tab(
        &mut self,
        document: Document,
        path: Option<PathBuf>,
        recovered: Option<PathBuf>,
    ) -> Result<(), String> {
        if let Some(path) = &path
            && let Some(index) = self.tabs.iter().position(|t| t.path.as_ref() == Some(path))
        {
            self.switch(index);
            return Ok(());
        }
        let id = self.next_tab;
        self.next_tab = id.checked_add(1).ok_or("Abas esgotadas.")?;
        let tab = Tab::new(id, document, path, recovered)?;
        self.tabs.push(tab);
        let index = self.tabs.len() - 1;
        self.switch(index);
        Ok(())
    }
    fn execute(&mut self, command: Command) {
        if self.busy() {
            return;
        }
        let removed_image = if let Command::RemoveReferenceImage { id } = &command {
            Some(*id)
        } else {
            None
        };
        let renamed = if let Command::RenameSketch { id, name } = &command {
            Some((*id, name.clone()))
        } else {
            None
        };
        match self.current_mut().session.execute(command) {
            Ok(effect) => {
                if removed_image
                    .is_some_and(|id| self.image_edit.as_ref().is_some_and(|d| d.image.id == id))
                {
                    self.image_edit = None;
                }
                let tab = self.current_mut();
                if let Some((id, name)) = &renamed
                    && let Some(work) = tab.sketch_edit.as_mut().filter(|w| w.id == *id)
                {
                    work.rename(name);
                }
                if let Effect::Imported { part, body } = effect {
                    tab.selection = Some(Selection::Body { part, id: body });
                }
                if let Effect::SketchCreated { part, .. } = effect {
                    tab.active_part = Some(part);
                }
                let consumed = matches!(effect, Effect::Imported { .. })
                    && tab.sketch_edit.as_ref().is_some_and(|w| {
                        tab.session
                            .document()
                            .sketch(w.id)
                            .is_some_and(|s| !s.visible)
                    });
                tab.changed();
                self.invalidate_scene();
                if consumed {
                    self.finish_sketch();
                }
                if let Effect::SketchCreated { part, sketch } = effect {
                    self.begin_sketch(part, sketch);
                }
                self.follow_assembly_effect(effect);
            }
            Err(error) => self.status.error(error.to_string()),
        }
    }
    /// Efeitos dos comandos de montagem na aba ativa: o rascunho de referência novo abre
    /// para edição; a peça nova entra em construção, pronta para o primeiro rascunho.
    fn follow_assembly_effect(&mut self, effect: Effect) {
        match effect {
            Effect::ReferenceSketchCreated { sketch } => self.begin_reference_sketch(sketch),
            Effect::PartCreated { part } => {
                let instance = self
                    .current()
                    .session
                    .document()
                    .instances()
                    .iter()
                    .find(|i| i.part == part)
                    .map(|i| i.id);
                if let Some(instance) = instance {
                    self.current_mut()
                        .select(Some(Selection::Instance(instance)));
                }
                self.current_mut().active_part = Some(part);
                self.shell.tab = shell::RibbonTab::Model;
            }
            _ => {}
        }
    }
    fn start(
        &mut self,
        context: &egui::Context,
        recovery: Option<(u64, u64)>,
        task: impl FnOnce() -> Result<Outcome, String> + Send + 'static,
    ) {
        if self.busy() {
            return;
        }
        let (sender, receiver) = mpsc::channel();
        let context = context.clone();
        match std::thread::Builder::new()
            .name("project-worker".into())
            .spawn(move || {
                let result = task();
                let _ = sender.send(result);
                context.request_repaint();
            }) {
            Ok(_) => {
                self.worker = Some(Worker { receiver, recovery });
                self.status.set(text(T::Loading));
            }
            Err(error) => self.status.error(error.to_string()),
        }
    }
    fn collect(&mut self, context: &egui::Context) {
        let Some(result) = self
            .worker
            .as_ref()
            .and_then(|w| match w.receiver.try_recv() {
                Ok(value) => Some(value),
                Err(mpsc::TryRecvError::Disconnected) => Some(Err(text(T::Failed).into())),
                Err(mpsc::TryRecvError::Empty) => None,
            })
        else {
            return;
        };
        let recovery = self.worker.take().and_then(|w| w.recovery);
        self.status.set(text(T::Ready));
        match result {
            Ok(Outcome::Picked {
                tab,
                revision,
                pick,
                mode,
                level,
                additive,
                topology,
            }) => {
                let current = self
                    .find_tab(tab)
                    .is_some_and(|t| t.session.revision() == revision);
                // Com um painel esperando, o clique pertence ao campo de seleção ativo.
                let consumed = topology.is_some();
                let external = pick.as_ref().is_some_and(|p| !self.current().in_edit(p));
                let active_pose = self
                    .feature_edit
                    .as_ref()
                    .and_then(|d| sketch_scene::part_placement(self.current(), d.part()).ok());
                if current
                    && let (Some(result), Some(p), Some(draft)) =
                        (topology, pick.as_ref(), self.feature_edit.as_mut())
                    && draft.tab() == tab
                {
                    match result {
                        Ok(feature_editor::Kept::PlanarFace(_, plane, _))
                            if external && draft.accepts_external_limit() =>
                        {
                            if let Some(pose) = active_pose {
                                let world_origin = p.placement.apply(plane.origin);
                                let world_normal = p.placement.apply_vector(plane.normal());
                                draft.choose_limit(
                                    nator_document::features::ExtrusionLimit::CapturedPlane {
                                        origin: pose.inverse_apply(world_origin),
                                        normal: pose.inverse_vector(world_normal),
                                    },
                                );
                            }
                        }
                        Ok(_) if external || p.part != draft.part() => {
                            self.status.warning(text(T::PickOtherPart));
                        }
                        Ok(kept) => {
                            self.status.set(feature_editor::Draft::describe(&kept));
                            draft.apply_pick(p.body, kept);
                            draft.capture_label_pick(p);
                        }
                        Err(error) => self.status.error(error),
                    }
                }
                if current && !consumed {
                    self.pick_mode = mode;
                }
                if let Some(target) = self
                    .find_tab(tab)
                    .filter(|t| t.session.revision() == revision && !consumed)
                {
                    if let Some(mut p) = pick {
                        navigation::snap_pick(&mut p, mode);
                        let item = match level {
                            1 => Some(Selection::Body {
                                part: p.part,
                                id: p.body,
                            }),
                            2 => Some(Selection::Instance(p.instance)),
                            _ => target.selection_for_pick(&p),
                        };
                        let Some(item) = item else {
                            return;
                        };
                        if additive {
                            target.toggle(item);
                        } else {
                            target.select(Some(item));
                            // Face ou aresta na peça em construção: o realce fica nela.
                            if level == 0 {
                                target.view.set_topology_only(Some(p.body));
                            }
                        }
                        target.picked = (level == 0).then_some(p);
                    } else if !additive {
                        target.picked = None;
                        target.select(None);
                    }
                }
            }
            Ok(Outcome::Prepared { tab, command }) => self.commit_prepared(tab, command),
            Ok(Outcome::PlaneChosen {
                tab,
                revision,
                plane,
            }) => self.receive_offset_base(tab, revision, plane),
            Ok(Outcome::Rejected {
                tab,
                command,
                error,
            }) => self.reject_command(tab, command, error),
            Ok(Outcome::SketchCanceled { tab, id, command }) => {
                let active = self.current().id == tab;
                let mut restored = false;
                if let Some(target) = self.find_tab(tab)
                    && target
                        .sketch_edit
                        .as_ref()
                        .is_some_and(|work| work.id == id)
                {
                    match target.session.commit(command) {
                        Ok(_) => {
                            if let Some(work) = target.sketch_edit.as_mut() {
                                work.pending = None;
                                work.reset_drawing(context);
                            }
                            if !active && let Some(work) = target.sketch_edit.take() {
                                target.camera.copy_orientation(&work.previous_camera);
                                target.camera_transition = None;
                            }
                            target.changed();
                            self.requested = None;
                            restored = true;
                        }
                        Err(error) => self.status.error(error.to_string()),
                    }
                }
                if restored {
                    self.pending_failure
                        .take_if(|failure| failure.tab == tab && failure.sketch == Some(id));
                    if active {
                        self.finish_sketch();
                    }
                }
            }
            Ok(Outcome::SketchSolved {
                tab,
                revision,
                id,
                report,
                prepared,
                chain_closed,
            }) => {
                let mut rejected = None;
                if let Some(target) = self
                    .find_tab(tab)
                    .filter(|t| t.session.revision() == revision)
                    && let Some(work) = target.sketch_edit.as_mut().filter(|w| w.id == id)
                {
                    work.status = report.status.clone();
                    work.redundant = report.redundant;
                    if report.status == nator_sketch::solver::Status::Conflict {
                        work.pending = Some(report.sketch);
                        self.status.warning(text(T::SketchConflict));
                    } else {
                        work.pending = None;
                        match prepared.and_then(|command| Ok(target.session.commit(command)?)) {
                            Ok(_) => {
                                if chain_closed && work.tool() == sketch_editor::Tool::Line {
                                    work.reset_drawing(context);
                                }
                                target.changed();
                                self.requested = None;
                            }
                            Err(error) => {
                                work.pending = Some(report.sketch.clone());
                                rejected = Some((error, report.sketch));
                            }
                        }
                    }
                }
                // A alteração do rascunho quebrou uma operação: ela fica pendente e o
                // usuário decide entre corrigir, suprimir ou cancelar.
                if let Some((error, sketch)) = rejected {
                    if error.failure.is_some() {
                        self.status.record(&error);
                    } else {
                        self.status.error(&error);
                    }
                    if let Some(failure) = error.failure {
                        self.pending_failure = Some(timeline::PendingFailure {
                            tab,
                            command: Command::UpdateSketch { id, sketch },
                            failure,
                            sketch: Some(id),
                            fixing: false,
                        });
                    }
                }
            }
            Err(error) => {
                if let Some((id, state)) = recovery
                    && let Some(tab) = self.find_tab(id)
                {
                    tab.recovery_state = Some(state);
                }
                self.status.error(format!(
                    "{}: {error}",
                    if recovery.is_some() {
                        text(T::RecoveryFailed)
                    } else {
                        text(T::Failed)
                    }
                ));
            }
            Ok(Outcome::Drawing {
                tab,
                revision,
                sheet,
            }) => {
                if self
                    .tabs
                    .iter()
                    .any(|t| t.id == tab && t.session.revision() == revision)
                    && let Some(d) = self.drawing_edit.as_mut().filter(|d| d.tab == tab)
                {
                    d.preview = Some(sheet);
                    d.preview_revision = Some(revision);
                }
            }
            Ok(Outcome::DrawingReference {
                tab,
                revision,
                first,
                reference,
            }) => {
                if self
                    .tabs
                    .iter()
                    .any(|t| t.id == tab && t.session.revision() == revision)
                    && let Some(draft) = self.drawing_edit.as_mut().filter(|d| d.tab == tab)
                {
                    draft.keep_reference(first, reference);
                }
            }
            Ok(Outcome::ImageLoaded {
                tab,
                revision,
                sketch,
                asset,
            }) => self.receive_reference_image(tab, revision, sketch, asset),
            Ok(Outcome::Cancelled) => {}
            Ok(Outcome::Imported {
                tab,
                revision,
                destination,
                name,
                geometry,
            }) => {
                let reference = std::mem::take(&mut self.import_reference);
                match deliver_import(
                    &mut self.tabs,
                    tab,
                    revision,
                    destination,
                    name,
                    geometry,
                    reference,
                ) {
                    Ok(true) => {
                        self.status.set(text(T::Imported));
                        self.requested = None;
                    }
                    Ok(false) => self.status.warning(text(T::StaleResult)),
                    Err(error) => self.status.error(error),
                }
            }
            Ok(Outcome::MeshRead {
                tab,
                revision,
                destination,
                name,
                mesh,
            }) => {
                let mut draft = mesh_import::MeshImportDraft::new(
                    tab,
                    revision,
                    destination,
                    name,
                    mesh,
                    self.import_scale,
                );
                draft.reference = std::mem::take(&mut self.import_reference);
                self.mesh_import = Some(draft);
            }
            Ok(Outcome::Opened {
                document,
                path,
                recovery,
            }) => {
                let recent = path.clone();
                if let Err(error) = self.add_tab(document, path, recovery) {
                    self.status.error(error);
                } else if let Some(path) = recent {
                    self.remember_recent(path);
                }
            }
            Ok(Outcome::Saved {
                tab,
                state,
                path,
                close_after,
            }) => {
                self.remember_recent(path.clone());
                if let Some(target) = self.find_tab(tab) {
                    target.path = Some(path);
                    target.session.mark_saved(state);
                    target.recovery_state = None;
                }
                self.status.set(text(T::Saved));
                if close_after {
                    self.close_tab(tab);
                }
            }
            Ok(Outcome::Exported) => self.status.set(text(T::Exported)),
            Ok(Outcome::ExportedWith(message)) => self.status.set(message),
            Ok(Outcome::ExportSummary {
                tab,
                revision,
                text,
            }) => {
                if let Some(draft) = self.export_edit.as_mut() {
                    draft.set_summary(tab, revision, text);
                }
            }
            Ok(Outcome::FitChecked {
                tab,
                revision,
                report,
            }) => {
                self.receive_fit_check(tab, revision, report);
            }
            Ok(Outcome::PrintChecked {
                tab,
                revision,
                body,
                report,
            }) => {
                self.receive_print_check(tab, revision, body, report);
                self.status.set(text(T::Ready));
            }
            Ok(Outcome::SolidChecked {
                tab,
                revision,
                body,
                report,
            }) => {
                if let Some(draft) = self.feature_edit.as_mut() {
                    draft.receive_check(tab, revision, body, report);
                }
                self.status.set(text(T::Ready));
            }
            Ok(Outcome::SketchTextPrepared {
                tab,
                revision,
                token,
                command,
            }) => {
                self.receive_sketch_text_prepared(context, tab, revision, token, command);
            }
            Ok(Outcome::SketchTextRejected {
                tab,
                revision,
                token,
                command,
                error,
            }) => {
                self.reject_sketch_text(tab, revision, token, command, error);
            }
            Ok(Outcome::MeasureTarget {
                tab,
                revision,
                target,
            }) => {
                if self.current().id == tab && self.current().session.revision() == revision {
                    match target {
                        Some(Ok(target)) => self.measure_tool.add(tab, revision, target),
                        Some(Err(error)) => self.status.error(error),
                        None => self.measure_tool.clear(),
                    }
                }
            }
        }
    }
    /// Publica um comando preparado na aba de origem, com os efeitos sobre seleção,
    /// rascunho, folhas e falhas pendentes.
    fn commit_prepared(&mut self, tab: u64, command: PreparedCommand) {
        let mut saved = None;
        let mut assembly_effect = None;
        let mut created = None;
        let mut consumed = false;
        let mut left_reference = false;
        let active_tab = self.current().id;
        let unverified = command.unverified_bodies().to_vec();
        if let Some(target) = self.find_tab(tab) {
            let imported_roots = if matches!(command.effect(), Effect::Imported { .. }) {
                let new_parts = command
                    .document()
                    .parts()
                    .iter()
                    .filter(|p| target.session.document().part(p.id).is_none())
                    .map(|p| p.id)
                    .collect::<HashSet<_>>();
                command
                    .document()
                    .instances()
                    .iter()
                    .filter(|i| {
                        target.session.document().instance(i.id).is_none()
                            && i.parent.is_none_or(|p| !new_parts.contains(&p))
                    })
                    .map(|i| Selection::Instance(i.id))
                    .collect::<Vec<_>>()
            } else {
                Vec::new()
            };

            match target.session.commit(command) {
                Ok(effect) => {
                    if let Some(work) = target.sketch_edit.as_mut()
                        && let Some(record) = target.session.document().sketch(work.id)
                    {
                        work.rename(&record.sketch.name);
                    }
                    if let Effect::SketchCreated { part, sketch } = effect {
                        target.active_part = Some(part);
                        let mut work = sketch_editor::Workspace::new(sketch);
                        work.original_sketch = target
                            .session
                            .document()
                            .sketch(sketch)
                            .map(|record| record.sketch.clone());
                        work.previous_camera = target.camera.clone();
                        work.placement = target
                            .plane_pick
                            .as_ref()
                            .map(|p| p.placement)
                            .unwrap_or_default();
                        if active_tab != tab {
                            target.sketch_edit = Some(work);
                            target.plane_pick = None;
                        }
                        created = Some((part, sketch));
                    }
                    if let Effect::Imported { part, body } = effect {
                        if target.active_part.is_none() && !imported_roots.is_empty() {
                            target.select_many(imported_roots, false);
                        } else {
                            target.select(Some(Selection::Body { part, id: body }));
                        }
                        consumed = target.sketch_edit.as_ref().is_some_and(|w| {
                            target
                                .session
                                .document()
                                .sketch(w.id)
                                .is_some_and(|s| !s.visible)
                        });
                        if consumed
                            && active_tab != tab
                            && let Some(work) = target.sketch_edit.take()
                        {
                            target.camera.copy_orientation(&work.previous_camera);
                            target.camera_transition = None;
                        }
                    }
                    if let Effect::SheetSaved { id } = effect {
                        saved = Some(id);
                    }
                    if matches!(
                        effect,
                        Effect::ReferenceSketchCreated { .. } | Effect::PartCreated { .. }
                    ) {
                        assembly_effect = Some(effect);
                    }
                    let active = target.active_part;
                    target.changed();
                    left_reference = active.is_some() && target.active_part.is_none();
                    self.requested = None;
                    self.resolve_pending_failure(tab);
                    if !unverified.is_empty() {
                        self.status.warning(format!(
                            "{}: {}",
                            text(T::StepUnverifiedBodies),
                            unverified.join(", ")
                        ));
                    }
                }
                Err(error) => self.status.error(error.to_string()),
            }
        }
        if tab == active_tab {
            if left_reference {
                self.shell.tab = shell::RibbonTab::Assembly;
            }
            if let Some((part, sketch)) = created {
                self.begin_sketch(part, sketch);
            }
            if consumed {
                self.finish_sketch();
            }
            if let Some(effect) = assembly_effect {
                self.follow_assembly_effect(effect);
            }
        }
        if let Some(id) = saved
            && let Some(draft) = self.drawing_edit.as_mut().filter(|d| d.tab == tab)
        {
            draft.keep_sheet_id(id);
        }
    }
    /// Edição recusada: uma falha atribuída a uma operação aguarda a decisão do usuário.
    fn reject_command(&mut self, tab: u64, command: Command, error: nator_commands::CommandError) {
        self.resolving = None;
        if error.failure.is_some() {
            self.status.record(&error);
        } else {
            self.status.error(&error);
        }
        if let Some(failure) = error.failure
            && self.tabs.iter().any(|t| t.id == tab)
        {
            // Uma resolução que falha em outra operação mantém o rascunho pendente.
            let sketch = self
                .pending_failure
                .take_if(|p| p.tab == tab)
                .and_then(|p| p.sketch);
            self.pending_failure = Some(timeline::PendingFailure {
                tab,
                command,
                failure,
                sketch,
                fixing: false,
            });
        }
    }
    /// Publica uma cena preparada no viewport, preservando o enquadramento em coordenadas
    /// do mundo quando os limites mudam.
    fn show_scene(
        &mut self,
        key: SceneKey,
        bounds: nator_geometry::Bounds,
        mesh: Option<Mesh>,
        prepared: Option<PreparedMesh>,
    ) {
        let mut camera = self.viewport.camera.clone();
        let previous = self.current().scene_bounds.or_else(|| {
            self.current()
                .sketch_edit
                .as_ref()
                .map(|_| sketch_scene::EMPTY_BOUNDS)
        });
        if let Some(previous) = previous {
            camera.reframe(previous, bounds);
            if let Some(transition) = &mut self.current_mut().camera_transition {
                transition.from.reframe(previous, bounds);
                transition.to.reframe(previous, bounds);
            }
        } else {
            let [w, h] = self.viewport.size();
            camera.fit(f64::from(w) / f64::from(h));
        }
        let result = if let Some(prepared) = prepared {
            self.viewport.set_prepared_mesh(&self.gpu.device, &prepared)
        } else {
            self.viewport.clear(&self.gpu.device);
            Ok(())
        };
        match result {
            Ok(()) => {
                self.current_mut().scene_bounds = Some(bounds);
                self.scene = mesh;
                self.rendered = Some(key);
                self.viewport.camera = camera;
            }
            Err(error) => self.status.error(error),
        }
    }
    fn scene_key(&self) -> SceneKey {
        SceneKey {
            tab: self.current().id,
            revision: self.current().session.revision(),
            view: self.current().view.version,
            active: self.current().active_part,
            preview: self.preview.shown,
        }
    }
    fn collect_scene(&mut self) {
        let Some(result) =
            self.scene_worker
                .as_ref()
                .and_then(|receiver| match receiver.try_recv() {
                    Ok(value) => Some(value),
                    Err(mpsc::TryRecvError::Disconnected) => Some(Err(text(T::Failed).into())),
                    Err(mpsc::TryRecvError::Empty) => None,
                })
        else {
            return;
        };
        self.scene_worker = None;
        match result {
            Ok(ready) => {
                if self.requested == Some(ready.key) {
                    self.requested = None;
                }
                if self.scene_key() == ready.key {
                    self.show_scene(ready.key, ready.bounds, ready.mesh, ready.prepared);
                }
            }
            Err(error) => {
                self.requested = None;
                self.status.error(error);
            }
        }
    }

    fn ensure_scene(&mut self, context: &egui::Context) {
        self.collect_scene();
        let key = self.scene_key();
        if self.rendered == Some(key) || self.requested == Some(key) || self.busy() {
            return;
        }
        self.requested = Some(key);
        let document = self.current().session.document().clone();
        let view = self.current().view.clone();
        let (sender, receiver) = mpsc::channel();
        let repaint = context.clone();
        match std::thread::Builder::new()
            .name("scene-worker".into())
            .spawn(move || {
                let result = (|| {
                    let scene = prepare_scene(&document, &view, key.active)?;
                    let (mesh, prepared) = match scene {
                        Some((mesh, prepared)) => (Some(mesh), Some(prepared)),
                        None => (None, None),
                    };
                    let bounds = mesh
                        .as_ref()
                        .map(Mesh::bounds)
                        .unwrap_or_else(|| sketch_scene::document_bounds(&document, &view));
                    Ok(SceneReady {
                        key,
                        bounds,
                        mesh,
                        prepared,
                    })
                })();
                let _ = sender.send(result);
                repaint.request_repaint();
            }) {
            Ok(_) => self.scene_worker = Some(receiver),
            Err(error) => {
                self.requested = None;
                self.status.error(error.to_string());
            }
        }
    }
    /// Importa um modelo para `destination` (peça em construção) ou, sem destino, como
    /// peça nova. O filtro do diálogo segue a origem escolhida.
    fn import(
        &mut self,
        context: &egui::Context,
        source: ImportSource,
        destination: Option<PartId>,
        reference: bool,
    ) {
        self.import_reference = reference;
        let tab = self.current().id;
        let revision = self.current().session.revision();
        let document = self.current().session.document().clone();
        // O seletor começa na pasta do projeto aberto, onde os modelos do usuário
        // costumam ficar. Projetos ainda não salvos mantêm o diretório do sistema.
        let directory = self
            .current()
            .path
            .as_ref()
            .and_then(|path| path.parent())
            .map(std::path::Path::to_path_buf);
        self.start(context, None, move || {
            let (mesh, name) = if source == ImportSource::Reference {
                (
                    reference_bracket().map_err(|e| e.to_string())?,
                    text(T::Reference).into(),
                )
            } else {
                // Os filtros dos diálogos no Linux distinguem maiúsculas: "PECA.STEP" também
                // precisa aparecer.
                let mut dialog = rfd::FileDialog::new().add_filter(
                    text(T::ModelFilter),
                    &["stl", "step", "stp", "3mf", "STL", "STEP", "STP", "3MF"],
                );
                if let Some(directory) = &directory {
                    dialog = dialog.set_directory(directory);
                }
                let Some(path) = dialog.pick_file() else {
                    return Ok(Outcome::Cancelled);
                };
                let name = path
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_else(|| text(T::MeshBody).into());
                if path.extension().is_some_and(|e| {
                    e.eq_ignore_ascii_case("step") || e.eq_ignore_ascii_case("stp")
                }) {
                    #[cfg(feature = "occt")]
                    {
                        let import = Command::ImportStep {
                            path,
                            destination,
                            name,
                        };
                        let command = PreparedCommand::new(
                            document,
                            revision,
                            if reference {
                                Command::ImportAsReference(Box::new(import))
                            } else {
                                import
                            },
                        )
                        .map_err(|e| e.to_string())?;
                        return Ok(Outcome::Prepared { tab, command });
                    }
                    #[cfg(not(feature = "occt"))]
                    {
                        let _ = document;
                        nator_kernel::require_available().map_err(|e| e.to_string())?;
                        return Err(text(T::KernelUnavailable).into());
                    }
                }
                // Sem escala: o painel de confirmação escolhe a unidade do arquivo. O 3MF
                // declara a unidade; a malha chega em milímetros.
                let mesh = if path
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("3mf"))
                {
                    nator_project_io::read_3mf(&path).map_err(|e| e.to_string())?
                } else {
                    nator_project_io::read_stl(&path, 1.).map_err(|e| e.to_string())?
                };
                return Ok(Outcome::MeshRead {
                    tab,
                    revision,
                    destination,
                    name,
                    mesh,
                });
            };
            Ok(Outcome::Imported {
                tab,
                revision,
                destination,
                name,
                geometry: Arc::new(MeshAsset::new(mesh)),
            })
        });
    }
    fn open(&mut self, context: &egui::Context, recovery: Option<PathBuf>) {
        self.read_project_path(context, None, recovery);
    }
    fn open_recent(&mut self, context: &egui::Context, path: PathBuf) {
        self.read_project_path(context, Some(path), None);
    }
    fn read_project_path(
        &mut self,
        context: &egui::Context,
        selected: Option<PathBuf>,
        recovery: Option<PathBuf>,
    ) {
        self.start(context, None, move || {
            let is_recovery = recovery.is_some();
            let path = if let Some(path) = recovery.or(selected) {
                path
            } else {
                let Some(path) = rfd::FileDialog::new()
                    .add_filter(text(T::FileFilter), &["3dnator"])
                    .pick_file()
                else {
                    return Ok(Outcome::Cancelled);
                };
                path
            };
            let path = path.canonicalize().map_err(|e| e.to_string())?;
            let document = read_project(&path).map_err(|e| e.to_string())?;
            Ok(Outcome::Opened {
                document,
                path: (!is_recovery).then(|| path.clone()),
                recovery: is_recovery.then_some(path),
            })
        });
    }
    fn save(&mut self, context: &egui::Context, tab_id: u64, save_as: bool, close_after: bool) {
        if self
            .tabs
            .iter()
            .find(|t| t.id == tab_id)
            .is_some_and(|t| t.sketch_edit.as_ref().is_some_and(|w| w.pending.is_some()))
        {
            self.status.warning(text(T::PendingEdit));
            return;
        }
        let other_paths = self
            .tabs
            .iter()
            .filter(|t| t.id != tab_id)
            .filter_map(|t| t.path.clone())
            .collect::<Vec<_>>();
        let Some(tab) = self.find_tab(tab_id) else {
            return;
        };
        let document = tab.session.document().clone();
        let state = tab.session.state();
        let existing = if save_as { None } else { tab.path.clone() };
        let recovery = tab.recovery_path.clone();
        let recovery_source = tab.recovery_source.clone();
        self.start(context, None, move || {
            let mut path = if let Some(path) = existing {
                path
            } else {
                let Some(path) = rfd::FileDialog::new()
                    .add_filter(text(T::FileFilter), &["3dnator"])
                    .set_file_name("projeto.3dnator")
                    .save_file()
                else {
                    return Ok(Outcome::Cancelled);
                };
                path
            };
            if !path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("3dnator"))
            {
                path.set_extension("3dnator");
            }
            let canonical = path.canonicalize().unwrap_or_else(|_| path.clone());
            if other_paths.contains(&canonical) {
                return Err(text(T::FileAlreadyOpen).into());
            }
            write_project(&path, &document).map_err(|e| e.to_string())?;
            // A recuperação só é removida após a confirmação da gravação principal.
            let _ = nator_project_io::remove_recovery(&recovery);
            if let Some(source) = recovery_source {
                let _ = nator_project_io::remove_recovery(&source);
            }
            Ok(Outcome::Saved {
                tab: tab_id,
                state,
                path: path.canonicalize().unwrap_or(path),
                close_after,
            })
        });
    }
    /// Exporta o escopo da aba capturada com cores e estrutura de montagem.
    fn export_step(
        &mut self,
        context: &egui::Context,
        tab: u64,
        scope: nator_commands::export::StepScope,
    ) {
        let Some(tab) = self.tabs.iter().find(|t| t.id == tab) else {
            return;
        };
        let document = tab.session.document().clone();
        let name = match scope {
            nator_commands::export::StepScope::Body(id) => {
                document.body(id).map(|b| b.name.as_str())
            }
            nator_commands::export::StepScope::Part(id) => {
                document.part(id).map(|p| p.name.as_str())
            }
            nator_commands::export::StepScope::Assembly => Some(document.name()),
        }
        .unwrap_or(document.name())
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect::<String>();
        self.start(context, None, move || {
            let Some(mut path) = rfd::FileDialog::new()
                .add_filter(text(T::StepFilter), &["step", "stp"])
                .set_file_name(format!("{name}.step"))
                .save_file()
            else {
                return Ok(Outcome::Cancelled);
            };
            if !path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("step") || e.eq_ignore_ascii_case("stp"))
            {
                path.set_extension("step");
            }
            if path.exists() {
                return Err(text(T::OutputExists).into());
            }
            #[cfg(feature = "occt")]
            {
                let scene = nator_commands::export::step_scene(&document, scope)
                    .map_err(|e| e.to_string())?;
                // Gerar em temporário e publicar sem substituir um arquivo existente.
                nator_project_io::export_step(&path, |temp| {
                    scene.write(temp).map_err(|e| e.to_string())
                })
                .map_err(|e| e.to_string())?;
                Ok(Outcome::Exported)
            }
            #[cfg(not(feature = "occt"))]
            {
                let _ = (document, scope);
                nator_kernel::require_available().map_err(|e| e.to_string())?;
                Err(text(T::KernelUnavailable).into())
            }
        });
    }
    fn collect_recovery(&mut self) {
        let Some(result) =
            self.recovery_worker
                .as_ref()
                .and_then(|w| match w.receiver.try_recv() {
                    Ok(value) => Some(value),
                    Err(mpsc::TryRecvError::Disconnected) => Some(Err(text(T::Failed).into())),
                    Err(mpsc::TryRecvError::Empty) => None,
                })
        else {
            return;
        };
        let Some(finished) = self.recovery_worker.take() else {
            return;
        };
        match result {
            Ok(()) => {
                if let Some(tab) = self.find_tab(finished.tab) {
                    if tab.session.is_dirty() {
                        tab.recovery_state = Some(finished.state);
                        if !self.busy() {
                            self.status.set(text(T::RecoverySaved));
                        }
                    } else {
                        // A aba foi salva enquanto a recuperação gravava: remove o temporário.
                        let _ = nator_project_io::remove_recovery(&finished.path);
                    }
                } else {
                    let _ = nator_project_io::remove_recovery(&finished.path);
                }
            }
            Err(_) => {
                // Evita repetir em loop em caso de erro de disco; próxima edição tenta de novo.
                if let Some(tab) = self.find_tab(finished.tab) {
                    tab.recovery_state = Some(finished.state);
                }
            }
        }
    }

    fn maybe_recover(&mut self, context: &egui::Context) {
        self.collect_recovery();
        if self.recovery_worker.is_some() || self.busy() {
            return;
        }
        let pending = self
            .tabs
            .iter()
            .find(|t| t.session.is_dirty() && t.recovery_state != Some(t.session.state()));
        let Some(tab) = pending else {
            return;
        };
        const RECOVERY_DEBOUNCE: Duration = Duration::from_secs(15);
        let elapsed = tab.changed_at.elapsed();
        if elapsed < RECOVERY_DEBOUNCE {
            context.request_repaint_after(RECOVERY_DEBOUNCE - elapsed);
            return;
        }
        let id = tab.id;
        let state = tab.session.state();
        let path = tab.recovery_path.clone();
        let worker_path = path.clone();
        let document = tab.session.document().clone();
        let (sender, receiver) = mpsc::channel();
        let repaint = context.clone();
        if std::thread::Builder::new()
            .name("project-recovery".into())
            .spawn(move || {
                let result = nator_project_io::write_recovery(&worker_path, &document)
                    .map_err(|e| e.to_string());
                let _ = sender.send(result);
                repaint.request_repaint();
            })
            .is_ok()
        {
            self.recovery_worker = Some(RecoveryWorker {
                tab: id,
                state,
                path,
                receiver,
            });
        }
    }
    fn close_tab(&mut self, id: u64) {
        let previous_active = self.current().id;
        let Some(index) = self.tabs.iter().position(|t| t.id == id) else {
            return;
        };
        if self.tabs.len() == 1 {
            let result = Document::new(text(T::Untitled))
                .map_err(|e| e.to_string())
                .and_then(|doc| self.add_tab(doc, None, None));
            if let Err(error) = result {
                self.status.error(error);
                return;
            }
        }
        let tab = self.tabs.remove(index);
        let _ = nator_project_io::remove_recovery(&tab.recovery_path);
        if let Some(source) = tab.recovery_source {
            let _ = nator_project_io::remove_recovery(&source);
        }
        self.active = self
            .tabs
            .iter()
            .position(|t| t.id == previous_active)
            .unwrap_or_else(|| index.min(self.tabs.len() - 1));
        self.viewport.clear(&self.gpu.device);
        self.scene = None;
        self.viewport.camera = self.current().camera.clone();
        self.invalidate_scene();
        self.pending_close = None;
    }
    fn request_close(&mut self, id: u64) {
        if self.busy() {
            return;
        }
        if self.tabs.iter().any(|t| t.id == id && t.modified()) {
            self.pending_close = Some(id);
        } else {
            self.close_tab(id);
        }
    }
}

impl eframe::App for Editor {
    fn raw_input_hook(&mut self, context: &egui::Context, input: &mut egui::RawInput) {
        self.route_camera_input(context, input);
    }
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.draw(ui);
    }
    fn on_exit(&mut self) {
        self.gpu.renderer.write().free_texture(&self.texture);
    }
}
impl Editor {
    fn draw(&mut self, ui: &mut egui::Ui) {
        // O tema do sistema pode mudar com o programa aberto: a vista acompanha.
        if theme::sync(ui.ctx()) {
            self.viewport.set_background(canvas_color());
        }
        self.collect(ui.ctx());
        command_panel::publish_settings(ui.ctx(), self.current().session.document().settings());
        if ui.ctx().input(|i| i.viewport().close_requested()) && !self.allow_exit {
            ui.ctx()
                .send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.want_exit = true;
        }
        if self.want_exit && !self.busy() && self.pending_close.is_none() {
            if let Some(tab) = self.tabs.iter().find(|t| t.modified()) {
                self.pending_close = Some(tab.id);
            } else {
                self.allow_exit = true;
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
        self.poll_preview(ui.ctx());
        self.ensure_scene(ui.ctx());
        // Um diálogo já aberto recebe Enter/Esc antes dos painéis de comando.
        // Mensagens geradas neste quadro ainda podem abrir ao final do desenho.
        let status_open = self.status.has_pending();
        if status_open {
            self.status_dialog(ui.ctx());
        }
        self.shortcuts(ui.ctx());
        self.toolbar(ui);
        self.canvas(ui);
        // Depois do canvas: árvore e balões flutuam sem reduzir a área de edição.
        if self.shell.browser_visible {
            self.tree(ui.ctx());
        }
        self.collapsed_tree(ui.ctx());
        self.edit_balloons(ui.ctx());
        self.navigation_bar(ui.ctx());
        self.sketch_tools_window(ui.ctx());
        self.sketch_action_panel(ui.ctx());
        self.reference_image_panel(ui.ctx());
        self.sketch_text_panel(ui.ctx());
        self.settings_dialog(ui.ctx());
        self.dialogs(ui.ctx());
        self.feature_dialog(ui.ctx());
        self.paint_panel(ui.ctx());
        self.assembly_panel(ui.ctx());
        self.section_panel(ui.ctx());
        self.offset_plane_panel(ui.ctx());
        self.sketch_repair_panel(ui.ctx());
        self.insert_part_panel(ui.ctx());
        self.mesh_import_panel(ui.ctx());
        self.drawing_dialog(ui.ctx());
        self.export_dialog(ui.ctx());
        self.parameter_dialog(ui.ctx());
        self.print_profile_dialog(ui.ctx());
        self.print_check_dialog(ui.ctx());
        self.fit_check_dialog(ui.ctx());
        self.calibration_dialog(ui.ctx());
        self.command_palette(ui.ctx());
        self.timeline_dialogs(ui.ctx());
        self.select_other_popup(ui.ctx());
        self.browser_rename_dialog(ui.ctx());
        self.preview.finish_frame(ui.ctx());
        window_frame::resize_handles(ui);
        self.maybe_recover(ui.ctx());
        if !status_open {
            self.status_dialog(ui.ctx());
        }
    }
}

/// Entrega identificada por aba e revisão, sem depender da aba que está visível.
fn deliver_import(
    tabs: &mut [Tab],
    id: u64,
    revision: u64,
    destination: Option<PartId>,
    name: String,
    geometry: Arc<MeshAsset>,
    reference: bool,
) -> Result<bool, String> {
    let Some(tab) = tabs
        .iter_mut()
        .find(|t| t.id == id && t.session.revision() == revision)
    else {
        return Ok(false);
    };
    let import = Command::ImportMesh {
        destination,
        name,
        geometry,
    };
    if let Effect::Imported { part, body } = tab
        .session
        .execute(if reference {
            Command::ImportAsReference(Box::new(import))
        } else {
            import
        })
        .map_err(|e| e.to_string())?
    {
        tab.selection = Some(Selection::Body { part, id: body });
    }
    tab.changed();
    Ok(true)
}

impl Editor {
    /// Aplica tema e idioma escolhidos (ou os do sistema).
    fn apply_preferences(&mut self, context: &egui::Context) {
        theme::apply(context, self.preferences.theme);
        self.viewport.set_background(canvas_color());
        crate::i18n::set_language(
            self.preferences
                .language
                .unwrap_or_else(crate::i18n::system_language),
        );
        context.request_repaint();
    }
    /// Grava as preferências; falhar não desfaz a escolha, só avisa.
    fn save_preferences(&mut self, context: &egui::Context) {
        self.apply_preferences(context);
        if let Some(path) = &self.preferences_path
            && let Err(error) = self.preferences.save(path)
        {
            self.status.warning(error);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn background_import_targets_original_tab_and_rejects_stale_results()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut tabs = vec![
            Tab::new(1, Document::new("A")?, None, None)?,
            Tab::new(2, Document::new("B")?, None, None)?,
        ];
        let asset = Arc::new(MeshAsset::new(reference_bracket()?));
        assert!(deliver_import(
            &mut tabs,
            1,
            0,
            None,
            "Base".into(),
            Arc::clone(&asset),
            false
        )?);
        assert_eq!(tabs[0].session.document().parts().len(), 1);
        assert!(tabs[1].session.document().parts().is_empty());
        assert!(!deliver_import(
            &mut tabs,
            1,
            0,
            None,
            "Resultado antigo".into(),
            asset,
            false
        )?);
        assert_eq!(tabs[0].session.document().parts().len(), 1);
        Ok(())
    }
}
