//! Треугольная сетка рельефа (TIN) и построение исходной плоской триангуляции.
//!
//! Геометрия хранит мировые вершины (`z = SURFACE_Z` на исходном этапе), индексы
//! треугольников `u32`, уникальные рёбра и смежность вершин. Структурные линии
//! становятся обязательными ограничениями триангуляции Делоне (`spade`) и
//! встраиваются в сетку: каждый их сегмент покрывается последовательностью рёбер.
//! Модуль не зависит от GPU, winit и Tauri.

use std::collections::{BTreeSet, HashMap};
use std::fmt;

use glam::{DVec2, Vec3, Vec4};
use spade::{ConstrainedDelaunayTriangulation, Point2, Triangulation};

use crate::mesh::{LineVertex, Vertex};
use crate::scene::SURFACE_Z;
use crate::structural_lines::StructuralLine;

/// Шаг внутренних узлов по умолчанию, в метрах.
pub const DEFAULT_SURFACE_GRID_STEP: f32 = 50.0;
/// Минимальный и максимальный шаг ручного ввода/пресетов на всю сцену, в метрах.
pub const MIN_SURFACE_GRID_STEP: f32 = 20.0;
pub const MAX_SURFACE_GRID_STEP: f32 = 500.0;
/// Пресеты шага для панели управления.
pub const SURFACE_GRID_STEP_PRESETS: [f32; 3] = [100.0, 50.0, 25.0];

/// Цвет линий каркаса треугольной сетки (тёмный графитовый, контрастен на белом
/// и на растрах, отличается от бирюзовых структурных линий).
pub const WIREFRAME_COLOR: Vec4 = Vec4::new(0.16, 0.18, 0.24, 1.0);

/// Допуск слияния совпадающих/слишком близких позиций при построении сетки (1 мм).
pub const POINT_MERGE_EPS: f64 = 1e-3;

/// Маркер «точка линии лежит вне сцены и не имеет вершины сетки» в `point_vertex_indices`.
pub const OUTSIDE_SCENE_VERTEX: u32 = u32::MAX;

/// Минимальная ориентированная площадь треугольника сетки в м² (при проверках).
const MIN_TRIANGLE_AREA: f64 = 1e-6;

/// Привязка встроенной в сетку структурной линии к вершинам триангуляции.
#[derive(Clone, Debug, PartialEq)]
pub struct EmbeddedLineBinding {
    /// Индекс линии в `SceneDocument::structural_lines` на момент построения.
    /// Актуальные текущие индексы встроенных линий (с учётом удалений новых
    /// невстроенных линий) хранятся в `SceneDocument::embedded_line_indices`
    /// в том же порядке позиций, что и эта таблица.
    pub line_index: usize,
    /// Индекс вершины сетки для каждой исходной точки `line.points` (длина равна
    /// `line.points.len()`); для точки вне границ сцены — `OUTSIDE_SCENE_VERTEX`.
    pub point_vertex_indices: Vec<u32>,
}

/// Построенная триангуляция поверхности и связи для последующего редактирования.
#[derive(Clone, Debug, PartialEq)]
pub struct TerrainMesh {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    /// Уникальные ненаправленные рёбра `[min, max]` (`a < b`), отсортированы.
    pub edges: Vec<[u32; 2]>,
    /// Соседние по рёбрам вершины для каждой вершины сетки (отсортированы).
    pub adjacent_vertices: Vec<Vec<u32>>,
    pub embedded_lines: Vec<EmbeddedLineBinding>,
    /// Шаг и снимок линий, из которых построена сетка (для признака устаревания).
    pub built_grid_step: f32,
    pub built_lines: Vec<StructuralLine>,
}

/// Ошибка построения триангуляции (без паник на пользовательском вводе).
#[derive(Clone, Debug, PartialEq)]
pub enum TerrainBuildError {
    InvalidStep(f32),
    InvalidBounds,
    ConstraintConflict,
    Triangulation(String),
    MissingVertex,
}

impl fmt::Display for TerrainBuildError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidStep(step) => write!(
                f,
                "некорректный шаг сетки {step}: допустимо от {MIN_SURFACE_GRID_STEP} до {MAX_SURFACE_GRID_STEP} м"
            ),
            Self::InvalidBounds => write!(f, "некорректные размеры сцены для построения поверхности"),
            Self::ConstraintConflict => write!(
                f,
                "не удалось совместить пересекающиеся ограничения структурных линий в сетке"
            ),
            Self::Triangulation(details) => {
                write!(f, "ошибка триангуляции поверхности: {details}")
            }
            Self::MissingVertex => {
                write!(f, "точка ограничения не найдена среди вершин триангуляции")
            }
        }
    }
}

impl std::error::Error for TerrainBuildError {}

/// Валидирует шаг сетки (конечное число в `MIN..=MAX`).
pub fn is_valid_surface_step(step: f32) -> bool {
    step.is_finite() && (MIN_SURFACE_GRID_STEP..=MAX_SURFACE_GRID_STEP).contains(&step)
}

impl TerrainMesh {
    /// Число треугольников сетки.
    pub fn triangle_count(&self) -> usize {
        self.indices.len() / 3
    }

    /// Встроена ли структурная линия с индексом `line_index` в эту сетку.
    pub fn is_line_embedded(&self, line_index: usize) -> bool {
        self.embedded_lines.iter().any(|b| b.line_index == line_index)
    }

    /// Вершины `LineVertex` каркаса по уникальным рёбрам на `SURFACE_Z`.
    pub fn wireframe_vertices(&self) -> Vec<LineVertex> {
        let mut out = Vec::with_capacity(self.edges.len() * 2);
        for edge in &self.edges {
            let a = self.vertices[edge[0] as usize].position;
            let b = self.vertices[edge[1] as usize].position;
            out.push(LineVertex::new(a, WIREFRAME_COLOR));
            out.push(LineVertex::new(b, WIREFRAME_COLOR));
        }
        out
    }

    /// Проверка геометрических инвариантов сетки: возвращает список проблем
    /// (пустой список — сетка корректна). Все измерения площадей — в `f64`.
    pub fn validate(&self, half_extent: f32, lines: &[StructuralLine]) -> Vec<String> {
        let mut errors = Vec::new();
        let vcount = self.vertices.len();
        if self.adjacent_vertices.len() != vcount {
            errors.push(format!(
                "смежность вершин ({}), не равна числу вершин ({vcount})",
                self.adjacent_vertices.len()
            ));
        }
        if self.indices.is_empty() || !self.indices.len().is_multiple_of(3) {
            errors.push(format!("некорректная длина индексов: {}", self.indices.len()));
            return errors;
        }

        let min_b = -(half_extent as f64) - POINT_MERGE_EPS;
        let max_b = half_extent as f64 + POINT_MERGE_EPS;
        for (i, v) in self.vertices.iter().enumerate() {
            let p = v.position;
            if !p.is_finite() || (p.z - SURFACE_Z).abs() > 0.0 {
                errors.push(format!("вершина {i} вне плоскости Z=0 или неконечна: {p:?}"));
            }
            if (p.x as f64) < min_b || (p.x as f64) > max_b || (p.y as f64) < min_b || (p.y as f64) > max_b {
                errors.push(format!("вершина {i} выходит за границы сцены: {p:?}"));
            }
            if (v.normal - Vec3::Z).length() > 1e-4 {
                errors.push(format!("нормаль вершины {i} не +Z: {:?}", v.normal));
            }
        }

        let mut total_area = 0.0_f64;
        for (t, tri) in self.indices.as_chunks::<3>().0.iter().enumerate() {
            let [a, b, c] = [tri[0] as usize, tri[1] as usize, tri[2] as usize];
            if a >= vcount || b >= vcount || c >= vcount {
                errors.push(format!("треугольник {t} имеет индекс вне вершин: {tri:?}"));
                continue;
            }
            if a == b || b == c || a == c {
                errors.push(format!("треугольник {t} с повторяющимися вершинами: {tri:?}"));
                continue;
            }
            let pa = dxy(self.vertices[a].position);
            let pb = dxy(self.vertices[b].position);
            let pc = dxy(self.vertices[c].position);
            let cross = cross2(pb - pa, pc - pa);
            if cross <= MIN_TRIANGLE_AREA {
                errors.push(format!("вырожденный или не-CCW треугольник {t}: площадь×2 = {cross}"));
            }
            total_area += cross * 0.5;
        }

        let expected_area = 4.0 * (half_extent as f64) * (half_extent as f64);
        if (total_area - expected_area).abs() > expected_area * 1e-6 {
            errors.push(format!(
                "сумма площадей треугольников {total_area} не равна площади сцены {expected_area}"
            ));
        }

        let mut edge_set = BTreeSet::new();
        for edge in &self.edges {
            let [a, b] = [edge[0] as usize, edge[1] as usize];
            if a >= vcount || b >= vcount || a >= b {
                errors.push(format!("некорректное ребро в edges: {edge:?}"));
                continue;
            }
            if !edge_set.insert((a, b)) {
                errors.push(format!("дубликат ребра в edges: {edge:?}"));
            }
        }

        // Каждая привязка ссылается на валидные вершины в позициях точек линии,
        // и каждый клиппированный сегмент покрыт последовательностью рёбер.
        for binding in &self.embedded_lines {
            let Some(line) = lines.get(binding.line_index) else {
                errors.push(format!("привязка к несуществующей линии {}", binding.line_index));
                continue;
            };
            if binding.point_vertex_indices.len() != line.points.len() {
                errors.push(format!(
                    "длина point_vertex_indices ({}) не совпадает с числом точек линии ({})",
                    binding.point_vertex_indices.len(),
                    line.points.len()
                ));
            }
            for (k, &vi) in binding.point_vertex_indices.iter().enumerate() {
                let Some(&p) = line.points.get(k) else { break };
                if point_inside_bounds(DVec2::new(p.x as f64, p.y as f64), half_extent as f64) {
                    if vi == OUTSIDE_SCENE_VERTEX || vi as usize >= vcount {
                        errors.push(format!("нет вершины сетки для точки {k} линии {}", binding.line_index));
                    } else {
                        let vp = dxy(self.vertices[vi as usize].position);
                        let dp = DVec2::new(p.x as f64, p.y as f64);
                        if (vp - dp).length() > POINT_MERGE_EPS * 2.0 {
                            errors.push(format!(
                                "вершина сетки {vi} далеко от точки {k} линии {}: {:?} против {:?}",
                                binding.line_index, vp, dp
                            ));
                        }
                    }
                }
            }

            let ext = half_extent as f64;
            for seg in line.points.windows(2) {
                let a = DVec2::new(seg[0].x as f64, seg[0].y as f64);
                let b = DVec2::new(seg[1].x as f64, seg[1].y as f64);
                if let Some((ca, cb)) = clip_segment(a, b, -ext, ext)
                    && !covered_by_edge_chain(ca, cb, &self.vertices, &self.edges)
                {
                    errors.push(format!(
                        "сегмент линии {} ({a:?}→{b:?}) не покрыт цепочкой рёбер сетки",
                        binding.line_index
                    ));
                }
            }
        }
        errors
    }
}

fn dxy(v: Vec3) -> DVec2 {
    DVec2::new(v.x as f64, v.y as f64)
}

fn cross2(a: DVec2, b: DVec2) -> f64 {
    a.x * b.y - a.y * b.x
}

fn point_inside_bounds(p: DVec2, ext: f64) -> bool {
    p.x.is_finite()
        && p.y.is_finite()
        && p.x >= -ext - POINT_MERGE_EPS
        && p.x <= ext + POINT_MERGE_EPS
        && p.y >= -ext - POINT_MERGE_EPS
        && p.y <= ext + POINT_MERGE_EPS
}

/// Прижимает координаты, попавшие в допуск к границе, ровно к `min`/`max`.
fn snap_to_bounds(p: DVec2, ext: f64) -> DVec2 {
    let snap = |v: f64| {
        if (v + ext).abs() < POINT_MERGE_EPS {
            -ext
        } else if (v - ext).abs() < POINT_MERGE_EPS {
            ext
        } else {
            v
        }
    };
    DVec2::new(snap(p.x), snap(p.y))
}

/// Клиппирование отрезка `a→b` квадратом `[-ext, ext]²` методом Лианга — Барски.
fn clip_segment(a: DVec2, b: DVec2, min: f64, max: f64) -> Option<(DVec2, DVec2)> {
    if !a.is_finite() || !b.is_finite() {
        return None;
    }
    let d = b - a;
    let p = [-d.x, d.x, -d.y, d.y];
    let q = [a.x - min, max - a.x, a.y - min, max - a.y];
    let (mut t0, mut t1) = (0.0_f64, 1.0_f64);
    for i in 0..4 {
        if p[i].abs() < 1e-12 {
            if q[i] < 0.0 {
                return None;
            }
        } else {
            let t = q[i] / p[i];
            if p[i] < 0.0 {
                if t > t1 {
                    return None;
                }
                t0 = t0.max(t);
            } else {
                if t < t0 {
                    return None;
                }
                t1 = t1.min(t);
            }
        }
    }
    (t0 <= t1).then(|| (a + d * t0, a + d * t1))
}

fn segment_intersection(a1: DVec2, b1: DVec2, a2: DVec2, b2: DVec2) -> Option<DVec2> {
    let r = b1 - a1;
    let s = b2 - a2;
    let denom = cross2(r, s);
    if denom.abs() < 1e-12 {
        return None;
    }
    let qp = a2 - a1;
    let t = cross2(qp, s) / denom;
    let u = cross2(qp, r) / denom;
    let margin = 1e-9;
    if t >= -margin && t <= 1.0 + margin && u >= -margin && u <= 1.0 + margin {
        Some(a1 + r * t.clamp(0.0, 1.0))
    } else {
        None
    }
}

/// Покрытие отрезка `ca→cb` последовательностью рёбер сетки без разрывов
/// (жадное покрытие отрезка `[0, len]` интервалами проекций рёбер на сегмент).
fn covered_by_edge_chain(
    ca: DVec2,
    cb: DVec2,
    vertices: &[Vertex],
    edges: &[[u32; 2]],
) -> bool {
    let seg = cb - ca;
    let len = seg.length();
    if len <= POINT_MERGE_EPS {
        return true;
    }
    let dir = seg / len;
    let line_eps = POINT_MERGE_EPS * 3.0;
    let mut intervals: Vec<(f64, f64)> = Vec::new();
    for edge in edges {
        let pa = dxy(vertices[edge[0] as usize].position);
        let pb = dxy(vertices[edge[1] as usize].position);
        let da = pa - ca;
        let db = pb - ca;
        // Проверяем попадание обоих концов ребра в узкий пояс вокруг сегмента.
        let perp_a = (da - dir * da.dot(dir)).length();
        let perp_b = (db - dir * db.dot(dir)).length();
        if perp_a > line_eps || perp_b > line_eps {
            continue;
        }
        let ta = da.dot(dir);
        let tb = db.dot(dir);
        let lo = ta.min(tb).max(-line_eps);
        let hi = ta.max(tb).min(len + line_eps);
        intervals.push((lo.max(0.0), hi.min(len)));
    }
    intervals.sort_by(|a, b| a.0.total_cmp(&b.0));

    let mut covered = 0.0_f64;
    let mut i = 0;
    while covered < len - line_eps {
        let mut reach = covered;
        while i < intervals.len() && intervals[i].0 <= covered + line_eps {
            reach = reach.max(intervals[i].1);
            i += 1;
        }
        if reach <= covered + line_eps {
            return false;
        }
        covered = reach.min(len);
    }
    true
}

/// Пространственный дедупликатор точек `f64` с допуском `POINT_MERGE_EPS`.
struct PointDedup {
    points: Vec<DVec2>,
    cells: HashMap<(i64, i64), Vec<usize>>,
}

impl PointDedup {
    fn new() -> Self {
        Self { points: Vec::new(), cells: HashMap::new() }
    }

    fn cell_of(p: DVec2) -> (i64, i64) {
        (
            (p.x / POINT_MERGE_EPS).floor() as i64,
            (p.y / POINT_MERGE_EPS).floor() as i64,
        )
    }

    fn insert(&mut self, p: DVec2) -> usize {
        let (cx, cy) = Self::cell_of(p);
        for dx in -1..=1 {
            for dy in -1..=1 {
                if let Some(list) = self.cells.get(&(cx + dx, cy + dy)) {
                    for &idx in list {
                        if (self.points[idx] - p).length_squared()
                            <= POINT_MERGE_EPS * POINT_MERGE_EPS
                        {
                            return idx;
                        }
                    }
                }
            }
        }
        let idx = self.points.len();
        self.points.push(p);
        self.cells.entry((cx, cy)).or_default().push(idx);
        idx
    }
}

/// Строит цепочку узлов сегмента `a→b` (крайние узлы `ia`, `ib` фиксированы) и
/// добавляет элементарные ненаправленные рёбра между соседними узлами в `out`.
fn collect_segment_constraints(
    a: DVec2,
    b: DVec2,
    ia: usize,
    ib: usize,
    dedup: &PointDedup,
    out: &mut BTreeSet<(usize, usize)>,
) {
    let seg = b - a;
    let len = seg.length();
    if ia == ib || len <= POINT_MERGE_EPS {
        return;
    }
    let dir = seg / len;
    let pts = &dedup.points;
    let min_x = a.x.min(b.x) - POINT_MERGE_EPS;
    let max_x = a.x.max(b.x) + POINT_MERGE_EPS;
    let min_y = a.y.min(b.y) - POINT_MERGE_EPS;
    let max_y = a.y.max(b.y) + POINT_MERGE_EPS;

    let mut interior: Vec<(f64, usize)> = Vec::new();
    for (u, &p) in pts.iter().enumerate() {
        if u == ia || u == ib {
            continue;
        }
        if p.x < min_x || p.x > max_x || p.y < min_y || p.y > max_y {
            continue;
        }
        let rel = p - a;
        let t = rel.dot(dir);
        if t <= POINT_MERGE_EPS || t >= len - POINT_MERGE_EPS {
            continue;
        }
        let perp = (rel - dir * t).length();
        if perp <= POINT_MERGE_EPS {
            interior.push((t, u));
        }
    }
    interior.sort_by(|x, y| x.0.total_cmp(&y.0));

    let mut chain: Vec<usize> = vec![ia];
    let mut last_t = 0.0_f64;
    for (t, u) in interior {
        if t - last_t >= POINT_MERGE_EPS {
            chain.push(u);
            last_t = t;
        }
    }
    chain.push(ib);
    for pair in chain.windows(2) {
        let (x, y) = (pair[0], pair[1]);
        if x != y {
            out.insert((x.min(y), x.max(y)));
        }
    }
}

impl TerrainMesh {
    /// Строит исходную плоскую сетку на квадрате `half_extent` с регулярными
    /// узлами шага `grid_step` и обязательными ограничениями структурных линий.
    pub fn build(
        half_extent: f32,
        grid_step: f32,
        lines: &[StructuralLine],
    ) -> Result<Self, TerrainBuildError> {
        if !is_valid_surface_step(grid_step) {
            return Err(TerrainBuildError::InvalidStep(grid_step));
        }
        if !half_extent.is_finite() || half_extent <= 0.0 {
            return Err(TerrainBuildError::InvalidBounds);
        }
        let ext = half_extent as f64;
        let h = grid_step as f64;

        // Углы и узлы рамки добавляются первыми: их точные координаты сохраняются
        // при слиянии с близкими точками линий.
        let mut dedup = PointDedup::new();
        let corners = [
            dedup.insert(DVec2::new(-ext, -ext)),
            dedup.insert(DVec2::new(ext, -ext)),
            dedup.insert(DVec2::new(ext, ext)),
            dedup.insert(DVec2::new(-ext, ext)),
        ];

        // Регулярные внутренние узлы и узлы сторон границы сцены.
        let k_max = ((2.0 * ext) / h).ceil() as i64;
        for k in 1..k_max {
            let x = -ext + k as f64 * h;
            if x <= -ext + POINT_MERGE_EPS || x >= ext - POINT_MERGE_EPS {
                continue;
            }
            dedup.insert(DVec2::new(x, -ext));
            dedup.insert(DVec2::new(x, ext));
            dedup.insert(DVec2::new(-ext, x));
            dedup.insert(DVec2::new(ext, x));
            for m in 1..k_max {
                let y = -ext + m as f64 * h;
                if y > -ext + POINT_MERGE_EPS && y < ext - POINT_MERGE_EPS {
                    dedup.insert(DVec2::new(x, y));
                }
            }
        }

        // Клиппированные по сцене сегменты всех линий и точки их взаимных пересечений.
        let mut clipped: Vec<(DVec2, DVec2, usize, usize)> = Vec::new();
        let mut line_point_pts: Vec<Vec<Option<usize>>> = Vec::with_capacity(lines.len());
        for line in lines {
            let mut mapping = Vec::with_capacity(line.points.len());
            for &p in &line.points {
                let dp = DVec2::new(p.x as f64, p.y as f64);
                if point_inside_bounds(dp, ext) {
                    mapping.push(Some(dedup.insert(snap_to_bounds(dp, ext))));
                } else {
                    mapping.push(None);
                }
            }
            line_point_pts.push(mapping);
            for seg in line.points.windows(2) {
                let a = DVec2::new(seg[0].x as f64, seg[0].y as f64);
                let b = DVec2::new(seg[1].x as f64, seg[1].y as f64);
                if let Some((ca, cb)) = clip_segment(a, b, -ext, ext) {
                    let ia = dedup.insert(ca);
                    let ib = dedup.insert(cb);
                    clipped.push((ca, cb, ia, ib));
                }
            }
        }
        for i in 0..clipped.len() {
            for j in (i + 1)..clipped.len() {
                if let Some(p) = segment_intersection(clipped[i].0, clipped[i].1, clipped[j].0, clipped[j].1) {
                    dedup.insert(p);
                }
            }
        }

        // Набор элементарных ограничивающих рёбер без пересечений и перекрытий.
        let mut constraints: BTreeSet<(usize, usize)> = BTreeSet::new();
        let border_pairs = [
            (corners[0], corners[1]),
            (corners[1], corners[2]),
            (corners[2], corners[3]),
            (corners[3], corners[0]),
        ];
        for (ia, ib) in border_pairs {
            let a = dedup.points[ia];
            let b = dedup.points[ib];
            collect_segment_constraints(a, b, ia, ib, &dedup, &mut constraints);
        }
        for &(ca, cb, ia, ib) in &clipped {
            collect_segment_constraints(ca, cb, ia, ib, &dedup, &mut constraints);
        }

        let spade_points: Vec<Point2<f64>> =
            dedup.points.iter().map(|p| Point2::new(p.x, p.y)).collect();
        let edges_input: Vec<[usize; 2]> =
            constraints.iter().map(|&(a, b)| [a, b]).collect();
        let mut conflicts = 0_usize;
        let cdt = ConstrainedDelaunayTriangulation::<Point2<f64>>::try_bulk_load_cdt(
            spade_points,
            edges_input,
            |_| {
                conflicts += 1;
            },
        )
        .map_err(|e| TerrainBuildError::Triangulation(format!("{e:?}")))?;
        if conflicts > 0 || cdt.num_constraints() != constraints.len() {
            return Err(TerrainBuildError::ConstraintConflict);
        }

        let mut positions = vec![Vec3::ZERO; cdt.num_vertices()];
        for v in cdt.vertices() {
            let p = v.position();
            positions[v.index()] = Vec3::new(p.x as f32, p.y as f32, SURFACE_Z);
        }
        let mut mesh_vertex_of_pt = vec![0_u32; dedup.points.len()];
        for (pt_idx, p) in dedup.points.iter().enumerate() {
            let handle = cdt
                .locate_vertex(Point2::new(p.x, p.y))
                .ok_or(TerrainBuildError::MissingVertex)?;
            mesh_vertex_of_pt[pt_idx] = handle.index() as u32;
        }

        let mut indices: Vec<u32> = Vec::with_capacity(cdt.num_inner_faces() * 3);
        for face in cdt.inner_faces() {
            let handles = face.vertices();
            let mut tri = [handles[0].index(), handles[1].index(), handles[2].index()];
            let ps: Vec<DVec2> = handles.iter().map(|h| {
                let p = h.position();
                DVec2::new(p.x, p.y)
            }).collect();
            if cross2(ps[1] - ps[0], ps[2] - ps[0]) < 0.0 {
                tri.swap(1, 2);
            }
            indices.push(tri[0] as u32);
            indices.push(tri[1] as u32);
            indices.push(tri[2] as u32);
        }

        let normals = compute_vertex_normals(&positions, &indices);
        let vertices: Vec<Vertex> = positions
            .into_iter()
            .zip(normals)
            .map(|(position, normal)| Vertex { position, normal })
            .collect();

        let mut edge_set: BTreeSet<(u32, u32)> = BTreeSet::new();
        for tri in indices.as_chunks::<3>().0.iter() {
            for (a, b) in [(tri[0], tri[1]), (tri[1], tri[2]), (tri[2], tri[0])] {
                if a != b {
                    edge_set.insert((a.min(b), a.max(b)));
                }
            }
        }
        let edges: Vec<[u32; 2]> = edge_set.into_iter().map(|(a, b)| [a, b]).collect();
        let mut adjacent_vertices = vec![Vec::new(); vertices.len()];
        for edge in &edges {
            adjacent_vertices[edge[0] as usize].push(edge[1]);
            adjacent_vertices[edge[1] as usize].push(edge[0]);
        }

        let embedded_lines = lines
            .iter()
            .enumerate()
            .map(|(line_index, _line)| {
                let point_vertex_indices = line_point_pts[line_index]
                    .iter()
                    .map(|opt| {
                        opt.map(|pt_idx| mesh_vertex_of_pt[pt_idx])
                            .unwrap_or(OUTSIDE_SCENE_VERTEX)
                    })
                    .collect();
                EmbeddedLineBinding {
                    line_index,
                    point_vertex_indices,
                }
            })
            .collect();

        Ok(Self {
            vertices,
            indices,
            edges,
            adjacent_vertices,
            embedded_lines,
            built_grid_step: grid_step,
            built_lines: lines.to_vec(),
        })
    }
}

/// Пересчитывает сглаженные нормали вершин по индексам треугольников (на плоской
/// сетке даёт `+Z`; для будущего рельефа и этапа высотных правок).
pub fn compute_vertex_normals(positions: &[Vec3], indices: &[u32]) -> Vec<Vec3> {
    let mut acc = vec![Vec3::ZERO; positions.len()];
    for tri in indices.as_chunks::<3>().0.iter() {
        let a = positions[tri[0] as usize];
        let b = positions[tri[1] as usize];
        let c = positions[tri[2] as usize];
        let n = (b - a).cross(c - a);
        for &i in &[tri[0] as usize, tri[1] as usize, tri[2] as usize] {
            acc[i] += n;
        }
    }
    acc.into_iter()
        .map(|n| if n.length_squared() > 1e-20 { n.normalize() } else { Vec3::Z })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec2;
    use crate::scene::SceneDocument;
    use crate::structural_lines::DEFAULT_STRUCTURAL_LINE_COLOR;

    fn line(points: &[[f32; 2]]) -> StructuralLine {
        StructuralLine {
            points: points.iter().map(|p| Vec2::new(p[0], p[1])).collect(),
            color: DEFAULT_STRUCTURAL_LINE_COLOR,
        }
    }

    fn assert_valid(mesh: &TerrainMesh, half_extent: f32, lines: &[StructuralLine]) {
        let errors = mesh.validate(half_extent, lines);
        assert!(errors.is_empty(), "ошибки сетки ({}): {:?}", errors.len(), &errors[..errors.len().min(5)]);
    }

    #[test]
    fn empty_scene_default_step_produces_regular_grid() {
        let mesh = TerrainMesh::build(2000.0, DEFAULT_SURFACE_GRID_STEP, &[]).unwrap();
        // 80×80 квадратов = 6400 квадратов, 12800 треугольников, 81×81 вершин.
        assert_eq!(mesh.vertices.len(), 81 * 81);
        assert_eq!(mesh.triangle_count(), 12_800);
        assert_eq!(mesh.wireframe_vertices().len(), mesh.edges.len() * 2);
        assert_valid(&mesh, 2000.0, &[]);
        for v in &mesh.vertices {
            assert_eq!(v.position.z, SURFACE_Z);
            assert_eq!(v.normal, Vec3::Z);
        }
        for wv in mesh.wireframe_vertices() {
            assert_eq!(wv.position[2], SURFACE_Z);
            assert_eq!(wv.color, WIREFRAME_COLOR.to_array());
        }
    }

    #[test]
    fn slanted_broken_line_is_embedded_as_edge_chain() {
        let lines = vec![line(&[[-1500.0, -1300.0], [120.0, -400.0], [1750.0, 1600.0]])];
        let mesh = TerrainMesh::build(2000.0, 50.0, &lines).unwrap();
        assert_valid(&mesh, 2000.0, &lines);
        assert_eq!(mesh.embedded_lines.len(), 1);
        let binding = &mesh.embedded_lines[0];
        for (k, &vi) in binding.point_vertex_indices.iter().enumerate() {
            assert_ne!(vi, OUTSIDE_SCENE_VERTEX);
            let vp = mesh.vertices[vi as usize].position.truncate();
            assert!((vp - lines[0].points[k]).length() < 0.01);
        }
    }

    #[test]
    fn intersecting_crossing_and_shared_vertex_lines() {
        let lines = vec![
            line(&[[-1900.0, -1900.0], [1900.0, 1900.0]]),
            line(&[[-1900.0, 1900.0], [1900.0, -1900.0]]),
            // Третья проходит ровно через точку пересечения (0, 0) и через чужую вершину (100, 100).
            line(&[[-2000.0, 0.0], [0.0, 0.0], [1000.0, 0.0]]),
        ];
        let mesh = TerrainMesh::build(2000.0, 100.0, &lines).unwrap();
        assert_valid(&mesh, 2000.0, &lines);
        let origin_exists = mesh
            .vertices
            .iter()
            .any(|v| v.position.truncate() == Vec2::new(0.0, 0.0));
        assert!(origin_exists, "точка пересечения линий должна быть вершиной сетки");
    }

    #[test]
    fn overlapping_collinear_duplicate_and_near_points() {
        let lines = vec![
            line(&[[-1000.0, 0.0], [0.0, 0.0], [1000.0, 0.0]]),
            // Перекрывает вторую половину первой и повторяет точку подряд.
            line(&[[0.0, 0.0], [500.0, 0.0], [500.0, 0.0], [1500.0, 0.0]]),
            // Почти совпадающая точка (< 1 мм от существующей).
            line(&[[0.0, 0.0], [500.0, 0.0004]]),
        ];
        let mesh = TerrainMesh::build(2000.0, 50.0, &lines).unwrap();
        assert_valid(&mesh, 2000.0, &lines);
    }

    #[test]
    fn lines_on_border_corners_and_outside_scene() {
        let lines = vec![
            // Вдоль верхней границы сцены.
            line(&[[-2000.0, 2000.0], [0.0, 2000.0], [2000.0, 2000.0]]),
            // Частично за пределами сцены: клиппируется до [-2000, 2000].
            line(&[[-3500.0, -100.0], [-1000.0, 100.0], [4500.0, 300.0]]),
            // Полностью за пределами сцены: не создаёт вершин сетки и не ломает построение.
            line(&[[5000.0, 5000.0], [6000.0, 5500.0]]),
        ];
        let mesh = TerrainMesh::build(2000.0, 50.0, &lines).unwrap();
        assert_valid(&mesh, 2000.0, &lines);
        let outside_binding = &mesh.embedded_lines[2];
        assert!(outside_binding.point_vertex_indices.iter().all(|&v| v == OUTSIDE_SCENE_VERTEX));
    }

    #[test]
    fn min_and_max_steps_produce_valid_meshes() {
        let lines = vec![line(&[[-1800.0, -900.0], [300.0, 700.0], [1900.0, -500.0]])];
        for step in [MIN_SURFACE_GRID_STEP, MAX_SURFACE_GRID_STEP] {
            let mesh = TerrainMesh::build(2000.0, step, &lines).unwrap();
            assert_valid(&mesh, 2000.0, &lines);
            assert_eq!(mesh.built_grid_step, step);
        }
    }

    #[test]
    fn invalid_steps_are_rejected_without_panic() {
        for bad in [0.0, -50.0, 10.0, 19.99, 500.01, 1000.0, f32::NAN, f32::INFINITY] {
            match TerrainMesh::build(2000.0, bad, &[]) {
                Err(TerrainBuildError::InvalidStep(s)) => {
                    assert_eq!(s.to_bits(), bad.to_bits(), "сообщён другой шаг: {s}");
                }
                other => panic!("ожидался InvalidStep для {bad}, получено {other:?}"),
            }
        }
        assert!(is_valid_surface_step(20.0) && is_valid_surface_step(500.0));
    }

    #[test]
    fn document_removal_renumbers_embedded_indices_without_touching_mesh_arc() {
        let l0 = line(&[[-100.0, 0.0], [100.0, 0.0]]);
        let l1 = line(&[[0.0, -100.0], [0.0, 100.0]]);
        let l2 = line(&[[-200.0, 200.0], [200.0, 200.0]]);
        let lines = vec![l0, l1, l2];
        let mut scene = SceneDocument::new();
        scene.structural_lines = lines.clone();
        scene.terrain = Some(std::sync::Arc::new(TerrainMesh::build(2000.0, 100.0, &lines).unwrap()));
        scene.embedded_line_indices = vec![0, 2]; // встроены 0 и 2, линия 1 — новая невстроенная
        let mesh_arc = scene.terrain.clone().unwrap();

        scene.remove_structural_line(1);
        assert_eq!(scene.embedded_line_indices, vec![0, 1]);
        assert!(scene.is_structural_line_embedded(0) && scene.is_structural_line_embedded(1));
        assert!(std::sync::Arc::ptr_eq(&mesh_arc, scene.terrain.as_ref().unwrap()));
        assert_eq!(scene.terrain.as_ref().unwrap().built_lines, lines);
    }

    #[test]
    fn half_extent_from_scene_constant_used_by_default() {
        let scene = SceneDocument::new();
        let mesh = TerrainMesh::build(scene.half_extent, scene.surface_grid_step, &scene.structural_lines).unwrap();
        assert!(scene.surface_grid_step == DEFAULT_SURFACE_GRID_STEP);
        assert_valid(&mesh, scene.half_extent, &[]);
    }
}
