//! Realce desenhado sobre a imagem da área 3D: pré-seleção sob o cursor, face ou aresta
//! escolhida e referências dos painéis de comando. Corpos e componentes selecionados são
//! tingidos na própria GPU (estilo de cena); aqui ficam os elementos menores que um corpo e
//! a pré-seleção, que muda a cada movimento do cursor e não pode reconstruir a cena.
//!
//! A geometria vem da malha de exibição, com a face de origem de cada triângulo: é só
//! apresentação. Referências persistidas usam nomes únicos ou índices com assinatura do B-rep.
use super::*;
mod native_edges;
use nator_document::{
    Body,
    assembly::Pick,
    features::{EdgeRef, FaceRef},
};
use nator_geometry::{cross, dot, norm, sub};
use std::collections::HashMap;

/// Intervalo mínimo entre consultas de pré-seleção, para não disputar a interface.
const HOVER_INTERVAL: Duration = Duration::from_millis(30);
/// Limiar das consultas síncronas. A seleção neutra continua no trabalhador em cenas maiores.
pub(super) const HOVER_TRIANGLES: usize = 400_000;

/// Geometria de realce em coordenadas do mundo.
#[derive(Debug, Default, Clone)]
pub(super) struct Overlay {
    /// Segmentos com a normal do triângulo de origem; segmentos de costas são omitidos.
    pub segments: Vec<([Point3; 2], Option<Point3>)>,
    pub triangles: Vec<[Point3; 3]>,
    pub points: Vec<Point3>,
    /// Contornos com furos de perfis livres, no referencial da montagem.
    pub contours: Vec<Vec<Point3>>,
    /// Desenhar mesmo de costas para a câmera e por cima do que estiver na frente: a face
    /// de trás escolhida com ↑/↓ continua visível através do corpo.
    pub through: bool,
}
impl Overlay {
    pub fn is_empty(&self) -> bool {
        self.segments.is_empty()
            && self.triangles.is_empty()
            && self.points.is_empty()
            && self.contours.is_empty()
    }
    pub(super) fn extend(&mut self, other: Overlay) {
        self.segments.extend(other.segments);
        self.triangles.extend(other.triangles);
        self.points.extend(other.points);
        self.contours.extend(other.contours);
        self.through |= other.through;
    }
}

/// Aparência do realce.
/// Faces da mesma concordância das escolhidas no Remover faces.
pub(super) const DEPENDENT: egui::Color32 = egui::Color32::from_rgb(214, 48, 48);

#[derive(Clone, Copy)]
pub(super) enum Look {
    Hover,
    Selected,
    /// Faces da mesma concordância das escolhidas (Remover faces), em vermelho.
    Dependent,
    /// Esqueleto do objeto na posição original, durante a movimentação.
    Ghost,
}
impl Look {
    fn color(self, alpha: u8) -> egui::Color32 {
        match self {
            Self::Ghost => egui::Color32::from_rgba_unmultiplied(70, 80, 96, alpha),
            Self::Hover => egui::Color32::from_rgba_unmultiplied(64, 156, 236, alpha),
            Self::Selected => egui::Color32::from_rgba_unmultiplied(28, 104, 196, alpha),
            Self::Dependent => egui::Color32::from_rgba_unmultiplied(
                DEPENDENT.r(),
                DEPENDENT.g(),
                DEPENDENT.b(),
                alpha,
            ),
        }
    }
}

/// Arestas internas de uma malha: vértices e os dois triângulos vizinhos.
type Adjacency = Vec<(u32, u32, usize, usize)>;
/// Arestas vivas com a normal do triângulo que as marca.
type Creases = Vec<([Point3; 2], Point3)>;

/// Dados derivados por geometria, reaproveitados enquanto o `MeshAsset` for o mesmo.
#[derive(Default)]
pub(super) struct Cache {
    stamp: u64,
    creases: HashMap<usize, (u64, Arc<Creases>)>,
    adjacency: HashMap<usize, (u64, Arc<Adjacency>)>,
    pub(super) native_edges: native_edges::NativeEdges,
}
impl Cache {
    fn key(body: &Body) -> usize {
        Arc::as_ptr(&body.geometry) as usize
    }
    fn next_stamp(&mut self) -> u64 {
        self.stamp = self.stamp.wrapping_add(1);
        self.stamp
    }
    fn trim_map<T>(map: &mut HashMap<usize, (u64, T)>, max: usize) {
        if map.len() <= max {
            return;
        }
        let mut stamps: Vec<u64> = map.values().map(|(s, _)| *s).collect();
        let target = max / 2;
        let index = stamps.len().saturating_sub(target);
        let cutoff = *stamps.select_nth_unstable(index).1;
        map.retain(|_, (s, _)| *s >= cutoff);
    }
    fn trim(&mut self) {
        // Mantém as entradas usadas mais recentemente em montagens grandes, sem limpar tudo.
        Self::trim_map(&mut self.creases, 2048);
        Self::trim_map(&mut self.adjacency, 256);
    }
    /// Arestas vivas do corpo, com a normal do triângulo que as marca.
    fn creases(&mut self, body: &Body) -> Arc<Creases> {
        let key = Self::key(body);
        let stamp = self.next_stamp();
        if let Some((last, cached)) = self.creases.get_mut(&key) {
            *last = stamp;
            return Arc::clone(cached);
        }
        self.trim();
        let mesh = body.geometry.mesh();
        let mut out = Vec::new();
        for (triangle, mask) in mesh.triangles().iter().zip(body.geometry.creases()) {
            let points = mesh.triangle_points(*triangle);
            let normal = cross(sub(points[1], points[0]), sub(points[2], points[0]));
            for k in 0..3 {
                // Bit k: aresta oposta ao canto k (ver `Mesh::edge_analysis`).
                if mask & (1 << k) != 0 {
                    out.push(([points[(k + 1) % 3], points[(k + 2) % 3]], normal));
                }
            }
        }
        let value = Arc::new(out);
        self.creases.insert(key, (stamp, Arc::clone(&value)));
        value
    }
    fn adjacency(&mut self, body: &Body) -> Arc<Adjacency> {
        let key = Self::key(body);
        let stamp = self.next_stamp();
        if let Some((last, cached)) = self.adjacency.get_mut(&key) {
            *last = stamp;
            return Arc::clone(cached);
        }
        self.trim();
        let mut edges: HashMap<(u32, u32), Vec<usize>> = HashMap::new();
        for (index, t) in body.geometry.mesh().triangles().iter().enumerate() {
            for k in 0..3 {
                let (a, b) = (t[k], t[(k + 1) % 3]);
                edges.entry((a.min(b), a.max(b))).or_default().push(index);
            }
        }
        let value = Arc::new(
            edges
                .into_iter()
                .filter_map(|((a, b), list)| match list.as_slice() {
                    [first, second] => Some((a, b, *first, *second)),
                    _ => None,
                })
                .collect(),
        );
        self.adjacency.insert(key, (stamp, Arc::clone(&value)));
        value
    }
}

fn transform(pose: Placement, normal: Point3) -> Point3 {
    sub(pose.apply(normal), pose.apply([0.; 3]))
}

/// Contorno (arestas vivas) de um corpo na pose dada.
pub(super) fn body_outline(cache: &mut Cache, body: &Body, pose: Placement) -> Overlay {
    Overlay {
        segments: cache
            .creases(body)
            .iter()
            .map(|(s, n)| (s.map(|p| pose.apply(p)), Some(transform(pose, *n))))
            .collect(),
        ..Default::default()
    }
}

/// Índice da face de origem pelo nome estável.
fn face_index(body: &Body, name: &str) -> Option<u32> {
    body.face_names
        .iter()
        .position(|n| n == name)
        .and_then(|i| u32::try_from(i).ok())
}

/// Triângulos de uma face de origem.
pub(super) fn face(body: &Body, pose: Placement, face: u32) -> Overlay {
    let Some(faces) = body.geometry.triangle_faces() else {
        return Overlay::default();
    };
    let mesh = body.geometry.mesh();
    Overlay {
        triangles: mesh
            .triangles()
            .iter()
            .zip(faces)
            .filter(|(_, f)| **f == face)
            .map(|(t, _)| mesh.triangle_points(*t).map(|p| pose.apply(p)))
            .collect(),
        ..Default::default()
    }
}

/// Segmentos da fronteira entre duas faces de origem.
pub(super) fn edge(cache: &mut Cache, body: &Body, pose: Placement, pair: [u32; 2]) -> Overlay {
    let Some(faces) = body.geometry.triangle_faces() else {
        return Overlay::default();
    };
    let mesh = body.geometry.mesh();
    let wanted = (pair[0].min(pair[1]), pair[0].max(pair[1]));
    Overlay {
        segments: cache
            .adjacency(body)
            .iter()
            .filter(|(_, _, t, u)| {
                let (f, g) = (faces[*t], faces[*u]);
                (f.min(g), f.max(g)) == wanted
            })
            .map(|(a, b, _, _)| {
                (
                    [
                        pose.apply(mesh.vertices()[*a as usize]),
                        pose.apply(mesh.vertices()[*b as usize]),
                    ],
                    None,
                )
            })
            .collect(),
        ..Default::default()
    }
}

/// Realce de uma referência gravada (aresta por par de faces ou face por nome).
pub(super) fn reference(
    cache: &mut Cache,
    body: &Body,
    pose: Placement,
    kept: &feature_editor::Kept,
) -> Overlay {
    match kept {
        feature_editor::Kept::Edge(EdgeRef::Index { index, signature }) => {
            cache.native_edges.overlay(body, pose, *index, *signature)
        }
        feature_editor::Kept::Edge(EdgeRef::Between([a, b])) => {
            match (face_index(body, a), face_index(body, b)) {
                (Some(a), Some(b)) => edge(cache, body, pose, [a, b]),
                _ => Overlay::default(),
            }
        }
        feature_editor::Kept::Face(FaceRef::Index { index, .. }) => u32::try_from(*index)
            .ok()
            .map(|i| face(body, pose, i))
            .unwrap_or_default(),
        feature_editor::Kept::Face(FaceRef::Named(name)) => face_index(body, name)
            .map(|f| face(body, pose, f))
            .unwrap_or_default(),
        // Vira arestas individuais ao chegar no painel; não fica guardado na seleção.
        feature_editor::Kept::Edges(_) => Overlay::default(),
        feature_editor::Kept::PlanarFace(face, ..) => {
            reference(cache, body, pose, &feature_editor::Kept::Face(face.clone()))
        }
        feature_editor::Kept::Body(_) | feature_editor::Kept::Component(..) => {
            body_outline(cache, body, pose)
        }
    }
}

/// Desenha o realce projetado no retângulo da área 3D.
pub(super) fn draw(
    painter: &egui::Painter,
    camera: &Camera,
    bounds: nator_geometry::Bounds,
    rect: egui::Rect,
    overlay: &Overlay,
    look: Look,
) {
    let toward = camera.direction();
    let project = |p: Point3| sketch_scene::project(camera, bounds, rect, p);
    let mut mesh = egui::Mesh::default();
    let fill = look.color(match look {
        Look::Hover => 70,
        Look::Selected | Look::Dependent => 95,
        Look::Ghost => 0,
    });
    for triangle in &overlay.triangles {
        let normal = cross(sub(triangle[1], triangle[0]), sub(triangle[2], triangle[0]));
        if !overlay.through && dot(normal, toward) <= 0. {
            continue;
        }
        let Some(points) = triangle
            .iter()
            .map(|p| project(*p))
            .collect::<Option<Vec<_>>>()
        else {
            continue;
        };
        let base = mesh.vertices.len() as u32;
        for p in points {
            mesh.colored_vertex(p, fill);
        }
        mesh.add_triangle(base, base + 1, base + 2);
    }
    if !mesh.is_empty() {
        painter.add(egui::Shape::mesh(mesh));
    }
    let stroke = egui::Stroke::new(
        match look {
            Look::Hover => 2.5,
            Look::Selected | Look::Dependent => 3.,
            Look::Ghost => 1.2,
        },
        look.color(255),
    );
    let contours = overlay
        .contours
        .iter()
        .filter_map(|c| c.iter().map(|p| project(*p)).collect::<Option<Vec<_>>>())
        .collect::<Vec<_>>();
    profile_pick::fill(painter, &contours, fill);
    for contour in contours {
        if contour.len() > 1 {
            painter.add(egui::Shape::closed_line(contour, stroke));
        }
    }
    for (segment, normal) in &overlay.segments {
        if !overlay.through && normal.is_some_and(|n| norm(n) > 0. && dot(n, toward) <= 0.) {
            continue;
        }
        if let (Some(a), Some(b)) = (project(segment[0]), project(segment[1])) {
            painter.line_segment([a, b], stroke);
        }
    }
    for point in &overlay.points {
        if let Some(p) = project(*point) {
            painter.circle(p, 5., egui::Color32::WHITE, stroke);
        }
    }
}

/// Pré-seleção calculada para a posição do cursor.
pub(super) struct Hover {
    pub tab: u64,
    pub revision: u64,
    pub position: egui::Pos2,
    /// Contexto que decidiu o tipo de realce (painel, modo de seleção, construção).
    pub context: String,
    pub overlay: Overlay,
    pub label: String,
    /// Cursor de captura desenhado no apoio; o ponteiro do sistema continua livre
    /// para sair do raio sem saltos artificiais ou dependência do sistema operacional.
    pub(super) captured: Option<Point3>,
    computed: Instant,
}

impl Hover {
    /// Realce definido por outro controle (por exemplo, a lista de sobrepostos).
    pub(super) fn fixed(
        tab: u64,
        revision: u64,
        position: egui::Pos2,
        overlay: Overlay,
        label: String,
    ) -> Self {
        Self {
            tab,
            revision,
            position,
            context: String::new(),
            overlay,
            label,
            captured: None,
            computed: Instant::now(),
        }
    }
}

impl Editor {
    /// Contexto de pré-seleção: muda quando o painel, o campo ou o modo mudam.
    fn hover_context(&self) -> String {
        format!(
            "{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}",
            self.alignment_hover_context(),
            self.feature_edit
                .as_ref()
                .and_then(|d| d.field().map(|f| (d.part(), d.output(), f))),
            (self.pick_mode, self.selection_filter),
            self.paint_edit.as_ref().map(|d| d.part),
            self.current().active_part,
            self.current().view.version,
            self.current().section,
            self.viewport.camera,
        )
    }

    /// Documento usado nas seleções: ao editar uma operação, o histórico até antes dela.
    pub(super) fn picking_document(&self) -> Document {
        let mut document = self.current().session.document().clone();
        if let Some(draft) = &self.feature_edit
            && let Some(output) = draft.output()
        {
            live_preview::roll_back(&mut document, draft.part(), output, true);
        }
        self.apply_carried_move(&mut document);
        document
    }

    /// Recalcula a pré-seleção quando o cursor se move sobre a área 3D.
    pub(super) fn update_hover(&mut self, ui: &egui::Ui, response: &egui::Response) {
        // Nos modos de câmera o botão esquerdo não escolhe nada: não há o que antecipar.
        if self.shell.camera_mode.is_some() {
            self.hover = None;
            return;
        }
        // Movendo, o manipulador tem prioridade: nada é realçado sob o cursor.
        if self.move_suppresses_hover() {
            self.hover = None;
            return;
        }
        if self.shell.measure_open {
            self.update_measure_hover(ui, response);
            return;
        }
        if self.current().plane_pick.is_some() {
            self.update_plane_hover(ui, response);
            return;
        }
        if self.gestures.other.is_none() && self.cell_hover_active() {
            self.update_cell_hover(ui, response);
            return;
        }
        // A lista de sobrepostos controla o realce enquanto está aberta.
        if self.gestures.other.is_some() {
            return;
        }
        let position = response.hover_pos();
        let blocked = self.current().sketch_edit.is_some()
            || self.current().plane_pick.is_some()
            || ui.input(|i| i.pointer.any_down())
            || self
                .feature_edit
                .as_ref()
                .is_some_and(|d| d.field() == Some(feature_editor::Field::Profile));
        let heavy = self
            .scene
            .as_ref()
            .is_none_or(|s| s.triangles().len() > HOVER_TRIANGLES);
        let points = self.alignment_pick_mode() == Some(navigation::PickMode::Vertex);
        let faces = self.alignment_pick_mode() == Some(navigation::PickMode::Face);
        // No ponto a ponto e no face a face o realce é o guia do movimento: continua em
        // cenas grandes, com o mesmo intervalo mínimo entre consultas da pré-seleção comum.
        let Some(position) = position.filter(|_| !blocked && (points || faces || !heavy)) else {
            self.hover = None;
            return;
        };
        let tab = self.current().id;
        let revision = self.current().session.revision();
        let context = self.hover_context();
        if points {
            if heavy
                && let Some(hover) = &self.hover
                && hover.tab == tab
                && hover.revision == revision
                && hover.context == context
                && hover.computed.elapsed() < HOVER_INTERVAL
            {
                if hover.captured.is_some() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::None);
                }
                if hover.position.distance(position) >= 1.5 {
                    ui.ctx().request_repaint_after(HOVER_INTERVAL);
                }
                return;
            }
            let Some(bounds) = self.current().scene_bounds else {
                return;
            };
            let document = self.picking_document();
            let model = self.point_target(&document, response.rect, position, ui.ctx());
            // Rascunhos e origens ganham do modelo, salvo um ponto do modelo capturado mais
            // perto do cursor.
            let reference = self
                .alignment_reference_point(bounds, response.rect, position)
                .filter(|(distance, ..)| {
                    model
                        .as_ref()
                        .is_none_or(|t| !t.captured || *distance <= t.distance)
                });
            // Sem corpo mapeado, a pré-seleção mostra o corpo a escolher; em cenas grandes,
            // o clique basta, sem consultar a cena a cada movimento.
            let choose_body =
                model.is_none() && reference.is_none() && self.alignment_awaits_body();
            if choose_body && heavy {
                self.hover = None;
                return;
            }
            if !choose_body {
                let (overlay, label, captured) = if let Some((_, point, label)) = reference {
                    (
                        Overlay {
                            points: vec![point],
                            ..Default::default()
                        },
                        label,
                        Some(point),
                    )
                } else if let Some(target) = model {
                    let label = match target.kind {
                        nator_commands::point_snap::PointKind::CircleCenter => {
                            text(if target.virtual_center {
                                T::VirtualCenter
                            } else {
                                T::CircleCenterPoint
                            })
                            .into()
                        }
                        nator_commands::point_snap::PointKind::ArcCenter => {
                            text(if target.virtual_center {
                                T::VirtualArcCenter
                            } else {
                                T::ArcCenterPoint
                            })
                            .into()
                        }
                        nator_commands::point_snap::PointKind::CircleBoundary => {
                            text(T::CircleBoundaryPoint).into()
                        }
                        nator_commands::point_snap::PointKind::EdgeMidpoint => {
                            text(T::EdgeMidpoint).into()
                        }
                        nator_commands::point_snap::PointKind::FaceCenter => {
                            text(T::FaceCenter).into()
                        }
                        nator_commands::point_snap::PointKind::Vertex => document
                            .body(target.pick.body)
                            .map(|b| b.name.clone())
                            .unwrap_or_default(),
                    };
                    (
                        Overlay {
                            points: vec![target.pick.point],
                            // O centro realça também o perímetro do círculo ou arco.
                            segments: target
                                .outline
                                .windows(2)
                                .map(|w| ([w[0], w[1]], None))
                                .collect(),
                            ..Default::default()
                        },
                        label,
                        target.captured.then_some(target.pick.point),
                    )
                } else {
                    (Overlay::default(), String::new(), None)
                };
                if captured.is_some() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::None);
                }
                self.hover = Some(Hover {
                    tab,
                    revision,
                    position,
                    context,
                    overlay,
                    label,
                    captured,
                    computed: Instant::now(),
                });
                return;
            }
        }
        // Ferramenta esperando uma face: ↑/↓ percorrem as faces sob o cursor.
        let face_await = self
            .feature_edit
            .as_ref()
            .is_some_and(|d| d.awaiting() == Some(feature_editor::Awaiting::Face));
        if face_await && self.face_layers.update(ui.ctx(), position) {
            self.hover = None;
        }
        if let Some(hover) = &self.hover
            && hover.tab == tab
            && hover.revision == revision
            && hover.context == context
            && (hover.position.distance(position) < 1.5
                || hover.computed.elapsed() < HOVER_INTERVAL)
        {
            if hover.position.distance(position) >= 1.5 {
                ui.ctx().request_repaint_after(HOVER_INTERVAL);
            }
            return;
        }
        let Some(bounds) = self.current().scene_bounds else {
            return;
        };
        let rect = response.rect;
        let ray = self.viewport.camera.world_ray(
            [
                f64::from((position.x - rect.center().x) / rect.width() * 2.),
                f64::from((rect.center().y - position.y) / rect.height() * 2.),
            ],
            bounds,
            f64::from(rect.aspect_ratio()),
        );
        let document = self.picking_document();
        let view = self.current().view.clone();
        let pick = if face_await {
            let layers =
                navigation::face_layers(&document, &view, self.current().section, ray, |p| {
                    document.face_at(p).is_ok()
                });
            self.face_layers.count = layers.len();
            layers.get(self.face_layers.layer).cloned().flatten()
        } else {
            document
                .pick_all_clipped_with(
                    ray,
                    |occurrence| view.pickable(occurrence),
                    section::clip(self.current().section),
                )
                .ok()
                .and_then(|picks| section::first_visible(picks, self.current().section))
        };
        let (mut overlay, label) = match pick {
            Some(pick) => self.pick_overlay(&document, &pick),
            None => (Overlay::default(), String::new()),
        };
        overlay.through = face_await && self.face_layers.layer > 0;
        let label = if face_await && !label.is_empty() {
            self.face_layers.label(&label)
        } else {
            label
        };
        self.hover = Some(Hover {
            tab,
            revision,
            position,
            context,
            overlay,
            label,
            captured: None,
            computed: Instant::now(),
        });
    }

    /// O que realçar para um ponto escolhido, conforme o painel ativo ou o modo de seleção.
    pub(super) fn pick_overlay(&mut self, document: &Document, pick: &Pick) -> (Overlay, String) {
        let Some(body) = document.body(pick.body) else {
            return Default::default();
        };
        let pose = pick
            .placement
            .compose(body.placement)
            .unwrap_or(pick.placement);
        let face_of = |pick: &Pick| {
            body.geometry
                .triangle_faces()
                .and_then(|faces| faces.get(pick.triangle).copied())
        };
        let awaiting = self
            .paint_edit
            .as_ref()
            .map(|_| feature_editor::Awaiting::Face)
            .or_else(|| self.feature_edit.as_ref().and_then(|d| d.awaiting()));
        let other_part = self
            .paint_edit
            .as_ref()
            .is_some_and(|d| d.part != pick.part)
            || self
                .feature_edit
                .as_ref()
                .is_some_and(|d| d.part() != pick.part);
        let construction = self.current().in_edit(pick);
        let mode = if self.selection_active() {
            let rect = self.canvas_rect;
            let bounds = self.display_bounds();
            let position = sketch_scene::project(&self.viewport.camera, bounds, rect, pick.point)
                .unwrap_or(rect.center());
            self.selection_filter
                .resolve(document, pick, self.pick_reach(position, rect, bounds))
        } else {
            self.pick_mode
        };
        let external_limit = self
            .feature_edit
            .as_ref()
            .is_some_and(|d| d.accepts_external_limit());
        let awaits_body = self.alignment_awaits_body();
        let alignment_face = self.alignment_face_eligible(pick);
        let selecting = self.selection_active();
        let cache = &mut self.highlight_cache;
        // Face a face: realça só a face elegível, inclusive nos objetos translúcidos fora da
        // peça em construção; o rótulo diz de quem ela é.
        if let Some(eligible) = alignment_face {
            if !eligible {
                return Default::default();
            }
            let owner = if construction {
                body.name.clone()
            } else {
                document
                    .instance(pick.instance)
                    .map(|i| i.name.clone())
                    .unwrap_or_else(|| body.name.clone())
            };
            return match face_of(pick) {
                Some(f) => (face(body, pose, f), owner),
                None => (
                    Overlay {
                        triangles: vec![pick.vertices],
                        ..Default::default()
                    },
                    owner,
                ),
            };
        }
        // Ponto a ponto antes de escolher o corpo: realça o corpo inteiro a mapear.
        if awaits_body {
            return (body_outline(cache, body, pose), body.name.clone());
        }
        if let Some(awaiting) = awaiting {
            if other_part && !external_limit {
                return Default::default();
            }
            return match awaiting {
                feature_editor::Awaiting::Edge => match document.edge_faces_at(pick) {
                    Ok([a, b]) => (
                        edge(cache, body, pose, [a as u32, b as u32]),
                        format!("#{} × #{}", a + 1, b + 1),
                    ),
                    _ => Default::default(),
                },
                feature_editor::Awaiting::Face => match face_of(pick) {
                    Some(f) => (
                        face(body, pose, f),
                        body.face_names.get(f as usize).cloned().unwrap_or_default(),
                    ),
                    None => Default::default(),
                },
                feature_editor::Awaiting::Body | feature_editor::Awaiting::Component => {
                    (body_outline(cache, body, pose), body.name.clone())
                }
            };
        }
        // Fora da peça em construção, a unidade é o componente inteiro.
        if !construction && !selecting {
            let mut overlay = Overlay::default();
            let occurrence = document.occurrence_at(pick).ok();
            let root = occurrence
                .as_ref()
                .and_then(|o| o.path.first())
                .copied()
                .unwrap_or(pick.instance);
            if let Ok(occurrences) = document.occurrences() {
                for occurrence in occurrences.iter().filter(|o| o.path.first() == Some(&root)) {
                    if let Some(part) = document
                        .instance(occurrence.instance)
                        .and_then(|i| document.part(i.part))
                    {
                        for body in part.shown_bodies() {
                            if let Ok(pose) = occurrence.placement.compose(body.placement) {
                                overlay.extend(body_outline(cache, body, pose));
                            }
                        }
                    }
                }
            }
            let name = document
                .instance(root)
                .map(|i| i.name.clone())
                .unwrap_or_default();
            return (overlay, name);
        }
        selection_overlay(document, pick, mode, cache)
    }

    /// Realces persistentes (referências do painel e face/aresta escolhida) e a pré-seleção.
    pub(super) fn draw_highlights(&mut self, ui: &egui::Ui, rect: egui::Rect) {
        self.update_selected_area(ui.ctx());
        self.viewport.clear_hover();
        let Some(bounds) = self.current().scene_bounds else {
            return;
        };
        let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        let camera = self.viewport.camera.clone();
        let mut selected = Overlay::default();
        let mut dependent = Overlay::default();
        // Referências escolhidas no painel de comando, sobre o corpo base.
        if let Some(draft) = self
            .feature_edit
            .as_ref()
            .filter(|d| d.tab() == self.current().id)
        {
            let document = self.picking_document();
            if let (Some(base), Ok(placement)) = (
                draft.base().and_then(|id| document.body(id).cloned()),
                sketch_scene::part_placement(self.current(), draft.part()),
            ) {
                let pose = placement.compose(base.placement).unwrap_or(placement);
                self.highlight_cache.native_edges.prepare(
                    &base,
                    draft.references().filter_map(|r| match r {
                        feature_editor::Kept::Edge(EdgeRef::Index { index, signature }) => {
                            Some((*index, *signature))
                        }
                        _ => None,
                    }),
                    ui.ctx(),
                );
                for kept in draft.references() {
                    selected.extend(reference(&mut self.highlight_cache, &base, pose, kept));
                }
                for face in draft.dependent_faces() {
                    dependent.extend(reference(
                        &mut self.highlight_cache,
                        &base,
                        pose,
                        &feature_editor::Kept::Face(face),
                    ));
                }
                selected
                    .points
                    .extend(draft.sliver_points().map(|p| placement.apply(p)));
                // Contatos ficam em cantos internos: o ponto os mantém visíveis de longe.
                for line in draft.contact_lines() {
                    let line = line.iter().map(|p| placement.apply(*p)).collect::<Vec<_>>();
                    selected.points.extend(line.first());
                    selected
                        .segments
                        .extend(line.windows(2).map(|s| ([s[0], s[1]], None)));
                }
            }
        }
        // Todas as faces/células escolhidas permanecem realçadas, independentemente do hover.
        if let Some(draft) = self
            .feature_edit
            .as_ref()
            .filter(|d| d.tab() == self.current().id)
        {
            let document = self.picking_document();
            if let Ok(placement) = sketch_scene::part_placement(self.current(), draft.part()) {
                for area in draft
                    .face_areas()
                    .into_iter()
                    .filter(|a| a.boundaries.is_empty())
                {
                    if let Some(body) = document.body(area.body) {
                        let pose = placement.compose(body.placement).unwrap_or(placement);
                        selected.extend(reference(
                            &mut self.highlight_cache,
                            body,
                            pose,
                            &feature_editor::Kept::Face(area.face),
                        ));
                    }
                }
                if let Some(cell) = draft.area_overlay() {
                    selected.extend(cell.clone());
                }
            }
        }
        if let Some(draft) = self
            .paint_edit
            .as_ref()
            .filter(|d| d.tab == self.current().id)
        {
            let document = self.current().session.document().clone();
            if let Ok(placement) = sketch_scene::part_placement(self.current(), draft.part) {
                for target in &draft.targets {
                    if let Some(body) = document.body(target.body()) {
                        let pose = placement.compose(body.placement).unwrap_or(placement);
                        let mut overlay = match target {
                            nator_commands::painting::Target::Body(_) => {
                                body_outline(&mut self.highlight_cache, body, pose)
                            }
                            nator_commands::painting::Target::Face { face, .. } => reference(
                                &mut self.highlight_cache,
                                body,
                                pose,
                                &feature_editor::Kept::Face(face.clone()),
                            ),
                        };
                        // O contorno indica seleção sem cobrir a cor real da prévia.
                        overlay.triangles.clear();
                        selected.extend(overlay);
                    }
                }
            }
        }
        if let Some(point) = self.print_check_focus().or(self.fit_check_focus()) {
            selected.points.push(point);
        }
        selected
            .segments
            .extend(self.excerpt_edges().into_iter().map(|edge| (edge, None)));
        // Face ou aresta escolhida com o modo de seleção, na peça em construção.
        if self.feature_edit.is_none()
            && self.paint_edit.is_none()
            && self.current().plane_pick.is_none()
            && let Some(pick) = self.current().picked.clone()
            && self.current().view.topology_only == Some(pick.body)
        {
            let document = self.current().session.document().clone();
            if let Some(body) = document.body(pick.body) {
                let pose = pick
                    .placement
                    .compose(body.placement)
                    .unwrap_or(pick.placement);
                let face_of = body
                    .geometry
                    .triangle_faces()
                    .and_then(|faces| faces.get(pick.triangle).copied());
                selected.extend(match (self.pick_mode, face_of) {
                    (navigation::PickMode::Face, Some(f)) => face(body, pose, f),
                    (navigation::PickMode::Edge, Some(_)) => match document.edge_faces_at(&pick) {
                        Ok([a, b]) => {
                            edge(&mut self.highlight_cache, body, pose, [a as u32, b as u32])
                        }
                        _ => Overlay::default(),
                    },
                    (navigation::PickMode::Vertex, _) => Overlay {
                        points: vec![pick.point],
                        ..Default::default()
                    },
                    _ => Overlay::default(),
                });
            }
        }
        if let Some(ghost) = self.move_ghost() {
            draw(&painter, &camera, bounds, rect, &ghost, Look::Ghost);
        }
        if !dependent.is_empty() {
            draw(&painter, &camera, bounds, rect, &dependent, Look::Dependent);
        }
        if !selected.is_empty() {
            draw(&painter, &camera, bounds, rect, &selected, Look::Selected);
        }
        if let Some(hover) = self
            .hover
            .as_ref()
            .filter(|h| h.tab == self.current().id && !h.overlay.is_empty())
        {
            if self.current().section_plane().is_some() && !hover.overlay.through {
                let mut segments: Vec<_> = hover
                    .overlay
                    .segments
                    .iter()
                    .filter(|(_, normal)| {
                        normal.is_none_or(|n| norm(n) == 0. || dot(n, camera.direction()) > 0.)
                    })
                    .map(|(segment, _)| *segment)
                    .collect();
                for contour in &hover.overlay.contours {
                    segments.extend(
                        contour
                            .iter()
                            .zip(contour.iter().cycle().skip(1))
                            .take(contour.len())
                            .map(|(a, b)| [*a, *b]),
                    );
                }
                self.viewport.set_hover(
                    &self.gpu.device,
                    &hover.overlay.triangles,
                    &segments,
                    &hover.overlay.points,
                );
            } else {
                draw(&painter, &camera, bounds, rect, &hover.overlay, Look::Hover);
            }
            if let Some(point) = hover.captured
                && let Some(p) = sketch_scene::project(&camera, bounds, rect, point)
            {
                let stroke = egui::Stroke::new(1.5, theme::accent());
                for axis in [egui::vec2(11., 0.), egui::vec2(0., 11.)] {
                    painter.line_segment(
                        [p - axis, p + axis],
                        egui::Stroke::new(3.5, egui::Color32::WHITE),
                    );
                    painter.line_segment([p - axis, p + axis], stroke);
                }
            }
            if !hover.label.is_empty() {
                let galley = painter.layout_no_wrap(
                    hover.label.clone(),
                    egui::FontId::proportional(11.5),
                    egui::Color32::WHITE,
                );
                let at = hover.position + egui::vec2(14., 14.);
                let frame = egui::Rect::from_min_size(at, galley.size() + egui::vec2(10., 6.));
                painter.rect_filled(
                    frame,
                    4,
                    egui::Color32::from_rgba_unmultiplied(40, 49, 64, 220),
                );
                painter.galley(at + egui::vec2(5., 3.), galley, egui::Color32::WHITE);
            }
        }
    }
}

/// Realce do alvo de seleção, também calculável no trabalhador de cenas grandes.
pub(super) fn selection_overlay(
    document: &Document,
    pick: &Pick,
    mode: navigation::PickMode,
    cache: &mut Cache,
) -> (Overlay, String) {
    let Some(body) = document.body(pick.body) else {
        return Default::default();
    };
    let pose = pick
        .placement
        .compose(body.placement)
        .unwrap_or(pick.placement);
    let face_of = |pick: &Pick| {
        body.geometry
            .triangle_faces()
            .and_then(|faces| faces.get(pick.triangle).copied())
    };
    match mode {
        navigation::PickMode::Face => match face_of(pick) {
            Some(f) => (face(body, pose, f), body.name.clone()),
            None => (
                Overlay {
                    triangles: vec![pick.vertices],
                    ..Default::default()
                },
                body.name.clone(),
            ),
        },
        navigation::PickMode::Edge => {
            let mut snapped = pick.clone();
            navigation::snap_topology(document, &mut snapped, navigation::PickMode::Edge);
            let overlay = match document.edge_faces_at(pick) {
                Ok([a, b]) => edge(cache, body, pose, [a as u32, b as u32]),
                // Malhas: a aresta do triângulo mais próxima do cursor.
                _ => Overlay {
                    segments: vec![([snapped.vertices[0], snapped.vertices[1]], None)],
                    ..Default::default()
                },
            };
            (overlay, body.name.clone())
        }
        navigation::PickMode::Vertex => {
            let mut snapped = pick.clone();
            navigation::snap_topology(document, &mut snapped, navigation::PickMode::Vertex);
            (
                Overlay {
                    points: vec![snapped.point],
                    ..Default::default()
                },
                body.name.clone(),
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A face de baixo de um cubo, vista de cima, está de costas para a câmera: o realce
    /// comum a descarta, mas o realce "através" (face escolhida com ↑/↓) a desenha.
    #[test]
    fn back_faces_are_drawn_only_when_the_overlay_goes_through() {
        let mut camera = Camera::default();
        camera.set_direction([0., 0., 1.]);
        let bounds = nator_geometry::Bounds {
            min: [0., 0., 0.],
            max: [20., 20., 20.],
        };
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(400., 300.));
        // Normal −Z: de costas para quem olha de cima.
        let bottom = [[0., 0., 0.], [0., 20., 0.], [20., 0., 0.]];
        let shapes = |through: bool| {
            let context = egui::Context::default();
            let mut count = 0;
            let mut output = context.run_ui(egui::RawInput::default(), |ui| {
                let overlay = Overlay {
                    triangles: vec![bottom],
                    segments: vec![([bottom[0], bottom[1]], Some([0., 0., -1.]))],
                    through,
                    ..Default::default()
                };
                draw(ui.painter(), &camera, bounds, rect, &overlay, Look::Hover);
            });
            output.textures_delta.clear();
            for clipped in &output.shapes {
                if matches!(
                    clipped.shape,
                    egui::Shape::Mesh(_) | egui::Shape::LineSegment { .. }
                ) {
                    count += 1;
                }
            }
            count
        };
        assert_eq!(shapes(false), 0);
        assert!(shapes(true) >= 2);
    }
}
