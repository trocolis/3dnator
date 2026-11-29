// Ponte original do 3dnator. Somente esta camada conhece os tipos do OCCT.
//
// Convenções do ABI:
// - Toda função é noexcept; exceções do OCCT/C++ viram `false`/nullptr e uma mensagem em
//   `nator_last_error`, válida até a próxima chamada na mesma thread.
// - `Shape*` é propriedade exclusiva do chamador e liberado com `nator_release`.
// - Índices de faces e arestas são base 0 e seguem a ordem de `TopExp::MapShapes`, que é
//   determinística para a mesma estrutura topológica e preservada na serialização B-rep.
// - Cada operação registra a origem das faces do resultado (`origins`), em trios
//   (tipo, entrada, índice). O lado Rust transforma essas origens em nomes estáveis.
#include <Bnd_Box.hxx>
#include <BRep_Builder.hxx>
#include <BRep_Tool.hxx>
#include <BRepAdaptor_Curve.hxx>
#include <BRepAdaptor_Surface.hxx>
#include <BRepAlgoAPI_BooleanOperation.hxx>
#include <BRepAlgoAPI_Common.hxx>
#include <BRepAlgoAPI_Cut.hxx>
#include <BRepAlgoAPI_Defeaturing.hxx>
#include <BRepAlgoAPI_Fuse.hxx>
#include <BRepBndLib.hxx>
#include <BRepBuilderAPI_MakeEdge.hxx>
#include <BRepBuilderAPI_MakeVertex.hxx>
#include <BRepBuilderAPI_MakeFace.hxx>
#include <BRepBuilderAPI_MakeShape.hxx>
#include <BRepBuilderAPI_MakeWire.hxx>
#include <BRepBuilderAPI_NurbsConvert.hxx>
#include <BRepBuilderAPI_Transform.hxx>
#include <BRepCheck_Analyzer.hxx>
#include <BRepFilletAPI_MakeChamfer.hxx>
#include <BRepFilletAPI_MakeFillet.hxx>
#include <BRepExtrema_DistShapeShape.hxx>
#include <BRepGProp.hxx>
#include <BRepGProp_Face.hxx>
#include <BRepClass_FaceClassifier.hxx>
#include <BRepAdaptor_Curve2d.hxx>
#include <BRepMesh_IncrementalMesh.hxx>
#include <BRepOffsetAPI_MakeThickSolid.hxx>
#include <BRepPrimAPI_MakeBox.hxx>
#include <BRepPrimAPI_MakeCylinder.hxx>
#include <BRepPrimAPI_MakePrism.hxx>
#include <BRepPrimAPI_MakeRevol.hxx>
#include <BRepTools.hxx>
#include <BRepTools_WireExplorer.hxx>
#include <ElSLib.hxx>
#include <GC_MakeArcOfCircle.hxx>
#include <GCPnts_AbscissaPoint.hxx>
#include <Geom2d_Curve.hxx>
#include <Geom_BSplineSurface.hxx>
#include <Geom_TrimmedCurve.hxx>
#include <Poly_PolygonOnTriangulation.hxx>
#include <gp_Ax1.hxx>
#include <gp_Ax2.hxx>
#include <gp_Ax3.hxx>
#include <gp_Circ.hxx>
#include <gp_Dir.hxx>
#include <gp_Pln.hxx>
#include <gp_Pnt.hxx>
#include <gp_Trsf.hxx>
#include <gp_Vec.hxx>
#include <GProp_GProps.hxx>
#include <IFSelect_ReturnStatus.hxx>
#include <Message.hxx>
#include <Message_Messenger.hxx>
#include <Message_PrinterOStream.hxx>
#include <Poly_Triangulation.hxx>
#include <Standard_Failure.hxx>
#include <Standard_Version.hxx>
#include <STEPControl_Reader.hxx>
#include <STEPControl_Writer.hxx>
#include <TopExp.hxx>
#include <TopExp_Explorer.hxx>
#include <TopLoc_Location.hxx>
#include <TopoDS.hxx>
#include <TopoDS_Compound.hxx>
#include <TopoDS_Edge.hxx>
#include <TopoDS_Face.hxx>
#include <TopoDS_Vertex.hxx>
#include <TopoDS_Wire.hxx>
#include <TopTools_IndexedDataMapOfShapeListOfShape.hxx>
#include <BRepBuilderAPI_Copy.hxx>
#include <ShapeFix_Shape.hxx>
#include <ShapeFix_ShapeTolerance.hxx>
#include <ShapeFix_Wire.hxx>
#include <ShapeUpgrade_UnifySameDomain.hxx>
#include <TopTools_IndexedDataMapOfShapeListOfShape.hxx>
#include <TopTools_IndexedMapOfShape.hxx>
#include <TopTools_MapOfShape.hxx>
#include <TopTools_ListOfShape.hxx>
#include <TopTools_DataMapOfShapeInteger.hxx>

#include <algorithm>
#include <optional>
#include <array>
#include <cmath>
#include <cstdint>
#include <exception>
#include <initializer_list>
#include <memory>
#include <numeric>
#include <sstream>
#include <stdexcept>
#include <string>
#include <vector>

namespace {
thread_local std::string last_error;
constexpr std::size_t max_triangles = 2'000'000;
constexpr std::size_t max_brep_bytes = 64 * 1024 * 1024;

// O OCCT imprime estatísticas (por exemplo, da escrita STEP) no stdout por padrão. A CLI do
// 3dnator usa o stdout para relatórios JSON, então a impressora padrão é removida uma vez.
// Falhas continuam chegando ao Rust pelas exceções e pelos estados IsDone das operações.
[[maybe_unused]] const bool quiet_messenger = [] {
    Message::DefaultMessenger()->RemovePrinters(STANDARD_TYPE(Message_PrinterOStream));
    return true;
}();

// Tipos de origem de uma face do resultado. Os valores fazem parte do ABI com native.rs.
enum Origin : std::int32_t {
    Unknown = 0,   // Sem origem conhecida: a face fica sem nome e não pode ser referenciada.
    Same = 1,      // A mesma face de uma entrada, sem alteração.
    Modified = 2,  // Face de uma entrada recortada/modificada pela operação.
    FromEdge = 3,  // Face nova gerada a partir de uma aresta de entrada (arredondamento etc.).
    Side = 4,      // Face lateral gerada pelo segmento `índice` do perfil.
    StartCap = 5,  // Tampa inicial da extrusão/revolução.
    EndCap = 6,    // Tampa final da extrusão/revolução.
};

struct Shape {
    TopoDS_Shape value;
    // Arestas do perfil na ordem dos registros recebidos de Rust (somente perfis).
    std::vector<TopoDS_Edge> profile_edges;
    // Trios (tipo, entrada, índice) por face do resultado, na ordem de MapShapes.
    std::vector<std::int32_t> origins;
    std::vector<double> mesh;
    // Face de origem de cada triângulo de `mesh`, para seleção gráfica.
    std::vector<std::int32_t> mesh_faces;
    std::string brep;
    // Mapas de índices e adjacência, montados na primeira consulta. `value` só muda durante
    // a construção, antes de qualquer consulta; o objeto não atravessa threads. Remontá-los
    // a cada chamada tornava quadráticas as consultas por aresta: uma placa de circuito
    // importada, com milhares de arestas, levava dezenas de segundos para projetar.
    mutable std::unique_ptr<TopTools_IndexedMapOfShape> edge_map;
    mutable std::unique_ptr<TopTools_IndexedMapOfShape> face_map;
    mutable std::vector<std::int32_t> edge_faces;
    mutable std::unique_ptr<TopTools_IndexedDataMapOfShapeListOfShape> ancestor_map;
};

// Todas as exceções ficam do lado C++; nenhuma atravessa o ABI C/Rust.
template <typename Function>
bool guarded(Function function) noexcept {
    try {
        last_error.clear();
        function();
        return true;
    } catch (const Standard_Failure& error) {
        last_error = error.GetMessageString() ? error.GetMessageString() : "Falha interna do OCCT.";
    } catch (const std::exception& error) {
        last_error = error.what();
    } catch (...) {
        last_error = "Falha nativa desconhecida.";
    }
    return false;
}

// Executa uma construção que preenche `Shape` e valida o resultado como B-rep.
template <typename Function>
Shape* build(Function function) noexcept {
    std::unique_ptr<Shape> result = std::make_unique<Shape>();
    const bool success = guarded([&] {
        function(*result);
        if (result->value.IsNull() || !BRepCheck_Analyzer(result->value).IsValid()) {
            throw std::runtime_error("O resultado não é uma geometria B-rep válida.");
        }
    });
    return success ? result.release() : nullptr;
}

// Isometrias (posição rígida e reflexão) preservam a validade: o resultado é tão válido
// quanto a entrada. Dispensar o BRepCheck aqui permite posicionar sólidos STEP aceitos
// sem verificação para medir, exportar e desenhar, e evita repetir a análise a cada uso.
template <typename Function>
Shape* build_isometry(Function function) noexcept {
    std::unique_ptr<Shape> result = std::make_unique<Shape>();
    const bool success = guarded([&] {
        function(*result);
        if (result->value.IsNull()) throw std::runtime_error("Geometria B-rep ausente.");
    });
    return success ? result.release() : nullptr;
}

// Forma simples, sem histórico: as faces ficam com origem desconhecida.
template <typename Function>
Shape* make_shape(Function function) noexcept {
    return build([&](Shape& shape) { shape.value = function(); });
}

// Entrega uma forma já existente sem repetir o BRepCheck. Serve só para geometria que
// não é construída aqui: sólidos STEP aceitos sem verificação (veja `step_scene.hpp`) e
// B-reps reabertos do projeto, que já passaram pela regra de origem quando foram criados.
// Operações sobre eles continuam validando o próprio resultado em `build`.
template <typename Function>
Shape* adopt_shape(Function function) noexcept {
    std::unique_ptr<Shape> result = std::make_unique<Shape>();
    const bool success = guarded([&] {
        result->value = function();
        if (result->value.IsNull()) throw std::runtime_error("Geometria B-rep ausente.");
    });
    return success ? result.release() : nullptr;
}

TopTools_IndexedMapOfShape map_of(const TopoDS_Shape& shape, TopAbs_ShapeEnum kind) {
    TopTools_IndexedMapOfShape map;
    TopExp::MapShapes(shape, kind, map);
    return map;
}

const TopTools_IndexedMapOfShape& edges_of(const Shape* shape) {
    if (!shape->edge_map) {
        shape->edge_map = std::make_unique<TopTools_IndexedMapOfShape>(map_of(shape->value, TopAbs_EDGE));
    }
    return *shape->edge_map;
}

// Faces vizinhas de cada aresta, pela mesma regra de montagem única.
const TopTools_IndexedDataMapOfShapeListOfShape& ancestors_of(const Shape* shape) {
    if (!shape->ancestor_map) {
        auto map = std::make_unique<TopTools_IndexedDataMapOfShapeListOfShape>();
        TopExp::MapShapesAndAncestors(shape->value, TopAbs_EDGE, TopAbs_FACE, *map);
        shape->ancestor_map = std::move(map);
    }
    return *shape->ancestor_map;
}

const TopTools_IndexedMapOfShape& faces_of(const Shape* shape) {
    if (!shape->face_map) {
        shape->face_map = std::make_unique<TopTools_IndexedMapOfShape>(map_of(shape->value, TopAbs_FACE));
    }
    return *shape->face_map;
}

TopoDS_Edge edge_at(const Shape* shape, std::size_t index) {
    const auto& edges = edges_of(shape);
    if (index >= static_cast<std::size_t>(edges.Extent())) {
        throw std::runtime_error("Aresta inexistente no resultado atual.");
    }
    return TopoDS::Edge(edges(static_cast<int>(index) + 1));
}

// Acumula origens sem sobrescrever a primeira classificação encontrada para cada face.
class OriginTable {
public:
    explicit OriginTable(const TopoDS_Shape& result)
        : faces_(map_of(result, TopAbs_FACE)),
          values_(static_cast<std::size_t>(faces_.Extent()) * 3, 0) {}

    void mark(const TopoDS_Shape& face, Origin kind, int input, int index) {
        if (face.ShapeType() != TopAbs_FACE) {
            return;
        }
        const int position = faces_.FindIndex(face);
        if (position == 0) {
            return;
        }
        auto* slot = &values_[static_cast<std::size_t>(position - 1) * 3];
        if (slot[0] == Unknown) {
            slot[0] = kind;
            slot[1] = input;
            slot[2] = index;
        }
    }

    void mark_all(const TopoDS_Shape& shape, Origin kind, int input, int index) {
        for (TopExp_Explorer explorer(shape, TopAbs_FACE); explorer.More(); explorer.Next()) {
            mark(explorer.Current(), kind, input, index);
        }
    }

    std::vector<std::int32_t> take() { return std::move(values_); }

    // Faces ainda sem origem, com sua posição base 0 na tabela.
    std::vector<std::pair<int, TopoDS_Face>> unknown() const {
        std::vector<std::pair<int, TopoDS_Face>> faces;
        for (int i = 1; i <= faces_.Extent(); ++i) {
            if (values_[static_cast<std::size_t>(i - 1) * 3] == Unknown) {
                faces.emplace_back(i - 1, TopoDS::Face(faces_(i)));
            }
        }
        return faces;
    }

    void set(int position, Origin kind, int input, int index) {
        auto* slot = &values_[static_cast<std::size_t>(position) * 3];
        slot[0] = kind;
        slot[1] = input;
        slot[2] = index;
    }

private:
    TopTools_IndexedMapOfShape faces_;
    std::vector<std::int32_t> values_;
};

// Histórico genérico de uma operação OCCT sobre até duas entradas.
// Ordem de classificação: faces preservadas, faces modificadas e por fim faces geradas por
// arestas. Assim uma face recortada nunca é confundida com uma face nova da operação.
std::vector<std::int32_t> history(BRepBuilderAPI_MakeShape& operation, const TopoDS_Shape& result,
                                  std::initializer_list<const TopoDS_Shape*> inputs) {
    OriginTable table(result);
    int input = 0;
    for (const TopoDS_Shape* source : inputs) {
        const auto faces = map_of(*source, TopAbs_FACE);
        for (int i = 1; i <= faces.Extent(); ++i) {
            table.mark(faces(i), Same, input, i - 1);
        }
        for (int i = 1; i <= faces.Extent(); ++i) {
            if (operation.IsDeleted(faces(i))) {
                continue;
            }
            for (const auto& modified : operation.Modified(faces(i))) {
                table.mark_all(modified, Modified, input, i - 1);
            }
        }
        ++input;
    }
    input = 0;
    for (const TopoDS_Shape* source : inputs) {
        const auto edges = map_of(*source, TopAbs_EDGE);
        for (int i = 1; i <= edges.Extent(); ++i) {
            for (const auto& generated : operation.Generated(edges(i))) {
                table.mark_all(generated, FromEdge, input, i - 1);
            }
        }
        ++input;
    }
    return table.take();
}

// Coordenadas (raio, altura) de um ponto em relação a um eixo.
std::array<double, 2> radial(const gp_Ax1& axis, const gp_Pnt& point) {
    const gp_Vec delta(axis.Location(), point);
    const gp_Vec direction(axis.Direction());
    const double height = delta.Dot(direction);
    return {(delta - direction * height).Magnitude(), height};
}

// O BRepPrimAPI_MakeRevol do OCCT 7.9 não informa em Generated() as faces planas geradas
// por segmentos perpendiculares ao eixo (topos, pisos de rebaixo, fundos de furo). Essas
// faces são identificadas pela definição da revolução: em coordenadas (raio, altura), os
// pontos do contorno de uma face plana assim gerada estão todos sobre o segmento de origem,
// e o centroide deles também. Só segmentos retos perpendiculares ao eixo são candidatos, e
// a correspondência precisa ser exata dentro da tolerância; caso contrário a face continua
// sem nome, e nenhuma outra origem é atribuída.
void match_planar_revolution_faces(OriginTable& table, const Shape* profile, const gp_Ax1& axis) {
    constexpr double tolerance = 1e-6;
    struct Segment {
        std::array<double, 2> a, b;
    };
    std::vector<std::pair<std::size_t, Segment>> candidates;
    for (std::size_t i = 0; i < profile->profile_edges.size(); ++i) {
        const TopoDS_Edge& edge = profile->profile_edges[i];
        BRepAdaptor_Curve curve(edge);
        if (curve.GetType() != GeomAbs_Line) {
            continue;
        }
        TopoDS_Vertex first, last;
        TopExp::Vertices(edge, first, last);
        const auto a = radial(axis, BRep_Tool::Pnt(first));
        const auto b = radial(axis, BRep_Tool::Pnt(last));
        if (std::abs(a[1] - b[1]) < tolerance && std::abs(a[0] - b[0]) > tolerance) {
            candidates.push_back({i, Segment{a, b}});
        }
    }
    for (const auto& [position, face] : table.unknown()) {
        if (BRepAdaptor_Surface(face).GetType() != GeomAbs_Plane) {
            continue;
        }
        // Centroide (raio, altura) de pontos amostrados no contorno da face.
        double r = 0, h = 0;
        int samples = 0;
        for (TopExp_Explorer explorer(face, TopAbs_EDGE); explorer.More(); explorer.Next()) {
            const TopoDS_Edge& edge = TopoDS::Edge(explorer.Current());
            if (BRep_Tool::Degenerated(edge)) {
                continue;
            }
            BRepAdaptor_Curve curve(edge);
            for (int k = 0; k <= 8; ++k) {
                const double t = curve.FirstParameter() +
                                 (curve.LastParameter() - curve.FirstParameter()) * k / 8.0;
                const auto point = radial(axis, curve.Value(t));
                r += point[0];
                h += point[1];
                ++samples;
            }
        }
        if (samples == 0) {
            continue;
        }
        r /= samples;
        h /= samples;
        int match = -1;
        for (const auto& [index, segment] : candidates) {
            const double low = std::min(segment.a[0], segment.b[0]) - tolerance;
            const double high = std::max(segment.a[0], segment.b[0]) + tolerance;
            if (std::abs(h - segment.a[1]) < tolerance && r >= low && r <= high) {
                // Dois segmentos sobrepostos tornariam a origem ambígua: a face fica sem nome.
                match = match == -1 ? static_cast<int>(index) : -2;
            }
        }
        if (match >= 0) {
            table.set(position, Side, 0, match);
        }
    }
}

// Varredura de um perfil: laterais nomeadas pelos segmentos do perfil e tampas pelas
// formas inicial e final. Funciona para prismas e revoluções; para revoluções, as faces
// planas que o OCCT não informa são completadas por `match_planar_revolution_faces`.
template <typename Sweep>
std::vector<std::int32_t> sweep_history(Sweep& sweep, const Shape* profile,
                                        const gp_Ax1* revolution_axis = nullptr) {
    const TopoDS_Shape result = sweep.Shape();
    OriginTable table(result);
    for (std::size_t i = 0; i < profile->profile_edges.size(); ++i) {
        for (const auto& generated : sweep.Generated(profile->profile_edges[i])) {
            table.mark_all(generated, Side, 0, static_cast<int>(i));
        }
    }
    table.mark_all(sweep.FirstShape(), StartCap, 0, 0);
    table.mark_all(sweep.LastShape(), EndCap, 0, 0);
    if (revolution_axis != nullptr) {
        match_planar_revolution_faces(table, profile, *revolution_axis);
    }
    return table.take();
}

// Partes conexas do resultado: sólidos que compartilham ao menos um vértice ficam juntos
// (contatos em linha continuam no mesmo corpo). Ordem pelo primeiro sólido de cada parte em
// `MapShapes`, determinística para a mesma topologia. Sem sólidos, a forma é uma parte só.
std::vector<std::vector<TopoDS_Shape>> connected_pieces(const TopoDS_Shape& value) {
    const auto solids = map_of(value, TopAbs_SOLID);
    const int count = solids.Extent();
    if (count <= 1) {
        return {{value}};
    }
    std::vector<int> parent(static_cast<std::size_t>(count));
    std::iota(parent.begin(), parent.end(), 0);
    const auto root = [&](int i) {
        while (parent[i] != i) {
            parent[i] = parent[parent[i]];
            i = parent[i];
        }
        return i;
    };
    TopTools_DataMapOfShapeInteger owners;
    for (int i = 0; i < count; ++i) {
        const auto vertices = map_of(solids(i + 1), TopAbs_VERTEX);
        for (int v = 1; v <= vertices.Extent(); ++v) {
            if (owners.IsBound(vertices(v))) {
                const int a = root(owners.Find(vertices(v)));
                const int b = root(i);
                parent[std::max(a, b)] = std::min(a, b);
            } else {
                owners.Bind(vertices(v), i);
            }
        }
    }
    std::vector<std::vector<TopoDS_Shape>> pieces;
    std::vector<int> slot(static_cast<std::size_t>(count), -1);
    for (int i = 0; i < count; ++i) {
        const int r = root(i);
        if (slot[r] < 0) {
            slot[r] = static_cast<int>(pieces.size());
            pieces.emplace_back();
        }
        pieces[slot[r]].push_back(solids(i + 1));
    }
    return pieces;
}

void require_profile(const Shape* face) {
    if (face->profile_edges.empty() || face->value.ShapeType() != TopAbs_FACE) {
        throw std::runtime_error("A varredura exige um perfil plano construído pela ponte.");
    }
}
}  // namespace

extern "C" {
const char* nator_last_error() noexcept { return last_error.c_str(); }
const char* nator_version() noexcept { return OCC_VERSION_COMPLETE; }
void nator_release(Shape* shape) noexcept { delete shape; }

Shape* nator_box(double x, double y, double z, double dx, double dy, double dz) noexcept {
    return make_shape([&] { return BRepPrimAPI_MakeBox(gp_Pnt(x, y, z), dx, dy, dz).Shape(); });
}

Shape* nator_cylinder(double x, double y, double z, double radius, double height) noexcept {
    return make_shape([&] {
        return BRepPrimAPI_MakeCylinder(gp_Ax2(gp_Pnt(x, y, z), gp_Dir(0, 0, 1)), radius, height)
            .Shape();
    });
}

// Corte não destrutivo usado pelos ensaios de validação.
Shape* nator_cut(const Shape* body, const Shape* tool) noexcept {
    return build([&](Shape& shape) {
        // Configurar antes de Build evita que o construtor execute um corte destrutivo.
        BRepAlgoAPI_Cut operation;
        TopTools_ListOfShape arguments;
        TopTools_ListOfShape tools;
        arguments.Append(body->value);
        tools.Append(tool->value);
        operation.SetArguments(arguments);
        operation.SetTools(tools);
        operation.SetNonDestructive(true);
        operation.Build();
        if (!operation.IsDone()) {
            throw std::runtime_error("Não foi possível concluir o corte.");
        }
        shape.value = operation.Shape();
        shape.origins = history(operation, shape.value, {&body->value, &tool->value});
    });
}

// Detecta vértices ou arestas com tolerância inflada (> 0,01 mm), que fazem o BOPAlgo
// acusar auto-interseção falsa e descartar silenciosamente um dos sólidos na booleana.
static bool has_inflated_tolerance(const TopoDS_Shape& shape) {
    for (TopExp_Explorer e(shape, TopAbs_VERTEX); e.More(); e.Next()) {
        if (BRep_Tool::Tolerance(TopoDS::Vertex(e.Current())) > 1e-2) return true;
    }
    for (TopExp_Explorer e(shape, TopAbs_EDGE); e.More(); e.Next()) {
        if (BRep_Tool::Tolerance(TopoDS::Edge(e.Current())) > 1e-2) return true;
    }
    return false;
}

// Limita tolerâncias excessivas em uma cópia independente, mantendo a ordem das faces
// e aceitando o resultado somente se o sólido permanecer válido no BRepCheck_Analyzer.
static TopoDS_Shape sanitize_tolerances(const TopoDS_Shape& shape) {
    if (!has_inflated_tolerance(shape)) return shape;
    for (double max_tol : {1e-3, 1e-2}) {
        TopoDS_Shape copy = BRepBuilderAPI_Copy(shape).Shape();
        ShapeFix_ShapeTolerance limiter;
        limiter.LimitTolerance(copy, 1e-7, max_tol);
        if (!copy.IsNull() && BRepCheck_Analyzer(copy).IsValid()) {
            return copy;
        }
    }
    return shape;
}

static double shape_volume(const TopoDS_Shape& shape) {
    GProp_GProps props;
    BRepGProp::VolumeProperties(shape, props, 1e-6);
    return std::abs(props.Mass());
}

Shape* nator_boolean(const Shape* a, const Shape* b, int mode) noexcept {
    return build([&](Shape& shape) {
        if (mode < 0 || mode > 2) {
            throw std::runtime_error("Operação booleana inválida.");
        }
        const double vol_a = shape_volume(a->value);
        const double vol_b = shape_volume(b->value);
        auto volume_sane = [&](const TopoDS_Shape& res) -> bool {
            if (res.IsNull() || !BRepCheck_Analyzer(res).IsValid()) return false;
            const double vol = shape_volume(res);
            if (!std::isfinite(vol)) return false;
            const double tol = 1e-2 * std::max({vol_a, vol_b, 1.0});
            if (mode == 0) {
                return vol + tol >= std::max(vol_a, vol_b) && vol <= vol_a + vol_b + tol;
            }
            if (mode == 1) {
                return vol <= vol_a + tol;
            }
            return vol <= std::min(vol_a, vol_b) + tol;
        };
        auto run = [&](const TopoDS_Shape& left, const TopoDS_Shape& right)
            -> std::unique_ptr<BRepAlgoAPI_BooleanOperation> {
            std::unique_ptr<BRepAlgoAPI_BooleanOperation> op;
            if (mode == 0) {
                op = std::make_unique<BRepAlgoAPI_Fuse>();
            } else if (mode == 1) {
                op = std::make_unique<BRepAlgoAPI_Cut>();
            } else {
                op = std::make_unique<BRepAlgoAPI_Common>();
            }
            TopTools_ListOfShape arguments;
            TopTools_ListOfShape tools;
            arguments.Append(left);
            tools.Append(right);
            op->SetArguments(arguments);
            op->SetTools(tools);
            op->SetNonDestructive(true);
            op->Build();
            return op;
        };
        TopoDS_Shape left = sanitize_tolerances(a->value);
        TopoDS_Shape right = sanitize_tolerances(b->value);
        auto operation = run(left, right);
        if (!operation->IsDone()) {
            throw std::runtime_error("Falha na operação booleana.");
        }
        if (!volume_sane(operation->Shape())) {
            throw std::runtime_error(
                "A operação booleana produziu uma geometria inconsistente.");
        }
        shape.value = operation->Shape();
        shape.origins = history(*operation, shape.value, {&left, &right});
    });
}

// Arredondamento de raio constante em uma ou mais arestas. O OCCT propaga cada contorno
// pelas arestas tangentes contínuas, como pede o README.
Shape* nator_fillet(const Shape* body, const std::size_t* edges, std::size_t count,
                    double radius) noexcept {
    return build([&](Shape& shape) {
        if (count == 0 || count > 1000) {
            throw std::runtime_error("Selecione de 1 a 1000 arestas.");
        }
        BRepFilletAPI_MakeFillet operation(body->value);
        for (std::size_t i = 0; i < count; ++i) {
            operation.Add(radius, edge_at(body, edges[i]));
        }
        operation.Build();
        if (!operation.IsDone()) {
            throw std::runtime_error("Não foi possível arredondar as arestas.");
        }
        shape.value = operation.Shape();
        shape.origins = history(operation, shape.value, {&body->value});
    });
}

// Chanfro simétrico (`angle` <= 0) ou por distância e ângulo. No segundo caso, a distância é
// medida sobre a primeira face adjacente de cada aresta, na ordem topológica do corpo.
Shape* nator_chamfer(const Shape* body, const std::size_t* edges, std::size_t count,
                     double distance, double angle) noexcept {
    return build([&](Shape& shape) {
        if (count == 0 || count > 1000) {
            throw std::runtime_error("Selecione de 1 a 1000 arestas.");
        }
        TopTools_IndexedDataMapOfShapeListOfShape ancestors;
        TopExp::MapShapesAndAncestors(body->value, TopAbs_EDGE, TopAbs_FACE, ancestors);
        BRepFilletAPI_MakeChamfer operation(body->value);
        for (std::size_t i = 0; i < count; ++i) {
            const TopoDS_Edge edge = edge_at(body, edges[i]);
            if (angle <= 0) {
                operation.Add(distance, edge);
                continue;
            }
            const auto* faces = ancestors.Seek(edge);
            if (faces == nullptr || faces->IsEmpty()) {
                throw std::runtime_error("Aresta sem face para medir o chanfro.");
            }
            const auto& faces_in_order = faces_of(body);
            TopoDS_Face reference;
            int best = 0;
            for (const auto& face : *faces) {
                const int index = faces_in_order.FindIndex(face);
                if (index > 0 && (best == 0 || index < best)) {
                    best = index;
                    reference = TopoDS::Face(face);
                }
            }
            operation.AddDA(distance, angle, edge, reference);
        }
        operation.Build();
        if (!operation.IsDone()) {
            throw std::runtime_error("Não foi possível chanfrar as arestas.");
        }
        shape.value = operation.Shape();
        shape.origins = history(operation, shape.value, {&body->value});
    });
}

static bool developable_shell(Shape& output, const TopoDS_Shape& body,
                              const TopTools_ListOfShape& removed, double thickness,
                              bool outward);

// Une faces coplanares vizinhas: só as arestas entre duas faces escolhidas desaparecem.
Shape* nator_merge_faces(const Shape* body, const std::size_t* faces, std::size_t count) noexcept {
    return build([&](Shape& shape) {
        const auto& all = faces_of(body);
        TopTools_MapOfShape chosen;
        for (std::size_t i = 0; i < count; ++i) {
            if (faces[i] >= static_cast<std::size_t>(all.Extent())) {
                throw std::runtime_error("Face inexistente na união de áreas.");
            }
            chosen.Add(all(static_cast<int>(faces[i]) + 1));
        }
        TopTools_IndexedDataMapOfShapeListOfShape ancestors;
        TopExp::MapShapesAndAncestors(body->value, TopAbs_EDGE, TopAbs_FACE, ancestors);
        ShapeUpgrade_UnifySameDomain unifier(body->value, Standard_False, Standard_True,
                                             Standard_False);
        for (int i = 1; i <= ancestors.Extent(); ++i) {
            bool inside = true;
            for (const auto& face : ancestors(i)) {
                inside = inside && chosen.Contains(face);
            }
            if (!inside) {
                unifier.KeepShape(ancestors.FindKey(i));
            }
        }
        unifier.Build();
        shape.value = unifier.Shape();
        OriginTable table(shape.value);
        const auto history = unifier.History();
        for (int i = 1; i <= all.Extent(); ++i) {
            table.mark(all(i), Same, 0, i - 1);
        }
        for (int i = 1; i <= all.Extent(); ++i) {
            for (const auto& modified : history->Modified(all(i))) {
                table.mark_all(modified, Modified, 0, i - 1);
            }
        }
        shape.origins = table.take();
    });
}

// Uniformiza o corpo: corrige micro-fendas e tolerâncias via ShapeFix_Shape e une todas
// as faces e arestas no mesmo domínio geométrico (planas ou curvas) via
// ShapeUpgrade_UnifySameDomain, preservando o volume e o mapeamento estável das faces.
Shape* nator_repair_body(const Shape* body) noexcept {
    return build([&](Shape& shape) {
        const auto& original_faces = faces_of(body);
        auto volume_of = [](const TopoDS_Shape& s) -> double {
            GProp_GProps props;
            BRepGProp::VolumeProperties(s, props, 1e-10);
            return props.Mass();
        };
        const double original_volume = volume_of(body->value);
        auto valid_candidate = [&](const TopoDS_Shape& candidate) -> bool {
            if (candidate.IsNull() || !BRepCheck_Analyzer(candidate).IsValid()) {
                return false;
            }
            const double vol = volume_of(candidate);
            if (!std::isfinite(vol)) {
                return false;
            }
            return std::abs(vol - original_volume) <=
                   1e-3 * std::max(std::abs(original_volume), 1.);
        };

        TopoDS_Shape current = sanitize_tolerances(body->value);
        const auto current_base_faces = map_of(current, TopAbs_FACE);
        const bool sanitized = current_base_faces.Extent() == original_faces.Extent();
        if (!sanitized) {
            current = body->value;
        }
        Handle(ShapeBuild_ReShape) pre_context;
        {
            ShapeFix_Shape fix(current);
            fix.SetPrecision(1e-6);
            fix.SetMinTolerance(1e-7);
            fix.SetMaxTolerance(1e-2);
            if (!fix.FixWireTool().IsNull()) {
                fix.FixWireTool()->FixSmallMode() = Standard_True;
                fix.FixWireTool()->FixGaps3dMode() = Standard_True;
                fix.FixWireTool()->FixGaps2dMode() = Standard_True;
            }
            fix.Perform();
            const TopoDS_Shape fixed = fix.Shape();
            if (valid_candidate(fixed)) {
                current = fixed;
                pre_context = fix.Context();
            }
        }

        Handle(BRepTools_History) unify_history;
        Handle(ShapeBuild_ReShape) post_context;
        {
            ShapeUpgrade_UnifySameDomain unifier(current, Standard_True, Standard_True,
                                                 Standard_True);
            unifier.AllowInternalEdges(Standard_False);
            unifier.SetLinearTolerance(1e-5);
            unifier.SetAngularTolerance(1e-4);
            unifier.Build();
            TopoDS_Shape unified = unifier.Shape();
            Handle(ShapeBuild_ReShape) candidate_post;
            if (!unified.IsNull() && !BRepCheck_Analyzer(unified).IsValid()) {
                ShapeFix_Shape post(unified);
                post.SetPrecision(1e-6);
                post.SetMinTolerance(1e-7);
                post.SetMaxTolerance(1e-2);
                post.Perform();
                if (!post.Shape().IsNull()) {
                    unified = post.Shape();
                    candidate_post = post.Context();
                }
            }
            if (valid_candidate(unified)) {
                current = unified;
                unify_history = unifier.History();
                post_context = candidate_post;
            }
        }

        shape.value = current;
        OriginTable table(shape.value);
        auto mark_final = [&](const TopoDS_Shape& candidate, Origin kind, int index) {
            if (candidate.IsNull()) {
                return;
            }
            const TopoDS_Shape mapped =
                post_context.IsNull() ? candidate : post_context->Apply(candidate);
            table.mark_all(mapped, kind, 0, index);
        };
        for (int i = 1; i <= original_faces.Extent(); ++i) {
            const TopoDS_Shape& base_face =
                sanitized ? current_base_faces(i) : original_faces(i);
            const TopoDS_Shape after_pre =
                pre_context.IsNull() ? base_face : pre_context->Apply(base_face);
            mark_final(after_pre, Same, i - 1);
            if (!unify_history.IsNull()) {
                for (TopExp_Explorer exp(after_pre, TopAbs_FACE); exp.More(); exp.Next()) {
                    for (const auto& modified : unify_history->Modified(exp.Current())) {
                        mark_final(modified, Modified, i - 1);
                    }
                }
            }
        }
        shape.origins = table.take();
    });
}

// Remoção de faces (defeaturing): arredondamentos, chanfros, furos ou ressaltos escolhidos
// somem e as faces vizinhas se estendem até se encontrarem de novo. Um aviso do OCCT indica
// que alguma face não pôde ser removida; nesse caso a operação falha inteira, em vez de
// devolver um sólido removido só em parte.
Shape* nator_remove_faces(const Shape* body, const std::size_t* faces, std::size_t count) noexcept {
    return build([&](Shape& shape) {
        if (count == 0 || count > 1000) {
            throw std::runtime_error("Selecione de 1 a 1000 faces.");
        }
        const auto& all = faces_of(body);
        BRepAlgoAPI_Defeaturing operation;
        operation.SetShape(body->value);
        for (std::size_t i = 0; i < count; ++i) {
            if (faces[i] >= static_cast<std::size_t>(all.Extent())) {
                throw std::runtime_error("Face inexistente na remoção.");
            }
            operation.AddFaceToRemove(all(static_cast<int>(faces[i]) + 1));
        }
        operation.SetToFillHistory(true);
        operation.Build();
        if (!operation.IsDone() || operation.HasErrors()) {
            throw std::runtime_error("Não foi possível remover as faces escolhidas.");
        }
        if (operation.HasWarnings()) {
            throw std::runtime_error(
                "Parte das faces não pôde ser removida: as vizinhas não se encontram sem elas.");
        }
        shape.value = operation.Shape();
        shape.origins = history(operation, shape.value, {&body->value});
    });
}

// Casca com as faces indicadas removidas. Paredes para dentro (espessura negativa no OCCT)
// ou para fora do sólido original.
Shape* nator_shell(const Shape* body, const std::size_t* faces, std::size_t count,
                   double thickness, bool outward) noexcept {
    return build([&](Shape& shape) {
        const auto& all = faces_of(body);
        TopTools_ListOfShape removed;
        for (std::size_t i = 0; i < count; ++i) {
            if (faces[i] >= static_cast<std::size_t>(all.Extent())) {
                throw std::runtime_error("Face inexistente.");
            }
            removed.Append(all(static_cast<int>(faces[i]) + 1));
        }
        if (developable_shell(shape, body->value, removed, thickness, outward)) {
            return;
        }
        // Junção por interseção mantém cantos vivos; a junção padrão (arco) arredondaria os
        // cantos externos de uma casca para fora.
        BRepOffsetAPI_MakeThickSolid operation;
        operation.MakeThickSolidByJoin(body->value, removed, outward ? thickness : -thickness,
                                       1e-6, BRepOffset_Skin, false, false, GeomAbs_Intersection);
        if (!operation.IsDone()) {
            throw std::runtime_error("Falha ao criar casca.");
        }
        shape.value = operation.Shape();
        shape.origins = history(operation, shape.value, {&body->value});
    });
}

// Matriz 3×4 por linhas (rotação | translação), em milímetros.
Shape* nator_transform(const Shape* body, const double* m) noexcept {
    return build_isometry([&](Shape& shape) {
        gp_Trsf transformation;
        transformation.SetValues(m[0], m[1], m[2], m[3], m[4], m[5], m[6], m[7], m[8], m[9], m[10],
                                 m[11]);
        BRepBuilderAPI_Transform operation(body->value, transformation, true);
        shape.value = operation.Shape();
        shape.origins = history(operation, shape.value, {&body->value});
    });
}

// Espelhamento pelo plano (origem, normal). A reflexão inverte a orientação; o
// BRepBuilderAPI_Transform corrige as faces, e o histórico preserva os nomes.
Shape* nator_mirror(const Shape* body, const double* origin, const double* normal) noexcept {
    return build_isometry([&](Shape& shape) {
        gp_Trsf reflection;
        reflection.SetMirror(gp_Ax2(gp_Pnt(origin[0], origin[1], origin[2]),
                                    gp_Dir(normal[0], normal[1], normal[2])));
        BRepBuilderAPI_Transform operation(body->value, reflection, true);
        shape.value = operation.Shape();
        shape.origins = history(operation, shape.value, {&body->value});
    });
}

// Bloco finito do lado para onde a normal aponta, grande o bastante para conter a parte do
// corpo nesse lado. Usado na divisão por plano (interseção com o corpo); um semiespaço
// infinito seria rejeitado pela verificação de validade B-rep.
Shape* nator_half_space(const Shape* body, const double* origin, const double* normal) noexcept {
    return build([&](Shape& shape) {
        Bnd_Box box;
        BRepBndLib::Add(body->value, box);
        if (box.IsVoid()) {
            throw std::runtime_error("Corpo sem extensão para dividir.");
        }
        const double size = std::sqrt(box.SquareExtent()) * 2.0 + 10.0;
        const gp_Pnt center(origin[0], origin[1], origin[2]);
        const gp_Dir direction(normal[0], normal[1], normal[2]);
        const gp_Pln plane(center, direction);
        // Quadrado no plano centrado na projeção do centro da caixa do corpo.
        double xmin, ymin, zmin, xmax, ymax, zmax;
        box.Get(xmin, ymin, zmin, xmax, ymax, zmax);
        const gp_Pnt middle((xmin + xmax) / 2, (ymin + ymax) / 2, (zmin + zmax) / 2);
        double u, v;
        ElSLib::Parameters(plane, middle, u, v);
        const TopoDS_Face face =
            BRepBuilderAPI_MakeFace(plane, u - size, u + size, v - size, v + size).Face();
        BRepPrimAPI_MakePrism prism(face, gp_Vec(direction) * (2 * size), false);
        if (!prism.IsDone()) {
            throw std::runtime_error("Falha ao construir o semiespaço da divisão.");
        }
        shape.value = prism.Shape();
    });
}

// Propriedades de massa com densidade uniforme: volume, área e centro de massa (5 doubles).
bool nator_properties(const Shape* body, double* output) noexcept {
    return guarded([&] {
        GProp_GProps volume;
        BRepGProp::VolumeProperties(body->value, volume, 1e-10);
        GProp_GProps surface;
        BRepGProp::SurfaceProperties(body->value, surface);
        const gp_Pnt center = volume.CentreOfMass();
        output[0] = volume.Mass();
        output[1] = surface.Mass();
        output[2] = center.X();
        output[3] = center.Y();
        output[4] = center.Z();
    });
}

// Medidas de uma face (8 doubles): área, tipo (0 plano, 1 cilindro, 2 cone, 3 esfera,
// 4 toro, 5 outro), raio (cilindro/esfera/toro maior; 0 nos demais), o raio menor do toro
// (posição 3) e, para planos, a normal (3 a 5) e a distância à origem (6).
bool nator_face_measure(const Shape* body, std::size_t index, double* output) noexcept {
    return guarded([&] {
        const auto& faces = faces_of(body);
        if (index >= static_cast<std::size_t>(faces.Extent())) {
            throw std::runtime_error("Face inexistente.");
        }
        const TopoDS_Face face = TopoDS::Face(faces(static_cast<int>(index) + 1));
        GProp_GProps properties;
        BRepGProp::SurfaceProperties(face, properties);
        BRepAdaptor_Surface surface(face);
        std::fill(output, output + 8, 0.0);
        output[0] = properties.Mass();
        switch (surface.GetType()) {
            case GeomAbs_Plane: {
                const gp_Pln plane = surface.Plane();
                gp_Dir normal = plane.Axis().Direction();
                if (face.Orientation() == TopAbs_REVERSED) {
                    normal.Reverse();
                }
                output[1] = 0;
                output[2] = 0;
                output[3] = normal.X();
                output[4] = normal.Y();
                output[5] = normal.Z();
                // Distância assinada do plano à origem ao longo da normal.
                output[6] = gp_Vec(plane.Location().XYZ()).Dot(gp_Vec(normal));
                break;
            }
            case GeomAbs_Cylinder:
                output[1] = 1;
                output[2] = surface.Cylinder().Radius();
                break;
            case GeomAbs_Cone:
                output[1] = 2;
                break;
            case GeomAbs_Sphere:
                output[1] = 3;
                output[2] = surface.Sphere().Radius();
                break;
            case GeomAbs_Torus:
                output[1] = 4;
                output[2] = surface.Torus().MajorRadius();
                output[3] = surface.Torus().MinorRadius();
                break;
            default:
                output[1] = 5;
        }
    });
}

// Medidas de uma aresta (3 doubles): comprimento, tipo (0 reta, 1 círculo, 2 outra) e raio.
// Distância exata ao clicar uma aresta sem nome estável. A consulta pertence ao
// worker; a tesselação serve apenas para reduzir o conjunto às faces vizinhas.
bool nator_edge_distance(const Shape* body,std::size_t index,const double* point,double* distance) noexcept {
    return guarded([&] {
        BRepExtrema_DistShapeShape query(edge_at(body,index),BRepBuilderAPI_MakeVertex(gp_Pnt(point[0],point[1],point[2])).Vertex());
        query.Perform();
        if (!query.IsDone()) throw std::runtime_error("Não foi possível localizar a aresta selecionada.");
        *distance=query.Value();
    });
}

bool nator_edge_measure(const Shape* body, std::size_t index, double* output) noexcept {
    return guarded([&] {
        const TopoDS_Edge edge = edge_at(body, index);
        GProp_GProps properties;
        BRepGProp::LinearProperties(edge, properties);
        BRepAdaptor_Curve curve(edge);
        output[0] = properties.Mass();
        output[1] = curve.GetType() == GeomAbs_Line ? 0 : curve.GetType() == GeomAbs_Circle ? 1 : 2;
        output[2] = curve.GetType() == GeomAbs_Circle ? curve.Circle().Radius() : 0;
    });
}

// Geometria exata de uma aresta (15 doubles): tipo (0 reta, 1 círculo, 2 outra curva),
// início, fim e meio do parâmetro, centro e raio, e 1 se a aresta fecha sobre si.
bool nator_edge_geometry(const Shape* body, std::size_t index, double* output) noexcept {
    return guarded([&] {
        const TopoDS_Edge edge = edge_at(body, index);
        BRepAdaptor_Curve curve(edge);
        const auto type = curve.GetType();
        output[0] = type == GeomAbs_Line ? 0 : type == GeomAbs_Circle ? 1 : 2;
        const double first = curve.FirstParameter();
        const double last = curve.LastParameter();
        const auto store = [&](std::size_t at, const gp_Pnt& p) {
            output[at] = p.X();
            output[at + 1] = p.Y();
            output[at + 2] = p.Z();
        };
        store(1, curve.Value(first));
        store(4, curve.Value(last));
        store(7, curve.Value((first + last) / 2));
        if (type == GeomAbs_Circle) {
            store(10, curve.Circle().Location());
            output[13] = curve.Circle().Radius();
        } else {
            output[10] = output[11] = output[12] = output[13] = 0;
        }
        output[14] = curve.IsClosed() ? 1 : 0;
    });
}

// Ponto de uma aresta em t entre 0 e 1 do parâmetro, para amostrar curvas livres.
bool nator_edge_point(const Shape* body, std::size_t index, double t, double* output) noexcept {
    return guarded([&] {
        BRepAdaptor_Curve curve(edge_at(body, index));
        const gp_Pnt p =
            curve.Value(curve.FirstParameter() + t * (curve.LastParameter() - curve.FirstParameter()));
        output[0] = p.X();
        output[1] = p.Y();
        output[2] = p.Z();
    });
}

// Menor distância entre dois sólidos e os pontos mais próximos (7 doubles).
bool nator_distance(const Shape* a, const Shape* b, double* output) noexcept {
    return guarded([&] {
        BRepExtrema_DistShapeShape distance(a->value, b->value);
        if (!distance.IsDone() || distance.NbSolution() == 0) {
            throw std::runtime_error("Não foi possível medir a distância entre os corpos.");
        }
        const gp_Pnt p = distance.PointOnShape1(1);
        const gp_Pnt q = distance.PointOnShape2(1);
        output[0] = distance.Value();
        output[1] = p.X();
        output[2] = p.Y();
        output[3] = p.Z();
        output[4] = q.X();
        output[5] = q.Y();
        output[6] = q.Z();
    });
}

// Quantidade de partes conexas (veja `connected_pieces`).
bool nator_piece_count(const Shape* body, std::size_t* count) noexcept {
    return guarded([&] { *count = connected_pieces(body->value).size(); });
}

// Parte conexa `index`. Cada face é a mesma face da entrada (origem Same), então os nomes
// estáveis passam inalterados. Subformas de um B-rep aceito dispensam nova verificação.
Shape* nator_piece(const Shape* body, std::size_t index) noexcept {
    return build_isometry([&](Shape& shape) {
        const auto pieces = connected_pieces(body->value);
        if (index >= pieces.size()) {
            throw std::runtime_error("Parte inexistente no resultado.");
        }
        const auto& solids = pieces[index];
        if (solids.size() == 1) {
            shape.value = solids.front();
        } else {
            TopoDS_Compound compound;
            BRep_Builder builder;
            builder.MakeCompound(compound);
            for (const auto& solid : solids) {
                builder.Add(compound, solid);
            }
            shape.value = compound;
        }
        const auto& source = faces_of(body);
        const auto faces = map_of(shape.value, TopAbs_FACE);
        shape.origins.reserve(static_cast<std::size_t>(faces.Extent()) * 3);
        for (int i = 1; i <= faces.Extent(); ++i) {
            const int found = source.FindIndex(faces(i));
            shape.origins.insert(shape.origins.end(),
                                 {found > 0 ? Same : Unknown, 0, found > 0 ? found - 1 : 0});
        }
    });
}

bool nator_volume(const Shape* body, double* volume) noexcept {
    return guarded([&] {
        GProp_GProps properties;
        BRepGProp::VolumeProperties(body->value, properties, 1e-10);
        *volume = properties.Mass();
    });
}

Shape* nator_read_step(const char* path) noexcept {
    return make_shape([&] {
        STEPControl_Reader reader;
        if (reader.ReadFile(path) != IFSelect_RetDone || reader.TransferRoots() <= 0) {
            throw std::runtime_error("Não foi possível importar a geometria STEP.");
        }
        return reader.OneShape();
    });
}

bool nator_write_step(const Shape* body, const char* path) noexcept {
    return guarded([&] {
        STEPControl_Writer writer;
        if (writer.Transfer(body->value, STEPControl_AsIs) != IFSelect_RetDone ||
            writer.Write(path) != IFSelect_RetDone) {
            throw std::runtime_error("Não foi possível exportar a geometria STEP.");
        }
    });
}

// Cones oblíquos das transições são retos do ápice ao arco, mas o gerador de malha espalha
// nós internos que viram ruído no sombreamento. Estas faces saem como leque regular sobre os
// nós do arco, os mesmos da tampa vizinha; as geratrizes só têm os extremos, então a malha
// continua fechada. Devolve falso para as demais faces, que seguem a triangulação comum.
static bool append_apex_fan(const TopoDS_Face& face, const Handle(Poly_Triangulation)& mesh,
                            const TopLoc_Location& location, std::vector<gp_Pnt>& fan) {
    const auto surface = Handle(Geom_BSplineSurface)::DownCast(BRep_Tool::Surface(face));
    if (surface.IsNull() || surface->VDegree() != 1 || surface->NbVPoles() != 2) {
        return false;
    }
    for (int i = 2; i <= surface->NbUPoles(); ++i) {
        if (surface->Pole(i, 2).Distance(surface->Pole(1, 2)) > 1e-9) {
            return false;
        }
    }
    const gp_Pnt apex = surface->Pole(1, 2);
    // Geratrizes tocam o ápice e só têm os extremos. O resto é o arco, que a costura do
    // círculo pode ter dividido em pedaços.
    std::vector<std::vector<gp_Pnt>> pieces;
    for (TopExp_Explorer it(face, TopAbs_EDGE); it.More(); it.Next()) {
        const auto edge = TopoDS::Edge(it.Current());
        if (BRep_Tool::Degenerated(edge)) {
            continue;
        }
        const auto polygon = BRep_Tool::PolygonOnTriangulation(edge, mesh, location);
        if (polygon.IsNull()) {
            return false;
        }
        const auto& nodes = polygon->Nodes();
        std::vector<gp_Pnt> points;
        for (int i = nodes.Lower(); i <= nodes.Upper(); ++i) {
            points.push_back(mesh->Node(nodes(i)).Transformed(location.Transformation()));
        }
        if (points.front().Distance(apex) < 1e-6 || points.back().Distance(apex) < 1e-6) {
            if (points.size() != 2) {
                return false;
            }
        } else {
            pieces.push_back(std::move(points));
        }
    }
    if (pieces.empty()) {
        return false;
    }
    std::vector<gp_Pnt> arc = std::move(pieces.back());
    pieces.pop_back();
    while (!pieces.empty()) {
        bool joined = false;
        for (std::size_t i = 0; i < pieces.size() && !joined; ++i) {
            auto& piece = pieces[i];
            if (piece.back().Distance(arc.back()) < 1e-6) {
                std::reverse(piece.begin(), piece.end());
            }
            if (piece.front().Distance(arc.back()) < 1e-6) {
                arc.insert(arc.end(), piece.begin() + 1, piece.end());
                pieces.erase(pieces.begin() + static_cast<std::ptrdiff_t>(i));
                joined = true;
            }
        }
        if (!joined) {
            std::reverse(arc.begin(), arc.end());
            for (std::size_t i = 0; i < pieces.size() && !joined; ++i) {
                joined = pieces[i].front().Distance(arc.back()) < 1e-6 ||
                         pieces[i].back().Distance(arc.back()) < 1e-6;
            }
            if (!joined) {
                return false;
            }
        }
    }
    if (arc.size() < 2) {
        return false;
    }
    // O sentido vem da triangulação do OCCT, que já respeita a orientação da face.
    gp_XYZ expected(0., 0., 0.);
    for (int i = 1; i <= mesh->NbTriangles(); ++i) {
        int a, b, c;
        mesh->Triangle(i).Get(a, b, c);
        if (face.Orientation() == TopAbs_REVERSED) {
            std::swap(b, c);
        }
        const gp_XYZ first = mesh->Node(a).XYZ();
        expected += (mesh->Node(b).XYZ() - first) ^ (mesh->Node(c).XYZ() - first);
    }
    gp_XYZ actual(0., 0., 0.);
    for (std::size_t i = 0; i + 1 < arc.size(); ++i) {
        actual += (arc[i].XYZ() - apex.XYZ()) ^ (arc[i + 1].XYZ() - apex.XYZ());
    }
    if (expected * actual < 0.) {
        std::reverse(arc.begin(), arc.end());
    }
    for (std::size_t i = 0; i + 1 < arc.size(); ++i) {
        fan.insert(fan.end(), {apex, arc[i], arc[i + 1]});
    }
    return true;
}

}  // extern "C"

static bool negligible_face(const TopoDS_Face& face) {
    GProp_GProps properties;
    BRepGProp::SurfaceProperties(face, properties);
    Bnd_Box box;
    BRepBndLib::Add(face, box);
    const double extent = box.IsVoid() ? 0. : box.SquareExtent();
    return std::abs(properties.Mass()) <= 1e-9 * std::max(extent, 1e-12);
}

// Fora do bloco C: devolve um tipo C++, o que o MSVC recusa com ligação C (C2526).
// Faces de STEP reais (cones e B-splines vindos do Fusion, por exemplo) às vezes fazem o
// BRepMesh falhar na tesselação conjunta, embora sejam válidas. Tenta-se primeiro remalhar a
// própria face com ângulo mais folgado, o que reaproveita a discretização das arestas
// compartilhadas; depois uma cópia NURBS com a qualidade pedida (a geometria é a mesma, só a
// parametrização muda); por fim, deflexões maiores. Devolve a face cuja triangulação vale,
// ou nada para uma face de área nula (uma "lasca" entre duas arestas coincidentes, que
// alguns exportadores deixam em sólidos válidos): ela não tem superfície a desenhar.
static std::optional<TopoDS_Face> triangulated_face(const TopoDS_Face& face, double linear,
                                                    double angular) {
    TopLoc_Location location;
    const auto meshed = [&](const TopoDS_Face& candidate) {
        return !BRep_Tool::Triangulation(candidate, location).IsNull();
    };
    if (meshed(face)) {
        return face;
    }
    if (negligible_face(face)) {
        return std::nullopt;
    }
    const double relaxed = std::max(angular, 0.5);
    BRepMesh_IncrementalMesh(face, linear, false, relaxed, false);
    if (meshed(face)) {
        return face;
    }
    BRepBuilderAPI_NurbsConvert converted(face, true);
    if (converted.IsDone() && converted.Shape().ShapeType() == TopAbs_FACE) {
        const auto nurbs = TopoDS::Face(converted.Shape());
        BRepMesh_IncrementalMesh(nurbs, linear, false, angular, false);
        if (meshed(nurbs)) {
            return nurbs;
        }
    }
    for (const double factor : {2., 4., 10.}) {
        BRepMesh_IncrementalMesh(face, linear * factor, false, relaxed, false);
        if (meshed(face)) {
            return face;
        }
    }
    throw std::runtime_error("Uma face não possui triangulação.");
}

extern "C" {

bool nator_tessellate(Shape* body, double linear, double angular, bool shared_edges) noexcept {
    return guarded([&] {
        BRepMesh_IncrementalMesh mesher(body->value, linear, false, angular, false);
        if (!mesher.IsDone()) {
            throw std::runtime_error("Falha na tesselação do sólido.");
        }
        const auto& faces = faces_of(body);
        const auto complete = [&] {
            for (int index = 1; index <= faces.Extent(); ++index) {
                const auto face = TopoDS::Face(faces(index));
                TopLoc_Location location;
                if (BRep_Tool::Triangulation(face, location).IsNull() && !negligible_face(face)) {
                    return false;
                }
            }
            return true;
        };
        // Recuperar faces no contexto do sólido reaproveita as discretizações das arestas
        // vizinhas. Remalhar só a face que falhou pode trocar seus nós de borda depois que
        // a vizinha já foi copiada, abrindo o STL mesmo quando o B-rep é válido.
        // Não limpar as triangulações: as faces que já atendem à qualidade são conservadas.
        if (shared_edges && !complete()) {
            for (const double factor : {1., 2., 4., 10., 20.}) {
                BRepMesh_IncrementalMesh(body->value, linear * factor, false,
                                        std::max(angular, 0.5), false);
                if (complete()) {
                    break;
                }
            }
        }
        // Construir em memória temporária preserva a malha anterior em caso de falha.
        std::vector<double> positions;
        std::vector<std::int32_t> faces_of_triangles;
        for (int index = 1; index <= faces.Extent(); ++index) {
            const auto meshable = triangulated_face(TopoDS::Face(faces(index)), linear, angular);
            if (!meshable) {
                continue;
            }
            const auto& face = *meshable;
            TopLoc_Location location;
            const auto mesh = BRep_Tool::Triangulation(face, location);
            std::vector<gp_Pnt> fan;
            if (append_apex_fan(face, mesh, location, fan)) {
                for (const auto& point : fan) {
                    positions.insert(positions.end(), {point.X(), point.Y(), point.Z()});
                }
                faces_of_triangles.insert(faces_of_triangles.end(), fan.size() / 3, index - 1);
                continue;
            }
            for (int i = 1; i <= mesh->NbTriangles(); ++i) {
                if (positions.size() / 9 >= max_triangles) {
                    throw std::runtime_error("Tesselação excedeu dois milhões de triângulos.");
                }
                int a, b, c;
                mesh->Triangle(i).Get(a, b, c);
                if (face.Orientation() == TopAbs_REVERSED) {
                    std::swap(b, c);
                }
                for (const int node : {a, b, c}) {
                    const auto point = mesh->Node(node).Transformed(location.Transformation());
                    positions.insert(positions.end(), {point.X(), point.Y(), point.Z()});
                }
                faces_of_triangles.push_back(index - 1);
            }
        }
        if (positions.empty()) {
            throw std::runtime_error("Tesselação vazia.");
        }
        body->mesh.swap(positions);
        body->mesh_faces.swap(faces_of_triangles);
    });
}

std::size_t nator_mesh_size(const Shape* body) noexcept { return body->mesh.size(); }

bool nator_mesh_copy(const Shape* body, double* output, std::size_t length) noexcept {
    return guarded([&] {
        if (length != body->mesh.size()) {
            throw std::runtime_error("Tamanho do destino da malha incorreto.");
        }
        std::copy(body->mesh.begin(), body->mesh.end(), output);
    });
}

bool nator_mesh_faces_copy(const Shape* body, std::int32_t* output, std::size_t length) noexcept {
    return guarded([&] {
        if (length != body->mesh_faces.size()) {
            throw std::runtime_error("Tamanho do destino das faces da malha incorreto.");
        }
        std::copy(body->mesh_faces.begin(), body->mesh_faces.end(), output);
    });
}

// Perfis preservam linhas/arcos/círculos exatos; amostragem é usada somente na apresentação.
// Cada registro tem 11 doubles: tipo (0 linha, 1 arco por três pontos, 2 círculo), três
// pontos/direções e raio. `ends[w]` é o registro final (exclusivo) do contorno `w`.
// `plane` traz origem, normal e eixo U do plano de apoio.
Shape* nator_profile(const double* records, std::size_t count, const std::size_t* ends,
                     std::size_t wires, const double* plane) noexcept {
    return build([&](Shape& shape) {
        if (!wires || !count || count > 1024) {
            throw std::runtime_error("Perfil vazio ou excessivo.");
        }
        std::vector<TopoDS_Wire> contours;
        std::size_t start = 0;
        for (std::size_t w = 0; w < wires; ++w) {
            if (ends[w] <= start || ends[w] > count) {
                throw std::runtime_error("Contorno inválido.");
            }
            BRepBuilderAPI_MakeWire wire;
            for (auto i = start; i < ends[w]; ++i) {
                const double* r = records + i * 11;
                const gp_Pnt a(r[1], r[2], r[3]), b(r[4], r[5], r[6]), c(r[7], r[8], r[9]);
                if (r[0] == 0) {
                    wire.Add(BRepBuilderAPI_MakeEdge(a, b).Edge());
                } else if (r[0] == 1) {
                    wire.Add(BRepBuilderAPI_MakeEdge(GC_MakeArcOfCircle(a, b, c).Value()).Edge());
                } else if (r[0] == 2) {
                    const gp_Ax2 axis(a, gp_Dir(r[4], r[5], r[6]), gp_Dir(r[7], r[8], r[9]));
                    wire.Add(BRepBuilderAPI_MakeEdge(gp_Circ(axis, r[10])).Edge());
                } else {
                    throw std::runtime_error("Tipo de curva inválido.");
                }
                if (!wire.IsDone()) {
                    throw std::runtime_error("Não foi possível construir o contorno.");
                }
                // A aresta pode ser copiada ao compartilhar vértices; guardar a que ficou no
                // contorno mantém a correspondência registro → aresta para o histórico.
                shape.profile_edges.push_back(wire.Edge());
            }
            contours.push_back(wire.Wire());
            start = ends[w];
        }
        const gp_Pln support(gp_Ax3(gp_Pnt(plane[0], plane[1], plane[2]),
                                    gp_Dir(plane[3], plane[4], plane[5]),
                                    gp_Dir(plane[6], plane[7], plane[8])));
        BRepBuilderAPI_MakeFace face(support, contours[0], true);
        for (std::size_t i = 1; i < contours.size(); ++i) {
            face.Add(contours[i]);
        }
        if (!face.IsDone()) {
            throw std::runtime_error("Perfil não forma uma face válida.");
        }
        shape.value = face.Shape();
    });
}

Shape* nator_extrude(const Shape* face, const double* direction) noexcept {
    return build([&](Shape& shape) {
        require_profile(face);
        // Sem cópia: o histórico Generated() é consultado com as arestas originais do perfil.
        BRepPrimAPI_MakePrism prism(face->value, gp_Vec(direction[0], direction[1], direction[2]),
                                    false);
        if (!prism.IsDone()) {
            throw std::runtime_error("Falha na extrusão do perfil.");
        }
        shape.value = prism.Shape();
        shape.origins = sweep_history(prism, face);
    });
}

// Extrusão direta de uma face plana, preservando todos os contornos (inclusive furos).
// A normal orientada para fora define o sinal da distância; a cópia transitória não
// altera o sólido de origem e continua pertencendo exclusivamente a esta chamada.
Shape* nator_extrude_face(const Shape* body, std::size_t index, double from, double to) noexcept {
    return build([&](Shape& shape) {
        const auto& faces = faces_of(body);
        if (index >= static_cast<std::size_t>(faces.Extent()) || !std::isfinite(from) ||
            !std::isfinite(to) || std::abs(to - from) < 1e-7) {
            throw std::runtime_error("Face ou limites de extrusão inválidos.");
        }
        const TopoDS_Face face = TopoDS::Face(faces(static_cast<int>(index) + 1));
        BRepAdaptor_Surface surface(face);
        if (surface.GetType() != GeomAbs_Plane) {
            throw std::runtime_error("Extrusão direta exige uma face plana.");
        }
        gp_Dir normal = surface.Plane().Axis().Direction();
        if (face.Orientation() == TopAbs_REVERSED) normal.Reverse();
        gp_Trsf translation;
        translation.SetTranslation(gp_Vec(normal) * from);
        BRepBuilderAPI_Transform moved(face, translation, true);
        Shape profile;
        profile.value = moved.Shape();
        const auto edges = map_of(face, TopAbs_EDGE);
        const auto& source_edges = edges_of(body);
        std::vector<int> source_indices;
        for (int i = 1; i <= edges.Extent(); ++i) {
            profile.profile_edges.push_back(TopoDS::Edge(moved.ModifiedShape(edges(i))));
            source_indices.push_back(source_edges.FindIndex(edges(i)) - 1);
        }
        BRepPrimAPI_MakePrism prism(profile.value, gp_Vec(normal) * (to - from), false);
        if (!prism.IsDone()) throw std::runtime_error("Falha na extrusão da face.");
        shape.value = prism.Shape();
        shape.origins = sweep_history(prism, &profile);
        // Laterais apontam para a aresta original do corpo, não para a posição
        // transitória na face copiada. Rust deriva nomes das faces adjacentes.
        for (std::size_t i = 0; i + 2 < shape.origins.size(); i += 3) {
            if (shape.origins[i] == Side) shape.origins[i + 2] = source_indices.at(shape.origins[i + 2]);
        }
    });
}

// Uma interseção vazia é uma consulta válida; não passa pela exigência de sólido
// com volume positivo usada nas operações que publicam um corpo no documento.
bool nator_common_volume(const Shape* left, const Shape* right, double* output) noexcept {
    return guarded([&] {
        const TopoDS_Shape a = sanitize_tolerances(left->value);
        const TopoDS_Shape b = sanitize_tolerances(right->value);
        BRepAlgoAPI_Common common(a, b);
        if (!common.IsDone()) throw std::runtime_error("Falha ao consultar a interseção dos sólidos.");
        GProp_GProps properties;
        BRepGProp::VolumeProperties(common.Shape(), properties, 1e-10);
        *output = std::abs(properties.Mass());
    });
}

Shape* nator_revolve(const Shape* face, const double* origin, const double* direction,
                     double angle) noexcept {
    return build([&](Shape& shape) {
        require_profile(face);
        const gp_Ax1 axis(gp_Pnt(origin[0], origin[1], origin[2]),
                          gp_Dir(direction[0], direction[1], direction[2]));
        BRepPrimAPI_MakeRevol revolution(face->value, axis, angle, false);
        if (!revolution.IsDone()) {
            throw std::runtime_error("Falha na revolução do perfil.");
        }
        shape.value = revolution.Shape();
        shape.origins = sweep_history(revolution, face, &axis);
    });
}

std::size_t nator_face_count(const Shape* body) noexcept {
    std::size_t count = 0;
    guarded([&] { count = static_cast<std::size_t>(faces_of(body).Extent()); });
    return count;
}

std::size_t nator_edge_count(const Shape* body) noexcept {
    std::size_t count = 0;
    guarded([&] { count = static_cast<std::size_t>(edges_of(body).Extent()); });
    return count;
}

// Para cada aresta, as duas faces adjacentes (índices base 0). Uma aresta de costura de
// superfície fechada repete a mesma face; aresta livre usa -1 no segundo índice.
// Para cada aresta, 1 quando as duas faces vizinhas se encontram sem quina (normais
// externas iguais no meio da aresta, a menos de 1°), como entre um arredondamento e as faces
// que ele concorda ou entre arredondamentos em cadeia; 0 para quinas, costuras e bordas.
bool nator_smooth_edges(const Shape* body, std::uint8_t* output, std::size_t length) noexcept {
    return guarded([&] {
        const auto& edges = edges_of(body);
        if (length != static_cast<std::size_t>(edges.Extent())) {
            throw std::runtime_error("Destino das arestas suaves inválido.");
        }
        const auto& ancestors = ancestors_of(body);
        const double limit = std::cos(std::acos(-1.0) / 180.0);
        for (int i = 1; i <= edges.Extent(); ++i) {
            output[i - 1] = 0;
            const TopoDS_Edge edge = TopoDS::Edge(edges(i));
            const auto* list = ancestors.Seek(edge);
            if (list == nullptr || BRep_Tool::Degenerated(edge)) {
                continue;
            }
            std::vector<TopoDS_Face> faces;
            for (const auto& face : *list) {
                if (std::none_of(faces.begin(), faces.end(),
                                 [&](const TopoDS_Face& f) { return f.IsSame(face); })) {
                    faces.push_back(TopoDS::Face(face));
                }
            }
            if (faces.size() != 2) {
                continue;
            }
            gp_Vec normals[2];
            bool valid = true;
            for (int k = 0; k < 2 && valid; ++k) {
                double first = 0.0;
                double last = 0.0;
                const Handle(Geom2d_Curve) curve =
                    BRep_Tool::CurveOnSurface(edge, faces[k], first, last);
                if (curve.IsNull()) {
                    valid = false;
                    break;
                }
                const gp_Pnt2d uv = curve->Value((first + last) / 2.0);
                gp_Pnt point;
                gp_Vec normal;
                BRepGProp_Face surface(faces[k]);
                surface.Normal(uv.X(), uv.Y(), point, normal);
                if (normal.Magnitude() < 1e-12) {
                    valid = false;
                    break;
                }
                normals[k] = normal.Normalized();
            }
            if (valid && normals[0].Dot(normals[1]) > limit) {
                output[i - 1] = 1;
            }
        }
    });
}

bool nator_edge_faces(const Shape* body, std::int32_t* output, std::size_t length) noexcept {
    return guarded([&] {
        const auto& edges = edges_of(body);
        const auto& faces = faces_of(body);
        if (length != static_cast<std::size_t>(edges.Extent()) * 2) {
            throw std::runtime_error("Destino da adjacência de arestas inválido.");
        }
        if (body->edge_faces.size() == length) {
            std::copy(body->edge_faces.begin(), body->edge_faces.end(), output);
            return;
        }
        TopTools_IndexedDataMapOfShapeListOfShape ancestors;
        TopExp::MapShapesAndAncestors(body->value, TopAbs_EDGE, TopAbs_FACE, ancestors);
        for (int i = 1; i <= edges.Extent(); ++i) {
            std::vector<std::int32_t> adjacent;
            if (const auto* list = ancestors.Seek(edges(i))) {
                for (const auto& face : *list) {
                    const std::int32_t index = faces.FindIndex(face) - 1;
                    if (index >= 0 &&
                        std::find(adjacent.begin(), adjacent.end(), index) == adjacent.end()) {
                        adjacent.push_back(index);
                    }
                }
            }
            if (adjacent.size() > 2) {
                throw std::runtime_error("Aresta não manifold no sólido.");
            }
            std::int32_t first = -1;
            std::int32_t second = -1;
            if (!adjacent.empty()) {
                first = adjacent[0];
            }
            if (adjacent.size() == 2) {
                second = adjacent[1];
            } else if (adjacent.size() == 1 &&
                       BRep_Tool::IsClosed(TopoDS::Edge(edges(i)), TopoDS::Face(faces(first + 1)))) {
                // Costura de cilindro/esfera: a aresta liga a face a ela mesma.
                second = first;
            }
            const std::size_t slot = static_cast<std::size_t>(i - 1) * 2;
            output[slot] = first;
            output[slot + 1] = second;
        }
        body->edge_faces.assign(output, output + length);
    });
}

std::size_t nator_origins_size(const Shape* body) noexcept { return body->origins.size(); }

bool nator_origins_copy(const Shape* body, std::int32_t* output, std::size_t length) noexcept {
    return guarded([&] {
        if (length != body->origins.size()) {
            throw std::runtime_error("Destino das origens de faces inválido.");
        }
        std::copy(body->origins.begin(), body->origins.end(), output);
    });
}

bool nator_brep_prepare(Shape* body) noexcept {
    return guarded([&] {
        std::ostringstream stream;
        BRepTools::Write(body->value, stream, false, false, TopTools_FormatVersion_CURRENT);
        body->brep = stream.str();
        if (body->brep.size() > max_brep_bytes) {
            throw std::runtime_error("B-rep excede 64 MiB.");
        }
    });
}

std::size_t nator_brep_size(const Shape* body) noexcept { return body->brep.size(); }

bool nator_brep_copy(const Shape* body, char* target, std::size_t size) noexcept {
    return guarded([&] {
        if (size != body->brep.size()) {
            throw std::runtime_error("Destino B-rep inválido.");
        }
        std::copy(body->brep.begin(), body->brep.end(), target);
    });
}

Shape* nator_brep_read(const char* data, std::size_t size) noexcept {
    return adopt_shape([&] {
        if (!size || size > max_brep_bytes) {
            throw std::runtime_error("B-rep vazio ou excessivo.");
        }
        std::istringstream stream(std::string(data, size));
        TopoDS_Shape shape;
        BRep_Builder builder;
        BRepTools::Read(shape, stream, builder);
        if (stream.fail()) {
            throw std::runtime_error("B-rep truncado ou inválido.");
        }
        return shape;
    });
}
}

#include "step_scene.hpp"
#include "projection.hpp"
#include "section.hpp"
#include "annotation.hpp"

#include "surface_appearance.hpp"

#include "support_holes.hpp"

#include "opposite_face.hpp"
#include "contacts.hpp"
#include "rim.hpp"

#include "transitions.hpp"

#include "labels.hpp"
